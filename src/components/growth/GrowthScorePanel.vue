<script setup lang="ts">
import { computed, watch } from "vue";
import { NButton } from "naive-ui";
import {
  Award,
  CircleAlert,
  RefreshCw,
  Trophy,
} from "lucide-vue-next";

import { useGrowthStore } from "../../stores/growth";
import type { GrowthScoreRecord } from "../../types";
import { scoreValue } from "../../utils/growth";

const props = defineProps<{ active: boolean }>();

const growth = useGrowthStore();

const detailItems = computed(() => growth.scoreDetail?.items ?? []);
const selectedRecord = computed(
  () =>
    growth.scoreRecords.find(
      (record) => record.term_id === growth.selectedTermId,
    ) ?? null,
);

watch(
  () => props.active,
  (active) => {
    if (active && !growth.scoresLoaded && !growth.scoresLoading) {
      void growth.loadScores();
    }
  },
  { immediate: true },
);

async function refresh(): Promise<void> {
  await growth.loadScores();
}

async function selectTerm(record: GrowthScoreRecord): Promise<void> {
  await growth.selectScoreTerm(record);
}

async function retryDetail(): Promise<void> {
  if (growth.selectedTermId) {
    await growth.loadScoreDetail(growth.selectedTermId);
  }
}
</script>

<template>
  <div class="growth-grid">
    <section class="growth-card growth-col-left">
      <div class="growth-card-head">
        <span class="growth-icon"><Trophy :size="21" :stroke-width="1.7" /></span>
        <h2 class="growth-card-title">成绩学期</h2>
        <span class="growth-card-sub">{{ growth.scoreRecords.length }} 条</span>
        <span class="grow" />
        <button
          type="button"
          class="growth-icon-btn"
          title="刷新成绩"
          aria-label="刷新成绩"
          :disabled="growth.scoresLoading"
          @click="refresh"
        >
          <RefreshCw :size="17" :stroke-width="1.7" />
        </button>
      </div>

      <div v-if="growth.scoresLoading && !growth.scoreRecords.length" class="growth-list">
        <div v-for="i in 3" :key="i" class="growth-skel" />
      </div>
      <div v-else-if="growth.scoresError" class="growth-state">
        <CircleAlert :size="30" :stroke-width="1.5" class="growth-state-icon" />
        <p class="growth-error">{{ growth.scoresError }}</p>
        <NButton size="small" @click="refresh">重试</NButton>
      </div>
      <div v-else-if="!growth.scoreRecords.length" class="growth-state">
        <Trophy :size="32" :stroke-width="1.4" class="growth-state-icon" />
        <strong>暂无成绩记录</strong>
        <p>学校发布养成成绩后会显示在这里。</p>
      </div>
      <div v-else class="growth-list">
        <button
          v-for="record in growth.scoreRecords"
          :key="record.id || record.term_id"
          type="button"
          class="score-term"
          :class="{ selected: record.term_id === growth.selectedTermId }"
          @click="selectTerm(record)"
        >
          <span class="score-term-top">
            <span class="score-term-name">{{ record.term_name || "学期" }}</span>
            <span class="score-term-score nums">{{ record.score || "0.00" }} 分</span>
          </span>
          <span class="score-term-link">查看成绩明细</span>
        </button>
      </div>
    </section>

    <section class="growth-card growth-col-right">
      <div class="growth-card-head">
        <span class="growth-icon"><Award :size="21" :stroke-width="1.7" /></span>
        <h2 class="growth-card-title">成绩明细</h2>
        <span v-if="selectedRecord" class="growth-card-sub">
          {{ selectedRecord.term_name || "学期" }}
        </span>
      </div>

      <div v-if="!growth.selectedTermId && !growth.scoresLoading" class="growth-state">
        <Award :size="32" :stroke-width="1.4" class="growth-state-icon" />
        <strong>选择左侧学期</strong>
        <p>查看该学期的养成教育各项成绩明细。</p>
      </div>
      <div v-else-if="growth.detailLoading" class="score-skeleton">
        <div v-for="i in 7" :key="i" class="growth-skel score-skel" />
      </div>
      <div v-else-if="growth.detailError" class="growth-state">
        <CircleAlert :size="30" :stroke-width="1.5" class="growth-state-icon" />
        <p class="growth-error">{{ growth.detailError }}</p>
        <NButton size="small" @click="retryDetail">重试</NButton>
      </div>
      <div v-else-if="growth.scoreDetail" class="score-table-wrap">
        <table class="score-table">
          <thead>
            <tr>
              <th class="col-group">项目（比例）</th>
              <th>指标</th>
              <th class="col-score">分值</th>
            </tr>
          </thead>
          <tbody>
            <tr>
              <td rowspan="4" class="group-cell">基础分(占60%)</td>
              <td>自觉选择</td>
              <td class="col-score nums">{{ scoreValue(detailItems, "1") }}</td>
            </tr>
            <tr>
              <td>制定计划</td>
              <td class="col-score nums">{{ scoreValue(detailItems, "2") }}</td>
            </tr>
            <tr>
              <td>参加活动</td>
              <td class="col-score nums">{{ scoreValue(detailItems, "3") }}</td>
            </tr>
            <tr>
              <td>行为记录</td>
              <td class="col-score nums">{{ scoreValue(detailItems, "4") }}</td>
            </tr>
            <tr>
              <td class="group-cell">理论教育(占10%)</td>
              <td>理论授课</td>
              <td class="col-score nums">{{ scoreValue(detailItems, "5") }}</td>
            </tr>
            <tr>
              <td class="group-cell">假期“六行动”(占10%)</td>
              <td>假期“六行动”</td>
              <td class="col-score nums">{{ scoreValue(detailItems, "6") }}</td>
            </tr>
            <tr>
              <td rowspan="3" class="group-cell">学期末测评(占20%)</td>
              <td>学生自评</td>
              <td class="col-score nums">{{ scoreValue(detailItems, "7") }}</td>
            </tr>
            <tr>
              <td>测评小组评分</td>
              <td class="col-score nums">{{ scoreValue(detailItems, "8") }}</td>
            </tr>
            <tr>
              <td>辅导员评分</td>
              <td class="col-score nums">{{ scoreValue(detailItems, "9") }}</td>
            </tr>
            <tr class="total-row">
              <td colspan="2" class="total-label">合计：</td>
              <td class="col-score total-value nums">{{ growth.scoreDetail.total }}</td>
            </tr>
          </tbody>
        </table>
      </div>
    </section>
  </div>
</template>

<style scoped>
.score-term {
  display: flex;
  flex-direction: column;
  gap: 6px;
  width: 100%;
  padding: 12px 14px;
  border: 1px solid transparent;
  border-radius: 12px;
  background: var(--bg);
  cursor: pointer;
  text-align: left;
  transition:
    border-color 160ms ease-out,
    background-color 160ms ease-out;
}

.score-term:hover {
  border-color: var(--border-strong);
}

.score-term.selected {
  border-color: var(--accent);
  background: var(--accent-soft);
}

.score-term-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  width: 100%;
}

.score-term-name {
  font-family: var(--serif);
  font-size: 15px;
  font-weight: 600;
  color: var(--text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.score-term-score {
  font-size: 17px;
  font-weight: 600;
  color: var(--seal);
  white-space: nowrap;
}

.score-term-link {
  font-size: 12px;
  color: var(--text-soft);
}

.score-term.selected .score-term-link {
  color: var(--accent);
}

.score-skeleton {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.score-skel {
  height: 36px;
}

.score-table-wrap {
  overflow-x: auto;
  border: 1px solid var(--border);
  border-radius: 12px;
}

.score-table {
  width: 100%;
  min-width: 420px;
  border-collapse: collapse;
  font-size: 14px;
  color: var(--text);
}

.score-table th {
  padding: 10px 12px;
  background: var(--bg);
  border-bottom: 1px solid var(--border);
  font-size: 13px;
  font-weight: 600;
  color: var(--text-soft);
  text-align: left;
  white-space: nowrap;
}

.score-table th.col-score {
  text-align: right;
}

.score-table td {
  padding: 10px 12px;
  border-bottom: 1px solid var(--border);
  vertical-align: middle;
}

.score-table tr:last-child td {
  border-bottom: none;
}

.group-cell {
  text-align: center;
  font-weight: 600;
  color: var(--text);
  background: var(--bg);
  border-right: 1px solid var(--border);
  white-space: nowrap;
}

.col-score {
  text-align: right;
  font-weight: 600;
  color: var(--text);
  white-space: nowrap;
}

.total-row td {
  background: var(--bg);
}

.total-label {
  text-align: right;
  font-weight: 600;
  color: var(--text-soft);
}

.total-value {
  color: var(--accent);
  font-size: 16px;
  font-weight: 700;
}
</style>
