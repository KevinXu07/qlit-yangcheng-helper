<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { NButton, NInput, useDialog } from "naive-ui";
import { CircleAlert, ClipboardList, RefreshCw, Send } from "lucide-vue-next";

import { errorText } from "../../api/ipc";
import { useAuthStore } from "../../stores/auth";
import { useGrowthStore } from "../../stores/growth";
import { useStudioStore } from "../../stores/studio";
import { askConfirm, growthDatePart } from "../../utils/growth";
import GrowthTermField from "./GrowthTermField.vue";

const props = defineProps<{ active: boolean }>();

const auth = useAuthStore();
const growth = useGrowthStore();
const studio = useStudioStore();
const dialog = useDialog();

const text = ref("");
/** 确认框打开期间不允许再次触发，避免叠出多个确认框。 */
const confirming = ref(false);

const readonly = computed(() => auth.demo);
const submitDisabled = computed(
  () =>
    !text.value.trim() ||
    growth.planSaving ||
    confirming.value ||
    !growth.canSubmit,
);

/** 供页面离开守卫判断是否有未提交的草稿。 */
function hasDraft(): boolean {
  return !readonly.value && text.value.trim().length > 0;
}

defineExpose({ hasDraft });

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

/** 校验后弹出确认框；计划提交后无法修改或删除，不允许直接提交。 */
async function confirmSubmit(): Promise<void> {
  if (readonly.value || growth.planSaving || confirming.value) return;
  const content = text.value.trim();
  if (!content) {
    studio.showToast("info", "请填写计划内容");
    return;
  }
  if (Array.from(content).length > 500) {
    studio.showToast("error", "计划内容不能超过 500 字");
    return;
  }
  const ctx = growth.context;
  if (!growth.canSubmit || !ctx) {
    studio.showToast("warning", "未找到当前学期，暂无法提交");
    return;
  }
  confirming.value = true;
  let ok = false;
  try {
    ok = await askConfirm(dialog, {
      kind: "info",
      title: "确认提交计划？",
      content: `将向「${ctx.term_name}」提交这条计划，提交后无法修改或删除。`,
      positiveText: "提交",
      negativeText: "再想想",
    });
  } finally {
    confirming.value = false;
  }
  if (!ok) return;
  // 确认期间学期可能被刷新/重置，学期变了就让用户重新确认。
  if (!growth.canSubmit || growth.context?.term_id !== ctx.term_id) {
    studio.showToast("warning", "学期信息已变化，请重新确认后提交");
    return;
  }
  await submit(content);
}

async function submit(content: string): Promise<void> {
  if (growth.planSaving) return;
  try {
    const result = await growth.createPlan(content);
    if (result === "ok") {
      if (text.value.trim() === content) text.value = "";
      studio.showToast("success", "计划已提交");
    } else {
      studio.showToast("warning", "网络异常，计划可能已提交，请刷新列表确认后再重试");
    }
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
        <GrowthTermField />
        <label class="growth-field">
          <span class="growth-field-label">计划内容</span>
          <n-input
            v-model:value="text"
            type="textarea"
            :autosize="{ minRows: 5, maxRows: 10 }"
            :maxlength="500"
            show-count
            :placeholder="
              readonly ? '示例模式不可提交' : '写下本学期的养成计划（最多 500 字），Ctrl+Enter 提交'
            "
            :disabled="growth.planSaving || readonly"
            @keydown.ctrl.enter.prevent="confirmSubmit"
          />
        </label>
        <div class="growth-form-foot">
          <span class="growth-hint">计划将提交到上方学期，提交后无法修改或删除，可在右侧查看。</span>
          <n-button
            type="primary"
            class="growth-submit"
            :loading="growth.planSaving"
            :disabled="submitDisabled"
            @click="confirmSubmit"
          >
            <template #icon><Send :size="16" :stroke-width="1.8" /></template>
            提交计划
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
        <p>在左侧写下本学期的养成计划后提交。</p>
      </div>
      <div v-else class="growth-list">
        <article
          v-for="(plan, index) in growth.plans"
          :key="plan.id || `${plan.created_at}-${index}`"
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
