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
  /** 示例模式（运行时开关）；true 时胶囊显示「示例模式」。 */
  const demo = ref(false);
  /** 最近一次探活结论：true 有效 / false 明确过期 / null 未知（网络等）。 */
  const sessionValid = ref<boolean | null>(null);

  function applyCheckResult(result: SessionCheckResult): void {
    lastResult.value = result;
    if (result.valid) {
      sessionValid.value = true;
    } else if (result.detail.startsWith("已过期")) {
      sessionValid.value = false;
    } else {
      sessionValid.value = null;
    }
  }

  function applyStatus(status: SessionStatus): void {
    session.value = status;
    app.updateSession(status);
  }

  function hydrate(): void {
    if (app.boot) {
      session.value = app.boot.session;
      demo.value = app.boot.demo;
    }
  }

  async function refreshStatus(): Promise<void> {
    applyStatus(await ipc.sessionStatus());
  }

  async function importSession(raw: string): Promise<SessionCheckResult> {
    importing.value = true;
    try {
      const result = await ipc.importSession(raw);
      applyCheckResult(result);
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
      applyCheckResult(result);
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
      applyCheckResult(result);
      if (!result.valid) {
        await refreshStatus();
      }
      return result;
    } finally {
      checking.value = false;
    }
  }

  /**
   * 会话监控用静默探活：网络错误或未连接时返回 null，不打扰界面。
   * 明确过期时由后端清凭据，这里同步刷新状态并标记 sessionValid=false。
   */
  async function checkSilent(): Promise<SessionCheckResult | null> {
    if (demo.value || !session.value.stored) return null;
    try {
      return await check();
    } catch {
      return null;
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
    sessionValid.value = null;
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
      sessionValid.value = true;
      // 同步乐观置为已存储：页面守卫（工作台/总览）读 session.stored 判断连接状态，
      // 若等 refreshStatus() 的 IPC 返回期间切页，会误判未连接并被弹回连接页。
      const secret = result.session ?? "";
      session.value = {
        stored: true,
        masked:
          secret.length > 12
            ? `${secret.slice(0, 4)}…${secret.slice(-4)}`
            : secret
              ? `已存储（${secret.length} 字符）`
              : session.value.masked,
        persisted: result.persisted,
        backend: session.value.backend || app.boot?.secure_store || "",
      };
      app.updateSession(session.value);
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
    demo,
    sessionValid,
    migration,
    hydrate,
    refreshStatus,
    importSession,
    importLegacy,
    check,
    checkSilent,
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
