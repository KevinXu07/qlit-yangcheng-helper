<script setup lang="ts">
import { ref, watch } from "vue";
import { NButton, NInput } from "naive-ui";
import {
  CalendarCheck,
  CircleAlert,
  ClipboardList,
  RefreshCw,
  Save,
} from "lucide-vue-next";

import { errorText } from "../../api/ipc";
import { useAuthStore } from "../../stores/auth";
import { useGrowthStore } from "../../stores/growth";
import { useStudioStore } from "../../stores/studio";
import { growthDatePart } from "../../utils/growth";

const props = defineProps<{ active: boolean }>();

const auth = useAuthStore();
const growth = useGrowthStore();
const studio = useStudioStore();

const text = ref("");

watch(
  () => props.active,
  (active) => {
    if (active && !growth.plansLoaded && !growth.plansLoading) {
      void growth.loadPlans();
    }
  },
  { immediate: true },
);

async function refresh(): Promise<void> {
  await growth.loadPlans();
}

async function submit(): Promise<void> {
  const content = text.value.trim();
  if (!content) {
    studio.showToast("info", "请填写计划内容");
    return;
  }
  if (Array.from(content).length > 500) {
    studio.showToast("error", "计划内容不能超过 500 字");
    return;
  }
  try {
    await growth.createPlan(content);
    text.value = "";
    studio.showToast("success", "计划已保存");
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}
</script>

<template>
  <div class="growth-grid">
    <section class="growth-card growth-col-left">
      <div class="growth-card-head">
        <span class="growth-icon"><ClipboardList :size="21" :stroke-width="1.7" /></span>
        <h2 class="growth-card-title">新增计划</h2>
      </div>
      <div class="growth-form">
        <div class="growth-field">
          <span class="growth-field-label">当前学期</span>
          <div class="growth-term">
            <CalendarCheck :size="16" :stroke-width="1.7" />
            <span>{{ auth.snapshot?.term_name || "当前学期" }}</span>
          </div>
        </div>
        <label class="growth-field">
          <span class="growth-field-label">计划内容</span>
          <n-input
            v-model:value="text"
            type="textarea"
            :autosize="{ minRows: 5, maxRows: 10 }"
            :maxlength="500"
            show-count
            placeholder="写下本学期的养成计划（最多 500 字）"
            :disabled="growth.planSaving"
            @keydown.ctrl.enter.prevent="submit"
          />
        </label>
        <div class="growth-form-foot">
          <span class="growth-hint">计划将提交到当前学期，保存后可在右侧查看。</span>
          <n-button
            type="primary"
            class="growth-submit"
            :loading="growth.planSaving"
            :disabled="!text.trim() || growth.planSaving"
            @click="submit"
          >
            <template #icon><Save :size="16" :stroke-width="1.8" /></template>
            保存计划
          </n-button>
        </div>
      </div>
    </section>

    <section class="growth-card growth-col-right">
      <div class="growth-card-head">
        <span class="growth-icon"><ClipboardList :size="21" :stroke-width="1.7" /></span>
        <h2 class="growth-card-title">计划记录</h2>
        <span class="growth-card-sub">{{ growth.plans.length }} 条</span>
        <span class="grow" />
        <button
          type="button"
          class="growth-icon-btn"
          title="刷新计划记录"
          aria-label="刷新计划记录"
          :disabled="growth.plansLoading"
          @click="refresh"
        >
          <RefreshCw :size="17" :stroke-width="1.7" />
        </button>
      </div>

      <div v-if="growth.plansLoading && !growth.plans.length" class="growth-list">
        <div v-for="i in 3" :key="i" class="growth-skel" />
      </div>
      <div v-else-if="growth.plansError" class="growth-state">
        <CircleAlert :size="30" :stroke-width="1.5" class="growth-state-icon" />
        <p class="growth-error">{{ growth.plansError }}</p>
        <NButton size="small" @click="refresh">重试</NButton>
      </div>
      <div v-else-if="!growth.plans.length" class="growth-state">
        <ClipboardList :size="32" :stroke-width="1.4" class="growth-state-icon" />
        <strong>暂无计划记录</strong>
        <p>在左侧写下本学期的养成计划后保存。</p>
      </div>
      <div v-else class="growth-list">
        <article
          v-for="plan in growth.plans"
          :key="plan.id || plan.created_at"
          class="growth-record"
        >
          <div class="growth-record-head">
            <span class="growth-record-title">{{ plan.term_name || "学期计划" }}</span>
            <span class="growth-record-score nums">{{ plan.score || "0" }} 分</span>
          </div>
          <p class="growth-record-meta">日期：{{ growthDatePart(plan.created_at) }}</p>
          <p v-if="plan.content" class="growth-record-content">{{ plan.content }}</p>
        </article>
      </div>
    </section>
  </div>
</template>
