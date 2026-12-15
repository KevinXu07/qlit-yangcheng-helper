import { computed, ref } from "vue";
import { defineStore } from "pinia";

import { ipc, toApiError } from "../api/ipc";
import type { ApiError, StudioEvent, StudioInputs, StudioView } from "../types";
import { useAuthStore } from "./auth";

export interface StudioToast {
  id: number;
  kind: "success" | "error" | "info" | "warning";
  text: string;
}

let toastSeq = 0;

/**
 * 工作台镜像状态：权威状态在后端 StudioState，这里只做镜像与节流刷新。
 * 输入修改由页面层防抖后调用 setInputs；生成/提交事件经 handleEvent 刷新。
 */
export const useStudioStore = defineStore("studio", () => {
  const view = ref<StudioView | null>(null);
  const loading = ref(false);
  const loadError = ref<ApiError | null>(null);
  const genLogs = ref<string[]>([]);
  const genDone = ref(0);
  const genTotal = ref(0);
  const toast = ref<StudioToast | null>(null);
  /** 总览点击分类时带入的目标类别，仅计划阶段消费一次。 */
  const pendingCategory = ref<string | null>(null);

  const busy = computed(
    () => view.value?.stage === "generating" || view.value?.stage === "submitting",
  );
  const stage = computed(() => view.value?.stage ?? "config");

  function showToast(kind: StudioToast["kind"], text: string): void {
    toast.value = { id: ++toastSeq, kind, text };
  }

  async function refresh(): Promise<void> {
    try {
      const next = await ipc.studioGet();
      view.value = next;
      loadError.value = null;
      if (next.stage === "generating") {
        genTotal.value = next.plan.length;
        genDone.value = next.entries.filter((e) => e.xwjl || e.zjfs).length;
      }
    } catch (error) {
      loadError.value = toApiError(error);
      throw error;
    }
  }

  /** 首次进入工作台/总览时调用；已有视图时不重复拉取全量。 */
  async function ensureLoaded(): Promise<void> {
    if (view.value) return;
    loading.value = true;
    try {
      await refresh();
    } catch {
      // loadError 已记录，页面渲染错误态。
    } finally {
      loading.value = false;
    }
  }

  let refreshTimer: ReturnType<typeof setTimeout> | null = null;
  function scheduleRefresh(): void {
    if (refreshTimer) return;
    refreshTimer = setTimeout(() => {
      refreshTimer = null;
      void refresh().catch(() => undefined);
    }, 150);
  }

  function handleEvent(event: StudioEvent): void {
    const auth = useAuthStore();
    switch (event.type) {
      case "gen_log":
        if (event.text) {
          genLogs.value = [...genLogs.value.slice(-29), event.text];
        }
        return;
      case "gen_progress":
        if (event.done != null) genDone.value = Math.max(genDone.value, event.done);
        if (event.total != null) genTotal.value = event.total;
        return;
      case "gen_error":
        showToast("error", `生成出错：${(event.error ?? "").slice(0, 60)}`);
        scheduleRefresh();
        return;
      case "auth_expired":
        auth.sessionValid = false;
        showToast("error", "请重新连接校园账号");
        scheduleRefresh();
        return;
      case "regen_done":
        if (event.error) {
          showToast("error", `重新生成失败：${event.error.slice(0, 60)}`);
        }
        scheduleRefresh();
        return;
      case "demo_changed":
        auth.demo = event.text === "on";
        scheduleRefresh();
        return;
      default:
        scheduleRefresh();
    }
  }

  async function applyInputs(inputs: StudioInputs): Promise<StudioView> {
    const next = await ipc.studioSetInputs(inputs);
    view.value = next;
    return next;
  }

  async function reseed(): Promise<StudioView> {
    const next = await ipc.studioReseed();
    view.value = next;
    return next;
  }

  async function generate(): Promise<void> {
    genLogs.value = [];
    genDone.value = 0;
    genTotal.value = view.value?.plan.length ?? 0;
    await ipc.studioGenerate();
    await refresh().catch(() => undefined);
  }

  async function cancelGenerate(): Promise<boolean> {
    return ipc.studioCancelGenerate();
  }

  async function regenerate(index: number, hint: string): Promise<void> {
    await ipc.studioRegenerate(index, hint);
  }

  async function regenerateAttention(): Promise<void> {
    await ipc.studioRegenerateAttention();
  }

  async function edit(index: number, xwjl: string, zjfs: string): Promise<void> {
    const next = await ipc.studioEdit(index, xwjl, zjfs);
    view.value = next;
  }

  async function toggleSkip(index: number, skip: boolean): Promise<void> {
    const next = await ipc.studioToggleSkip(index, skip);
    view.value = next;
  }

  async function submit(interval?: number, retry?: number, indices?: number[]): Promise<void> {
    await ipc.studioSubmit(interval, retry, indices);
    await refresh().catch(() => undefined);
  }

  async function cancelSubmit(): Promise<boolean> {
    return ipc.studioCancelSubmit();
  }

  async function retryFailed(interval?: number, retry?: number): Promise<void> {
    await ipc.studioRetryFailed(interval, retry);
    await refresh().catch(() => undefined);
  }

  async function newRound(): Promise<StudioView> {
    const next = await ipc.studioNewRound();
    view.value = next;
    genLogs.value = [];
    genDone.value = 0;
    genTotal.value = 0;
    return next;
  }

  async function backToConfig(): Promise<StudioView> {
    const next = await ipc.studioBackToConfig();
    view.value = next;
    return next;
  }

  /** 消费总览带入的类别：仅计划阶段生效，切换为「只写一个」。 */
  async function consumePendingCategory(): Promise<void> {
    const category = pendingCategory.value;
    pendingCategory.value = null;
    if (!category || !view.value || view.value.stage !== "config") return;
    await applyInputs({
      ...view.value.inputs,
      strategy: "fixed",
      chosen: [category],
    }).catch(() => undefined);
  }

  function requestCategory(category: string): void {
    pendingCategory.value = category;
  }

  return {
    view,
    loading,
    loadError,
    genLogs,
    genDone,
    genTotal,
    toast,
    pendingCategory,
    busy,
    stage,
    showToast,
    refresh,
    ensureLoaded,
    handleEvent,
    applyInputs,
    reseed,
    generate,
    cancelGenerate,
    regenerate,
    regenerateAttention,
    edit,
    toggleSkip,
    submit,
    cancelSubmit,
    retryFailed,
    newRound,
    backToConfig,
    consumePendingCategory,
    requestCategory,
  };
});
