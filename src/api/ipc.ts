import { invoke } from "@tauri-apps/api/core";
import type {
  AiKeyStatus,
  AiModelsResult,
  AiPreviewInput,
  AiTestResult,
  ApiError,
  AppSettings,
  BootstrapInfo,
  CampusRecord,
  CampusSnapshot,
  CaptureResult,
  FillRequest,
  GeneratedContent,
  GrowthActivity,
  GrowthActivityInput,
  GrowthContext,
  GrowthPlan,
  GrowthPlanFillResult,
  GrowthScoreDetail,
  GrowthScoreRecord,
  GrowthUploadedImage,
  LogEvent,
  RecordUpdateInput,
  SessionCheckResult,
  SessionStatus,
  StartFillResult,
  StudioInputs,
  StudioView,
  TaskEvent,
  UpdateCheckResult,
} from "../types";

/** 把任意 invoke 拒绝值规范化为 ApiError。 */
export function toApiError(err: unknown): ApiError {
  if (typeof err === "object" && err !== null && "code" in err && "message" in err) {
    return err as ApiError;
  }
  if (err instanceof Error) {
    return { code: "INTERNAL", message: err.message, retryable: false };
  }
  return { code: "INTERNAL", message: String(err), retryable: false };
}

export function errorText(err: unknown): string {
  return toApiError(err).message;
}

export const ipc = {
  bootstrap: () => invoke<BootstrapInfo>("bootstrap"),

  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) =>
    invoke<AppSettings>("save_settings", { settings }),

  sessionStatus: () => invoke<SessionStatus>("session_status"),
  importSession: (raw: string) =>
    invoke<SessionCheckResult>("import_session", { raw }),
  clearSession: () => invoke<void>("clear_session"),
  checkSession: () => invoke<SessionCheckResult>("check_session"),
  loadCampusSnapshot: () => invoke<CampusSnapshot>("load_campus_snapshot"),
  importLegacySession: () => invoke<SessionCheckResult>("import_legacy_session"),
  startCapture: (timeoutSecs?: number) =>
    invoke<StartFillResult>("start_capture", { timeout_secs: timeoutSecs }),
  removeCaptureCa: () => invoke<string>("remove_capture_ca"),

  setAiKey: (key: string, remember: boolean) =>
    invoke<AiKeyStatus>("set_ai_key", { input: { key, remember } }),
  clearAiKey: () => invoke<AiKeyStatus>("clear_ai_key"),
  aiKeyStatus: () => invoke<AiKeyStatus>("ai_key_status_command"),
  testAiConnection: (aiKey?: string) =>
    invoke<AiTestResult>("test_ai_connection", { ai_key: aiKey }),
  listAiModels: (aiKey?: string) =>
    invoke<AiModelsResult>("list_ai_models", { ai_key: aiKey }),
  previewDraft: (input: AiPreviewInput) =>
    invoke<GeneratedContent>("preview_draft", { input }),
  aiConfigured: () => invoke<boolean>("ai_configured"),

  startFill: (request: FillRequest) =>
    invoke<StartFillResult>("start_fill", { request }),
  cancelTask: (taskId: string) =>
    invoke<boolean>("cancel_task", { task_id: taskId }),
  listTasks: () => invoke<TaskEvent[]>("list_tasks"),
  resolveFillPreview: (
    taskId: string,
    seq: number,
    approved: boolean,
    xwjl?: string,
    zjfs?: string,
  ) =>
    invoke<boolean>("resolve_fill_preview", {
      task_id: taskId,
      seq,
      approved,
      xwjl,
      zjfs,
    }),
  saveRecord: (input: RecordUpdateInput) =>
    invoke<void>("save_record", { input }),
  recordDetail: (recordId: string) =>
    invoke<CampusRecord>("record_detail", { record_id: recordId }),

  getLogs: (limit?: number) => invoke<LogEvent[]>("get_logs", { limit }),
  clearLogs: () => invoke<void>("clear_logs"),
  exportLogs: () => invoke<string>("export_logs"),

  updateCheck: () => invoke<UpdateCheckResult>("update_check"),
  updateInstall: () => invoke<UpdateCheckResult>("update_install"),
  updaterReady: () => invoke<boolean>("updater_ready"),

  // 工作台状态机（济南版）
  studioGet: () => invoke<StudioView>("studio_get"),
  studioSetInputs: (inputs: StudioInputs) =>
    invoke<StudioView>("studio_set_inputs", { inputs }),
  studioReseed: () => invoke<StudioView>("studio_reseed"),
  studioGenerate: () => invoke<void>("studio_generate"),
  studioCancelGenerate: () => invoke<boolean>("studio_cancel_generate"),
  studioRegenerate: (index: number, hint: string) =>
    invoke<void>("studio_regenerate", { index, hint }),
  studioRegenerateAttention: () =>
    invoke<void>("studio_regenerate_attention"),
  studioEdit: (index: number, xwjl: string, zjfs: string) =>
    invoke<StudioView>("studio_edit", { index, xwjl, zjfs }),
  studioToggleSkip: (index: number, skip: boolean) =>
    invoke<StudioView>("studio_toggle_skip", { index, skip }),
  studioSubmit: (interval?: number, retry?: number, indices?: number[]) =>
    invoke<void>("studio_submit_cmd", { interval, retry, indices }),
  studioCancelSubmit: () => invoke<boolean>("studio_cancel_submit"),
  studioRetryFailed: (interval?: number, retry?: number) =>
    invoke<void>("studio_retry_failed", { interval, retry }),
  studioNewRound: () => invoke<StudioView>("studio_new_round"),
  studioBackToConfig: () => invoke<StudioView>("studio_back_to_config"),
  setDemo: (enabled: boolean) => invoke<boolean>("set_demo", { enabled }),
  demoMode: () => invoke<boolean>("demo_mode"),

  // 养成教育线上模块
  growthContext: () => invoke<GrowthContext>("growth_context"),
  growthListPlans: () => invoke<GrowthPlan[]>("growth_list_plans"),
  growthCreatePlan: (content: string) =>
    invoke<void>("growth_create_plan", { content }),
  growthFillPlan: (draft?: string) =>
    invoke<GrowthPlanFillResult>("growth_fill_plan", { draft: draft ?? "" }),
  growthListActivities: () => invoke<GrowthActivity[]>("growth_list_activities"),
  growthCreateActivity: (input: GrowthActivityInput) =>
    invoke<void>("growth_create_activity", { input }),
  growthUploadActivityImage: (
    activityId: string,
    fileName: string,
    dataBase64: string,
  ) =>
    invoke<GrowthUploadedImage>("growth_upload_activity_image", {
      activity_id: activityId,
      file_name: fileName,
      data_base64: dataBase64,
    }),
  growthSubmitSelfEval: (score: string) =>
    invoke<void>("growth_submit_self_eval", { score }),
  growthListScores: () => invoke<GrowthScoreRecord[]>("growth_list_scores"),
  growthScoreDetail: (termId: string) =>
    invoke<GrowthScoreDetail>("growth_score_detail", { term_id: termId }),
};
