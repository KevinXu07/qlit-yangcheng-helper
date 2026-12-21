import { computed, ref } from "vue";
import { defineStore } from "pinia";

import { errorText, ipc, toApiError } from "../api/ipc";
import type {
  ApiError,
  GrowthActivity,
  GrowthActivityInput,
  GrowthContext,
  GrowthPlan,
  GrowthPlanFillResult,
  GrowthScoreDetail,
  GrowthScoreRecord,
  GrowthUploadedImage,
} from "../types";
import {
  countPlansWithContent,
  isSessionLostCode,
  isUncertainWriteCode,
} from "../utils/growth";
import {
  DEMO_GROWTH_ACTIVITIES,
  DEMO_GROWTH_CONTEXT,
  DEMO_GROWTH_PLANS,
  DEMO_GROWTH_SCORES,
  demoGrowthScoreDetail,
} from "../utils/growthDemo";
import { useAuthStore } from "./auth";

/** 写入结果："ok" 已确认提交；"uncertain" 超时/网络中断且无法确认是否已入库。 */
export type GrowthWriteResult = "ok" | "uncertain";

const DEMO_WRITE_BLOCKED: ApiError = {
  code: "BLOCKED",
  message: "示例模式仅供预览，不能提交到校园平台",
  retryable: false,
};

export const useGrowthStore = defineStore("growth", () => {
  const auth = useAuthStore();

  /**
   * 代次：reset() 自增。异步加载开始时记下代次，结束时代次已变则丢弃结果，
   * 避免切换账号/示例模式后旧请求覆盖新数据或错误地清掉加载状态。
   */
  let generation = 0;
  /** 成绩明细请求序号：只有最后一次 loadScoreDetail 能写回明细状态。 */
  let detailSeq = 0;

  // 写入目标学期
  const context = ref<GrowthContext | null>(null);
  const contextLoading = ref(false);
  const contextError = ref("");

  // 制定计划
  const plans = ref<GrowthPlan[]>([]);
  const plansLoaded = ref(false);
  const plansLoading = ref(false);
  const plansError = ref("");
  const planSaving = ref(false);
  const planFilling = ref(false);
  /** AI 填写请求序号：reset 或新请求会使旧结果失效。 */
  let planFillSeq = 0;

  // 养成活动
  const activities = ref<GrowthActivity[]>([]);
  const activitiesLoaded = ref(false);
  const activitiesLoading = ref(false);
  const activitiesError = ref("");
  const activitySaving = ref(false);
  const imageUploading = ref(0);

  // 学生自评
  const selfEvalSaving = ref(false);

  // 养成成绩
  const scoreRecords = ref<GrowthScoreRecord[]>([]);
  const scoresLoaded = ref(false);
  const scoresLoading = ref(false);
  const scoresError = ref("");
  const selectedTermId = ref("");
  const scoreDetail = ref<GrowthScoreDetail | null>(null);
  const detailLoading = ref(false);
  const detailError = ref("");

  /** 示例模式：只展示本地示例数据，绝不调用养成教育 IPC。 */
  const demo = computed(() => auth.demo);

  /** 已拿到服务端明确标记的当前学期，才允许写入。 */
  const contextReady = computed(
    () =>
      !!context.value &&
      context.value.is_current &&
      !contextLoading.value &&
      !contextError.value,
  );

  /** 计划/活动/自评提交总开关（各面板另行叠加自身的忙碌状态）。 */
  const canSubmit = computed(() => !demo.value && contextReady.value);

  /** 统一错误处理：返回可展示文案；仅 AUTH_EXPIRED / AUTH_REQUIRED 标记登录失效。 */
  function noteError(error: unknown): string {
    const api = toApiError(error);
    if (isSessionLostCode(api.code)) {
      auth.sessionValid = false;
    }
    return errorText(error);
  }

  async function loadContext(): Promise<void> {
    const gen = generation;
    if (demo.value) {
      context.value = { ...DEMO_GROWTH_CONTEXT };
      contextError.value = "";
      contextLoading.value = false;
      return;
    }
    contextLoading.value = true;
    contextError.value = "";
    try {
      const next = await ipc.growthContext();
      if (gen !== generation) return;
      context.value = next;
    } catch (error) {
      if (gen !== generation) return;
      context.value = null;
      contextError.value = noteError(error);
    } finally {
      if (gen === generation) contextLoading.value = false;
    }
  }

  async function loadPlans(): Promise<void> {
    const gen = generation;
    if (demo.value) {
      plans.value = DEMO_GROWTH_PLANS.map((plan) => ({ ...plan }));
      plansLoaded.value = true;
      plansError.value = "";
      plansLoading.value = false;
      return;
    }
    plansLoading.value = true;
    plansError.value = "";
    try {
      const list = await ipc.growthListPlans();
      if (gen !== generation) return;
      plans.value = list;
      plansLoaded.value = true;
    } catch (error) {
      if (gen !== generation) return;
      plansError.value = noteError(error);
    } finally {
      if (gen === generation) plansLoading.value = false;
    }
  }

  async function createPlan(content: string): Promise<GrowthWriteResult> {
    if (demo.value) throw DEMO_WRITE_BLOCKED;
    const gen = generation;
    // 提交前已有的同内容条数：超时后若条数增加，说明这次其实已经入库。
    // 提交前列表未加载时没有基线可比，超时只能按“无法确认”处理。
    const before = plansLoaded.value ? countPlansWithContent(plans.value, content) : null;
    planSaving.value = true;
    try {
      await ipc.growthCreatePlan(content);
      await loadPlans();
      return "ok";
    } catch (error) {
      const api = toApiError(error);
      if (!isUncertainWriteCode(api.code)) {
        noteError(error);
        throw error;
      }
      // 超时/网络中断：请求可能已被服务端保存，重新拉列表核对，避免重复提交。
      await loadPlans();
      if (
        before !== null &&
        gen === generation &&
        plansLoaded.value &&
        countPlansWithContent(plans.value, content) > before
      ) {
        return "ok";
      }
      return "uncertain";
    } finally {
      // 只由本次写入自己清除，reset() 不动，防止重置后重新允许重复提交。
      planSaving.value = false;
    }
  }

  /**
   * 生成计划草稿。返回 null 表示结果已过期（账号切换或更新的填写请求）。
   * 不在这里改输入框，由面板决定是否写入。
   */
  async function fillPlan(draft: string): Promise<GrowthPlanFillResult | null> {
    if (demo.value) throw DEMO_WRITE_BLOCKED;
    const gen = generation;
    const seq = ++planFillSeq;
    planFilling.value = true;
    try {
      const result = await ipc.growthFillPlan(draft);
      if (gen !== generation || seq !== planFillSeq) return null;
      return result;
    } catch (error) {
      if (gen !== generation || seq !== planFillSeq) return null;
      noteError(error);
      throw error;
    } finally {
      if (seq === planFillSeq) planFilling.value = false;
    }
  }

  async function loadActivities(): Promise<void> {
    const gen = generation;
    if (demo.value) {
      activities.value = DEMO_GROWTH_ACTIVITIES.map((item) => ({ ...item }));
      activitiesLoaded.value = true;
      activitiesError.value = "";
      activitiesLoading.value = false;
      return;
    }
    activitiesLoading.value = true;
    activitiesError.value = "";
    try {
      const list = await ipc.growthListActivities();
      if (gen !== generation) return;
      activities.value = list;
      activitiesLoaded.value = true;
    } catch (error) {
      if (gen !== generation) return;
      activitiesError.value = noteError(error);
    } finally {
      if (gen === generation) activitiesLoading.value = false;
    }
  }

  async function createActivity(input: GrowthActivityInput): Promise<GrowthWriteResult> {
    if (demo.value) throw DEMO_WRITE_BLOCKED;
    activitySaving.value = true;
    try {
      await ipc.growthCreateActivity(input);
      await loadActivities();
      return "ok";
    } catch (error) {
      const api = toApiError(error);
      if (!isUncertainWriteCode(api.code)) {
        noteError(error);
        throw error;
      }
      // 活动列表只有按学期汇总的篇数，无法按正文核对；刷新列表并提示用户自行确认。
      await loadActivities();
      return "uncertain";
    } finally {
      activitySaving.value = false;
    }
  }

  async function uploadActivityImage(
    activityId: string,
    fileName: string,
    dataBase64: string,
  ): Promise<GrowthUploadedImage> {
    if (demo.value) throw DEMO_WRITE_BLOCKED;
    imageUploading.value += 1;
    try {
      return await ipc.growthUploadActivityImage(
        activityId,
        fileName,
        dataBase64,
      );
    } catch (error) {
      noteError(error);
      throw error;
    } finally {
      imageUploading.value = Math.max(0, imageUploading.value - 1);
    }
  }

  async function submitSelfEval(score: string): Promise<GrowthWriteResult> {
    if (demo.value) throw DEMO_WRITE_BLOCKED;
    selfEvalSaving.value = true;
    try {
      await ipc.growthSubmitSelfEval(score);
      return "ok";
    } catch (error) {
      const api = toApiError(error);
      if (isUncertainWriteCode(api.code)) return "uncertain";
      noteError(error);
      throw error;
    } finally {
      selfEvalSaving.value = false;
    }
  }

  async function loadScoreDetail(termId: string): Promise<void> {
    const gen = generation;
    const seq = ++detailSeq;
    const latest = (): boolean => gen === generation && seq === detailSeq;
    detailLoading.value = true;
    detailError.value = "";
    try {
      const detail = demo.value
        ? demoGrowthScoreDetail(termId)
        : await ipc.growthScoreDetail(termId);
      if (!latest()) return;
      if (selectedTermId.value === termId) {
        scoreDetail.value = detail;
      }
    } catch (error) {
      if (gen !== generation) return;
      const text = noteError(error);
      if (!latest()) return;
      if (selectedTermId.value === termId) {
        scoreDetail.value = null;
      }
      detailError.value = text;
    } finally {
      if (latest()) detailLoading.value = false;
    }
  }

  async function loadScores(): Promise<void> {
    const gen = generation;
    scoresLoading.value = true;
    scoresError.value = "";
    try {
      const list = demo.value
        ? DEMO_GROWTH_SCORES.map((record) => ({ ...record }))
        : await ipc.growthListScores();
      if (gen !== generation) return;
      scoreRecords.value = list;
      scoresLoaded.value = true;
      if (!list.length) {
        detailSeq += 1;
        selectedTermId.value = "";
        scoreDetail.value = null;
        detailError.value = "";
        detailLoading.value = false;
        return;
      }
      const keep =
        list.find((record) => record.term_id === selectedTermId.value) ??
        list[0];
      selectedTermId.value = keep.term_id;
      await loadScoreDetail(keep.term_id);
    } catch (error) {
      if (gen !== generation) return;
      scoresError.value = noteError(error);
    } finally {
      if (gen === generation) scoresLoading.value = false;
    }
  }

  async function selectScoreTerm(record: GrowthScoreRecord): Promise<void> {
    if (
      selectedTermId.value === record.term_id &&
      (scoreDetail.value || detailLoading.value)
    ) {
      return;
    }
    selectedTermId.value = record.term_id;
    scoreDetail.value = null;
    await loadScoreDetail(record.term_id);
  }

  /**
   * 退出页面/切换账号或模式时清空缓存；下次进入重新加载。
   * 不重置 *Saving / imageUploading：进行中的写入由其自身 finally 清除，
   * 否则重置会让按钮提前恢复可点，造成重复提交。
   */
  function reset(): void {
    generation += 1;
    detailSeq += 1;
    planFillSeq += 1;
    planFilling.value = false;
    context.value = null;
    contextLoading.value = false;
    contextError.value = "";
    plans.value = [];
    plansLoaded.value = false;
    plansLoading.value = false;
    plansError.value = "";
    activities.value = [];
    activitiesLoaded.value = false;
    activitiesLoading.value = false;
    activitiesError.value = "";
    scoreRecords.value = [];
    scoresLoaded.value = false;
    scoresLoading.value = false;
    scoresError.value = "";
    selectedTermId.value = "";
    scoreDetail.value = null;
    detailLoading.value = false;
    detailError.value = "";
  }

  return {
    context,
    contextLoading,
    contextError,
    contextReady,
    canSubmit,
    plans,
    plansLoaded,
    plansLoading,
    plansError,
    planSaving,
    planFilling,
    activities,
    activitiesLoaded,
    activitiesLoading,
    activitiesError,
    activitySaving,
    imageUploading,
    selfEvalSaving,
    scoreRecords,
    scoresLoaded,
    scoresLoading,
    scoresError,
    selectedTermId,
    scoreDetail,
    detailLoading,
    detailError,
    loadContext,
    loadPlans,
    createPlan,
    fillPlan,
    loadActivities,
    createActivity,
    uploadActivityImage,
    submitSelfEval,
    loadScoreDetail,
    loadScores,
    selectScoreTerm,
    reset,
  };
});
