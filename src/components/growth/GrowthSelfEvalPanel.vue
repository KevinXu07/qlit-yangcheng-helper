<script setup lang="ts">
import { computed, ref } from "vue";
import { NButton, NInput, useDialog } from "naive-ui";
import { Info, Send, Star } from "lucide-vue-next";

import { errorText } from "../../api/ipc";
import { useAuthStore } from "../../stores/auth";
import { useGrowthStore } from "../../stores/growth";
import { useStudioStore } from "../../stores/studio";
import { askConfirm } from "../../utils/growth";
import GrowthTermField from "./GrowthTermField.vue";

defineProps<{ active: boolean }>();

const auth = useAuthStore();
const growth = useGrowthStore();
const studio = useStudioStore();
const dialog = useDialog();

const score = ref("");
const scoreError = ref("");
/** 确认框打开期间不允许再次触发（回车连按会叠出多个确认框）。 */
const confirming = ref(false);

const readonly = computed(() => auth.demo);
const busy = computed(() => growth.selfEvalSaving || confirming.value);
const submitDisabled = computed(
  () => !score.value.trim() || busy.value || !growth.canSubmit,
);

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

/** 自评每学期仅一次且不可修改：校验后必须经确认框才提交（回车也只打开确认框）。 */
async function confirmSubmit(): Promise<void> {
  if (readonly.value || busy.value) return;
  scoreError.value = validateScore(score.value);
  if (scoreError.value) {
    studio.showToast("error", scoreError.value);
    return;
  }
  const ctx = growth.context;
  if (!growth.canSubmit || !ctx) {
    studio.showToast("warning", "未找到当前学期，暂无法提交");
    return;
  }
  const value = score.value.trim();
  confirming.value = true;
  let ok = false;
  try {
    ok = await askConfirm(dialog, {
      kind: "warning",
      title: "确认提交学生自评？",
      content: `将向「${ctx.term_name}」提交自评成绩 ${value} 分，每学期仅可提交一次，提交后无法修改。`,
      positiveText: "提交",
      negativeText: "再想想",
    });
  } finally {
    confirming.value = false;
  }
  if (!ok) return;
  if (
    !growth.canSubmit ||
    growth.context?.term_id !== ctx.term_id ||
    score.value.trim() !== value
  ) {
    studio.showToast("warning", "学期或分数已变化，请重新确认后提交");
    return;
  }
  await submit(value);
}

async function submit(value: string): Promise<void> {
  if (growth.selfEvalSaving) return;
  try {
    const result = await growth.submitSelfEval(value);
    if (result === "uncertain") {
      studio.showToast(
        "warning",
        "网络异常，自评成绩可能已提交，请在「养成成绩」中确认后再重试",
      );
      return;
    }
    score.value = "";
    scoreError.value = "";
    studio.showToast("success", "学生自评成绩已提交");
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
        <GrowthTermField />
        <label class="growth-field">
          <span class="growth-field-label">自评成绩</span>
          <n-input
            v-model:value="score"
            :placeholder="readonly ? '示例模式不可提交' : '请输入学生自评成绩（0–100）'"
            inputmode="decimal"
            :maxlength="6"
            :disabled="growth.selfEvalSaving || readonly"
            :status="scoreError ? 'error' : undefined"
            @update:value="onInput"
            @keydown.enter.prevent="confirmSubmit"
          />
          <span v-if="scoreError" class="growth-error">{{ scoreError }}</span>
          <span v-else class="growth-hint">支持整数或小数，范围 0–100。</span>
        </label>
        <div class="growth-note">
          <Info :size="16" :stroke-width="1.8" />
          <span>
            自评成绩每学期仅可提交一次，提交后无法修改；提交后可在「养成成绩」中查看明细。
          </span>
        </div>
        <div class="growth-form-foot">
          <span class="growth-hint">请确认分数无误后再提交。</span>
          <NButton
            type="primary"
            class="growth-submit"
            :loading="growth.selfEvalSaving"
            :disabled="submitDisabled"
            @click="confirmSubmit"
          >
            <template #icon><Send :size="16" :stroke-width="1.8" /></template>
            提交自评成绩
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
