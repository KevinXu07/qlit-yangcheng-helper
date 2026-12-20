<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from "vue";
import { useRouter } from "vue-router";
import {
  NButton,
  NDatePicker,
  NInput,
  NInputNumber,
  NModal,
  NProgress,
  NSwitch,
} from "naive-ui";
import {
  AlarmClock,
  ArrowLeft,
  ArrowRight,
  Bookmark,
  CalendarDays,
  Check,
  CheckCircle2,
  ChevronDown,
  History,
  ChevronRight,
  CircleAlert,
  ClipboardCheck,
  Info,
  List,
  NotebookPen,
  Pencil,
  RefreshCw,
  RotateCcw,
  Send,
  Settings as SettingsIcon,
  Shuffle,
  SlidersHorizontal,
  Sparkles,
} from "lucide-vue-next";

import Segmented from "../components/Segmented.vue";
import StudioEntryCard from "../components/StudioEntryCard.vue";
import StudioHistoryModal from "../components/StudioHistoryModal.vue";
import { errorText } from "../api/ipc";
import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";
import { useStudioStore } from "../stores/studio";
import type { StudioEntry, StudioInputs } from "../types";
import { addDaysYmd, tsFromYmd, ymdFromTs } from "../utils/date";

const app = useAppStore();
const auth = useAuthStore();
const studio = useStudioStore();
const router = useRouter();

const STAGE_NAMES = [
  ["config", "计划"],
  ["generating", "生成"],
  ["review", "审阅"],
  ["submitting", "提交"],
  ["done", "结果"],
] as const;

const STRATEGIES: Record<string, { label: string; desc: string }> = {
  balance: { label: "均衡补齐", desc: "优先安排本学期记录较少的主题。" },
  rotate: { label: "依次轮换", desc: "按顺序轮换，每天安排一个主题。" },
  fixed: { label: "只写一个", desc: "选一个主题用于所有日期，数字为本学期已写篇数。" },
  subset: { label: "指定几个", desc: "在所选主题中均衡安排，数字为本学期已写篇数。" },
};

const CAT_COLORS_LIGHT = [
  "#516481", "#52726B", "#865E39", "#77658A",
  "#777045", "#426E7A", "#8A6156", "#636B81",
];
const CAT_COLORS_DARK = [
  "#B5C9E6", "#A7C9C1", "#E2BD96", "#CDB9DE",
  "#CFC796", "#9CC5D0", "#DDB8A9", "#BAC2D9",
];

const WEEKDAYS = "一二三四五六日";

function cloneInputs<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

const view = computed(() => studio.view);
const stage = computed(() => view.value?.stage ?? "config");
const isDark = computed(() => app.resolvedTheme === "dark");
const historyOpen = ref(false);

// 提交完成后刷新快照，让头部历史记录数量与最新已填日期同步。
watch(stage, (next, previous) => {
  if (next === "done" && previous && previous !== "done") {
    void auth.loadSnapshot().catch(() => undefined);
  }
});

/* ---------- 本地输入镜像 ---------- */
const localInputs = ref<StudioInputs | null>(null);
let inputsTimer: ReturnType<typeof setTimeout> | null = null;
let applyingInputs = false;

watch(
  () => view.value?.inputs,
  (inputs) => {
    if (inputs && !applyingInputs) {
      localInputs.value = cloneInputs(inputs);
    }
  },
  { immediate: true, deep: true },
);

function scheduleApplyInputs(): void {
  if (!localInputs.value) return;
  if (inputsTimer) clearTimeout(inputsTimer);
  inputsTimer = setTimeout(() => {
    void applyInputsNow();
  }, 250);
}

async function applyInputsNow(): Promise<void> {
  if (!localInputs.value) return;
  applyingInputs = true;
  try {
    const next = await studio.applyInputs(cloneInputs(localInputs.value));
    localInputs.value = cloneInputs(next.inputs);
  } catch (error) {
    studio.showToast("error", errorText(error));
  } finally {
    applyingInputs = false;
  }
}

function mutateInputs(mutator: (inputs: StudioInputs) => void): void {
  if (!localInputs.value) return;
  mutator(localInputs.value);
  scheduleApplyInputs();
}

/* ---------- 类别 ---------- */
const categories = computed<string[]>(() => {
  if (auth.snapshot?.categories?.length) return auth.snapshot.categories;
  const fromPlan = [...new Set(view.value?.plan.map((p) => p.category) ?? [])];
  return fromPlan;
});

function catColor(category: string): string {
  const palette = isDark.value ? CAT_COLORS_DARK : CAT_COLORS_LIGHT;
  const index = categories.value.indexOf(category);
  return palette[(index >= 0 ? index : 0) % palette.length];
}

const statCount = computed(() => {
  const map = new Map<string, number>();
  for (const stat of auth.snapshot?.stats ?? []) map.set(stat.category, stat.count);
  if (!map.size) {
    for (const record of auth.snapshot?.records ?? []) {
      map.set(record.category, (map.get(record.category) ?? 0) + 1);
    }
  }
  return map;
});

const filledDateSet = computed(
  () => new Set((auth.snapshot?.records ?? []).map((r) => r.rq.slice(0, 10))),
);

/* ---------- 日期 ---------- */
function todayDate(): Date {
  const now = new Date();
  return new Date(now.getFullYear(), now.getMonth(), now.getDate());
}

function parseYmd(value: string): Date {
  return new Date(`${value}T00:00:00`);
}

function weekdayLabel(dstr: string): string {
  const d = parseYmd(dstr);
  if (Number.isNaN(d.getTime())) return "";
  return `周${WEEKDAYS[(d.getDay() + 6) % 7]}`;
}

function fmtDate(dstr: string): string {
  const d = parseYmd(dstr);
  if (Number.isNaN(d.getTime())) return dstr;
  return `${d.getMonth() + 1}月${`${d.getDate()}`.padStart(2, "0")}日`;
}

const startTs = computed({
  get: () => (localInputs.value ? tsFromYmd(localInputs.value.start) : null),
  set: (ts: number | null) => {
    if (ts == null) return;
    mutateInputs((i) => {
      i.start = ymdFromTs(ts);
    });
  },
});

const endTs = computed({
  get: () => (localInputs.value ? tsFromYmd(localInputs.value.end) : null),
  set: (ts: number | null) => {
    if (ts == null) return;
    mutateInputs((i) => {
      i.end = ymdFromTs(ts);
    });
  },
});

const rangeDays = computed(() => {
  if (!localInputs.value) return 0;
  const s = tsFromYmd(localInputs.value.start);
  const e = tsFromYmd(localInputs.value.end);
  if (s == null || e == null) return 0;
  return Math.round((e - s) / 86400000) + 1;
});

const filledInRange = computed(() => {
  const inputs = localInputs.value;
  if (!inputs) return 0;
  let n = 0;
  for (const day of filledDateSet.value) {
    if (day >= inputs.start && day <= inputs.end) n++;
  }
  return n;
});

const weekendsInRange = computed(() => {
  const inputs = localInputs.value;
  if (!inputs) return 0;
  const s = tsFromYmd(inputs.start);
  if (s == null) return 0;
  let n = 0;
  const cursor = new Date(s);
  for (let i = 0; i < Math.max(rangeDays.value, 0); i++) {
    const wd = (cursor.getDay() + 6) % 7;
    if (wd >= 5) n++;
    cursor.setDate(cursor.getDate() + 1);
  }
  return n;
});

function termStartStr(): string {
  const dates = (auth.snapshot?.records ?? [])
    .map((r) => r.rq.slice(0, 10))
    .filter((d) => /^\d{4}-\d{2}-\d{2}$/.test(d))
    .sort();
  return dates[0] ?? addDaysYmd(ymdFromTs(todayDate().getTime()), -60);
}

function isQuickSelected(days: number | null): boolean {
  const inputs = localInputs.value;
  if (!inputs) return false;
  if (inputs.end !== ymdFromTs(todayDate().getTime())) return false;
  if (days == null) return inputs.start === termStartStr();
  return rangeDays.value === days;
}

function quickRange(days: number | null): void {
  const today = ymdFromTs(todayDate().getTime());
  mutateInputs((i) => {
    i.end = today;
    i.start = days
      ? addDaysYmd(today, -(days - 1))
      : termStartStr();
  });
}

/* ---------- 主题策略 ---------- */
function setStrategy(strategy: string): void {
  mutateInputs((i) => {
    i.strategy = strategy;
    if ((strategy === "fixed" || strategy === "subset") && !i.chosen.length) {
      i.chosen = categories.value.slice(0, 2);
    }
    if (strategy === "fixed") i.chosen = i.chosen.slice(0, 1);
  });
}

function toggleCategory(category: string): void {
  mutateInputs((i) => {
    if (i.strategy === "fixed") {
      i.chosen = [category];
    } else if (i.chosen.includes(category)) {
      i.chosen = i.chosen.filter((c) => c !== category);
    } else {
      i.chosen = [...i.chosen, category];
    }
  });
}

/* ---------- 计划预览 ---------- */
const planError = computed(() => {
  if (view.value?.validation_error) return view.value.validation_error;
  if (!view.value?.plan.length) return "暂无可用主题";
  return null;
});

interface Segment {
  category: string;
  count: number;
  color: string;
}

const planSegments = computed<Segment[]>(() => {
  const counts = new Map<string, number>();
  for (const item of view.value?.plan ?? []) {
    counts.set(item.category, (counts.get(item.category) ?? 0) + 1);
  }
  return [...counts.entries()]
    .sort((a, b) => b[1] - a[1])
    .map(([category, count]) => ({
      category,
      count,
      color: catColor(category),
    }));
});

const dayMenu = ref<{ date: string; category: string } | null>(null);
const excludedOpen = ref(false);

function openDayMenu(date: string, category: string): void {
  dayMenu.value = { date, category };
}

function pickCategory(category: string): void {
  const menu = dayMenu.value;
  dayMenu.value = null;
  if (!menu) return;
  mutateInputs((i) => {
    i.manual_overrides = { ...i.manual_overrides, [menu.date]: category };
  });
}

function resetDay(): void {
  const menu = dayMenu.value;
  dayMenu.value = null;
  if (!menu) return;
  mutateInputs((i) => {
    const overrides = { ...i.manual_overrides };
    delete overrides[menu.date];
    i.manual_overrides = overrides;
    i.excluded = i.excluded.filter((d) => d !== menu.date);
  });
}

function excludeDay(): void {
  const menu = dayMenu.value;
  dayMenu.value = null;
  if (!menu) return;
  mutateInputs((i) => {
    if (!i.excluded.includes(menu.date)) i.excluded = [...i.excluded, menu.date];
  });
}

function restoreExcluded(day: string): void {
  mutateInputs((i) => {
    i.excluded = i.excluded.filter((d) => d !== day);
  });
}

async function reseedPlan(): Promise<void> {
  try {
    const next = await studio.reseed();
    localInputs.value = cloneInputs(next.inputs);
    studio.showToast("info", "已换一批排期");
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

async function startGeneration(): Promise<void> {
  if (stage.value !== "config" || planError.value) return;
  filter.value = "all";
  cancelling.value = false;
  try {
    await studio.generate();
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

/* ---------- 生成中 ---------- */
const cancelling = ref(false);
const logBox = ref<HTMLElement | null>(null);

watch(
  () => studio.genLogs.length,
  async () => {
    await nextTick();
    if (logBox.value) logBox.value.scrollTop = logBox.value.scrollHeight;
  },
);

watch(stage, () => {
  cancelling.value = false;
});

const genOkCount = computed(
  () =>
    view.value?.entries.filter((e) => e.xwjl && e.zjfs).length ?? 0,
);

const genDoneCount = computed(() =>
  Math.max(genOkCount.value, studio.genDone),
);

const genPercent = computed(() => {
  const total = view.value?.plan.length ?? 0;
  if (!total) return 0;
  return Math.min(100, Math.round((genDoneCount.value / total) * 100));
});

const genCatRows = computed(() => {
  const totals = new Map<string, number>();
  for (const item of view.value?.plan ?? []) {
    totals.set(item.category, (totals.get(item.category) ?? 0) + 1);
  }
  const done = new Map<string, number>();
  for (const entry of view.value?.entries ?? []) {
    if (entry.xwjl && entry.zjfs) {
      done.set(entry.category, (done.get(entry.category) ?? 0) + 1);
    }
  }
  return [...totals.entries()].map(([category, total]) => ({
    category,
    total,
    done: done.get(category) ?? 0,
    color: catColor(category),
  }));
});

function ringDashOffset(percent: number): number {
  const circumference = 2 * Math.PI * 31.5;
  return circumference * (1 - percent / 100);
}

async function cancelCurrent(): Promise<void> {
  cancelling.value = true;
  try {
    if (stage.value === "generating") await studio.cancelGenerate();
    else if (stage.value === "submitting") await studio.cancelSubmit();
  } catch {
    cancelling.value = false;
  }
}

/* ---------- 审阅 ---------- */
const filter = ref<"all" | "attn" | "skip">("all");
const attentionSet = computed(() => new Set(view.value?.attention ?? []));

const entries = computed<StudioEntry[]>(() => view.value?.entries ?? []);
const skippedCount = computed(() => entries.value.filter((e) => e.skip).length);
const rewritingList = computed(() => view.value?.rewriting ?? []);
const anyRewriting = computed(() => rewritingList.value.length > 0);

const filteredEntries = computed(() => {
  return entries.value.filter((entry) => {
    if (stage.value === "review") {
      if (filter.value === "attn" && !attentionSet.value.has(entry.index)) return false;
      if (filter.value === "skip" && !entry.skip) return false;
    }
    return true;
  });
});

const rewriteAttentionDisabled = computed(() => {
  if (anyRewriting.value) return true;
  const edited = new Set(view.value?.entries.map((e, i) => (e.edited ? i : -1)) ?? []);
  return ![...attentionSet.value].some((i) => !edited.has(i));
});

async function onEdit(index: number, xwjl: string, zjfs: string): Promise<void> {
  try {
    await studio.edit(index, xwjl, zjfs);
  } catch {
    // 编辑防抖保存失败不打断输入（后端日志已记录）。
  }
}

async function onToggleSkip(index: number, skip: boolean): Promise<void> {
  try {
    await studio.toggleSkip(index, skip);
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

async function onRegenerate(index: number, hint: string): Promise<void> {
  try {
    await studio.regenerate(index, hint);
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

async function regenerateAttention(): Promise<void> {
  try {
    await studio.regenerateAttention();
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

/* 返回修改计划 */
const backConfirmOpen = ref(false);
function backToConfig(): void {
  const hasContent = entries.value.some((e) => e.xwjl && e.zjfs);
  if (hasContent) {
    backConfirmOpen.value = true;
  } else {
    void doBackToConfig();
  }
}
async function doBackToConfig(): Promise<void> {
  backConfirmOpen.value = false;
  try {
    const next = await studio.backToConfig();
    localInputs.value = cloneInputs(next.inputs);
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

/* 提交设置 */
const submitSettingsOpen = ref(false);
const submitInterval = ref(app.settings.interval);
const submitRetry = ref(app.settings.retry);

watch(
  () => app.settings.interval,
  (v) => {
    submitInterval.value = v;
  },
);
watch(
  () => app.settings.retry,
  (v) => {
    submitRetry.value = v;
  },
);

async function saveSubmitSettings(): Promise<void> {
  try {
    await app.saveSettings({
      interval: Math.max(0, submitInterval.value || 0),
      retry: Math.max(0, Math.floor(submitRetry.value || 0)),
    });
    submitSettingsOpen.value = false;
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

/* 确认提交 */
const submitConfirmOpen = ref(false);
const nonSkipEntries = computed(() =>
  entries.value.filter((e) => !e.skip && e.xwjl && e.zjfs),
);
const overwritingCount = computed(() => {
  if (!localInputs.value?.override_existing) return 0;
  return nonSkipEntries.value.filter((e) => filledDateSet.value.has(e.date)).length;
});

function openSubmitConfirm(): void {
  if (anyRewriting.value) return;
  if (!nonSkipEntries.value.length) {
    studio.showToast("info", "没有要提交的条目");
    return;
  }
  submitConfirmOpen.value = true;
}

const submitRangeText = computed(() => {
  const list = nonSkipEntries.value;
  if (!list.length) return "";
  const dates = [...list.map((e) => e.date)].sort();
  return `${fmtDate(dates[0])} 到 ${fmtDate(dates[dates.length - 1])}，共 ${dates.length} 篇。`;
});

async function doSubmit(): Promise<void> {
  submitConfirmOpen.value = false;
  cancelling.value = false;
  try {
    await studio.submit();
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

/* ---------- 提交中 ---------- */
const submitCounts = computed(() => {
  const counts: Record<string, number> = {};
  for (const entry of entries.value) {
    counts[entry.status || ""] = (counts[entry.status || ""] ?? 0) + 1;
  }
  return counts;
});

const subCompleted = computed(
  () => (submitCounts.value["ok"] ?? 0) + (submitCounts.value["fail"] ?? 0),
);
const subTotal = computed(
  () =>
    subCompleted.value +
    (submitCounts.value["running"] ?? 0) +
    (submitCounts.value["queued"] ?? 0),
);
const subCurrent = computed(() => {
  const running = entries.value.find((e) => e.status === "running");
  return running ? fmtDate(running.date) : null;
});
const subPercent = computed(() =>
  subTotal.value ? Math.round((subCompleted.value / subTotal.value) * 100) : 0,
);

/* ---------- 结果 ---------- */
const doneFailed = computed(() => submitCounts.value["fail"] ?? 0);
const donePending = computed(() => {
  const empty = submitCounts.value[""] ?? 0;
  return Math.max(0, empty - skippedCount.value);
});

const doneTitle = computed(() => {
  const failed = doneFailed.value;
  const nonSkip = entries.value.length - skippedCount.value;
  let title = failed ? "部分提交失败" : "提交完成";
  if (failed > 0 && failed === nonSkip) title = "提交失败";
  if (donePending.value > 0 || (cancelling.value && failed > 0)) {
    title = "提交已停止";
  }
  return title;
});

const doneDetail = computed(() => {
  const ok = submitCounts.value["ok"] ?? 0;
  let text = `成功 ${ok} 篇  ·  失败 ${doneFailed.value} 篇  ·  跳过 ${skippedCount.value} 篇`;
  if (donePending.value > 0) text += `  ·  未提交 ${donePending.value} 篇`;
  return text;
});

const doneBad = computed(() => doneFailed.value > 0 || donePending.value > 0);

async function retryFailedAll(): Promise<void> {
  cancelling.value = false;
  try {
    await studio.retryFailed();
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

async function retryOne(index: number): Promise<void> {
  cancelling.value = false;
  try {
    await studio.submit(undefined, undefined, [index]);
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

async function newRound(): Promise<void> {
  try {
    const next = await studio.newRound();
    localInputs.value = cloneInputs(next.inputs);
    filter.value = "all";
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}

/* ---------- 加载 / 错误态 ---------- */
const connected = computed(() => auth.demo || auth.session.stored);
const loadFailed = computed(() => !!studio.loadError && !view.value);

function isAuthLoadError(): boolean {
  const err = studio.loadError;
  if (!err) return false;
  if (err.code === "AUTH_EXPIRED" || err.code === "AUTH_REQUIRED" || err.code === "AUTH_INVALID") {
    return true;
  }
  const lower = err.message.toLowerCase();
  if (lower.startsWith("网络")) return false;
  return [
    "session", "鉴权", "过期", "登录", "auth", "401", "403", "sso",
    "短 jwt", "长 jwt",
  ].some((k) => lower.includes(k));
}

const loadErrorText = computed(() => {
  const err = studio.loadError;
  if (!err) return "";
  return err.message
    .replace(/<[^>]*>/g, " ")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 160);
});

async function retryLoad(): Promise<void> {
  studio.loadError = null;
  await studio.refresh().catch(() => undefined);
}

onMounted(() => {
  void (async () => {
    // 守卫兜底：本地状态可能落后于后端（如抓取刚成功、状态刷新未返回），
    // 跳转连接页前先同步一次登录状态，避免误判未连接。
    if (!auth.demo && !auth.session.stored) {
      await auth.refreshStatus().catch(() => undefined);
      if (!auth.demo && !auth.session.stored) {
        void router.replace("/connect");
        return;
      }
    }
    await studio.ensureLoaded().catch(() => undefined);
    localInputs.value = view.value
      ? cloneInputs(view.value.inputs)
      : null;
    if (connected.value && !auth.snapshot) {
      await auth.loadSnapshot().catch(() => undefined);
    }
    await studio.consumePendingCategory().catch(() => undefined);
    if (view.value) localInputs.value = cloneInputs(view.value.inputs);
  })();
});

watch(
  () => auth.demo,
  () => {
    // 示例模式切换后后端状态已重置，本地镜像同步刷新。
    void studio.refresh().catch(() => undefined);
  },
);

</script>

<template>
  <div class="studio-root">
    <!-- 头部：标题 + 步骤条 -->
    <header class="studio-header">
      <h1 class="serif studio-title">工作台</h1>
      <div class="stepper">
        <template v-for="(step, i) in STAGE_NAMES" :key="step[0]">
          <span
            v-if="i > 0"
            class="step-line"
            :class="{ done: i <= STAGE_NAMES.findIndex((s) => s[0] === stage) }"
          />
          <span
            class="step-circle"
            :class="{
              active: step[0] === stage,
              complete:
                i < STAGE_NAMES.findIndex((s) => s[0] === stage),
            }"
          >
            <Check
              v-if="i < STAGE_NAMES.findIndex((s) => s[0] === stage)"
              :size="17"
              :stroke-width="2"
            />
            <span v-else class="nums">{{ i + 1 }}</span>
          </span>
          <span
            class="step-label"
            :class="{ active: step[0] === stage }"
          >
            {{ step[1] }}
          </span>
        </template>
      </div>
    </header>

    <!-- 登录过期横幅 -->
    <div
      v-if="auth.sessionValid === false && !auth.demo"
      class="session-banner"
    >
      <CircleAlert :size="16" :stroke-width="1.8" class="banner-icon" />
      <span class="grow">登录已过期</span>
      <n-button size="small" @click="router.push('/connect')">重新连接</n-button>
    </div>

    <!-- 加载骨架 -->
    <div v-if="studio.loading && !view" class="studio-loading">
      <div class="skeleton skel-heading" />
      <div class="loading-cols">
        <div class="skeleton skel-box" style="flex: 5" />
        <div class="skeleton skel-box" style="flex: 7" />
      </div>
    </div>

    <!-- 鉴权错误 -->
    <div v-else-if="loadFailed && isAuthLoadError()" class="center-state">
      <AlarmClock :size="40" :stroke-width="1.4" class="amber-icon" />
      <h2 class="state-title">登录已过期</h2>
      <p class="state-desc">需要重新连接本人的校园账号</p>
      <n-button
        type="primary"
        style="width: 170px"
        class="state-btn"
        @click="router.push('/connect')"
      >
        重新连接
      </n-button>
    </div>

    <!-- 通用错误 -->
    <div v-else-if="loadFailed" class="center-state">
      <CircleAlert :size="40" :stroke-width="1.4" class="err-icon" />
      <h2 class="state-title">加载失败</h2>
      <p class="state-desc">{{ loadErrorText }}</p>
      <n-button type="primary" class="state-btn" @click="retryLoad">重试</n-button>
    </div>

    <template v-else-if="view">
      <!-- ═══ CONFIG ═══ -->
      <div v-if="stage === 'config' && localInputs" class="stage-body config-grid">
        <div class="config-left">
          <!-- 日期卡 -->
          <section class="card date-card">
            <div class="card-heading-row">
              <span class="heading-icon"><CalendarDays :size="21" :stroke-width="1.7" /></span>
              <h2 class="serif card-heading">日期范围</h2>
              <span class="grow" />
              <span
                class="range-days"
                :class="{ error: rangeDays <= 0 }"
              >
                {{ rangeDays > 0 ? `共 ${rangeDays} 天` : "日期有误" }}
              </span>
            </div>

            <div class="date-boxes">
              <div class="date-box">
                <div class="date-box-label">
                  <span>开始日期 · {{ weekdayLabel(localInputs.start) }}</span>
                  <ChevronDown :size="17" :stroke-width="1.7" class="muted-icon" />
                </div>
                <n-date-picker
                  v-model:value="startTs"
                  type="date"
                  :clearable="false"
                  format="yyyy-MM-dd"
                  class="date-picker"
                />
              </div>
              <ArrowRight :size="16" :stroke-width="1.7" class="muted-icon arrow-icon" />
              <div class="date-box">
                <div class="date-box-label">
                  <span>结束日期 · {{ weekdayLabel(localInputs.end) }}</span>
                  <ChevronDown :size="17" :stroke-width="1.7" class="muted-icon" />
                </div>
                <n-date-picker
                  v-model:value="endTs"
                  type="date"
                  :clearable="false"
                  format="yyyy-MM-dd"
                  class="date-picker"
                />
              </div>
            </div>

            <div class="quick-row">
              <button
                type="button"
                class="quick-chip"
                :class="{ selected: isQuickSelected(7) }"
                @click="quickRange(7)"
              >
                近 7 天
              </button>
              <button
                type="button"
                class="quick-chip"
                :class="{ selected: isQuickSelected(14) }"
                @click="quickRange(14)"
              >
                近 14 天
              </button>
              <button
                type="button"
                class="quick-chip"
                :class="{ selected: isQuickSelected(30) }"
                @click="quickRange(30)"
              >
                近 30 天
              </button>
              <button
                type="button"
                class="quick-chip wide"
                :class="{ selected: isQuickSelected(null) }"
                @click="quickRange(null)"
              >
                本学期至今
              </button>
            </div>

            <div class="rule spaced-rule" />

            <div class="switch-row">
              <span class="switch-label">跳过周末</span>
              <span class="switch-detail">共 {{ weekendsInRange }} 天</span>
              <n-switch
                :value="localInputs.skip_weekend"
                title="跳过周末"
                @update:value="(v: boolean) => mutateInputs((i) => { i.skip_weekend = v; })"
              />
            </div>
            <div class="switch-row">
              <span class="switch-label">覆盖已填日期</span>
              <span class="switch-detail">已有 {{ filledInRange }} 天记录</span>
              <n-switch
                :value="localInputs.override_existing"
                title="覆盖已填日期"
                @update:value="(v: boolean) => mutateInputs((i) => { i.override_existing = v; })"
              />
            </div>
            <p v-if="localInputs.override_existing" class="override-warn">
              提交后会改写这些日期的原记录。
            </p>
          </section>

          <!-- 主题卡 -->
          <section class="card topic-card">
            <div class="card-heading-row">
              <span class="heading-icon"><Bookmark :size="21" :stroke-width="1.7" /></span>
              <h2 class="serif card-heading">手记主题</h2>
            </div>
            <Segmented
              :options="
                Object.entries(STRATEGIES).map(([value, s]) => ({
                  value,
                  label: s.label,
                }))
              "
              :model-value="localInputs.strategy"
              :height="38"
              class="strategy-seg"
              @update:model-value="setStrategy"
            />
            <p class="strategy-desc">
              {{ STRATEGIES[localInputs.strategy]?.desc ?? "" }}
            </p>
            <div
              v-if="localInputs.strategy === 'fixed' || localInputs.strategy === 'subset'"
              class="cat-chips"
            >
              <button
                v-for="cat in categories"
                :key="cat"
                type="button"
                class="cat-chip"
                :class="{ selected: localInputs.chosen.includes(cat) }"
                :title="cat"
                @click="toggleCategory(cat)"
              >
                <Check
                  v-if="localInputs.chosen.includes(cat)"
                  :size="14"
                  :stroke-width="2.2"
                  class="chip-check"
                />
                <span
                  v-else
                  class="chip-dot"
                  :style="{ background: catColor(cat) }"
                />
                <span class="chip-name">{{ cat }}</span>
                <span class="chip-count nums">{{ statCount.get(cat) ?? 0 }}</span>
              </button>
            </div>
          </section>

          <button
            type="button"
            class="history-card"
            title="查看历史填写记录"
            @click="historyOpen = true"
          >
            <span class="history-card-icon">
              <History :size="20" :stroke-width="1.7" />
            </span>
            <span class="history-card-text">
              <span class="serif history-card-title">历史填写记录</span>
              <span class="history-card-desc">
                <!-- 快照未加载时不显示数量，避免误显示「0 篇」。 -->
                <template v-if="auth.snapshot">
                  查看本学期已填写的 {{ auth.snapshot.records.length }} 篇记录
                </template>
                <template v-else>查看本学期已填写的记录</template>
              </span>
            </span>
            <ChevronRight :size="18" :stroke-width="1.7" class="muted-icon" />
          </button>
        </div>

        <!-- 预览卡 -->
        <section class="card preview-card">
          <div class="preview-head">
            <span class="heading-icon"><List :size="21" :stroke-width="1.7" /></span>
            <h2 class="serif card-heading">计划预览</h2>
            <span class="plan-count">{{ view.plan.length }} 篇</span>
            <span class="grow" />
            <button
              v-if="localInputs.excluded.length"
              type="button"
              class="text-action muted-action"
              @click="excludedOpen = true"
            >
              <RotateCcw :size="17" :stroke-width="1.8" />
              <span>已排除 {{ localInputs.excluded.length }}</span>
            </button>
            <button
              v-if="view.plan.length"
              type="button"
              class="text-action"
              @click="reseedPlan"
            >
              <Shuffle :size="17" :stroke-width="1.8" />
              <span>换一批排期</span>
            </button>
          </div>

          <div class="preview-scroll">
            <template v-if="view.plan.length">
              <div class="segments-wrap">
                <div class="segments-bar">
                  <span
                    v-for="seg in planSegments"
                    :key="seg.category"
                    class="segment-piece"
                    :style="{ background: seg.color, flexGrow: seg.count }"
                  />
                </div>
                <div class="segments-legend">
                  <span
                    v-for="seg in planSegments"
                    :key="seg.category"
                    class="legend-item"
                  >
                    <span class="legend-dot" :style="{ background: seg.color }" />
                    <span class="legend-name" :title="seg.category">{{ seg.category }}</span>
                    <span class="legend-count nums">{{ seg.count }}</span>
                  </span>
                </div>
              </div>
              <div class="rule" />
              <div
                v-for="item in view.plan"
                :key="item.date"
                class="day-row"
                title="更换主题或排除这一天"
                @click="openDayMenu(item.date, item.category)"
              >
                <span class="day-date">{{ fmtDate(item.date) }}</span>
                <span
                  class="day-weekday"
                  :class="{ weekend: parseYmd(item.date).getDay() === 0 || parseYmd(item.date).getDay() === 6 }"
                >
                  {{ weekdayLabel(item.date) }}
                </span>
                <span
                  class="day-bar"
                  :class="{ manual: item.manual_category }"
                />
                <span class="cat-dot" :style="{ background: catColor(item.category) }" />
                <span class="day-cat">{{ item.category }}</span>
                <Pencil
                  v-if="item.manual_category"
                  :size="16"
                  :stroke-width="1.7"
                  class="manual-icon"
                  title="手动指定"
                />
                <span v-if="item.overwrite" class="overwrite-tag">将覆盖</span>
                <ChevronRight :size="18" :stroke-width="1.7" class="muted-icon" />
              </div>
            </template>
            <div v-else class="preview-empty">
              <NotebookPen :size="36" :stroke-width="1.4" class="empty-icon" />
              <p class="empty-title">{{ planError }}</p>
              <p class="empty-hint">
                {{
                  localInputs.excluded.length
                    ? "可调整日期范围，或恢复已排除的日期。"
                    : "请调整日期或主题后再生成。"
                }}
              </p>
            </div>
          </div>

          <div class="rule" />
          <div class="generate-area">
            <template v-if="!view.has_api_key">
              <Info :size="17" :stroke-width="1.8" class="amber-icon inline-icon" />
              <span class="generate-note">未配置模型，将使用本地模板</span>
              <button
                type="button"
                class="text-action muted-action"
                @click="router.push('/settings')"
              >
                <SettingsIcon :size="17" :stroke-width="1.8" />
                <span>去设置</span>
              </button>
            </template>
            <template v-else>
              <NotebookPen :size="20" :stroke-width="1.7" class="amber-icon inline-icon" />
              <span class="generate-note">生成后可逐篇修改，确认后再提交。</span>
            </template>
            <n-button
              type="primary"
              class="generate-btn"
              :disabled="!!planError"
              :style="{ opacity: planError ? 0.45 : 1 }"
              @click="startGeneration"
            >
              <template #icon><Sparkles :size="17" :stroke-width="1.8" /></template>
              开始生成
            </n-button>
          </div>
        </section>
      </div>

      <!-- ═══ GENERATING ═══ -->
      <div v-else-if="stage === 'generating'" class="stage-body generating-grid">
        <section class="card gen-panel">
          <div class="card-heading-row">
            <span class="heading-icon"><NotebookPen :size="21" :stroke-width="1.7" /></span>
            <h2 class="serif card-heading">正在生成手记</h2>
          </div>

          <div class="gen-overview">
            <div class="gen-ring-wrap">
              <svg width="70" height="70" class="gen-ring">
                <circle
                  cx="35"
                  cy="35"
                  r="31.5"
                  fill="none"
                  stroke="var(--accent-soft)"
                  stroke-width="5"
                />
                <circle
                  cx="35"
                  cy="35"
                  r="31.5"
                  fill="none"
                  stroke="var(--accent)"
                  stroke-width="5"
                  stroke-linecap="round"
                  :stroke-dasharray="2 * Math.PI * 31.5"
                  :stroke-dashoffset="ringDashOffset(genPercent)"
                  transform="rotate(-90 35 35)"
                />
              </svg>
              <span class="gen-percent nums">{{ genPercent }}%</span>
            </div>
            <div class="gen-overview-text">
              <p class="gen-status">已生成 {{ genDoneCount }} / {{ view.plan.length }} 篇</p>
              <p class="gen-sub">取消后会保留已写好的手记。</p>
            </div>
          </div>

          <div class="rule" />

          <div class="gen-cat-rows">
            <div v-for="row in genCatRows" :key="row.category" class="gen-cat-row">
              <span class="cat-dot" :style="{ background: row.color }" />
              <span class="gen-cat-name" :title="row.category">{{ row.category }}</span>
              <n-progress
                type="line"
                :percentage="row.total ? Math.round((row.done / row.total) * 100) : 0"
                :height="5"
                :show-indicator="false"
                :color="row.color"
                rail-color="var(--border)"
                class="gen-cat-bar"
              />
              <span class="gen-cat-count nums">{{ row.done }} / {{ row.total }}</span>
            </div>
          </div>

          <div class="rule" />

          <p class="gen-log-title">生成日志</p>
          <div ref="logBox" class="gen-log-box">
            <p class="gen-log-text">
              {{ studio.genLogs.length ? studio.genLogs.join("\n") : "正在准备手记…" }}
            </p>
          </div>

          <div class="grow" />
          <n-button
            class="cancel-gen-btn"
            :disabled="cancelling"
            style="align-self: flex-start"
            @click="cancelCurrent"
          >
            {{ cancelling ? "正在取消…" : "取消生成" }}
          </n-button>
        </section>

        <div class="cards-scroll">
          <StudioEntryCard
            v-for="entry in entries"
            :key="entry.index"
            :entry="entry"
            :stage="stage"
            :attention="attentionSet.has(entry.index)"
            :categories="categories"
            @edit="onEdit"
            @toggle-skip="onToggleSkip"
            @regenerate="onRegenerate"
            @retry-one="retryOne"
          />
        </div>
      </div>

      <!-- ═══ REVIEW ═══ -->
      <div v-else-if="stage === 'review'" class="stage-body review-col">
        <div class="review-tools">
          <Segmented
            :options="[
              { value: 'all', label: `全部 ${entries.length}` },
              { value: 'attn', label: `需留意 ${attentionSet.size}` },
              { value: 'skip', label: `已跳过 ${skippedCount}` },
            ]"
            :model-value="filter"
            :height="36"
            width="350px"
            class="review-seg"
            @update:model-value="(v: string) => (filter = v as typeof filter.value)"
          />
          <span class="grow" />
          <button
            type="button"
            class="text-action muted-action"
            :disabled="anyRewriting"
            @click="backToConfig"
          >
            <ArrowLeft :size="17" :stroke-width="1.8" />
            <span>返回修改计划</span>
          </button>
          <button
            type="button"
            class="text-action"
            :disabled="rewriteAttentionDisabled"
            :style="{ opacity: rewriteAttentionDisabled ? 0.45 : 1 }"
            title="保留手动修改过的内容"
            @click="regenerateAttention"
          >
            <RefreshCw :size="17" :stroke-width="1.8" />
            <span>重新生成需留意项</span>
          </button>
        </div>

        <div class="cards-scroll grow-scroll">
          <StudioEntryCard
            v-for="entry in filteredEntries"
            :key="entry.index"
            :entry="entry"
            :stage="stage"
            :attention="attentionSet.has(entry.index)"
            :categories="categories"
            @edit="onEdit"
            @toggle-skip="onToggleSkip"
            @regenerate="onRegenerate"
            @retry-one="retryOne"
          />
          <section v-if="!filteredEntries.length" class="empty-filter card">
            没有符合筛选的手记
          </section>
        </div>

        <section class="card submit-bar">
          <ClipboardCheck :size="22" :stroke-width="1.6" class="heading-icon" />
          <span class="submit-count">将提交 {{ entries.length - skippedCount }} 篇</span>
          <span class="submit-status grow">
            {{
              anyRewriting
                ? `正在重写 ${rewritingList.length} 篇`
                : `已跳过 ${skippedCount} 篇`
            }}
          </span>
          <button
            type="button"
            class="text-action muted-action"
            @click="submitSettingsOpen = true"
          >
            <SlidersHorizontal :size="17" :stroke-width="1.8" />
            <span>提交设置</span>
          </button>
          <n-button
            type="primary"
            class="confirm-submit-btn"
            :disabled="anyRewriting || entries.length === skippedCount"
            :style="{
              opacity: anyRewriting || entries.length === skippedCount ? 0.45 : 1,
            }"
            @click="openSubmitConfirm"
          >
            <template #icon><Send :size="17" :stroke-width="1.8" /></template>
            确认提交
          </n-button>
        </section>
      </div>

      <!-- ═══ SUBMITTING ═══ -->
      <div v-else-if="stage === 'submitting'" class="stage-body review-col">
        <section class="card submit-progress-card">
          <div class="submit-progress-row">
            <span class="serif sub-status">提交进度&nbsp;&nbsp;{{ subCompleted }} / {{ subTotal }}</span>
            <span class="sub-detail grow">
              成功 {{ submitCounts["ok"] ?? 0 }} 篇&nbsp;&nbsp;·&nbsp;&nbsp;失败
              {{ submitCounts["fail"] ?? 0 }} 篇{{
                subCurrent ? `  ·  正在提交 ${subCurrent}` : ""
              }}
            </span>
            <n-button
              class="cancel-submit-btn"
              :disabled="cancelling"
              @click="cancelCurrent"
            >
              {{ cancelling ? "正在取消…" : "取消提交" }}
            </n-button>
          </div>
          <n-progress
            type="line"
            :percentage="subPercent"
            :height="6"
            :show-indicator="false"
            :color="app.resolvedTheme === 'dark' ? '#f2efe9' : '#242220'"
            rail-color="var(--accent-soft)"
            class="sub-bar"
          />
        </section>

        <div class="cards-scroll grow-scroll">
          <StudioEntryCard
            v-for="entry in entries"
            :key="entry.index"
            :entry="entry"
            :stage="stage"
            :attention="attentionSet.has(entry.index)"
            :categories="categories"
            @edit="onEdit"
            @toggle-skip="onToggleSkip"
            @regenerate="onRegenerate"
            @retry-one="retryOne"
          />
        </div>
      </div>

      <!-- ═══ DONE ═══ -->
      <div v-else-if="stage === 'done'" class="stage-body review-col">
        <section class="card done-summary">
          <component
            :is="doneBad ? CircleAlert : CheckCircle2"
            :size="44"
            :stroke-width="1.5"
            class="done-stamp"
            :class="doneBad ? 'done-stamp-bad' : 'done-stamp-ok'"
          />
          <div class="done-text grow">
            <p class="serif done-title">{{ doneTitle }}</p>
            <p class="done-detail">{{ doneDetail }}</p>
          </div>
          <n-button
            v-if="doneFailed > 0"
            type="primary"
            class="done-action"
            @click="retryFailedAll"
          >
            <template #icon><RefreshCw :size="17" :stroke-width="1.8" /></template>
            重试失败的
          </n-button>
          <n-button
            :type="doneFailed > 0 ? 'default' : 'primary'"
            class="done-action"
            @click="router.push('/')"
          >
            回到总览
          </n-button>
          <n-button class="done-action" @click="newRound">再写一批</n-button>
        </section>

        <div class="cards-scroll grow-scroll">
          <StudioEntryCard
            v-for="entry in entries"
            :key="entry.index"
            :entry="entry"
            :stage="stage"
            :attention="attentionSet.has(entry.index)"
            :categories="categories"
            @edit="onEdit"
            @toggle-skip="onToggleSkip"
            @regenerate="onRegenerate"
            @retry-one="retryOne"
          />
        </div>
      </div>
    </template>

    <!-- 更换主题弹窗 -->
    <n-modal
      :show="!!dayMenu"
      preset="card"
      class="day-menu-modal"
      @update:show="(v: boolean) => { if (!v) dayMenu = null; }"
    >
      <template #header>
        <span class="serif modal-title">
          {{ dayMenu ? `${fmtDate(dayMenu.date)} · 更换主题` : "" }}
        </span>
      </template>
      <div class="day-menu-rows">
        <button
          v-for="cat in categories"
          :key="cat"
          type="button"
          class="day-menu-row"
          @click="pickCategory(cat)"
        >
          <span class="cat-dot" :style="{ background: catColor(cat) }" />
          <span class="grow">{{ cat }}</span>
          <Check
            v-if="dayMenu?.category === cat"
            :size="15"
            :stroke-width="2"
            class="heading-icon"
          />
          <span v-else class="check-holder" />
        </button>
      </div>
      <template #footer>
        <div class="modal-footer">
          <n-button text @click="dayMenu = null">取消</n-button>
          <n-button text class="footer-muted" @click="resetDay">恢复自动</n-button>
          <n-button text type="error" class="footer-danger" @click="excludeDay">
            排除这一天
          </n-button>
        </div>
      </template>
    </n-modal>

    <!-- 已排除弹窗 -->
    <n-modal
      v-model:show="excludedOpen"
      preset="card"
      class="excluded-modal"
    >
      <template #header>
        <span class="serif modal-title">已排除的日期</span>
      </template>
      <div class="excluded-rows">
        <div
          v-for="day in [...(localInputs?.excluded ?? [])].sort()"
          :key="day"
          class="excluded-row"
        >
          <span class="grow">{{ day }}</span>
          <button type="button" class="text-action" @click="restoreExcluded(day)">
            <RotateCcw :size="17" :stroke-width="1.8" />
            <span>恢复</span>
          </button>
        </div>
      </div>
      <template #footer>
        <div class="modal-footer-end">
          <n-button text @click="excludedOpen = false">关闭</n-button>
        </div>
      </template>
    </n-modal>

    <!-- 返回修改计划确认 -->
    <n-modal v-model:show="backConfirmOpen" preset="card" class="confirm-modal">
      <template #header>
        <span class="serif modal-title">返回修改计划？</span>
      </template>
      <p class="confirm-body">重新生成会覆盖已写好的内容（手动改过的也会丢）。</p>
      <template #footer>
        <div class="modal-footer-end">
          <n-button text @click="backConfirmOpen = false">取消</n-button>
          <n-button text type="primary" class="footer-primary" @click="doBackToConfig">
            返回
          </n-button>
        </div>
      </template>
    </n-modal>

    <!-- 提交设置 -->
    <n-modal v-model:show="submitSettingsOpen" preset="card" class="confirm-modal">
      <template #header>
        <span class="serif modal-title">提交设置</span>
      </template>
      <div class="submit-settings-fields">
        <label class="ss-field">
          <span>提交间隔（秒）</span>
          <n-input-number
            v-model:value="submitInterval"
            :min="0"
            :max="60"
            :step="0.5"
            style="width: 180px"
          />
        </label>
        <label class="ss-field">
          <span>失败重试（次）</span>
          <n-input-number
            v-model:value="submitRetry"
            :min="0"
            :max="10"
            :step="1"
            style="width: 180px"
          />
        </label>
      </div>
      <template #footer>
        <div class="modal-footer-end">
          <n-button text type="primary" class="footer-primary" @click="saveSubmitSettings">
            保存
          </n-button>
        </div>
      </template>
    </n-modal>

    <!-- 确认提交 -->
    <n-modal v-model:show="submitConfirmOpen" preset="card" class="confirm-modal">
      <template #header>
        <span class="serif modal-title">确认提交？</span>
      </template>
      <p class="confirm-body">{{ submitRangeText }}</p>
      <p v-if="overwritingCount > 0" class="confirm-body confirm-error">
        其中 {{ overwritingCount }} 篇会覆盖已提交的记录，不可撤回。
      </p>
      <template #footer>
        <div class="modal-footer-end">
          <n-button text class="footer-muted" @click="submitConfirmOpen = false">
            再想想
          </n-button>
          <n-button text type="primary" class="footer-primary" @click="doSubmit">
            提交
          </n-button>
        </div>
      </template>
    </n-modal>

    <StudioHistoryModal v-model:show="historyOpen" />
  </div>
</template>

<style scoped>
.studio-root {
  height: calc(100vh - 76px);
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 16px 36px 18px;
  max-width: 1280px;
  margin: 0 auto;
  width: 100%;
}

.studio-header {
  display: flex;
  align-items: center;
  height: 42px;
  flex-shrink: 0;
}

.studio-title {
  flex: 2;
  font-size: 30px;
  font-weight: 600;
  color: var(--text);
  white-space: nowrap;
}

.history-card {
  display: flex;
  align-items: center;
  gap: 12px;
  width: 100%;
  padding: 15px 18px;
  border: 1px solid var(--border);
  border-radius: 17px;
  background: var(--surface);
  box-shadow: var(--card-shadow);
  text-align: left;
  cursor: pointer;
  flex-shrink: 0;
  transition:
    border-color 160ms ease-out,
    transform 160ms ease-out;
}

.history-card:hover {
  border-color: var(--border-strong);
  transform: translateY(-1px);
}

.history-card-icon {
  width: 38px;
  height: 38px;
  border-radius: 11px;
  background: var(--accent-soft);
  color: var(--accent);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}

.history-card-text {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.history-card-title {
  font-family: var(--serif);
  font-size: 16px;
  font-weight: 600;
  color: var(--text);
}

.history-card-desc {
  font-size: 12.5px;
  color: var(--text-soft);
}

.stepper {
  flex: 5;
  display: flex;
  align-items: center;
  gap: 9px;
  min-width: 0;
}

.step-line {
  flex: 1;
  height: 2px;
  border-radius: 2px;
  background: var(--border);
  transition: background-color 240ms ease-out;
}

.step-line.done {
  background: var(--accent);
}

.step-circle {
  width: 28px;
  height: 28px;
  border-radius: 14px;
  border: 1px solid var(--border);
  background: var(--surface);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--text-soft);
  font-size: 13px;
  font-weight: 600;
  flex-shrink: 0;
  transition:
    background-color 240ms ease-out,
    border-color 240ms ease-out;
}

.step-circle.active {
  background: var(--accent);
  border-color: var(--accent);
  color: var(--on-accent);
}

.step-circle.complete {
  background: var(--accent-soft);
  color: var(--accent);
}

.step-label {
  font-size: 14px;
  color: var(--text-soft);
  white-space: nowrap;
}

.step-label.active {
  font-weight: 600;
  color: var(--accent);
}

.session-banner {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 14px;
  border-radius: 12px;
  background: var(--amber-soft);
  font-size: 13px;
  color: var(--text);
  flex-shrink: 0;
}

.banner-icon {
  color: var(--amber);
  flex-shrink: 0;
}

.stage-body {
  flex: 1;
  min-height: 0;
  display: flex;
}

/* 通用卡片与标题 */
.card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 17px;
  box-shadow: var(--card-shadow);
}

.card-heading-row {
  display: flex;
  align-items: center;
  gap: 9px;
}

.heading-icon {
  color: var(--accent);
  display: inline-flex;
  flex-shrink: 0;
}

.card-heading {
  font-size: 18px;
  font-weight: 600;
  color: var(--text);
}

.rule {
  height: 1px;
  background: var(--border);
  flex-shrink: 0;
}

.spaced-rule {
  margin: 12px 0 6px;
}

.muted-icon {
  color: var(--muted);
}

.amber-icon {
  color: var(--amber);
}

.err-icon {
  color: var(--err);
}

.inline-icon {
  flex-shrink: 0;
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
  flex-shrink: 0;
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

.cat-dot {
  width: 8px;
  height: 8px;
  border-radius: 4px;
  flex-shrink: 0;
}

/* CONFIG */
.config-grid {
  gap: 18px;
}

.config-left {
  flex: 5;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 14px;
  overflow-y: auto;
  padding-right: 2px;
}

.date-card {
  padding: 18px 20px 14px;
  flex-shrink: 0;
}

.card-heading-row .grow,
.preview-head .grow {
  flex: 1;
}

.range-days {
  font-size: 13px;
  color: var(--text-soft);
}

.range-days.error {
  color: var(--err);
}

.date-boxes {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 14px;
}

.date-box {
  flex: 1;
  min-width: 0;
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 8px 12px;
}

.date-box-label {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 12px;
  color: var(--text-soft);
  margin-bottom: 2px;
}

.date-picker {
  width: 100%;
}

.date-picker :deep(.n-input),
.date-picker :deep(.n-input-wrapper) {
  background: transparent;
  box-shadow: none;
}

.date-picker :deep(.n-input .n-input__border),
.date-picker :deep(.n-input .n-input__state-border) {
  box-shadow: none;
}

.date-picker :deep(.n-input__input-el) {
  font-size: 16px;
  font-weight: 600;
  color: var(--text);
}

.arrow-icon {
  flex-shrink: 0;
}

.quick-row {
  display: flex;
  gap: 3px;
  margin-top: 10px;
}

.quick-chip {
  flex: 4;
  height: 32px;
  border: none;
  border-radius: 9px;
  background: transparent;
  color: var(--text-soft);
  font-size: 13px;
  cursor: pointer;
  transition:
    background-color 160ms ease-out,
    color 160ms ease-out;
}

.quick-chip.wide {
  flex: 5;
}

.quick-chip:hover {
  color: var(--text);
}

.quick-chip.selected {
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.switch-row {
  display: flex;
  align-items: center;
  gap: 12px;
  height: 46px;
}

.switch-label {
  font-size: 14px;
  color: var(--text);
}

.switch-detail {
  flex: 1;
  font-size: 12px;
  color: var(--text-soft);
}

.override-warn {
  font-size: 13px;
  color: var(--amber);
  margin-top: 2px;
}

.topic-card {
  padding: 18px 20px;
  display: flex;
  flex-direction: column;
  gap: 13px;
  flex-shrink: 0;
}

.strategy-seg {
  width: 100%;
}

.strategy-desc {
  font-size: 13px;
  color: var(--text-soft);
}

.cat-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.cat-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 7px 10px;
  border: 1px solid var(--border);
  border-radius: 9px;
  background: transparent;
  cursor: pointer;
  transition:
    border-color 160ms ease-out,
    background-color 160ms ease-out;
}

.cat-chip:hover {
  border-color: var(--border-strong);
}

.cat-chip.selected {
  border-color: var(--accent);
  background: var(--accent-soft);
}

.chip-check {
  color: var(--accent);
  flex-shrink: 0;
}

.chip-dot {
  width: 8px;
  height: 8px;
  border-radius: 4px;
  flex-shrink: 0;
}

.chip-name {
  font-size: 13px;
  color: var(--text);
  max-width: 196px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.cat-chip.selected .chip-name {
  color: var(--accent);
}

.chip-count {
  font-size: 12px;
  color: var(--text-soft);
}

/* 预览卡 */
.preview-card {
  flex: 7;
  min-width: 0;
  display: flex;
  flex-direction: column;
  padding: 16px 22px;
}

.preview-head {
  display: flex;
  align-items: center;
  gap: 7px;
  height: 36px;
  flex-shrink: 0;
}

.plan-count {
  font-size: 14px;
  font-weight: 600;
  color: var(--accent);
}

.preview-scroll {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
}

.segments-wrap {
  padding: 14px 0 16px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.segments-bar {
  display: flex;
  gap: 3px;
}

.segment-piece {
  height: 6px;
  border-radius: 3px;
  min-width: 0;
}

.segments-legend {
  display: flex;
  flex-wrap: wrap;
  gap: 7px 16px;
}

.legend-item {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.legend-dot {
  width: 8px;
  height: 8px;
  border-radius: 4px;
  flex-shrink: 0;
}

.legend-name {
  font-size: 12px;
  color: var(--text-soft);
  max-width: 150px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.legend-count {
  font-size: 12px;
  font-weight: 600;
  color: var(--text);
}

.day-row {
  display: flex;
  align-items: center;
  gap: 9px;
  height: 46px;
  padding: 0 6px;
  border-bottom: 1px solid var(--border);
  cursor: pointer;
}

.day-row:hover {
  background: var(--hover);
}

.day-date {
  width: 76px;
  flex-shrink: 0;
  font-size: 14px;
  font-weight: 500;
  color: var(--text);
}

.day-weekday {
  width: 37px;
  flex-shrink: 0;
  font-size: 13px;
  color: var(--text-soft);
}

.day-weekday.weekend {
  color: var(--amber);
}

.day-bar {
  width: 2px;
  height: 45px;
  background: var(--accent-soft);
  flex-shrink: 0;
}

.day-bar.manual {
  background: var(--accent);
}

.day-cat {
  flex: 1;
  min-width: 0;
  font-size: 14px;
  color: var(--text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.manual-icon {
  color: var(--accent);
  flex-shrink: 0;
}

.overwrite-tag {
  font-size: 12px;
  color: var(--amber);
  flex-shrink: 0;
}

.preview-empty {
  height: 210px;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  text-align: center;
}

.empty-icon {
  color: var(--accent);
  margin-bottom: 8px;
}

.empty-title {
  font-size: 16px;
  font-weight: 600;
  color: var(--text);
}

.empty-hint {
  font-size: 13px;
  color: var(--text-soft);
}

.generate-area {
  display: flex;
  align-items: center;
  gap: 8px;
  padding-top: 14px;
  flex-shrink: 0;
}

.generate-note {
  flex: 1;
  min-width: 0;
  font-size: 13px;
  color: var(--text-soft);
}

.generate-btn {
  width: 148px;
  height: 44px;
  font-size: 14px;
  font-weight: 500;
  flex-shrink: 0;
}

/* GENERATING */
.generating-grid {
  gap: 18px;
}

.gen-panel {
  flex: 5;
  min-width: 0;
  padding: 20px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.gen-overview {
  display: flex;
  align-items: center;
  gap: 16px;
}

.gen-ring-wrap {
  position: relative;
  width: 70px;
  height: 70px;
  flex-shrink: 0;
}

.gen-ring {
  position: absolute;
  inset: 0;
}

.gen-percent {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 16px;
  font-weight: 600;
  color: var(--accent);
}

.gen-overview-text {
  flex: 1;
  min-width: 0;
}

.gen-status {
  font-size: 17px;
  font-weight: 600;
  color: var(--text);
}

.gen-sub {
  font-size: 13px;
  color: var(--text-soft);
  margin-top: 4px;
}

.gen-cat-rows {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.gen-cat-row {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 22px;
}

.gen-cat-name {
  flex: 1;
  min-width: 0;
  font-size: 13px;
  color: var(--text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.gen-cat-bar {
  flex: 1;
  min-width: 60px;
}

.gen-cat-count {
  width: 54px;
  text-align: right;
  font-size: 12px;
  color: var(--text-soft);
  flex-shrink: 0;
}

.gen-log-title {
  font-size: 14px;
  font-weight: 600;
  color: var(--text);
}

.gen-log-box {
  height: 100px;
  overflow-y: auto;
  background: var(--bg);
  border-radius: 10px;
  padding: 12px;
  flex-shrink: 0;
}

.gen-log-text {
  font-size: 12px;
  line-height: 1.6;
  color: var(--text-soft);
  white-space: pre-wrap;
  word-break: break-all;
  user-select: text;
}

.cancel-gen-btn {
  height: 38px;
}

.cards-scroll {
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 12px;
  overflow-y: auto;
  padding-right: 2px;
}

.generating-grid .cards-scroll {
  flex: 7;
  min-width: 0;
}

.grow-scroll {
  flex: 1;
}

/* REVIEW / SUBMITTING / DONE */
.review-col {
  flex-direction: column;
  gap: 12px;
}

.review-tools {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-shrink: 0;
}

.review-seg {
  flex-shrink: 0;
}

.submit-bar {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 20px 10px 12px;
  flex-shrink: 0;
}

.submit-count {
  font-size: 16px;
  font-weight: 600;
  color: var(--text);
  white-space: nowrap;
}

.submit-status {
  font-size: 13px;
  color: var(--text-soft);
  min-width: 0;
}

.confirm-submit-btn {
  width: 140px;
  height: 42px;
  font-weight: 500;
  flex-shrink: 0;
}

.empty-filter {
  padding: 40px 20px;
  text-align: center;
  font-size: 14px;
  color: var(--text-soft);
}

.submit-progress-card {
  padding: 14px 20px;
  display: flex;
  flex-direction: column;
  gap: 12px;
  flex-shrink: 0;
}

.submit-progress-row {
  display: flex;
  align-items: center;
  gap: 16px;
}

.sub-status {
  font-size: 18px;
  font-weight: 600;
  color: var(--text);
  white-space: nowrap;
}

.sub-detail {
  font-size: 13px;
  color: var(--text-soft);
  min-width: 0;
}

.cancel-submit-btn {
  width: 130px;
  height: 38px;
  flex-shrink: 0;
}

.done-summary {
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 18px 22px;
  flex-shrink: 0;
}

.done-stamp {
  flex-shrink: 0;
  animation: stamp-pop 240ms ease-out;
}

.done-stamp-ok {
  color: var(--accent);
}

.done-stamp-bad {
  color: var(--amber);
}

@keyframes stamp-pop {
  from {
    transform: scale(0.8);
  }
  to {
    transform: scale(1);
  }
}

html[data-reduce-motion="1"] .done-stamp {
  animation: none;
}

.done-text {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.done-title {
  font-size: 18px;
  font-weight: 600;
  color: var(--text);
}

.done-detail {
  font-size: 13px;
  color: var(--text-soft);
}

.done-action {
  height: 40px;
  flex-shrink: 0;
}

/* 加载与错误 */
.studio-loading {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 18px;
}

.skeleton {
  border-radius: 10px;
  background: linear-gradient(
    90deg,
    var(--surface-2) 25%,
    var(--border) 50%,
    var(--surface-2) 75%
  );
  background-size: 200% 100%;
  animation: skel-pulse 1.4s ease-in-out infinite;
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

.skel-heading {
  width: 160px;
  height: 32px;
  flex-shrink: 0;
}

.loading-cols {
  flex: 1;
  min-height: 0;
  display: flex;
  gap: 18px;
}

.skel-box {
  border-radius: 17px;
}

.center-state {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  text-align: center;
  padding: 40px 20px;
}

.state-title {
  font-size: 18px;
  font-weight: 600;
  color: var(--text);
  margin-top: 10px;
}

.state-desc {
  font-size: 13px;
  color: var(--text-soft);
  max-width: 460px;
}

.state-btn {
  margin-top: 14px;
}

/* 弹窗 */
.modal-title {
  font-size: 18px;
  font-weight: 600;
  color: var(--text);
}

.day-menu-modal {
  width: 320px;
  max-width: calc(100vw - 48px);
}

.day-menu-rows {
  display: flex;
  flex-direction: column;
  max-height: 280px;
  overflow-y: auto;
}

.day-menu-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 10px;
  border: none;
  border-radius: 8px;
  background: transparent;
  font-size: 14px;
  color: var(--text);
  cursor: pointer;
  text-align: left;
}

.day-menu-row:hover {
  background: var(--hover);
}

.check-holder {
  width: 15px;
  flex-shrink: 0;
}

.modal-footer {
  display: flex;
  align-items: center;
  gap: 16px;
}

.modal-footer-end {
  display: flex;
  justify-content: flex-end;
  align-items: center;
  gap: 16px;
}

.footer-muted {
  color: var(--text-soft);
}

.footer-danger {
  margin-left: auto;
}

.footer-primary {
  font-weight: 600;
}

.excluded-modal {
  width: 300px;
  max-width: calc(100vw - 48px);
}

.excluded-rows {
  display: flex;
  flex-direction: column;
  max-height: 260px;
  overflow-y: auto;
}

.excluded-row {
  display: flex;
  align-items: center;
  font-size: 14px;
  color: var(--text);
  padding: 4px 0;
}

.confirm-modal {
  width: 380px;
  max-width: calc(100vw - 48px);
}

.confirm-body {
  font-size: 14px;
  color: var(--text-soft);
  line-height: 1.6;
}

.confirm-error {
  color: var(--err);
  margin-top: 6px;
}

.submit-settings-fields {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.ss-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 13px;
  color: var(--text-soft);
}

@media (max-width: 980px) {
  .studio-root {
    padding: 16px 18px;
    height: auto;
    min-height: calc(100vh - 76px);
  }

  .config-grid,
  .generating-grid {
    flex-direction: column;
  }

  .config-left,
  .preview-card,
  .gen-panel,
  .generating-grid .cards-scroll {
    overflow-y: visible;
  }

  .preview-scroll {
    overflow-y: visible;
  }
}
</style>
