import { ref } from "vue";
import { defineStore } from "pinia";

import { errorText, ipc, toApiError } from "../api/ipc";
import type {
  GrowthActivity,
  GrowthActivityInput,
  GrowthPlan,
  GrowthScoreDetail,
  GrowthScoreRecord,
  GrowthUploadedImage,
} from "../types";
import { useAuthStore } from "./auth";

function isAuthMessage(text: string): boolean {
  const lower = text.toLowerCase();
  if (lower.startsWith("网络")) return false;
  return [
    "session",
    "鉴权",
    "过期",
    "登录",
    "auth",
    "401",
    "403",
    "sso",
    "短 jwt",
    "长 jwt",
  ].some((keyword) => lower.includes(keyword));
}

export const useGrowthStore = defineStore("growth", () => {
  const auth = useAuthStore();

  // 制定计划
  const plans = ref<GrowthPlan[]>([]);
  const plansLoaded = ref(false);
  const plansLoading = ref(false);
  const plansError = ref("");
  const planSaving = ref(false);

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

  /** 统一错误处理：返回可展示文案；鉴权类错误同步标记登录过期。 */
  function noteError(error: unknown): string {
    const api = toApiError(error);
    if (
      api.code === "AUTH_EXPIRED" ||
      api.code === "AUTH_REQUIRED" ||
      api.code === "AUTH_INVALID" ||
      isAuthMessage(api.message)
    ) {
      auth.sessionValid = false;
    }
    return errorText(error);
  }

  async function loadPlans(): Promise<void> {
    plansLoading.value = true;
    plansError.value = "";
    try {
      plans.value = await ipc.growthListPlans();
      plansLoaded.value = true;
    } catch (error) {
      plansError.value = noteError(error);
    } finally {
      plansLoading.value = false;
    }
  }

  async function createPlan(content: string): Promise<void> {
    planSaving.value = true;
    try {
      await ipc.growthCreatePlan(content);
      await loadPlans();
    } catch (error) {
      noteError(error);
      throw error;
    } finally {
      planSaving.value = false;
    }
  }

  async function loadActivities(): Promise<void> {
    activitiesLoading.value = true;
    activitiesError.value = "";
    try {
      activities.value = await ipc.growthListActivities();
      activitiesLoaded.value = true;
    } catch (error) {
      activitiesError.value = noteError(error);
    } finally {
      activitiesLoading.value = false;
    }
  }

  async function createActivity(input: GrowthActivityInput): Promise<void> {
    activitySaving.value = true;
    try {
      await ipc.growthCreateActivity(input);
      await loadActivities();
    } catch (error) {
      noteError(error);
      throw error;
    } finally {
      activitySaving.value = false;
    }
  }

  async function uploadActivityImage(
    activityId: string,
    fileName: string,
    dataBase64: string,
  ): Promise<GrowthUploadedImage> {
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

  async function submitSelfEval(score: string): Promise<void> {
    selfEvalSaving.value = true;
    try {
      await ipc.growthSubmitSelfEval(score);
    } catch (error) {
      noteError(error);
      throw error;
    } finally {
      selfEvalSaving.value = false;
    }
  }

  async function loadScoreDetail(termId: string): Promise<void> {
    detailLoading.value = true;
    detailError.value = "";
    try {
      const detail = await ipc.growthScoreDetail(termId);
      if (selectedTermId.value === termId) {
        scoreDetail.value = detail;
      }
    } catch (error) {
      if (selectedTermId.value === termId) {
        scoreDetail.value = null;
      }
      detailError.value = noteError(error);
    } finally {
      detailLoading.value = false;
    }
  }

  async function loadScores(): Promise<void> {
    scoresLoading.value = true;
    scoresError.value = "";
    try {
      const list = await ipc.growthListScores();
      scoreRecords.value = list;
      scoresLoaded.value = true;
      if (!list.length) {
        selectedTermId.value = "";
        scoreDetail.value = null;
        detailError.value = "";
        return;
      }
      const keep =
        list.find((record) => record.term_id === selectedTermId.value) ??
        list[0];
      selectedTermId.value = keep.term_id;
      await loadScoreDetail(keep.term_id);
    } catch (error) {
      scoresError.value = noteError(error);
    } finally {
      scoresLoading.value = false;
    }
  }

  async function selectScoreTerm(record: GrowthScoreRecord): Promise<void> {
    if (selectedTermId.value === record.term_id && scoreDetail.value) return;
    selectedTermId.value = record.term_id;
    scoreDetail.value = null;
    await loadScoreDetail(record.term_id);
  }

  /** 退出页面/切换模式时清空缓存；下次进入重新加载。 */
  function reset(): void {
    plans.value = [];
    plansLoaded.value = false;
    plansLoading.value = false;
    plansError.value = "";
    planSaving.value = false;
    activities.value = [];
    activitiesLoaded.value = false;
    activitiesLoading.value = false;
    activitiesError.value = "";
    activitySaving.value = false;
    imageUploading.value = 0;
    selfEvalSaving.value = false;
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
    plans,
    plansLoaded,
    plansLoading,
    plansError,
    planSaving,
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
    loadPlans,
    createPlan,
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
