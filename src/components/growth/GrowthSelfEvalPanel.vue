<script setup lang="ts">
import { ref } from "vue";
import { NButton, NInput } from "naive-ui";
import { CalendarCheck, Info, Save, Star } from "lucide-vue-next";

import { errorText } from "../../api/ipc";
import { useAuthStore } from "../../stores/auth";
import { useGrowthStore } from "../../stores/growth";
import { useStudioStore } from "../../stores/studio";

defineProps<{ active: boolean }>();

const auth = useAuthStore();
const growth = useGrowthStore();
const studio = useStudioStore();

const score = ref("");
const scoreError = ref("");

function validateScore(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "请输入学生自评成绩";
  if (!/^\d+(\.\d+)?$/.test(trimmed)) {
    return "自评成绩请输入 0–100 之间的数值";
  }
  const value = Number(trimmed);
  if (!Number.isFinite(value) || value < 0 || value > 100) {
    return "自评成绩请输入 0–100 之间的数值";
  }
  return "";
}

function onInput(): void {
  if (scoreError.value) scoreError.value = validateScore(score.value);
}

async function submit(): Promise<void> {
  if (growth.selfEvalSaving) return;
  scoreError.value = validateScore(score.value);
  if (scoreError.value) {
    studio.showToast("error", scoreError.value);
    return;
  }
  try {
    await growth.submitSelfEval(score.value.trim());
    score.value = "";
    scoreError.value = "";
    studio.showToast("success", "学生自评成绩已保存");
    if (growth.scoresLoaded) {
      void growth.loadScores();
    }
  } catch (error) {
    studio.showToast("error", errorText(error));
  }
}
</script>

<template>
  <div class="self-eval-wrap">
    <section class="growth-card">
      <div class="growth-card-head">
        <span class="growth-icon"><Star :size="21" :stroke-width="1.7" /></span>
        <h2 class="growth-card-title">学生自评</h2>
        <span class="growth-card-sub">每学期一次成绩提交</span>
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
          <span class="growth-field-label">自评成绩</span>
          <n-input
            v-model:value="score"
            placeholder="请输入学生自评成绩（0–100）"
            inputmode="decimal"
            :maxlength="6"
            :disabled="growth.selfEvalSaving"
            :status="scoreError ? 'error' : undefined"
            @update:value="onInput"
            @keydown.enter.prevent="submit"
          />
          <span v-if="scoreError" class="growth-error">{{ scoreError }}</span>
          <span v-else class="growth-hint">支持整数或小数，范围 0–100。</span>
        </label>
        <div class="growth-note">
          <Info :size="16" :stroke-width="1.8" />
          <span>自评成绩按当前学期提交，提交后可在「养成成绩」中查看明细。</span>
        </div>
        <div class="growth-form-foot">
          <span class="growth-hint">请确认分数无误后再保存。</span>
          <NButton
            type="primary"
            class="growth-submit"
            :loading="growth.selfEvalSaving"
            :disabled="!score.trim() || growth.selfEvalSaving"
            @click="submit"
          >
            <template #icon><Save :size="16" :stroke-width="1.8" /></template>
            保存自评成绩
          </NButton>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.self-eval-wrap {
  max-width: 640px;
}
</style>
