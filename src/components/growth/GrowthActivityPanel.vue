<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { NButton, useDialog } from "naive-ui";
import {
  Bold,
  CircleAlert,
  ImagePlus,
  Italic,
  List,
  ListOrdered,
  PartyPopper,
  RefreshCw,
  Send,
  Underline,
} from "lucide-vue-next";

import { errorText } from "../../api/ipc";
import { useAuthStore } from "../../stores/auth";
import { useGrowthStore } from "../../stores/growth";
import { useStudioStore } from "../../stores/studio";
import { askConfirm, isBlankActivityHtml } from "../../utils/growth";
import GrowthTermField from "./GrowthTermField.vue";

const props = defineProps<{ active: boolean }>();

const auth = useAuthStore();
const growth = useGrowthStore();
const studio = useStudioStore();
const dialog = useDialog();

const MAX_IMAGE_BYTES = 10 * 1024 * 1024;
/** 与文件选择框 accept 保持一致；粘贴/拖入的图片同样受此限制。 */
const ALLOWED_IMAGE_TYPES = new Set([
  "image/png",
  "image/jpeg",
  "image/gif",
  "image/webp",
  "image/bmp",
]);

const editorEl = ref<HTMLDivElement | null>(null);
const fileInput = ref<HTMLInputElement | null>(null);
const hasContent = ref(false);
const uploaded = ref<{ name: string; url: string }[]>([]);
const activityId = ref(newActivityId());
const confirming = ref(false);
let savedRange: Range | null = null;
/** 组件已卸载：上传循环据此停止，且不再操作已不存在的编辑器。 */
let disposed = false;

const readonly = computed(() => auth.demo);
const uploading = computed(() => growth.imageUploading > 0);
const saving = computed(() => growth.activitySaving);
const busy = computed(() => uploading.value || saving.value);
const submitDisabled = computed(
  () => !hasContent.value || busy.value || confirming.value || !growth.canSubmit,
);

onBeforeUnmount(() => {
  disposed = true;
});

/** 供页面离开守卫判断是否有未提交的正文或已上传图片。 */
function hasDraft(): boolean {
  if (readonly.value) return false;
  return hasContent.value || uploaded.value.length > 0 || uploading.value;
}

defineExpose({ hasDraft });

/** 编辑器仍挂载在文档中时才返回，避免对已卸载节点执行 execCommand。 */
function liveEditor(): HTMLDivElement | null {
  if (disposed) return null;
  const el = editorEl.value;
  return el && el.isConnected ? el : null;
}

function newActivityId(): string {
  const alphabet =
    "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
  const bytes = new Uint8Array(32);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (byte) => alphabet[byte % alphabet.length]).join("");
}

watch(
  () => props.active,
  (active) => {
    if (active && !growth.activitiesLoaded && !growth.activitiesLoading) {
      void growth.loadActivities();
    }
  },
  { immediate: true },
);

function selectionInsideEditor(): boolean {
  const el = editorEl.value;
  const sel = window.getSelection();
  if (!el || !sel || sel.rangeCount === 0) return false;
  return el.contains(sel.getRangeAt(0).commonAncestorContainer);
}

function saveSelection(): void {
  if (!selectionInsideEditor()) return;
  const sel = window.getSelection();
  if (sel) savedRange = sel.getRangeAt(0).cloneRange();
}

/**
 * 让编辑器获得焦点并恢复选区。键盘操作工具栏时焦点在按钮上，
 * 必须先把焦点还给编辑器，execCommand 才会作用于正文。
 */
function restoreSelection(): boolean {
  const el = liveEditor();
  if (!el) return false;
  const sel = window.getSelection();
  // focus() 可能把光标移到开头，先记下当前（或上次保存的）选区。
  let range: Range | null = null;
  if (selectionInsideEditor() && sel) {
    range = sel.getRangeAt(0).cloneRange();
  } else if (savedRange && el.contains(savedRange.commonAncestorContainer)) {
    range = savedRange;
  }
  if (document.activeElement !== el) el.focus();
  if (!sel) return true;
  if (!range) {
    range = document.createRange();
    range.selectNodeContents(el);
    range.collapse(false);
  }
  sel.removeAllRanges();
  sel.addRange(range);
  return true;
}

function syncContent(): void {
  const el = editorEl.value;
  if (!el) return;
  hasContent.value = !isBlankActivityHtml(el.innerHTML);
  saveSelection();
}

function normalizeEmpty(): void {
  const el = editorEl.value;
  if (!el) return;
  if (isBlankActivityHtml(el.innerHTML)) {
    el.innerHTML = "";
    hasContent.value = false;
    savedRange = null;
  } else {
    saveSelection();
  }
}

function exec(command: string): void {
  if (readonly.value) return;
  if (!restoreSelection()) return;
  document.execCommand(command, false);
  syncContent();
}

function pickImage(): void {
  if (readonly.value || busy.value) return;
  saveSelection();
  fileInput.value?.click();
}

function readAsDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result ?? ""));
    reader.onerror = () => reject(new Error("读取图片失败"));
    reader.readAsDataURL(file);
  });
}

function onFilesPicked(event: Event): void {
  const input = event.target as HTMLInputElement;
  const files = Array.from(input.files ?? []);
  input.value = "";
  void uploadImages(files);
}

/** 选择/粘贴/拖入的图片统一走这里：逐张校验、上传并插入正文。 */
async function uploadImages(files: File[]): Promise<void> {
  if (!files.length || readonly.value) return;
  for (const file of files) {
    // 卸载后停止后续上传。
    if (disposed) return;
    if (!ALLOWED_IMAGE_TYPES.has(file.type)) {
      studio.showToast("error", "仅支持 PNG / JPG / GIF / WEBP / BMP 图片");
      continue;
    }
    if (file.size > MAX_IMAGE_BYTES) {
      studio.showToast("error", `${file.name || "图片"} 超过 10 MB，已跳过`);
      continue;
    }
    try {
      const dataUrl = await readAsDataUrl(file);
      if (disposed) return;
      const result = await growth.uploadActivityImage(
        activityId.value,
        file.name || `image-${Date.now()}.${file.type.split("/")[1] || "png"}`,
        dataUrl,
      );
      // 上传期间组件可能已卸载，编辑器不在了就不再插入。
      if (!liveEditor()) return;
      uploaded.value = [...uploaded.value, result];
      if (!restoreSelection()) return;
      document.execCommand("insertImage", false, result.url);
      syncContent();
    } catch (error) {
      if (disposed) return;
      studio.showToast("error", errorText(error));
    }
  }
}

function imageFilesOf(data: DataTransfer | null): File[] {
  if (!data) return [];
  return Array.from(data.files ?? []).filter((file) => file.type.startsWith("image/"));
}

/** 粘贴时不接受外部 HTML/图片链接：图片文件走上传，其余只插入纯文本。 */
function onPaste(event: ClipboardEvent): void {
  event.preventDefault();
  if (readonly.value) return;
  const data = event.clipboardData;
  const images = imageFilesOf(data);
  if (images.length) {
    if (busy.value) {
      studio.showToast("info", "图片正在上传，请稍候再粘贴");
      return;
    }
    saveSelection();
    void uploadImages(images);
    return;
  }
  const text = data?.getData("text/plain") ?? "";
  if (!text) return;
  document.execCommand("insertText", false, text);
  syncContent();
}

/** 拖入同样只接受图片文件或纯文本，避免带入外部 HTML。 */
function onDrop(event: DragEvent): void {
  event.preventDefault();
  if (readonly.value) return;
  const data = event.dataTransfer;
  const images = imageFilesOf(data);
  if (images.length) {
    if (busy.value) {
      studio.showToast("info", "图片正在上传，请稍候");
      return;
    }
    void uploadImages(images);
    return;
  }
  const text = data?.getData("text/plain") ?? "";
  if (!text || !restoreSelection()) return;
  document.execCommand("insertText", false, text);
  syncContent();
}

function resetForm(): void {
  const el = editorEl.value;
  if (el) el.innerHTML = "";
  uploaded.value = [];
  hasContent.value = false;
  savedRange = null;
  activityId.value = newActivityId();
}

/** 只取仍留在正文中的已上传图片（用户可能在编辑器里删掉了某张图）；按 src 属性精确比对。 */
function imagesInEditor(el: HTMLElement): string[] {
  const srcs = new Set(
    Array.from(el.querySelectorAll("img"), (img) => img.getAttribute("src") ?? ""),
  );
  return uploaded.value.filter((item) => srcs.has(item.url)).map((item) => item.name);
}

/** 校验后弹出确认框；活动提交后无法修改或删除。 */
async function confirmSubmit(): Promise<void> {
  const el = liveEditor();
  if (!el || readonly.value || busy.value || confirming.value) return;
  if (isBlankActivityHtml(el.innerHTML)) {
    studio.showToast("info", "请填写活动内容");
    return;
  }
  const ctx = growth.context;
  if (!growth.canSubmit || !ctx) {
    studio.showToast("warning", "未找到当前学期，暂无法提交");
    return;
  }
  const imageCount = imagesInEditor(el).length;
  confirming.value = true;
  let ok = false;
  try {
    ok = await askConfirm(dialog, {
      kind: "info",
      title: "确认提交活动记录？",
      content: `将向「${ctx.term_name}」提交这条活动记录（${
        imageCount ? `含 ${imageCount} 张图片` : "不含图片"
      }），提交后无法修改或删除。`,
      positiveText: "提交",
      negativeText: "再想想",
    });
  } finally {
    confirming.value = false;
  }
  if (!ok) return;
  if (!growth.canSubmit || growth.context?.term_id !== ctx.term_id) {
    studio.showToast("warning", "学期信息已变化，请重新确认后提交");
    return;
  }
  await submit();
}

async function submit(): Promise<void> {
  const el = liveEditor();
  if (!el || busy.value) return;
  const html = el.innerHTML;
  if (isBlankActivityHtml(html)) {
    studio.showToast("info", "请填写活动内容");
    return;
  }
  const images = imagesInEditor(el);
  try {
    const result = await growth.createActivity({
      activity_id: activityId.value,
      content_html: html,
      images,
    });
    if (result === "uncertain") {
      studio.showToast(
        "warning",
        "网络异常，活动记录可能已提交，请刷新列表确认后再重试",
      );
      return;
    }
    studio.showToast("success", "活动记录已提交");
    resetForm();
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

async function refresh(): Promise<void> {
  await growth.loadActivities();
}
</script>

<template>
  <div class="growth-grid">
    <section class="growth-card growth-col-left">
      <div class="growth-card-head">
        <span class="growth-icon"><PartyPopper :size="21" :stroke-width="1.7" /></span>
        <h2 class="growth-card-title">新增活动</h2>
      </div>
      <div class="growth-form">
        <GrowthTermField />

        <div class="growth-field">
          <span class="growth-field-label">活动内容</span>
          <div class="editor-shell">
            <!-- mousedown.prevent 保留正文选区；动作放在 click 上，键盘 Enter/空格同样可用。 -->
            <div class="editor-toolbar" role="toolbar" aria-label="活动内容格式">
              <button
                type="button"
                class="editor-btn"
                title="加粗"
                aria-label="加粗"
                :disabled="readonly"
                @mousedown.prevent
                @click="exec('bold')"
              >
                <Bold :size="16" :stroke-width="1.8" />
              </button>
              <button
                type="button"
                class="editor-btn"
                title="斜体"
                aria-label="斜体"
                :disabled="readonly"
                @mousedown.prevent
                @click="exec('italic')"
              >
                <Italic :size="16" :stroke-width="1.8" />
              </button>
              <button
                type="button"
                class="editor-btn"
                title="下划线"
                aria-label="下划线"
                :disabled="readonly"
                @mousedown.prevent
                @click="exec('underline')"
              >
                <Underline :size="16" :stroke-width="1.8" />
              </button>
              <span class="editor-sep" />
              <button
                type="button"
                class="editor-btn"
                title="无序列表"
                aria-label="无序列表"
                :disabled="readonly"
                @mousedown.prevent
                @click="exec('insertUnorderedList')"
              >
                <List :size="16" :stroke-width="1.8" />
              </button>
              <button
                type="button"
                class="editor-btn"
                title="有序列表"
                aria-label="有序列表"
                :disabled="readonly"
                @mousedown.prevent
                @click="exec('insertOrderedList')"
              >
                <ListOrdered :size="16" :stroke-width="1.8" />
              </button>
              <span class="editor-sep" />
              <button
                type="button"
                class="editor-btn"
                title="插入图片"
                aria-label="插入图片"
                :disabled="busy || readonly"
                @mousedown.prevent
                @click="pickImage"
              >
                <ImagePlus :size="16" :stroke-width="1.8" />
              </button>
              <span v-if="uploading" class="editor-uploading">正在上传图片…</span>
            </div>
            <div
              ref="editorEl"
              class="editor-content"
              :class="{ readonly }"
              :contenteditable="readonly ? 'false' : 'true'"
              role="textbox"
              aria-multiline="true"
              aria-label="活动内容"
              :aria-readonly="readonly"
              spellcheck="false"
              :data-placeholder="
                readonly ? '示例模式不可提交' : '记录本次养成活动的真实经历，可插入或粘贴图片…'
              "
              @input="syncContent"
              @keyup="saveSelection"
              @mouseup="saveSelection"
              @blur="normalizeEmpty"
              @paste="onPaste"
              @dragover.prevent
              @drop="onDrop"
            />
            <input
              ref="fileInput"
              type="file"
              accept="image/png,image/jpeg,image/gif,image/webp,image/bmp"
              multiple
              class="editor-file"
              @change="onFilesPicked"
            />
          </div>
        </div>

        <div class="growth-form-foot">
          <span class="growth-hint">
            活动内容会提交到上方学期，提交后无法修改或删除；图片支持 PNG / JPG / GIF / WEBP / BMP。
          </span>
          <NButton
            type="primary"
            class="growth-submit"
            :loading="saving"
            :disabled="submitDisabled"
            @click="confirmSubmit"
          >
            <template #icon><Send :size="16" :stroke-width="1.8" /></template>
            提交活动
          </NButton>
        </div>
      </div>
    </section>

    <section class="growth-card growth-col-right">
      <div class="growth-card-head">
        <span class="growth-icon"><PartyPopper :size="21" :stroke-width="1.7" /></span>
        <h2 class="growth-card-title">活动记录</h2>
        <span class="growth-card-sub">{{ growth.activities.length }} 条</span>
        <span class="grow" />
        <button
          type="button"
          class="growth-icon-btn"
          title="刷新活动记录"
          aria-label="刷新活动记录"
          :disabled="growth.activitiesLoading"
          @click="refresh"
        >
          <RefreshCw :size="17" :stroke-width="1.7" />
        </button>
      </div>

      <div
        v-if="growth.activitiesLoading && !growth.activities.length"
        class="growth-list"
      >
        <div v-for="i in 3" :key="i" class="growth-skel" />
      </div>
      <div v-else-if="growth.activitiesError" class="growth-state">
        <CircleAlert :size="30" :stroke-width="1.5" class="growth-state-icon" />
        <p class="growth-error">{{ growth.activitiesError }}</p>
        <NButton size="small" @click="refresh">重试</NButton>
      </div>
      <div v-else-if="!growth.activities.length" class="growth-state">
        <PartyPopper :size="32" :stroke-width="1.4" class="growth-state-icon" />
        <strong>暂无活动记录</strong>
        <p>在左侧填写本次养成活动内容后提交。</p>
      </div>
      <div v-else class="growth-list">
        <article
          v-for="(item, index) in growth.activities"
          :key="item.id || `${item.term_name}-${index}`"
          class="growth-record"
        >
          <div class="growth-record-head">
            <span class="growth-record-title">
              {{ item.term_name || "学期活动" }}
            </span>
            <span class="activity-head-right">
              <span
                v-if="!item.flag"
                class="activity-flag"
                title="该学期活动记录有待关注事项"
              >
                <CircleAlert :size="12" :stroke-width="2" aria-hidden="true" />
                待关注
              </span>
              <span class="growth-record-score nums">
                {{ item.score || "0.00" }} 分
              </span>
            </span>
          </div>
          <p class="growth-record-meta">
            参加活动篇数：<span class="nums">{{ item.count || "0" }}</span>
          </p>
        </article>
      </div>
    </section>
  </div>
</template>

<style scoped>
.editor-shell {
  border: 1px solid var(--border);
  border-radius: 10px;
  background: var(--surface);
  overflow: hidden;
}

.editor-shell:focus-within {
  border-color: var(--accent);
  box-shadow: 0 0 0 2px rgba(36, 34, 32, 0.14);
}

[data-theme="dark"] .editor-shell:focus-within {
  box-shadow: 0 0 0 2px rgba(242, 239, 233, 0.16);
}

.editor-toolbar {
  display: flex;
  align-items: center;
  gap: 2px;
  padding: 5px 6px;
  border-bottom: 1px solid var(--border);
  background: var(--bg);
  flex-wrap: wrap;
}

.editor-btn {
  width: 30px;
  height: 28px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 7px;
  background: transparent;
  color: var(--text-soft);
  cursor: pointer;
}

.editor-btn:hover:not(:disabled) {
  background: var(--hover);
  color: var(--text);
}

.editor-btn:disabled {
  opacity: 0.45;
  cursor: default;
}

.editor-sep {
  width: 1px;
  height: 16px;
  margin: 0 4px;
  background: var(--border);
}

.editor-uploading {
  font-size: 12px;
  color: var(--text-soft);
  margin-left: 6px;
}

.editor-content {
  min-height: 128px;
  max-height: 280px;
  overflow-y: auto;
  padding: 10px 12px;
  font-size: 14px;
  line-height: 1.7;
  color: var(--text);
  outline: none;
  word-break: break-word;
}

.editor-content:empty::before {
  content: attr(data-placeholder);
  color: var(--text-soft);
  pointer-events: none;
}

.editor-content :deep(img) {
  max-width: 100%;
  border-radius: 8px;
  display: block;
  margin: 8px 0;
}

.editor-content :deep(p) {
  margin: 0 0 6px;
}

.editor-content :deep(ul),
.editor-content :deep(ol) {
  margin: 4px 0 6px;
  padding-left: 22px;
}

.editor-file {
  display: none;
}

.activity-head-right {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}

.activity-flag {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  height: 20px;
  padding: 0 7px;
  border-radius: 999px;
  background: var(--amber-soft);
  color: var(--amber);
  font-size: 12px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
}

.editor-content.readonly {
  cursor: default;
  opacity: 0.7;
}
</style>
