import { computed, ref } from "vue";
import { defineStore } from "pinia";

import { ipc } from "../api/ipc";
import type {
  FillPreviewEvent,
  FillRequest,
  FillSummary,
  StartFillResult,
  TaskEvent,
} from "../types";

export const useRecordsStore = defineStore("records", () => {
  const task = ref<TaskEvent | null>(null);
  const previews = ref<FillPreviewEvent[]>([]);
  const summary = ref<FillSummary | null>(null);
  const starting = ref(false);
  const cancelling = ref(false);

  const isRunning = computed(
    () =>
      task.value?.state === "running" || task.value?.state === "cancelling",
  );
  const activePreview = computed(() => previews.value[0] ?? null);
  const progress = computed(() => {
    if (!task.value || task.value.total === 0) return 0;
    return Math.min(100, Math.round((task.value.done / task.value.total) * 100));
  });

  function applyTask(event: TaskEvent): void {
    if (event.kind !== "fill") return;
    task.value = event;
    if (event.state === "done" || event.state === "cancelled" || event.state === "error") {
      previews.value = [];
    }
  }

  function enqueuePreview(event: FillPreviewEvent): void {
    if (!previews.value.some((item) => item.seq === event.seq && item.task_id === event.task_id)) {
      previews.value = [...previews.value, event].sort((a, b) => a.seq - b.seq);
    }
  }

  function setSummary(value: FillSummary): void {
    summary.value = value;
  }

  async function start(request: FillRequest): Promise<StartFillResult> {
    starting.value = true;
    summary.value = null;
    previews.value = [];
    try {
      const result = await ipc.startFill(request);
      task.value = {
        task_id: result.task_id,
        kind: "fill",
        state: "running",
        done: 0,
        total: result.total,
        detail: "",
      };
      return result;
    } finally {
      starting.value = false;
    }
  }

  async function cancel(): Promise<void> {
    if (!task.value || !isRunning.value) return;
    cancelling.value = true;
    try {
      await ipc.cancelTask(task.value.task_id);
    } finally {
      cancelling.value = false;
    }
  }

  async function resolvePreview(
    approved: boolean,
    xwjl?: string,
    zjfs?: string,
  ): Promise<boolean> {
    const current = activePreview.value;
    if (!current) return false;
    const ok = await ipc.resolveFillPreview(
      current.task_id,
      current.seq,
      approved,
      xwjl,
      zjfs,
    );
    if (ok) {
      previews.value = previews.value.filter((item) => item.seq !== current.seq);
    }
    return ok;
  }

  async function hydrate(): Promise<void> {
    const tasks = await ipc.listTasks();
    const fills = tasks.filter((item) => item.kind === "fill");
    if (!fills.length) return;
    // 优先运行中的任务；其次取数值序号最大（最新）的任务。
    // 后端 list 已按序号升序，这里按 task_id 尾部数字再确认，避免字符串排序问题。
    const seqOf = (id: string): number => {
      const tail = id.split("-").pop() ?? "";
      const value = Number(tail);
      return Number.isFinite(value) ? value : -1;
    };
    const running = fills.find(
      (item) => item.state === "running" || item.state === "cancelling",
    );
    task.value =
      running ?? fills.reduce((best, item) => (seqOf(item.task_id) > seqOf(best.task_id) ? item : best));
  }

  async function refreshSnapshot(): Promise<void> {
    const { useAuthStore } = await import("./auth");
    await useAuthStore().loadSnapshot();
  }

  return {
    task,
    previews,
    summary,
    starting,
    cancelling,
    isRunning,
    activePreview,
    progress,
    applyTask,
    enqueuePreview,
    setSummary,
    start,
    cancel,
    resolvePreview,
    hydrate,
    refreshSnapshot,
  };
});
