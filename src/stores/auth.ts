import { ref } from "vue";
import { defineStore } from "pinia";

import { ipc } from "../api/ipc";
import type {
  CampusSnapshot,
  CaptureResult,
  TaskEvent,
  MigrationReport,
  SessionCheckResult,
  SessionStatus,
} from "../types";
import { useAppStore } from "./app";

export const useAuthStore = defineStore("auth", () => {
  const app = useAppStore();
  const session = ref<SessionStatus>({
    stored: false,
    masked: null,
    persisted: false,
    backend: "",
  });
  const snapshot = ref<CampusSnapshot | null>(null);
  const lastResult = ref<SessionCheckResult | null>(null);
  const importing = ref(false);
  const checking = ref(false);
  const loadingSnapshot = ref(false);

  function applyStatus(status: SessionStatus): void {
    session.value = status;
    app.updateSession(status);
  }

  function hydrate(): void {
    if (app.boot) {
      session.value = app.boot.session;
    }
  }

  async function refreshStatus(): Promise<void> {
    applyStatus(await ipc.sessionStatus());
  }

  async function importSession(raw: string): Promise<SessionCheckResult> {
    importing.value = true;
    try {
      const result = await ipc.importSession(raw);
      lastResult.value = result;
      if (result.valid) {
        await refreshStatus();
        // 快照加载失败（网络/鉴权链）不应让已成功的导入看起来失败。
        await loadSnapshot().catch(() => undefined);
      }
      return result;
    } finally {
      importing.value = false;
    }
  }

  async function importLegacy(): Promise<SessionCheckResult> {
    importing.value = true;
    try {
      const result = await ipc.importLegacySession();
      lastResult.value = result;
      if (result.valid) {
        await refreshStatus();
        // 快照加载失败（网络/鉴权链）不应让已成功的导入看起来失败。
        await loadSnapshot().catch(() => undefined);
      }
      return result;
    } finally {
      importing.value = false;
    }
  }

  async function check(): Promise<SessionCheckResult> {
    checking.value = true;
    try {
      const result = await ipc.checkSession();
      lastResult.value = result;
      if (!result.valid) {
        await refreshStatus();
      }
      return result;
    } finally {
      checking.value = false;
    }
  }

  async function loadSnapshot(): Promise<CampusSnapshot> {
    loadingSnapshot.value = true;
    try {
      const data = await ipc.loadCampusSnapshot();
      snapshot.value = data;
      return data;
    } finally {
      loadingSnapshot.value = false;
    }
  }

  async function clear(): Promise<void> {
    await ipc.clearSession();
    snapshot.value = null;
    lastResult.value = null;
    await refreshStatus();
  }

  const capturing = ref(false);
  const captureTaskId = ref<string | null>(null);
  const captureDetail = ref("");
  const captureResult = ref<CaptureResult | null>(null);

  async function startCapture(timeoutSecs = 300): Promise<void> {
    const result = await ipc.startCapture(timeoutSecs);
    captureTaskId.value = result.task_id;
    capturing.value = true;
    captureResult.value = null;
    captureDetail.value = "代理已启动，等待微信登录…";
  }

  async function stopCapture(): Promise<void> {
    if (captureTaskId.value) {
      captureDetail.value = "正在停止，恢复系统设置中…";
      await ipc.cancelTask(captureTaskId.value);
    }
  }

  function applyCaptureTask(event: TaskEvent): void {
    if (event.kind !== "capture") return;
    captureTaskId.value = event.task_id;
    capturing.value = event.state === "running" || event.state === "cancelling";
    if (event.detail) {
      captureDetail.value = event.detail;
    }
  }

  function applyCaptureResult(result: CaptureResult): void {
    captureResult.value = result;
    captureDetail.value = result.detail;
    capturing.value = false;
    if (result.valid) {
      void refreshStatus()
        .then(() => loadSnapshot().catch(() => undefined))
        .catch(() => undefined);
    }
    void app.load().catch(() => undefined);
  }

  async function removeCaptureCa(): Promise<string> {
    const detail = await ipc.removeCaptureCa();
    await app.load().catch(() => undefined);
    return detail;
  }

  const migration = ref<MigrationReport | null>(null);
  function hydrateMigration(): void {
    migration.value = app.boot?.migration ?? null;
  }

  return {
    session,
    snapshot,
    lastResult,
    importing,
    checking,
    loadingSnapshot,
    migration,
    hydrate,
    refreshStatus,
    importSession,
    importLegacy,
    check,
    loadSnapshot,
    clear,
    capturing,
    captureTaskId,
    captureDetail,
    captureResult,
    startCapture,
    stopCapture,
    applyCaptureTask,
    applyCaptureResult,
    removeCaptureCa,
    hydrateMigration,
  };
});
