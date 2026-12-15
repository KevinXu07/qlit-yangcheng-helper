<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useRouter } from "vue-router";
import { NButton, NProgress, NSpin, useMessage } from "naive-ui";
import { ChevronLeft, ChevronRight } from "lucide-vue-next";

import StatusPill from "../components/StatusPill.vue";
import { errorText } from "../api/ipc";
import { useAiStore } from "../stores/ai";
import { useAppStore } from "../stores/app";
import { useAuthStore } from "../stores/auth";
import { useLogsStore } from "../stores/logs";
import { useRecordsStore } from "../stores/records";
import type { CampusRecord } from "../types";
import coverDay from "../assets/campus/jinan-cover.webp";
import coverNight from "../assets/campus/jinan-cover-night.webp";

const app = useAppStore();
const auth = useAuthStore();
const ai = useAiStore();
const logs = useLogsStore();
const records = useRecordsStore();
const router = useRouter();
const message = useMessage();

const CAT_COLORS_LIGHT = [
  "#516481", "#52726B", "#865E39", "#77658A",
  "#777045", "#426E7A", "#8A6156", "#636B81",
];
const CAT_COLORS_DARK = [
  "#b5c9e6", "#a7c9c1", "#e2bd96", "#cdb9de",
  "#cfc796", "#9cc5d0", "#ddb8a9", "#bac2d9",
];
const WEEKDAY_CN = ["一", "二", "三", "四", "五", "六", "日"];

const isDark = computed(() => app.resolvedTheme === "dark");
const coverSrc = computed(() => (isDark.value ? coverNight : coverDay));

function ymd(d: Date): string {
  const m = `${d.getMonth() + 1}`.padStart(2, "0");
  const day = `${d.getDate()}`.padStart(2, "0");
  return `${d.getFullYear()}-${m}-${day}`;
}

const today = new Date();
const todayStr = ymd(today);
const todayDay = today.getDate();
const todayWeekday = WEEKDAY_CN[(today.getDay() + 6) % 7];
const monthCursor = ref(new Date(today.getFullYear(), today.getMonth(), 1));
const selectedDate = ref(todayStr);

const sessionTone = computed<"idle" | "ok" | "warn">(() => {
  if (!auth.session.stored) return "idle";
  return auth.session.persisted ? "ok" : "warn";
});

const sessionText = computed(() => {
  if (!auth.session.stored) return "未连接";
  return auth.session.persisted ? "已连接" : "仅本次运行";
});

const recordByDate = computed(() => {
  const map = new Map<string, CampusRecord>();
  for (const record of auth.snapshot?.records ?? []) {
    map.set(record.rq, record);
  }
  return map;
});

const filledCount = computed(() => auth.snapshot?.records.length ?? 0);

const lastFilledDate = computed(() => {
  const dates = [...recordByDate.value.keys()].sort();
  return dates[dates.length - 1] ?? null;
});

const monthFilledCount = computed(() => {
  const prefix = ymd(monthCursor.value).slice(0, 7);
  return [...recordByDate.value.keys()].filter((d) => d.startsWith(prefix)).length;
});

const last14Unfilled = computed(() => {
  let count = 0;
  for (let i = 13; i >= 0; i--) {
    const d = new Date(today.getTime() - i * 86400000);
    if (!recordByDate.value.has(ymd(d))) count++;
  }
  return count;
});

const monthLabel = computed(
  () => `${monthCursor.value.getFullYear()} 年 ${monthCursor.value.getMonth() + 1} 月`,
);

interface CalCell {
  dateStr: string;
  dayNum: number;
  isToday: boolean;
  record?: CampusRecord;
}

const calCells = computed<CalCell[]>(() => {
  const year = monthCursor.value.getFullYear();
  const month = monthCursor.value.getMonth();
  const firstWeekday = (new Date(year, month, 1).getDay() + 6) % 7;
  const daysInMonth = new Date(year, month + 1, 0).getDate();
  const cells: CalCell[] = [];
  for (let i = 0; i < firstWeekday; i++) {
    cells.push({ dateStr: "", dayNum: 0, isToday: false });
  }
  for (let day = 1; day <= daysInMonth; day++) {
    const dateStr = ymd(new Date(year, month, day));
    cells.push({
      dateStr,
      dayNum: day,
      isToday: dateStr === todayStr,
      record: recordByDate.value.get(dateStr),
    });
  }
  return cells;
});

const selectedRecord = computed(() => recordByDate.value.get(selectedDate.value));

function categoryColor(category: string): string {
  const palette = isDark.value ? CAT_COLORS_DARK : CAT_COLORS_LIGHT;
  const index = (auth.snapshot?.categories ?? []).indexOf(category);
  const safeIndex = index >= 0 ? index : category.length % palette.length;
  return palette[safeIndex % palette.length];
}

function shiftMonth(delta: number): void {
  const d = monthCursor.value;
  monthCursor.value = new Date(d.getFullYear(), d.getMonth() + delta, 1);
}

function selectDay(cell: CalCell): void {
  if (!cell.dateStr) return;
  selectedDate.value = cell.dateStr;
}

function goRecords(date?: string, category?: string): void {
  router.push({
    path: "/records",
    query: {
      ...(date ? { date } : {}),
      ...(category ? { category } : {}),
    },
  });
}

const taskLabel = computed(() => {
  const state = records.task?.state;
  if (state === "running") return "正在填写";
  if (state === "cancelling") return "正在停止";
  if (state === "cancelled") return "已取消";
  if (state === "done") return "已完成";
  if (state === "error") return "失败";
  return "空闲";
});

const taskTone = computed<"idle" | "ok" | "warn" | "err">(() => {
  const state = records.task?.state;
  if (state === "running" || state === "cancelling") return "warn";
  if (state === "done") return "ok";
  if (state === "error") return "err";
  return "idle";
});

const recentLogs = computed(() => logs.entries.slice(-4).reverse());

async function checkSession(): Promise<void> {
  try {
    const result = await auth.check();
    if (result.valid) {
      message.success("登录有效");
      await auth.loadSnapshot().catch(() => undefined);
    } else {
      message.warning(result.detail);
    }
  } catch (error) {
    message.error(errorText(error));
  }
}

async function loadSnapshot(): Promise<void> {
  try {
    await auth.loadSnapshot();
  } catch (error) {
    message.error(errorText(error));
  }
}

async function stopTask(): Promise<void> {
  try {
    await records.cancel();
  } catch (error) {
    message.error(errorText(error));
  }
}

onMounted(() => {
  if (auth.session.stored && !auth.snapshot) {
    void loadSnapshot();
  }
});
</script>

<template>
  <div class="page">
    <!-- 校区封面 -->
    <div class="cover">
      <img :src="coverSrc" alt="" class="cover-img" />
      <div class="cover-shade" />
      <div class="cover-date">
        <div class="cover-day nums">{{ todayDay }}</div>
        <div class="cover-meta">
          <span class="serif">{{ today.getMonth() + 1 }} 月</span>
          <span class="seal-box serif">星期{{ todayWeekday }}</span>
          <span class="serif">{{ today.getFullYear() }}</span>
        </div>
      </div>
    </div>

    <!-- 未连接 -->
    <div v-if="!auth.session.stored" class="card center-state">
      <p class="serif state-title">还没有连接校园账号</p>
      <p class="muted mt-8">连接之后才能看到本学期填写情况。</p>
      <div class="mt-16">
        <n-button type="primary" size="large" @click="router.push('/login')">
          去连接
        </n-button>
      </div>
    </div>

    <!-- 加载中 -->
    <div v-else-if="auth.loadingSnapshot && !auth.snapshot" class="card center-state">
      <n-spin size="medium" />
      <p class="muted mt-12">正在读取本学期的记录…</p>
    </div>

    <!-- 已连接：问候与指标 -->
    <template v-else-if="auth.snapshot">
      <div class="greet-row mt-20">
        <div>
          <h2 class="serif greet">你好，{{ auth.snapshot.student || "同学" }}</h2>
          <p class="muted mt-8">
            已填写 {{ filledCount }} 天
            <template v-if="lastFilledDate"> · 最近填写于 {{ lastFilledDate }}</template>
          </p>
        </div>
        <n-button type="primary" size="large" @click="goRecords()">
          {{ filledCount ? "去填写" : "写第一篇" }}
        </n-button>
      </div>

      <div class="metric-row mt-16">
        <div class="metric cardless">
          <div class="metric-num nums">{{ filledCount }}</div>
          <div class="metric-label">已填天数</div>
        </div>
        <div class="metric cardless">
          <div class="metric-num nums">{{ monthFilledCount }}</div>
          <div class="metric-label">本月已填</div>
        </div>
        <div class="metric cardless">
          <div class="metric-num nums" :class="{ seal: last14Unfilled > 0 }">
            {{ last14Unfilled }}
          </div>
          <div class="metric-label">近 14 天未填</div>
        </div>
      </div>

      <div v-if="auth.snapshot.categories.length" class="mt-16">
        <p class="muted" style="font-size: 12px">
          好习惯 · {{ auth.snapshot.categories.length }} 类
        </p>
        <div class="cat-row mt-8">
          <button
            v-for="category in auth.snapshot.categories"
            :key="category"
            type="button"
            class="cat-chip"
            @click="goRecords(undefined, category)"
          >
            <span class="cat-dot" :style="{ background: categoryColor(category) }" />
            {{ category }}
          </button>
        </div>
      </div>

      <!-- 月历 + 手记 -->
      <div class="cal-grid mt-16">
        <section class="card cal-card">
          <div class="row-between mb-12">
            <h3 class="serif cal-title">{{ monthLabel }}</h3>
            <div class="row">
              <n-button size="tiny" quaternary circle @click="shiftMonth(-1)">
                <template #icon><ChevronLeft :size="16" /></template>
              </n-button>
              <n-button size="tiny" quaternary circle @click="shiftMonth(1)">
                <template #icon><ChevronRight :size="16" /></template>
              </n-button>
            </div>
          </div>
          <div class="week-head">
            <span v-for="w in WEEKDAY_CN" :key="w">{{ w }}</span>
          </div>
          <div class="cal-cells">
            <template v-for="(cell, i) in calCells" :key="i">
              <span v-if="!cell.dateStr" class="cal-empty" />
              <button
                v-else
                type="button"
                class="cal-cell"
                :class="{
                  today: cell.isToday,
                  selected: cell.dateStr === selectedDate,
                }"
                @click="selectDay(cell)"
              >
                <span class="cal-num nums">{{ cell.dayNum }}</span>
                <span
                  v-if="cell.record"
                  class="cal-dot"
                  :style="{ background: categoryColor(cell.record.category) }"
                />
                <span v-else class="cal-dot placeholder" />
              </button>
            </template>
          </div>
          <p class="muted mt-12" style="font-size: 12px">
            {{ last14Unfilled > 0 ? `近两周还有 ${last14Unfilled} 天未填` : "近 14 天已全部填写" }}
          </p>
        </section>

        <aside class="card detail-card">
          <p class="serif detail-date">
            {{ selectedDate.slice(0, 4) }} 年 {{ Number(selectedDate.slice(5, 7)) }} 月
            {{ Number(selectedDate.slice(8, 10)) }} 日
          </p>
          <template v-if="selectedRecord">
            <div class="row mt-12">
              <span
                class="cat-tag"
                :style="{
                  color: categoryColor(selectedRecord.category),
                  borderColor: categoryColor(selectedRecord.category),
                }"
              >
                {{ selectedRecord.category }}
              </span>
              <span class="muted" style="font-size: 12px">已填写</span>
              <span class="grow" />
              <n-button size="tiny" quaternary @click="goRecords(selectedDate)">
                编辑
              </n-button>
            </div>
            <p class="detail-label serif mt-16">行为记录</p>
            <p class="detail-text">{{ selectedRecord.xwjl }}</p>
            <p class="detail-label serif mt-16">总结反思</p>
            <p class="detail-text">{{ selectedRecord.zjfs }}</p>
          </template>
          <template v-else>
            <p class="muted mt-12">尚未填写</p>
            <div class="mt-16">
              <n-button type="primary" @click="goRecords(selectedDate)">去填写</n-button>
            </div>
          </template>
        </aside>
      </div>
    </template>

    <!-- 状态小结 -->
    <section class="card mt-16 status-card">
      <div class="plain-list">
        <div class="plain-row">
          <span>登录</span>
          <span class="row">
            <StatusPill :tone="sessionTone" :text="sessionText" />
            <n-button size="tiny" quaternary :loading="auth.checking" @click="checkSession">
              检查
            </n-button>
          </span>
        </div>
        <div class="plain-row">
          <span>填写任务</span>
          <span class="row">
            <StatusPill :tone="taskTone" :text="taskLabel" />
            <template v-if="records.task">
              <span class="mono muted nums">
                {{ records.task.done }}/{{ records.task.total }}
              </span>
            </template>
            <n-button
              v-if="records.isRunning"
              size="tiny"
              quaternary
              type="warning"
              :loading="records.cancelling"
              @click="stopTask"
            >
              停止
            </n-button>
            <n-button v-else size="tiny" quaternary @click="router.push('/records')">
              工作台
            </n-button>
          </span>
        </div>
        <div class="plain-row">
          <span>AI 密钥</span>
          <StatusPill
            :tone="ai.keyStatus.stored ? 'ok' : 'idle'"
            :text="ai.keyStatus.stored ? '已保存' : '未保存'"
          />
        </div>
      </div>
      <div v-if="records.task && records.isRunning" class="mt-12">
        <n-progress
          type="line"
          :percentage="records.progress"
          :height="5"
          :show-indicator="false"
        />
      </div>
      <p v-if="records.summary" class="muted mt-8" style="font-size: 12px">
        上次填写：成功 {{ records.summary.ok }} · 失败 {{ records.summary.fail }} · 跳过
        {{ records.summary.skip }}
      </p>
      <div v-if="recentLogs.length" class="logs mt-12">
        <div v-for="(entry, index) in recentLogs" :key="index" class="log-line">
          <span class="mono muted">{{ entry.ts.slice(11, 19) }}</span>
          <span class="lv" :class="`lv-${entry.level.toLowerCase()}`">{{ entry.level }}</span>
          <span class="msg">{{ entry.message }}</span>
        </div>
      </div>
    </section>

    <p class="note mt-16">
      未登录时可在<a href="#/login">账号</a>页自动抓取（Windows/macOS）或手动导入本人
      JSESSIONID。
    </p>
  </div>
</template>

<style scoped>
.card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--card-radius);
  box-shadow: var(--card-shadow);
  padding: 20px 22px;
}

.cover {
  position: relative;
  height: 210px;
  border-radius: var(--card-radius);
  overflow: hidden;
  border: 1px solid var(--border);
}

.cover-img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}

.cover-shade {
  position: absolute;
  inset: 0;
  background: linear-gradient(
    to top,
    rgba(19, 19, 19, 0.52),
    rgba(19, 19, 19, 0.12) 45%,
    transparent 70%
  );
}

.cover-date {
  position: absolute;
  left: 26px;
  bottom: 18px;
  display: flex;
  align-items: flex-end;
  gap: 14px;
  color: #fff8ee;
}

.cover-day {
  font-size: 56px;
  line-height: 0.95;
  font-weight: 600;
}

.cover-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  padding-bottom: 7px;
  font-size: 14px;
}

.seal-box {
  background: var(--seal);
  color: #fdf6ec;
  border-radius: 4px;
  padding: 2px 7px;
  font-size: 12.5px;
}

.center-state {
  margin-top: 16px;
  text-align: center;
  padding: 34px 22px;
}

.state-title {
  font-size: 19px;
  font-weight: 600;
}

.greet-row {
  display: flex;
  align-items: flex-end;
  justify-content: space-between;
  gap: 18px;
}

.greet {
  font-size: 27px;
  font-weight: 600;
  line-height: 1.25;
}

.metric-row {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 14px;
}

.metric {
  padding: 16px 20px 14px;
}

.metric-num {
  font-size: 30px;
  font-weight: 600;
  line-height: 1.1;
}

.metric-num.seal {
  color: var(--seal);
}

.metric-label {
  margin-top: 4px;
  font-size: 12px;
  color: var(--muted);
}

.cat-row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.cat-chip {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  padding: 7px 13px;
  border: 1px solid var(--border);
  border-radius: 999px;
  background: var(--surface);
  color: var(--text-soft);
  font-size: 13px;
  cursor: pointer;
}

.cat-chip:hover {
  border-color: var(--border-strong);
  color: var(--text);
}

.cat-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  flex-shrink: 0;
}

.cal-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 340px;
  gap: 14px;
  align-items: start;
}

.cal-title {
  font-size: 20px;
  font-weight: 600;
}

.week-head {
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  text-align: center;
  color: var(--muted);
  font-size: 12px;
  padding-bottom: 6px;
}

.cal-cells {
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  gap: 2px;
}

.cal-empty {
  aspect-ratio: 1;
}

.cal-cell {
  height: 54px;
  border: none;
  border-radius: 10px;
  background: transparent;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 3px;
  cursor: pointer;
  color: var(--text-soft);
  padding: 0;
}

.cal-cell:hover {
  background: var(--hover);
}

.cal-cell.selected {
  box-shadow: inset 0 0 0 1.5px var(--border-strong);
}

.cal-cell.today .cal-num {
  background: var(--seal);
  color: #fdf6ec;
  border-radius: 8px;
  padding: 2px 8px;
}

.cal-num {
  font-size: 16px;
  font-weight: 600;
  line-height: 1;
}

.cal-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
}

.cal-dot.placeholder {
  background: transparent;
}

.detail-date {
  font-size: 21px;
  font-weight: 600;
}

.cat-tag {
  font-size: 12px;
  border: 1px solid;
  border-radius: 999px;
  padding: 2px 10px;
}

.detail-label {
  font-size: 13px;
  font-weight: 600;
  color: var(--muted);
  margin-bottom: 4px;
}

.detail-text {
  font-size: 13.5px;
  line-height: 1.8;
  color: var(--text-soft);
  white-space: pre-wrap;
}

.status-card {
  padding-top: 8px;
  padding-bottom: 12px;
}

.logs {
  display: flex;
  flex-direction: column;
  gap: 2px;
  border-top: 1px solid var(--border);
  padding-top: 10px;
}

.log-line {
  display: flex;
  align-items: baseline;
  gap: 10px;
  font-size: 12px;
  line-height: 1.7;
}

.lv {
  width: 40px;
  flex-shrink: 0;
  font-family: var(--mono);
  font-size: 10.5px;
  color: var(--muted);
}

.lv-warn {
  color: var(--warn);
}

.lv-error {
  color: var(--err);
}

.msg {
  color: var(--text-soft);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

@media (max-width: 900px) {
  .cal-grid {
    grid-template-columns: minmax(0, 1fr);
  }

  .metric-row {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
}
</style>
