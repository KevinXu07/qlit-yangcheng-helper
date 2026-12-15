<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { useRouter } from "vue-router";
import { NButton, NModal } from "naive-ui";
import {
  AlarmClock,
  Bookmark,
  BookOpen,
  ChevronLeft,
  ChevronRight,
  CircleAlert,
  Copy,
  Flag,
  Flower2,
  Handshake,
  Heart,
  Link2Off,
  NotebookPen,
  PiggyBank,
  RefreshCw,
  Scale,
  Users,
} from "lucide-vue-next";

import Panorama from "../components/Panorama.vue";
import { errorText, toApiError } from "../api/ipc";
import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";
import { useStudioStore } from "../stores/studio";
import type { CampusRecord } from "../types";

const app = useAppStore();
const auth = useAuthStore();
const studio = useStudioStore();
const router = useRouter();

const CAT_COLORS_LIGHT = [
  "#516481", "#52726B", "#865E39", "#77658A",
  "#777045", "#426E7A", "#8A6156", "#636B81",
];
const CAT_COLORS_DARK = [
  "#B5C9E6", "#A7C9C1", "#E2BD96", "#CDB9DE",
  "#CFC796", "#9CC5D0", "#DDB8A9", "#BAC2D9",
];
const WEEKDAY_CN = ["一", "二", "三", "四", "五", "六", "日"];

const CAT_ICONS: Record<string, unknown> = {
  爱国守法: Scale,
  诚实守信: Handshake,
  勤奋学习: BookOpen,
  文明礼貌: Flower2,
  勤俭节约: PiggyBank,
  团结友爱: Users,
  孝亲敬老: Heart,
  自强自立: Flag,
};

const isDark = computed(() => app.resolvedTheme === "dark");
const connected = computed(() => auth.demo || auth.session.stored);

const loading = ref(false);
const loadError = ref<{ text: string; auth: boolean } | null>(null);
const entered = ref(false);
const displayCounts = ref<Record<string, number>>({});

const today = new Date();
today.setHours(0, 0, 0, 0);
const monthCursor = ref(new Date(today.getFullYear(), today.getMonth(), 1));

const dayDialog = ref<{ date: string; records: CampusRecord[] } | null>(null);

function ymd(d: Date): string {
  const m = `${d.getMonth() + 1}`.padStart(2, "0");
  const day = `${d.getDate()}`.padStart(2, "0");
  return `${d.getFullYear()}-${m}-${day}`;
}

const todayStr = ymd(today);

const byDate = computed(() => {
  const map = new Map<string, CampusRecord[]>();
  for (const record of auth.snapshot?.records ?? []) {
    const day = (record.rq ?? "").slice(0, 10);
    if (!/^\d{4}-\d{2}-\d{2}$/.test(day)) continue;
    const list = map.get(day) ?? [];
    list.push(record);
    map.set(day, list);
  }
  return map;
});

const statByCat = computed(() => {
  const map = new Map<string, { count: number; dates: string[] }>();
  for (const stat of auth.snapshot?.stats ?? []) {
    map.set(stat.category, { count: stat.count, dates: stat.dates });
  }
  return map;
});

const filledDays = computed(() => byDate.value.size);

const lastFilledRel = computed(() => {
  const dates = [...byDate.value.keys()].sort();
  const last = dates[dates.length - 1];
  if (!last) return "尚未填写";
  const diff = Math.round(
    (today.getTime() - new Date(`${last}T00:00:00`).getTime()) / 86400000,
  );
  if (diff <= 0) return "今天";
  if (diff === 1) return "昨天";
  if (diff < 30) return `${diff} 天前`;
  return `${Math.floor(diff / 30)} 个月前`;
});

const missed14 = computed(() => {
  let missed = 0;
  for (let i = 0; i < 14; i++) {
    const d = new Date(today.getFullYear(), today.getMonth(), today.getDate() - i);
    if (!byDate.value.has(ymd(d))) missed++;
  }
  return missed;
});

const statusLine = computed(() =>
  missed14.value > 0
    ? `近两周还有 ${missed14.value} 天未填`
    : "近 14 天已全部填写",
);

const earliestMonth = computed(() => {
  const dates = [...byDate.value.keys()].sort();
  const current = new Date(today.getFullYear(), today.getMonth(), 1);
  if (!dates.length) return current;
  const first = new Date(`${dates[0]}T00:00:00`);
  const firstMonth = new Date(first.getFullYear(), first.getMonth(), 1);
  return firstMonth < current ? firstMonth : current;
});

const canPrev = computed(() => monthCursor.value > earliestMonth.value);
const canNext = computed(
  () =>
    monthCursor.value <
    new Date(today.getFullYear(), today.getMonth(), 1),
);

const monthLabel = computed(
  () => `${monthCursor.value.getFullYear()} 年 ${monthCursor.value.getMonth() + 1} 月`,
);

interface CalCell {
  dayNum: number;
  dateStr: string;
  filled: boolean;
  isToday: boolean;
  future: boolean;
  tooltip: string | null;
}

const calWeeks = computed<CalCell[][]>(() => {
  const year = monthCursor.value.getFullYear();
  const month = monthCursor.value.getMonth();
  const firstWeekday = (new Date(year, month, 1).getDay() + 6) % 7;
  const daysInMonth = new Date(year, month + 1, 0).getDate();
  const cells: (CalCell | null)[] = [];
  for (let i = 0; i < firstWeekday; i++) cells.push(null);
  for (let day = 1; day <= daysInMonth; day++) {
    const dateStr = ymd(new Date(year, month, day));
    const records = byDate.value.get(dateStr);
    cells.push({
      dayNum: day,
      dateStr,
      filled: !!records,
      isToday: dateStr === todayStr,
      future: dateStr > todayStr,
      tooltip: records
        ? records.map((r) => r.category || "已填写").join("、")
        : null,
    });
  }
  const weeks: CalCell[][] = [];
  for (let i = 0; i < cells.length; i += 7) {
    const slice = cells.slice(i, i + 7);
    while (slice.length < 7) slice.push(null);
    weeks.push(slice as CalCell[]);
  }
  return weeks;
});

function categoryColor(category: string): string {
  const palette = isDark.value ? CAT_COLORS_DARK : CAT_COLORS_LIGHT;
  const index = (auth.snapshot?.categories ?? []).indexOf(category);
  const safe = index >= 0 ? index : category.length;
  return palette[safe % palette.length];
}

function badgeBg(color: string): string {
  return `${color}${isDark.value ? "24" : "18"}`;
}

function catIcon(category: string): unknown {
  return CAT_ICONS[category] ?? Bookmark;
}

function catCount(category: string): number {
  return statByCat.value.get(category)?.count ?? 0;
}

function displayedCount(category: string): number {
  return displayCounts.value[category] ?? catCount(category);
}

function animateCounts(): void {
  const categories = auth.snapshot?.categories ?? [];
  if (app.reduceMotion) {
    displayCounts.value = Object.fromEntries(
      categories.map((c) => [c, catCount(c)]),
    );
    return;
  }
  const start = performance.now();
  const step = (now: number) => {
    const t = Math.min(1, (now - start) / 600);
    const eased = 1 - Math.pow(1 - t, 3);
    displayCounts.value = Object.fromEntries(
      categories.map((c) => [c, Math.round(catCount(c) * eased)]),
    );
    if (t < 1) requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
}

function isAuthErrorText(text: string): boolean {
  const lower = text.toLowerCase();
  if (lower.startsWith("网络")) return false;
  return [
    "session", "鉴权", "过期", "登录", "auth", "401", "403", "sso",
    "短 jwt", "长 jwt",
  ].some((k) => lower.includes(k));
}

function sanitize(text: string): string {
  return text
    .replace(/<[^>]*>/g, " ")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 160);
}

async function load(): Promise<void> {
  if (!connected.value) return;
  if (auth.snapshot) {
    loadError.value = null;
    return;
  }
  loading.value = true;
  loadError.value = null;
  try {
    await auth.loadSnapshot();
  } catch (error) {
    const api = toApiError(error);
    const authError =
      api.code === "AUTH_EXPIRED" ||
      api.code === "AUTH_REQUIRED" ||
      api.code === "AUTH_INVALID" ||
      isAuthErrorText(api.message);
    if (authError) {
      auth.sessionValid = false;
    }
    loadError.value = { text: errorText(error), auth: authError };
  } finally {
    loading.value = false;
  }
}

async function retry(): Promise<void> {
  auth.snapshot = null;
  loadError.value = null;
  await load();
}

async function copyError(): Promise<void> {
  try {
    await navigator.clipboard.writeText(loadError.value?.text ?? "");
    studio.showToast("success", "已复制");
  } catch {
    // 剪贴板不可用时静默（与原版一致）。
  }
}

function gotoStudio(category?: string): void {
  if (category) studio.requestCategory(category);
  void router.push("/studio");
}

function shiftMonth(delta: number): void {
  const d = monthCursor.value;
  monthCursor.value = new Date(d.getFullYear(), d.getMonth() + delta, 1);
}

function openDay(cell: CalCell): void {
  if (!cell.filled) return;
  const records = byDate.value.get(cell.dateStr);
  if (records) dayDialog.value = { date: cell.dateStr, records };
}

const dialogTitle = computed(() => {
  if (!dayDialog.value) return "";
  const [y, m, d] = dayDialog.value.date.split("-").map(Number);
  return `${y} 年 ${m} 月 ${d} 日`;
});

watch(
  () => auth.snapshot,
  (snap) => {
    if (snap) animateCounts();
  },
);

watch(
  () => app.reduceMotion,
  () => animateCounts(),
);

// 示例模式切换后快照已被上层置空，需要重新加载当前模式的数据。
watch(
  () => [auth.demo, auth.session.stored] as const,
  () => {
    loadError.value = null;
    if (connected.value && !auth.snapshot && !loading.value) {
      void load();
    }
  },
);

onMounted(() => {
  void load();
  if (!app.reduceMotion) {
    setTimeout(() => {
      entered.value = true;
    }, 65);
  } else {
    entered.value = true;
  }
});
</script>

<template>
  <div class="page overview-page">
    <!-- 骨架 -->
    <template v-if="loading && !auth.snapshot">
      <Panorama>
        <div class="skel-head">
          <div class="skeleton skel-title" ></div>
          <p class="skel-text">正在读取本学期的记录…</p>
        </div>
      </Panorama>
      <div class="overview-grid">
        <section class="card skel-card" style="flex: 6">
          <div class="skeleton skel-line" style="width: 128px" ></div>
          <div v-for="i in 4" :key="i" class="skeleton skel-row" ></div>
        </section>
        <section class="card skel-card" style="flex: 4">
          <div class="skeleton skel-line" style="width: 128px" ></div>
          <div v-for="i in 4" :key="i" class="skeleton skel-row" ></div>
        </section>
      </div>
    </template>

    <!-- 未连接 -->
    <div v-else-if="!connected" class="center-state">
      <Link2Off :size="44" :stroke-width="1.4" class="state-icon muted-icon" />
      <h2 class="serif state-title">还没有连接校园账号</h2>
      <p class="state-desc">连接之后才能看到本学期填写情况</p>
      <n-button
        type="primary"
        class="state-btn"
        style="width: 160px"
        @click="router.push('/connect')"
      >
        去连接
      </n-button>
    </div>

    <!-- 鉴权过期 -->
    <div v-else-if="loadError?.auth && !auth.snapshot" class="center-state">
      <AlarmClock :size="44" :stroke-width="1.4" class="state-icon amber-icon" />
      <h2 class="serif state-title">登录已过期</h2>
      <p class="state-desc">需要重新连接本人的校园账号</p>
      <div class="row state-actions">
        <n-button
          type="primary"
          style="width: 170px"
          @click="router.push('/connect')"
        >
          重新连接
        </n-button>
        <n-button style="width: 110px" @click="retry">重试</n-button>
      </div>
    </div>

    <!-- 通用错误 -->
    <div v-else-if="loadError && !auth.snapshot" class="center-state">
      <CircleAlert :size="44" :stroke-width="1.4" class="state-icon err-icon" />
      <h2 class="serif state-title">加载失败</h2>
      <p class="state-desc error-detail">{{ sanitize(loadError.text) }}</p>
      <div class="row state-actions">
        <n-button type="primary" style="width: 130px" @click="retry">
          重试
        </n-button>
        <button type="button" class="copy-action" @click="copyError">
          <Copy :size="13" :stroke-width="1.8" />
          <span>复制错误详情</span>
        </button>
      </div>
    </div>

    <!-- 正式内容 -->
    <template v-else-if="auth.snapshot">
      <div
        v-if="auth.sessionValid === false && !auth.demo"
        class="session-banner"
      >
        <CircleAlert :size="16" :stroke-width="1.8" class="banner-icon" />
        <span class="grow">登录已过期</span>
        <button
          type="button"
          class="banner-btn"
          @click="router.push('/connect')"
        >
          重新连接
        </button>
      </div>

      <Panorama>
        <div class="head-row">
          <span class="term-name">{{ auth.snapshot.term_name || "本学期" }}</span>
          <button
            type="button"
            class="refresh-btn"
            title="刷新记录"
            aria-label="刷新记录"
            @click="retry"
          >
            <RefreshCw :size="17" :stroke-width="1.7" />
          </button>
        </div>
        <h2 class="serif greeting">你好，{{ auth.snapshot.student || "同学" }}</h2>
        <p class="status-line">
          已填写 {{ filledDays }} 天&nbsp;&nbsp;&nbsp;·&nbsp;&nbsp;&nbsp;{{ statusLine }}
        </p>
        <div class="head-spacer" ></div>
        <n-button
          type="primary"
          class="cta-btn"
          @click="gotoStudio()"
        >
          <template #icon><NotebookPen :size="17" :stroke-width="1.7" /></template>
          {{ filledDays ? "去填写" : "写第一篇" }}
        </n-button>
      </Panorama>

      <div class="overview-grid">
        <!-- 好习惯 -->
        <section class="card span-6">
          <div class="card-head">
            <h3 class="serif card-title">好习惯</h3>
            <span class="head-count">{{ auth.snapshot.categories.length }} 类</span>
            <span class="grow" ></span>
            <span class="head-last">
              {{
                lastFilledRel === "尚未填写"
                  ? "尚未填写"
                  : `最近填写  ${lastFilledRel}`
              }}
            </span>
          </div>
          <div v-if="auth.snapshot.categories.length" class="cat-grid">
            <button
              v-for="(category, index) in auth.snapshot.categories"
              :key="category"
              type="button"
              class="cat-cell"
              :class="{ entered }"
              :style="{ transitionDelay: `${Math.floor(index / 2) * 55}ms` }"
              :title="
                statByCat.get(category)?.dates?.length
                  ? `${category} · 最近填写于 ${statByCat.get(category)?.dates[statByCat.get(category)!.dates.length - 1]}`
                  : `填写「${category}」`
              "
              @click="gotoStudio(category)"
            >
              <span
                class="cat-badge"
                :style="{
                  color: categoryColor(category),
                  background: badgeBg(categoryColor(category)),
                }"
              >
                <component :is="catIcon(category)" :size="21" :stroke-width="1.7" />
              </span>
              <span class="cat-name">{{ category }}</span>
              <span class="cat-count nums">{{ displayedCount(category) }}</span>
              <span class="cat-unit">篇</span>
            </button>
            <span
              v-if="auth.snapshot.categories.length % 2 === 1"
              class="cat-cell-placeholder"
            ></span>
          </div>
          <p v-else class="empty-text">暂无可填写的习惯类别</p>
        </section>

        <!-- 月历 -->
        <section class="card span-4">
          <div class="cal-head">
            <h3 class="serif card-title grow">{{ monthLabel }}</h3>
            <button
              type="button"
              class="cal-arrow"
              title="上个月"
              aria-label="上个月"
              :disabled="!canPrev"
              @click="shiftMonth(-1)"
            >
              <ChevronLeft :size="19" :stroke-width="1.7" />
            </button>
            <button
              type="button"
              class="cal-arrow"
              title="下个月"
              aria-label="下个月"
              :disabled="!canNext"
              @click="shiftMonth(1)"
            >
              <ChevronRight :size="19" :stroke-width="1.7" />
            </button>
          </div>
          <div class="week-head">
            <span v-for="w in WEEKDAY_CN" :key="w">{{ w }}</span>
          </div>
          <div class="cal-grid-body">
            <div v-for="(week, wi) in calWeeks" :key="wi" class="cal-week">
              <template v-for="(cell, ci) in week" :key="ci">
                <span v-if="!cell" class="cal-slot" ></span>
                <span v-else class="cal-slot">
                  <button
                    type="button"
                    class="cal-day nums"
                    :class="{
                      today: cell.isToday,
                      filled: cell.filled && !cell.isToday,
                    }"
                    :style="{
                      opacity: cell.future ? 0.34 : 1,
                      fontWeight: cell.isToday || cell.filled ? 600 : 400,
                      transform: cell.isToday ? 'rotate(-0.055rad)' : undefined,
                    }"
                    :title="cell.tooltip ?? undefined"
                    @click="openDay(cell)"
                  >
                    {{ cell.dayNum }}
                  </button>
                </span>
              </template>
            </div>
          </div>
          <div class="cal-legend">
            <span class="legend-swatch filled-swatch" ></span>
            <span class="grow">已填 · 点击查看</span>
            <span class="legend-swatch seal-swatch" ></span>
            <span>{{ byDate.has(todayStr) ? "今天已填" : "今天" }}</span>
          </div>
        </section>
      </div>
    </template>

    <!-- 日详情弹窗 -->
    <n-modal
      :show="!!dayDialog"
      preset="card"
      :title="dialogTitle"
      class="day-modal"
      @update:show="(v: boolean) => { if (!v) dayDialog = null; }"
    >
      <div v-if="dayDialog" class="day-blocks">
        <template v-for="(record, ri) in dayDialog.records" :key="ri">
          <p class="day-cat">{{ record.category || "手记" }}</p>
          <template v-if="record.xwjl">
            <p class="day-label">行为记录</p>
            <p class="day-text">{{ record.xwjl }}</p>
          </template>
          <template v-if="record.zjfs">
            <p class="day-label">总结反思</p>
            <p class="day-text">{{ record.zjfs }}</p>
          </template>
        </template>
      </div>
      <template #footer>
        <div class="day-footer">
          <n-button text type="primary" @click="dayDialog = null">关闭</n-button>
        </div>
      </template>
    </n-modal>
  </div>
</template>

<style scoped>
.overview-page {
  display: flex;
  flex-direction: column;
  gap: 18px;
  min-height: 100%;
}

.card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 17px;
  box-shadow: var(--card-shadow);
  padding: 20px;
}

.overview-grid {
  display: flex;
  gap: 18px;
  align-items: flex-start;
}

.span-6 {
  flex: 6;
  min-width: 0;
}

.span-4 {
  flex: 4;
  min-width: 0;
}

/* 骨架 */
.skel-head {
  margin: auto 0;
  display: flex;
  flex-direction: column;
  gap: 10px;
  align-items: flex-start;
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

.skel-title {
  width: 168px;
  height: 28px;
}

.skel-text {
  font-size: 14px;
  color: var(--text-soft);
}

.skel-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.skel-line {
  height: 24px;
}

.skel-row {
  height: 58px;
  border-radius: 14px;
}

/* 居中状态 */
.center-state {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  text-align: center;
  padding: 60px 20px;
}

.state-icon {
  margin-bottom: 12px;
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

.state-title {
  font-size: 18px;
  font-weight: 600;
  color: var(--text);
}

.state-desc {
  margin-top: 4px;
  font-size: 14px;
  color: var(--text-soft);
  max-width: 480px;
}

.state-actions {
  margin-top: 18px;
}

.copy-action {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 6px 8px;
  border: none;
  border-radius: 8px;
  background: transparent;
  color: var(--muted);
  font-size: 13px;
  cursor: pointer;
}

.copy-action:hover {
  background: var(--hover);
  color: var(--text-soft);
}

/* 过期横幅 */
.session-banner {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 14px;
  border-radius: 12px;
  background: var(--amber-soft);
  font-size: 13px;
  color: var(--text);
}

.banner-icon {
  color: var(--amber);
  flex-shrink: 0;
}

.banner-btn {
  padding: 5px 10px;
  border: 1px solid var(--accent);
  border-radius: 8px;
  background: transparent;
  color: var(--accent);
  font-size: 13px;
  cursor: pointer;
  flex-shrink: 0;
}

.banner-btn:hover {
  background: var(--hover);
}

/* 全景头内容 */
.head-row {
  display: flex;
  align-items: center;
  gap: 4px;
}

.term-name {
  font-size: 13px;
  font-weight: 500;
  color: var(--text-soft);
}

.refresh-btn {
  width: 28px;
  height: 28px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 14px;
  background: transparent;
  color: var(--text-soft);
  cursor: pointer;
}

.refresh-btn:hover {
  background: var(--hover);
  color: var(--text);
}

.greeting {
  margin-top: 5px;
  font-size: 32px;
  font-weight: 600;
  line-height: 1.3;
  color: var(--text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  max-width: 100%;
}

.status-line {
  margin-top: 3px;
  font-size: 14px;
  color: var(--text-soft);
}

.head-spacer {
  height: 7px;
}

.cta-btn {
  width: 134px;
  height: 42px;
  font-size: 14px;
  font-weight: 500;
}

/* 分类卡 */
.card-head {
  display: flex;
  align-items: center;
  gap: 10px;
  height: 32px;
  margin-bottom: 10px;
}

.card-title {
  font-size: 18px;
  font-weight: 600;
  color: var(--text);
}

.head-count {
  font-size: 13px;
  color: var(--muted);
}

.head-last {
  font-size: 13px;
  color: var(--text-soft);
  white-space: nowrap;
}

.cat-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.cat-cell {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 11px 9px;
  border: none;
  border-radius: 11px;
  background: var(--surface);
  cursor: pointer;
  text-align: left;
  opacity: 0;
  transform: translateY(10px);
  transition:
    opacity 260ms ease-out,
    transform 330ms cubic-bezier(0.22, 0.61, 0.21, 1),
    background-color 160ms ease-out;
}

.cat-cell.entered {
  opacity: 1;
  transform: translateY(0);
}

.cat-cell:hover {
  background: var(--accent-soft);
  transform: scale(1.017);
}

.cat-cell.entered:hover {
  transform: scale(1.017);
}

.cat-cell-placeholder {
  display: block;
}

.cat-badge {
  width: 37px;
  height: 37px;
  border-radius: 11px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}

.cat-name {
  flex: 1;
  min-width: 0;
  font-size: 14px;
  font-weight: 600;
  color: var(--text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.cat-count {
  font-size: 19px;
  font-weight: 600;
  color: var(--text);
}

.cat-unit {
  font-size: 12px;
  color: var(--muted);
}

.empty-text {
  font-size: 14px;
  color: var(--text-soft);
}

/* 月历卡 */
.cal-head {
  display: flex;
  align-items: center;
  gap: 7px;
  margin-bottom: 9px;
}

.cal-arrow {
  width: 32px;
  height: 32px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: none;
  border-radius: 12px;
  background: var(--bg);
  color: var(--text);
  cursor: pointer;
  flex-shrink: 0;
}

.cal-arrow:hover:not(:disabled) {
  background: var(--accent-soft);
}

.cal-arrow:disabled {
  opacity: 0.38;
  cursor: default;
}

.week-head {
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  text-align: center;
  font-size: 12px;
  color: var(--muted);
  margin-bottom: 3px;
}

.cal-grid-body {
  height: 208px;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
}

.cal-week {
  display: flex;
}

.cal-slot {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
}

.cal-day {
  width: 31px;
  height: 31px;
  border: none;
  border-radius: 9px;
  background: transparent;
  color: var(--text);
  font-size: 15px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0;
}

.cal-day.filled {
  border: 1px solid var(--border);
  background: var(--border);
}

.cal-day.today {
  background: var(--seal);
  color: #ffffff;
}

.cal-day.filled:hover {
  border-color: var(--border-strong);
}

button.cal-day {
  cursor: default;
}

button.cal-day.filled,
button.cal-day.today {
  cursor: pointer;
}

.cal-legend {
  display: flex;
  align-items: center;
  gap: 7px;
  margin-top: 9px;
  font-size: 12px;
  color: var(--text-soft);
}

.legend-swatch {
  width: 10px;
  height: 10px;
  border-radius: 3px;
  flex-shrink: 0;
}

.filled-swatch {
  background: var(--border);
}

.seal-swatch {
  background: var(--seal);
}

/* 日详情弹窗 */
.day-modal {
  width: 480px;
  max-width: calc(100vw - 48px);
}

.day-blocks {
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 60vh;
  overflow-y: auto;
}

.day-cat {
  font-size: 14px;
  font-weight: 600;
  color: var(--accent);
  margin-top: 6px;
}

.day-cat:first-child {
  margin-top: 0;
}

.day-label {
  font-size: 13px;
  color: var(--muted);
  margin-top: 8px;
}

.day-text {
  font-size: 14px;
  line-height: 1.65;
  color: var(--text);
  white-space: pre-wrap;
  user-select: text;
}

.day-footer {
  display: flex;
  justify-content: flex-end;
}

@media (max-width: 980px) {
  .overview-grid {
    flex-direction: column;
  }

  .span-6,
  .span-4 {
    width: 100%;
  }
}

</style>
