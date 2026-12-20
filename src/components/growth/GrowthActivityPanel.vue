<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { NButton } from "naive-ui";
import {
  Bold,
  CalendarCheck,
  CircleAlert,
  ImagePlus,
  Italic,
  List,
  ListOrdered,
  PartyPopper,
  RefreshCw,
  Save,
  Underline,
} from "lucide-vue-next";

import { errorText } from "../../api/ipc";
import { useAuthStore } from "../../stores/auth";
import { useGrowthStore } from "../../stores/growth";
import { useStudioStore } from "../../stores/studio";
import { isBlankActivityHtml } from "../../utils/growth";

const props = defineProps<{ active: boolean }>();

const auth = useAuthStore();
const growth = useGrowthStore();
const studio = useStudioStore();

const MAX_IMAGE_BYTES = 10 * 1024 * 1024;

const editorEl = ref<HTMLDivElement | null>(null);
const fileInput = ref<HTMLInputElement | null>(null);
const hasContent = ref(false);
const uploaded = ref<{ name: string; url: string }[]>([]);
const activityId = ref(newActivityId());
let savedRange: Range | null = null;

const uploading = computed(() => growth.imageUploading > 0);
const saving = computed(() => growth.activitySaving);
const busy = computed(() => uploading.value || saving.value);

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

function restoreSelection(): void {
  const el = editorEl.value;
  if (!el) return;
  if (selectionInsideEditor()) return;
  el.focus();
  const sel = window.getSelection();
  if (!sel) return;
  if (savedRange && el.contains(savedRange.commonAncestorContainer)) {
    sel.removeAllRanges();
    sel.addRange(savedRange);
  } else {
    const range = document.createRange();
    range.selectNodeContents(el);
    range.collapse(false);
    sel.removeAllRanges();
    sel.addRange(range);
  }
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
  restoreSelection();
  document.execCommand(command, false);
  syncContent();
}

function pickImage(): void {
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

async function onFilesPicked(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement;
  const files = Array.from(input.files ?? []);
  input.value = "";
  if (!files.length) return;
  for (const file of files) {
    if (!file.type.startsWith("image/")) {
      studio.showToast("error", "仅支持图片文件");
      continue;
    }
    if (file.size > MAX_IMAGE_BYTES) {
      studio.showToast("error", `${file.name} 超过 10 MB，已跳过`);
      continue;
    }
    try {
      const dataUrl = await readAsDataUrl(file);
      const result = await growth.uploadActivityImage(
        activityId.value,
        file.name,
        dataUrl,
      );
      uploaded.value = [...uploaded.value, result];
      restoreSelection();
      document.execCommand("insertImage", false, result.url);
      syncContent();
    } catch (error) {
      studio.showToast("error", errorText(error));
    }
  }
}

function resetForm(): void {
  const el = editorEl.value;
  if (el) el.innerHTML = "";
  uploaded.value = [];
  hasContent.value = false;
  savedRange = null;
  activityId.value = newActivityId();
}

async function submit(): Promise<void> {
  const el = editorEl.value;
  if (!el || busy.value) return;
  const html = el.innerHTML;
  if (isBlankActivityHtml(html)) {
    studio.showToast("info", "请填写活动内容");
    return;
  }
  // 只提交仍留在正文中的已上传图片（用户可能在编辑器里删掉了某张图）。
  const images = uploaded.value
    .filter((item) => html.includes(item.url))
    .map((item) => item.name);
  try {
    await growth.createActivity({
      activity_id: activityId.value,
      content_html: html,
      images,
    });
    studio.showToast("success", "活动记录已保存");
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
        <div class="growth-field">
          <span class="growth-field-label">当前学期</span>
          <div class="growth-term">
            <CalendarCheck :size="16" :stroke-width="1.7" />
            <span>{{ auth.snapshot?.term_name || "当前学期" }}</span>
          </div>
        </div>

        <div class="growth-field">
          <span class="growth-field-label">活动内容</span>
          <div class="editor-shell">
            <div class="editor-toolbar">
              <button
                type="button"
                class="editor-btn"
                title="加粗"
                aria-label="加粗"
                @mousedown.prevent="exec('bold')"
              >
                <Bold :size="16" :stroke-width="1.8" />
              </button>
              <button
                type="button"
                class="editor-btn"
                title="斜体"
                aria-label="斜体"
                @mousedown.prevent="exec('italic')"
              >
                <Italic :size="16" :stroke-width="1.8" />
              </button>
              <button
                type="button"
                class="editor-btn"
                title="下划线"
                aria-label="下划线"
                @mousedown.prevent="exec('underline')"
              >
                <Underline :size="16" :stroke-width="1.8" />
              </button>
              <span class="editor-sep" />
              <button
                type="button"
                class="editor-btn"
                title="无序列表"
                aria-label="无序列表"
                @mousedown.prevent="exec('insertUnorderedList')"
              >
                <List :size="16" :stroke-width="1.8" />
              </button>
              <button
                type="button"
                class="editor-btn"
                title="有序列表"
                aria-label="有序列表"
                @mousedown.prevent="exec('insertOrderedList')"
              >
                <ListOrdered :size="16" :stroke-width="1.8" />
              </button>
              <span class="editor-sep" />
              <button
                type="button"
                class="editor-btn"
                title="插入图片"
                aria-label="插入图片"
                :disabled="busy"
                @mousedown.prevent="pickImage"
              >
                <ImagePlus :size="16" :stroke-width="1.8" />
              </button>
              <span v-if="uploading" class="editor-uploading">正在上传图片…</span>
            </div>
            <div
              ref="editorEl"
              class="editor-content"
              contenteditable="true"
              role="textbox"
              aria-multiline="true"
              aria-label="活动内容"
              spellcheck="false"
              data-placeholder="记录本次养成活动的真实经历，可插入图片…"
              @input="syncContent"
              @keyup="saveSelection"
              @mouseup="saveSelection"
              @blur="normalizeEmpty"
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
          <span class="growth-hint">活动内容会提交到当前学期；图片支持 PNG / JPG / GIF / WEBP / BMP。</span>
          <NButton
            type="primary"
            class="growth-submit"
            :loading="saving"
            :disabled="!hasContent || busy"
            @click="submit"
          >
            <template #icon><Save :size="16" :stroke-width="1.8" /></template>
            保存活动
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
        <p>在左侧填写本次养成活动内容后保存。</p>
      </div>
      <div v-else class="growth-list">
        <article
          v-for="item in growth.activities"
          :key="item.id || item.term_name"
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
                !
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
  width: 18px;
  height: 18px;
  border-radius: 50%;
  background: var(--amber-soft);
  color: var(--amber);
  font-size: 12px;
  font-weight: 700;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  line-height: 1;
}
</style>
