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
/** records 是否已来自某次快照（含缓存）；为 false 时才显示整块骨架屏。 */
const hasRecords = ref(false);
/** 无缓存时的首次加载（骨架屏）。 */
const loading = ref(false);
/** 已有缓存时的后台刷新（仅转动刷新图标）。 */
const refreshing = ref(false);
const error = ref("");
/** 后台刷新失败但保留缓存列表时的轻提示。 */
const refreshWarning = ref("");
const loadErrorIsAuth = ref(false);
const query = ref("");
const category = ref("all");
const expandedKey = ref("");
const details = ref<Record<string, CampusRecord>>({});
// 详情状态按记录 id 分别保存，互不干扰。
const detailLoading = ref<Record<string, boolean>>({});
const detailErrors = ref<Record<string, string>>({});
/** 进行中的详情请求：同一记录重复展开/复制时复用，不重复发请求。 */
const detailInflight = new Map<string, Promise<CampusRecord>>();
/** 清空详情时递增，过期请求回来后不再写入状态。 */
let detailEpoch = 0;
/** 历史列表请求序号，只采用最新一次的结果。 */
let historySeq = 0;

/** 只有后端明确的会话失效码才标记过期，不解析错误文案。 */
function markSessionExpired(err: unknown): boolean {
  const api = toApiError(err);
  const isAuth = api.code === "AUTH_EXPIRED" || api.code === "AUTH_REQUIRED";
  if (isAuth) {
    auth.sessionValid = false;
  }
  return isAuth;
}

function without<T>(map: Record<string, T>, key: string): Record<string, T> {
  const next = { ...map };
  delete next[key];
  return next;
}

function clearDetails(): void {
  detailEpoch += 1;
  detailInflight.clear();
  expandedKey.value = "";
  details.value = {};
  detailLoading.value = {};
  detailErrors.value = {};
}

function applyRecords(list: CampusRecord[]): void {
  records.value = [...list];
  hasRecords.value = true;
  if (
    category.value !== "all" &&
    !records.value.some((record) => record.category === category.value)
  ) {
    category.value = "all";
  }
}

async function loadHistory(clearDetail = false): Promise<void> {
  const seq = ++historySeq;
  const background = hasRecords.value;
  loading.value = !background;
  refreshing.value = background;
  error.value = "";
  refreshWarning.value = "";
  loadErrorIsAuth.value = false;
  if (clearDetail) {
    clearDetails();
  }
  try {
    // 重新拉取最新快照，顺带刷新总览/工作台的已填统计。
    const snap = await auth.loadSnapshot();
    if (seq !== historySeq) return;
    applyRecords(snap.records);
  } catch (err) {
    const isAuth = markSessionExpired(err);
    if (seq !== historySeq) return;
    loadErrorIsAuth.value = isAuth;
    if (hasRecords.value) {
      // 已有缓存：继续展示，只给出不打断的提示。
      refreshWarning.value = errorText(err);
    } else {
      error.value = errorText(err);
    }
  } finally {
    if (seq === historySeq) {
      loading.value = false;
      refreshing.value = false;
    }
  }
}

watch(
  () => props.show,
  (show) => {
    if (!show) return;
    query.value = "";
    category.value = "all";
    // 先用已加载的快照立即展示，再在后台刷新。
    const cached = auth.snapshot?.records;
    if (cached) {
      applyRecords(cached);
    } else {
      records.value = [];
      hasRecords.value = false;
    }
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

/**
 * 读取单条记录的完整内容。已在请求中的记录直接复用同一个 Promise；
 * 失败时写入该记录自己的错误并向调用方抛出。
 */
function ensureDetail(record: CampusRecord): Promise<CampusRecord> {
  const id = record.id;
  const cached = details.value[id];
  if (!needsDetail(record) || cached) {
    return Promise.resolve(cached ?? record);
  }
  const pending = detailInflight.get(id);
  if (pending) return pending;

  const epoch = detailEpoch;
  detailLoading.value = { ...detailLoading.value, [id]: true };
  detailErrors.value = without(detailErrors.value, id);
  const task = ipc
    .recordDetail(id)
    .then((detail) => {
      if (epoch === detailEpoch) {
        details.value = { ...details.value, [id]: detail };
      }
      return detail;
    })
    .catch((err: unknown) => {
      markSessionExpired(err);
      if (epoch === detailEpoch) {
        detailErrors.value = { ...detailErrors.value, [id]: errorText(err) };
      }
      throw err;
    })
    .finally(() => {
      // 被清空（重新打开/刷新）后的旧请求不再改动新状态。
      if (detailInflight.get(id) === task) {
        detailInflight.delete(id);
        detailLoading.value = without(detailLoading.value, id);
      }
    });
  detailInflight.set(id, task);
  return task;
}

function toggle(record: CampusRecord): void {
  if (isExpanded(record)) {
    expandedKey.value = "";
    return;
  }
  expandedKey.value = keyOf(record);
  // 错误已写入该记录的 detailErrors，在展开区域内展示。
  void ensureDetail(record).catch(() => undefined);
}

function retryDetail(record: CampusRecord): void {
  void ensureDetail(record).catch(() => undefined);
}

async function copyRecord(record: CampusRecord): Promise<void> {
  let target: CampusRecord;
  try {
    target = await ensureDetail(record);
  } catch (err) {
    studio.showToast("error", errorText(err));
    return;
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
  return !!record.id && !!detailErrors.value[record.id] && !details.value[record.id];
}

// NModal 内容经 Teleport 渲染，scoped 样式到不了卡片根节点，宽度直接用内联样式；
// 最小窗口 960px 时左右仍各留 32px。
const MODAL_STYLE = { width: "min(920px, calc(100vw - 64px))" };
</script>

<template>
  <NModal
    v-model:show="visible"
    preset="card"
    :bordered="false"
    class="history-modal"
    :style="MODAL_STYLE"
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
          :disabled="loading || refreshing"
          @click="loadHistory(true)"
        >
          <RefreshCw
            :size="17"
            :stroke-width="1.7"
            class="history-refresh-icon"
            :class="{ spinning: loading || refreshing }"
          />
        </button>
      </div>

      <div v-if="refreshWarning" class="history-warning" role="status">
        <CircleAlert :size="14" :stroke-width="1.7" class="history-warning-icon" />
        <span class="history-warning-text">
          刷新失败，以下为上次加载的记录：{{ refreshWarning }}
        </span>
        <NButton
          v-if="loadErrorIsAuth"
          size="tiny"
          type="primary"
          secondary
          @click="goConnect"
        >
          重新连接
        </NButton>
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
                <NSpin v-if="detailLoading[record.id]" :size="14" />
                <Copy v-else :size="15" :stroke-width="1.7" />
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
                v-if="detailLoading[record.id]"
                class="history-detail-state"
              >
                <NSpin :size="16" />
                <span>正在读取完整内容…</span>
              </div>
              <div
                v-else-if="detailFailed(record)"
                class="history-detail-state error"
              >
                <span>{{ detailErrors[record.id] }}</span>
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

.history-refresh-icon.spinning {
  animation: history-spin 1s linear infinite;
}

@keyframes history-spin {
  to {
    transform: rotate(360deg);
  }
}

html[data-reduce-motion="1"] .history-refresh-icon.spinning {
  animation: none;
}

.history-warning {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 10px;
  border: 1px solid var(--border);
  border-radius: 9px;
  background: var(--surface-2);
  font-size: 12.5px;
  color: var(--text-soft);
  line-height: 1.5;
}

.history-warning-icon {
  color: var(--amber);
  flex-shrink: 0;
}

.history-warning-text {
  flex: 1;
  min-width: 0;
  word-break: break-word;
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
