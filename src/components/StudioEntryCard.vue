<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { NInput, NSpin, NSwitch } from "naive-ui";
import {
  CheckCircle2,
  CircleAlert,
  CircleMinus,
  Clock,
  Copy,
  Info,
  RefreshCw,
} from "lucide-vue-next";

import { useAppStore } from "../stores/app";
import { useStudioStore } from "../stores/studio";
import type { StudioEntry, StudioStage } from "../types";

const props = defineProps<{
  entry: StudioEntry;
  stage: StudioStage;
  attention: boolean;
  categories: string[];
}>();

const emit = defineEmits<{
  edit: [index: number, xwjl: string, zjfs: string];
  toggleSkip: [index: number, skip: boolean];
  regenerate: [index: number, hint: string];
  retryOne: [index: number];
}>();

const app = useAppStore();
const studio = useStudioStore();

const CAT_COLORS_LIGHT = [
  "#516481", "#52726B", "#865E39", "#77658A",
  "#777045", "#426E7A", "#8A6156", "#636B81",
];
const CAT_COLORS_DARK = [
  "#B5C9E6", "#A7C9C1", "#E2BD96", "#CDB9DE",
  "#CFC796", "#9CC5D0", "#DDB8A9", "#BAC2D9",
];

const WEEKDAYS = "一二三四五六日";

function fmtDate(dstr: string): string {
  const d = new Date(`${dstr}T00:00:00`);
  if (Number.isNaN(d.getTime())) return dstr;
  return `${d.getMonth() + 1}月${`${d.getDate()}`.padStart(2, "0")}日`;
}

function weekday(dstr: string): string {
  const d = new Date(`${dstr}T00:00:00`);
  if (Number.isNaN(d.getTime())) return "";
  return `周${WEEKDAYS[(d.getDay() + 6) % 7]}`;
}

function catColor(category: string): string {
  const palette =
    app.resolvedTheme === "dark" ? CAT_COLORS_DARK : CAT_COLORS_LIGHT;
  const index = props.categories.indexOf(category);
  return palette[(index >= 0 ? index : 0) % palette.length];
}

function cjkCount(text: string): number {
  let n = 0;
  for (const ch of text) {
    if (ch >= "一" && ch <= "鿿") n++;
  }
  return n;
}

function sanitize(text: string): string {
  return text
    .replace(/<[^>]*>/g, " ")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 160);
}

const entryOk = computed(() => !!props.entry.xwjl && !!props.entry.zjfs);
const busy = computed(() => studio.view?.rewriting.includes(props.entry.index) ?? false);
const readonly = computed(
  () =>
    props.stage === "submitting" ||
    props.stage === "done" ||
    props.entry.skip ||
    busy.value,
);

const xText = ref(props.entry.xwjl);
const zText = ref(props.entry.zjfs);
const hintOpen = ref(false);
const hintText = ref("");

const xLimits = computed(() => [app.settings.xwjl_min, app.settings.xwjl_max] as const);
const zLimits = computed(() => [app.settings.zjfs_min, app.settings.zjfs_max] as const);

function countColor(text: string, limits: readonly [number, number]): string {
  const n = cjkCount(text);
  return n >= limits[0] && n <= limits[1] ? "var(--text-soft)" : "var(--amber)";
}

// 后端刷新（重写完成/切阶段）时同步文本；用户正在输入（edited=true）时不覆盖。
watch(
  () => [props.entry.index, props.stage] as const,
  () => {
    xText.value = props.entry.xwjl;
    zText.value = props.entry.zjfs;
    hintOpen.value = false;
    hintText.value = "";
  },
);

watch(
  () => props.entry.edited,
  (edited, prev) => {
    if (!edited && prev) {
      xText.value = props.entry.xwjl;
      zText.value = props.entry.zjfs;
    }
  },
);

let editTimer: ReturnType<typeof setTimeout> | null = null;
function onTextInput(): void {
  if (editTimer) clearTimeout(editTimer);
  editTimer = setTimeout(() => {
    emit("edit", props.entry.index, xText.value, zText.value);
  }, 400);
}

const attentionWhy = computed(() => {
  if (entryOk.value === false) return "内容尚未写完";
  if (props.entry.notes.length) return props.entry.notes.join("、");
  return props.entry.source === "template" ? "使用了本地模板" : "与已有内容相似";
});

const statusMeta = computed(() => {
  switch (props.entry.status) {
    case "ok":
      return { label: "提交成功", tone: "primary" as const, icon: CheckCircle2 };
    case "fail":
      return { label: "提交失败", tone: "error" as const, icon: CircleAlert };
    case "running":
      return { label: "提交中", tone: "primary" as const, icon: null };
    case "queued":
      return { label: "等待提交", tone: "muted" as const, icon: Clock };
    default:
      return {
        label: props.entry.skip ? "已跳过" : "未提交",
        tone: "muted" as const,
        icon: CircleMinus,
      };
  }
});

function submitRegen(): void {
  hintOpen.value = false;
  emit("regenerate", props.entry.index, hintText.value);
  hintText.value = "";
}

async function copyEntry(): Promise<void> {
  const text = `${props.entry.date} ${props.entry.category}\n\n行为记录：\n${props.entry.xwjl}\n\n总结反思：\n${props.entry.zjfs}`;
  try {
    await navigator.clipboard.writeText(text);
    studio.showToast("success", "已复制");
  } catch {
    studio.showToast("error", "复制失败");
  }
}
</script>

<template>
  <!-- 生成中未完成：骨架卡 -->
  <section v-if="stage === 'generating' && !entryOk" class="entry-card pending-card">
    <div class="heading-row">
      <span class="heading-date serif">{{ fmtDate(entry.date) }}</span>
      <span class="heading-wd">{{ weekday(entry.date) }}</span>
      <span class="heading-divider" />
      <span class="cat-dot" :style="{ background: catColor(entry.category) }" />
      <span class="heading-cat">{{ entry.category }}</span>
      <span class="heading-wait">等待生成</span>
    </div>
    <div class="rule" />
    <div class="skeleton skel-bar" />
    <div class="skeleton skel-bar" />
    <div class="skeleton skel-bar short" />
  </section>

  <section v-else class="entry-card">
    <div class="heading-row">
      <span class="heading-date serif">{{ fmtDate(entry.date) }}</span>
      <span class="heading-wd">{{ weekday(entry.date) }}</span>
      <span class="heading-divider" />
      <span class="cat-dot" :style="{ background: catColor(entry.category) }" />
      <span class="heading-cat">{{ entry.category }}</span>
      <span v-if="entry.edited" class="edited-label">已手改</span>
      <span class="source-label">
        {{ entry.source === "ai" ? "AI 生成" : "本地模板" }}
      </span>
      <template v-if="busy">
        <n-spin :size="15" />
        <span class="busy-label">正在重写</span>
      </template>
      <template v-if="stage === 'submitting' || stage === 'done'">
        <component
          :is="statusMeta.icon"
          v-if="statusMeta.icon"
          :size="17"
          :stroke-width="1.8"
          :class="`status-${statusMeta.tone}`"
        />
        <n-spin v-else :size="16" />
        <span class="status-label" :class="`status-${statusMeta.tone}`">
          {{ statusMeta.label }}
        </span>
        <button
          v-if="entry.status === 'fail' && stage === 'done'"
          type="button"
          class="text-action"
          @click="emit('retryOne', entry.index)"
        >
          <RefreshCw :size="17" :stroke-width="1.8" />
          <span>重试这条</span>
        </button>
      </template>
    </div>

    <p
      v-if="entry.status === 'fail' && (stage === 'submitting' || stage === 'done')"
      class="fail-reason"
    >
      {{ sanitize(entry.error || "提交失败，请重试") }}
    </p>

    <div v-if="attention && stage !== 'generating'" class="attention-note">
      <Info :size="16" :stroke-width="1.8" class="attention-icon" />
      <span class="attention-text" :title="attentionWhy">
        需留意 · {{ attentionWhy }}
      </span>
    </div>

    <div
      class="fields"
      :class="{ stacked: stage === 'generating', skipped: entry.skip }"
    >
      <div class="field">
        <div class="field-label-row">
          <span class="field-label">行为记录</span>
          <span
            class="field-count nums"
            :style="{ color: countColor(xText, xLimits) }"
            :title="`建议 ${xLimits[0]}–${xLimits[1]} 字`"
          >
            {{ cjkCount(xText) }} 字
          </span>
        </div>
        <n-input
          v-model:value="xText"
          type="textarea"
          :autosize="{ minRows: 3, maxRows: 9 }"
          :readonly="readonly"
          :placeholder="readonly ? '尚未生成' : '填写行为记录'"
          :class="readonly ? 'field-readonly' : 'field-editable'"
          @update:value="onTextInput"
        />
      </div>
      <div class="field">
        <div class="field-label-row">
          <span class="field-label">总结反思</span>
          <span
            class="field-count nums"
            :style="{ color: countColor(zText, zLimits) }"
            :title="`建议 ${zLimits[0]}–${zLimits[1]} 字`"
          >
            {{ cjkCount(zText) }} 字
          </span>
        </div>
        <n-input
          v-model:value="zText"
          type="textarea"
          :autosize="{ minRows: 3, maxRows: 9 }"
          :readonly="readonly"
          :placeholder="readonly ? '尚未生成' : '填写总结反思'"
          :class="readonly ? 'field-readonly' : 'field-editable'"
          @update:value="onTextInput"
        />
      </div>
    </div>

    <div v-if="stage === 'review'" class="card-footer">
      <button
        type="button"
        class="text-action"
        :disabled="busy"
        @click="hintOpen = !hintOpen"
      >
        <RefreshCw :size="17" :stroke-width="1.8" />
        <span>{{ hintOpen ? "收起重写" : "重新生成" }}</span>
      </button>
      <button
        type="button"
        class="text-action muted-action"
        :disabled="busy"
        @click="copyEntry"
      >
        <Copy :size="17" :stroke-width="1.8" />
        <span>复制全文</span>
      </button>
      <span class="grow" />
      <span class="skip-label">跳过</span>
      <n-switch
        :value="entry.skip"
        :disabled="busy"
        title="跳过这篇手记"
        @update:value="(v: boolean) => emit('toggleSkip', entry.index, v)"
      />
    </div>

    <div v-if="stage === 'review' && hintOpen && !busy" class="regen-row">
      <n-input
        v-model:value="hintText"
        placeholder="可选要求，例如换成在图书馆的经历"
        class="grow"
        @keydown.enter.prevent="submitRegen"
      />
      <n-button type="primary" class="regen-btn" @click="submitRegen">
        重新写
      </n-button>
    </div>
  </section>
</template>

<style scoped>
.entry-card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 17px;
  box-shadow: var(--card-shadow);
  padding: 16px 20px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.heading-row {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.heading-date {
  font-size: 18px;
  font-weight: 600;
  color: var(--text);
  white-space: nowrap;
}

.heading-wd {
  font-size: 13px;
  color: var(--text-soft);
  white-space: nowrap;
}

.heading-divider {
  width: 1px;
  height: 15px;
  background: var(--border);
  flex-shrink: 0;
}

.cat-dot {
  width: 8px;
  height: 8px;
  border-radius: 4px;
  flex-shrink: 0;
}

.heading-cat {
  flex: 1;
  min-width: 0;
  font-size: 14px;
  color: var(--text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.heading-wait {
  font-size: 13px;
  color: var(--muted);
  flex-shrink: 0;
}

.edited-label {
  font-size: 12px;
  color: var(--accent);
  flex-shrink: 0;
}

.source-label {
  font-size: 12px;
  color: var(--text-soft);
  flex-shrink: 0;
}

.busy-label {
  font-size: 13px;
  color: var(--accent);
}

.status-primary {
  color: var(--accent);
}

.status-error {
  color: var(--err);
}

.status-muted {
  color: var(--muted);
}

.status-label {
  font-size: 13px;
  font-weight: 500;
  white-space: nowrap;
}

.text-action {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 34px;
  padding: 0 8px;
  border: none;
  border-radius: 9px;
  background: transparent;
  color: var(--accent);
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
  white-space: nowrap;
}

.text-action:hover:not(:disabled) {
  background: var(--accent-soft);
}

.text-action:disabled {
  opacity: 0.45;
  cursor: default;
}

.muted-action {
  color: var(--text-soft);
}

.fail-reason {
  font-size: 13px;
  color: var(--err);
  user-select: text;
  word-break: break-all;
}

.attention-note {
  display: flex;
  align-items: center;
  gap: 6px;
}

.attention-icon {
  color: var(--amber);
  flex-shrink: 0;
}

.attention-text {
  flex: 1;
  min-width: 0;
  font-size: 13px;
  color: var(--amber);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.fields {
  display: flex;
  gap: 18px;
  align-items: flex-start;
  transition: opacity 160ms ease-out;
}

.fields.stacked {
  flex-direction: column;
}

.fields.skipped {
  opacity: 0.6;
}

.field {
  flex: 1;
  min-width: 0;
  width: 100%;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.field-label-row {
  display: flex;
  align-items: center;
}

.field-label {
  flex: 1;
  font-size: 13px;
  font-weight: 600;
  color: var(--text-soft);
}

.field-count {
  font-size: 12px;
}

.field-editable :deep(.n-input),
.field-editable :deep(.n-input-wrapper) {
  background: var(--bg);
}

.field-editable :deep(.n-input .n-input__border),
.field-editable :deep(.n-input .n-input__state-border) {
  border-color: transparent;
  box-shadow: none;
}

.field-readonly :deep(.n-input),
.field-readonly :deep(.n-input-wrapper) {
  background: var(--surface);
}

.card-footer {
  display: flex;
  align-items: center;
  gap: 6px;
  height: 36px;
}

.skip-label {
  font-size: 13px;
  color: var(--text-soft);
}

.regen-row {
  display: flex;
  align-items: center;
  gap: 10px;
}

.regen-btn {
  width: 104px;
  height: 40px;
  flex-shrink: 0;
}

/* 骨架 */
.pending-card {
  gap: 14px;
}

.rule {
  height: 1px;
  background: var(--border);
}

.skeleton {
  border-radius: 8px;
  background: linear-gradient(
    90deg,
    var(--surface-2) 25%,
    var(--border) 50%,
    var(--surface-2) 75%
  );
  background-size: 200% 100%;
  animation: skel-pulse 1.4s ease-in-out infinite;
}

.skel-bar {
  height: 12px;
}

.skel-bar.short {
  width: 180px;
  max-width: 100%;
}

@keyframes skel-pulse {
  0% {
    background-position: 200% 0;
  }
  100% {
    background-position: -200% 0;
  }
}

html[data-reduce-motion="1"] .skeleton {
  animation: none;
}
</style>
