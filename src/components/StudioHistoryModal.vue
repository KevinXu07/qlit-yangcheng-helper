<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useRouter } from "vue-router";
import { NButton, NInput, NModal, NSpin } from "naive-ui";
import {
  ChevronDown,
  CircleAlert,
  Copy,
  History,
  NotebookPen,
  RefreshCw,
  Search,
} from "lucide-vue-next";

import { errorText, ipc, toApiError } from "../api/ipc";
import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";
import { useStudioStore } from "../stores/studio";
import type { CampusRecord } from "../types";

const props = defineProps<{ show: boolean }>();
const emit = defineEmits<{ "update:show": [value: boolean] }>();

const app = useAppStore();
const auth = useAuthStore();
const studio = useStudioStore();
const router = useRouter();

const visible = computed({
  get: () => props.show,
  set: (value: boolean) => emit("update:show", value),
});

const CAT_COLORS_LIGHT = [
  "#516481", "#52726B", "#865E39", "#77658A",
  "#777045", "#426E7A", "#8A6156", "#636B81",
];
const CAT_COLORS_DARK = [
  "#B5C9E6", "#A7C9C1", "#E2BD96", "#CDB9DE",
  "#CFC796", "#9CC5D0", "#DDB8A9", "#BAC2D9",
];
const WEEKDAYS = "一二三四五六日";

const records = ref<CampusRecord[]>([]);
const loading = ref(false);
const error = ref("");
const loadErrorIsAuth = ref(false);
const query = ref("");
const category = ref("all");
const expandedKey = ref("");
const details = ref<Record<string, CampusRecord>>({});
const detailLoadingId = ref("");
const detailError = ref("");
const detailFailedKeys = ref<Record<string, boolean>>({});

function authMessage(text: string): boolean {
  const lower = text.toLowerCase();
  if (lower.startsWith("网络")) return false;
  return [
    "session", "鉴权", "过期", "登录", "auth", "401", "403", "sso",
    "短 jwt", "长 jwt",
  ].some((keyword) => lower.includes(keyword));
}

function markAuthError(err: unknown): string {
  const api = toApiError(err);
  const isAuth =
    api.code === "AUTH_EXPIRED" ||
    api.code === "AUTH_REQUIRED" ||
    api.code === "AUTH_INVALID" ||
    authMessage(api.message);
  if (isAuth) {
    auth.sessionValid = false;
  }
  loadErrorIsAuth.value = isAuth;
  return errorText(err);
}

async function loadHistory(clearDetail = false): Promise<void> {
  loading.value = true;
  error.value = "";
  loadErrorIsAuth.value = false;
  if (clearDetail) {
    expandedKey.value = "";
    details.value = {};
    detailLoadingId.value = "";
    detailError.value = "";
    detailFailedKeys.value = {};
  }
  try {
    // 重新拉取最新快照，顺带刷新总览/工作台的已填统计。
    const snap = await auth.loadSnapshot();
    records.value = [...snap.records];
    if (
      category.value !== "all" &&
      !records.value.some((record) => record.category === category.value)
    ) {
      category.value = "all";
    }
  } catch (err) {
    error.value = markAuthError(err);
  } finally {
    loading.value = false;
  }
}

watch(
  () => props.show,
  (show) => {
    if (!show) return;
    query.value = "";
    category.value = "all";
    void loadHistory(true);
  },
  { immediate: true },
);

const totalCount = computed(() => records.value.length);

const daysCount = computed(
  () => new Set(records.value.map((record) => record.rq).filter(Boolean)).size,
);

const summaryText = computed(() => {
  const term = auth.snapshot?.term_name || "本学期";
  return `${term} · 已填写 ${totalCount.value} 篇 · 覆盖 ${daysCount.value} 天`;
});

const categories = computed<string[]>(() => {
  const present = new Set(
    records.value.map((record) => record.category).filter(Boolean),
  );
  const ordered = (auth.snapshot?.categories ?? []).filter((item) =>
    present.has(item),
  );
  const extra = [...present].filter((item) => !ordered.includes(item));
  return [...ordered, ...extra];
});

const categoryCounts = computed(() => {
  const map = new Map<string, number>();
  for (const record of records.value) {
    map.set(record.category, (map.get(record.category) ?? 0) + 1);
  }
  return map;
});

const sortedRecords = computed(() =>
  [...records.value].sort(
    (a, b) =>
      (b.rq || "").localeCompare(a.rq || "") ||
      (a.category || "").localeCompare(b.category || ""),
  ),
);

const filteredRecords = computed(() => {
  const needle = query.value.trim().toLowerCase();
  return sortedRecords.value.filter((record) => {
    if (category.value !== "all" && record.category !== category.value) {
      return false;
    }
    if (!needle) return true;
    return [record.rq, record.category, record.xwjl, record.zjfs].some((value) =>
      (value ?? "").toLowerCase().includes(needle),
    );
  });
});

function keyOf(record: CampusRecord): string {
  return record.id || `${record.rq}|${record.category}`;
}

function isExpanded(record: CampusRecord): boolean {
  return expandedKey.value === keyOf(record);
}

function hasBody(record: CampusRecord): boolean {
  return !!(record.xwjl.trim() || record.zjfs.trim());
}

function needsDetail(record: CampusRecord): boolean {
  return !!record.id && !hasBody(record) && !auth.demo;
}

function displayRecord(record: CampusRecord): CampusRecord {
  return (record.id && details.value[record.id]) || record;
}

function catColor(name: string): string {
  const palette =
    app.resolvedTheme === "dark" ? CAT_COLORS_DARK : CAT_COLORS_LIGHT;
  const index = categories.value.indexOf(name);
  return palette[(index >= 0 ? index : 0) % palette.length];
}

function fmtDate(value: string): string {
  const date = new Date(`${value}T00:00:00`);
  if (Number.isNaN(date.getTime())) return value || "—";
  return `${date.getMonth() + 1}月${`${date.getDate()}`.padStart(2, "0")}日`;
}

function weekday(value: string): string {
  const date = new Date(`${value}T00:00:00`);
  if (Number.isNaN(date.getTime())) return "";
  return `周${WEEKDAYS[(date.getDay() + 6) % 7]}`;
}

function excerpt(record: CampusRecord): string {
  const text = (record.xwjl || record.zjfs || "").replace(/\s+/g, " ").trim();
  if (!text) return "";
  return Array.from(text).length > 100
    ? `${Array.from(text).slice(0, 100).join("")}…`
    : text;
}

async function ensureDetail(record: CampusRecord): Promise<void> {
  const key = keyOf(record);
  if (!needsDetail(record) || details.value[record.id]) return;
  detailLoadingId.value = record.id;
  detailError.value = "";
  detailFailedKeys.value = { ...detailFailedKeys.value, [key]: false };
  try {
    const detail = await ipc.recordDetail(record.id);
    details.value = { ...details.value, [record.id]: detail };
  } catch (err) {
    const api = toApiError(err);
    if (
      api.code === "AUTH_EXPIRED" ||
      api.code === "AUTH_REQUIRED" ||
      api.code === "AUTH_INVALID" ||
      authMessage(api.message)
    ) {
      auth.sessionValid = false;
    }
    detailError.value = errorText(err);
    detailFailedKeys.value = { ...detailFailedKeys.value, [key]: true };
  } finally {
    if (detailLoadingId.value === record.id) {
      detailLoadingId.value = "";
    }
  }
}

async function toggle(record: CampusRecord): Promise<void> {
  if (isExpanded(record)) {
    expandedKey.value = "";
    detailError.value = "";
    return;
  }
  expandedKey.value = keyOf(record);
  detailError.value = "";
  if (needsDetail(record)) {
    await ensureDetail(record);
  }
}

async function retryDetail(record: CampusRecord): Promise<void> {
  await ensureDetail(record);
}

async function copyRecord(record: CampusRecord): Promise<void> {
  let target = displayRecord(record);
  if (needsDetail(record) && !details.value[record.id]) {
    await ensureDetail(record);
    if (detailError.value) {
      studio.showToast("error", detailError.value);
      return;
    }
    target = displayRecord(record);
  }
  const text = `${target.rq} ${target.category}\n\n行为记录：\n${target.xwjl}\n\n总结反思：\n${target.zjfs}`;
  try {
    await navigator.clipboard.writeText(text);
    studio.showToast("success", "已复制");
  } catch {
    studio.showToast("error", "复制失败");
  }
}

function resetFilters(): void {
  query.value = "";
  category.value = "all";
}

function goConnect(): void {
  visible.value = false;
  void router.push("/connect");
}

function detailFailed(record: CampusRecord): boolean {
  return !!detailFailedKeys.value[keyOf(record)];
}
</script>

<template>
  <NModal
    v-model:show="visible"
    preset="card"
    :bordered="false"
    class="history-modal"
  >
    <template #header>
      <div class="history-head">
        <span class="history-head-icon">
          <History :size="20" :stroke-width="1.7" />
        </span>
        <span class="serif history-title">历史填写记录</span>
      </div>
    </template>

    <div class="history-body">
      <div class="history-summary-row">
        <p class="history-summary">{{ summaryText }}</p>
        <button
          type="button"
          class="history-icon-btn"
          title="刷新历史记录"
          aria-label="刷新历史记录"
          :disabled="loading"
          @click="loadHistory(true)"
        >
          <RefreshCw :size="17" :stroke-width="1.7" />
        </button>
      </div>

      <label class="history-search">
        <NInput
          v-model:value="query"
          placeholder="搜索日期、类别或正文…"
          clearable
        >
          <template #prefix>
            <Search :size="15" :stroke-width="1.7" />
          </template>
        </NInput>
      </label>

      <div v-if="categories.length" class="history-cats">
        <button
          type="button"
          class="history-chip"
          :class="{ selected: category === 'all' }"
          @click="category = 'all'"
        >
          <span>全部</span>
          <span class="history-chip-count nums">{{ totalCount }}</span>
        </button>
        <button
          v-for="cat in categories"
          :key="cat"
          type="button"
          class="history-chip"
          :class="{ selected: category === cat }"
          :title="cat"
          @click="category = cat"
        >
          <span class="history-dot" :style="{ background: catColor(cat) }" />
          <span class="history-chip-name">{{ cat }}</span>
          <span class="history-chip-count nums">
            {{ categoryCounts.get(cat) ?? 0 }}
          </span>
        </button>
      </div>

      <div class="history-scroll">
        <div v-if="loading" class="history-list">
          <div v-for="i in 4" :key="i" class="history-skel" />
        </div>

        <div v-else-if="error" class="history-state">
          <CircleAlert :size="32" :stroke-width="1.4" class="history-state-icon err" />
          <p class="history-state-title">加载历史记录失败</p>
          <p class="history-error">{{ error }}</p>
          <div class="history-state-actions">
            <NButton size="small" @click="loadHistory(true)">重试</NButton>
            <NButton
              v-if="loadErrorIsAuth"
              size="small"
              type="primary"
              @click="goConnect"
            >
              重新连接
            </NButton>
          </div>
        </div>

        <div v-else-if="!records.length" class="history-state">
          <NotebookPen :size="34" :stroke-width="1.3" class="history-state-icon" />
          <p class="history-state-title">本学期还没有填写记录</p>
          <p class="history-state-desc">在工作台生成并提交后，这里会显示历史内容。</p>
        </div>

        <div v-else-if="!filteredRecords.length" class="history-state">
          <Search :size="34" :stroke-width="1.3" class="history-state-icon" />
          <p class="history-state-title">没有符合条件的记录</p>
          <NButton size="small" @click="resetFilters">清空筛选</NButton>
        </div>

        <div v-else class="history-list">
          <article
            v-for="record in filteredRecords"
            :key="keyOf(record)"
            class="history-item"
            :class="{ open: isExpanded(record) }"
          >
            <div class="history-item-head">
              <button
                type="button"
                class="history-toggle"
                :aria-expanded="isExpanded(record)"
                @click="toggle(record)"
              >
                <span class="history-date serif">{{ fmtDate(record.rq) }}</span>
                <span class="history-week">{{ weekday(record.rq) }}</span>
                <span
                  class="history-dot"
                  :style="{ background: catColor(record.category) }"
                />
                <span class="history-cat">{{ record.category || "未分类" }}</span>
                <span class="grow" />
                <ChevronDown
                  :size="17"
                  :stroke-width="1.7"
                  class="history-chevron"
                />
              </button>
              <button
                type="button"
                class="history-icon-btn"
                title="复制全文"
                aria-label="复制全文"
                @click="copyRecord(record)"
              >
                <Copy :size="15" :stroke-width="1.7" />
              </button>
            </div>

            <template v-if="!isExpanded(record)">
              <p v-if="excerpt(record)" class="history-excerpt">
                {{ excerpt(record) }}
              </p>
              <p v-else class="history-excerpt placeholder">点击展开查看正文</p>
            </template>

            <div v-else class="history-detail">
              <div
                v-if="detailLoadingId === record.id"
                class="history-detail-state"
              >
                <NSpin :size="16" />
                <span>正在读取完整内容…</span>
              </div>
              <div
                v-else-if="detailFailed(record) && !details[record.id]"
                class="history-detail-state error"
              >
                <span>{{ detailError }}</span>
                <NButton size="tiny" @click="retryDetail(record)">重试</NButton>
              </div>
              <template v-else>
                <div class="history-block">
                  <p class="history-label">行为记录</p>
                  <p class="history-text">
                    {{ displayRecord(record).xwjl || "（无内容）" }}
                  </p>
                </div>
                <div class="history-block">
                  <p class="history-label">总结反思</p>
                  <p class="history-text">
                    {{ displayRecord(record).zjfs || "（无内容）" }}
                  </p>
                </div>
              </template>
            </div>
          </article>
        </div>
      </div>
    </div>

    <template #footer>
      <div class="history-footer">
        <NButton @click="visible = false">关闭</NButton>
      </div>
    </template>
  </NModal>
</template>

<style scoped>
.history-modal {
  width: min(860px, calc(100vw - 48px));
}

.history-head {
  display: flex;
  align-items: center;
  gap: 9px;
}

.history-head-icon {
  color: var(--accent);
  display: inline-flex;
  align-items: center;
}

.history-title {
  font-family: var(--serif);
  font-size: 20px;
  font-weight: 600;
  color: var(--text);
}

.history-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.history-summary-row {
  display: flex;
  align-items: center;
  gap: 10px;
}

.history-summary {
  flex: 1;
  min-width: 0;
  font-size: 13px;
  color: var(--text-soft);
  line-height: 1.5;
}

.history-icon-btn {
  width: 30px;
  height: 30px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 9px;
  background: transparent;
  color: var(--text-soft);
  cursor: pointer;
  flex-shrink: 0;
}

.history-icon-btn:hover:not(:disabled) {
  background: var(--hover);
  color: var(--text);
}

.history-icon-btn:disabled {
  opacity: 0.45;
  cursor: default;
}

.history-search {
  display: block;
}

.history-cats {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.history-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 10px;
  border: 1px solid var(--border);
  border-radius: 999px;
  background: transparent;
  color: var(--text-soft);
  font-size: 12.5px;
  cursor: pointer;
  transition:
    border-color 160ms ease-out,
    background-color 160ms ease-out,
    color 160ms ease-out;
}

.history-chip:hover {
  border-color: var(--border-strong);
  color: var(--text);
}

.history-chip.selected {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.history-chip-name {
  max-width: 120px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.history-chip-count {
  font-size: 11.5px;
  opacity: 0.8;
}

.history-dot {
  width: 8px;
  height: 8px;
  border-radius: 4px;
  flex-shrink: 0;
}

.history-scroll {
  max-height: min(52vh, 440px);
  overflow-y: auto;
  padding-right: 2px;
}

.history-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.history-skel {
  height: 66px;
  border-radius: 12px;
  background: linear-gradient(
    90deg,
    var(--surface-2) 25%,
    var(--border) 50%,
    var(--surface-2) 75%
  );
  background-size: 200% 100%;
  animation: history-skel-pulse 1.4s ease-in-out infinite;
}

@keyframes history-skel-pulse {
  0% {
    background-position: 200% 0;
  }
  100% {
    background-position: -200% 0;
  }
}

html[data-reduce-motion="1"] .history-skel {
  animation: none;
}

.history-item {
  border: 1px solid transparent;
  border-radius: 12px;
  background: var(--bg);
  transition:
    border-color 160ms ease-out,
    background-color 160ms ease-out;
}

.history-item:hover {
  border-color: var(--border);
}

.history-item.open {
  border-color: var(--border-strong);
  background: var(--surface);
}

.history-item-head {
  display: flex;
  align-items: center;
  gap: 2px;
  padding: 4px 6px 4px 0;
}

.history-toggle {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 42px;
  padding: 0 10px 0 12px;
  border: none;
  background: transparent;
  cursor: pointer;
  text-align: left;
}

.history-date {
  font-family: var(--serif);
  font-size: 15px;
  font-weight: 600;
  color: var(--text);
  white-space: nowrap;
}

.history-week {
  font-size: 12.5px;
  color: var(--text-soft);
  white-space: nowrap;
}

.history-cat {
  font-size: 13px;
  color: var(--text-soft);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.history-chevron {
  color: var(--muted);
  flex-shrink: 0;
  transition: transform 180ms ease-out;
}

.history-item.open .history-chevron {
  transform: rotate(180deg);
}

.history-excerpt {
  margin: 0 12px 10px 12px;
  font-size: 13px;
  color: var(--text-soft);
  line-height: 1.6;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.history-excerpt.placeholder {
  color: var(--muted);
  font-size: 12.5px;
}

.history-detail {
  padding: 2px 14px 14px 14px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.history-block {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.history-label {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--text-soft);
}

.history-text {
  font-size: 14px;
  color: var(--text);
  line-height: 1.72;
  white-space: pre-wrap;
  word-break: break-word;
  user-select: text;
}

.history-detail-state {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  color: var(--text-soft);
  padding: 4px 0;
}

.history-detail-state.error {
  color: var(--err);
}

.history-state {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 220px;
  padding: 28px 16px;
  text-align: center;
}

.history-state-icon {
  color: var(--muted);
}

.history-state-icon.err {
  color: var(--err);
}

.history-state-title {
  font-size: 15px;
  font-weight: 600;
  color: var(--text);
}

.history-state-desc {
  font-size: 13px;
  color: var(--text-soft);
}

.history-error {
  font-size: 13px;
  color: var(--err);
  line-height: 1.55;
  max-width: 460px;
  word-break: break-word;
}

.history-state-actions {
  display: flex;
  gap: 8px;
  margin-top: 4px;
}

.history-footer {
  display: flex;
  justify-content: flex-end;
}
</style>
