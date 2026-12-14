// 与 Rust DTO 对齐的类型契约。字段保持 snake_case，避免双重命名转换。

export type ThemeMode = "light" | "dark" | "system";

export interface AppSettings {
  theme_mode: ThemeMode;
  ai_base: string;
  ai_model: string;
  ai_style: string;
  xwjl_min: number;
  xwjl_max: number;
  zjfs_min: number;
  zjfs_max: number;
  prompt_template: string;
  skip_weekend: boolean;
  force_override: boolean;
  confirm_each: boolean;
  exclude_dates: string;
  interval: number;
  retry: number;
  category_mode: "rotate-all" | "fixed" | "rotate-subset";
  category_text: string;
  remember_ai_key: boolean;
  update_endpoint: string;
}

export interface SessionStatus {
  stored: boolean;
  masked: string | null;
  persisted: boolean;
  backend: string;
}

export interface AiKeyStatus {
  stored: boolean;
  masked: string | null;
  persisted: boolean;
  backend: string;
}

export interface SessionCheckResult {
  valid: boolean;
  detail: string;
  persisted: boolean;
}

export interface CampusRecord {
  id: string;
  rq: string;
  category: string;
  xwjl: string;
  zjfs: string;
}

export interface CampusSnapshot {
  student: string;
  term: string;
  categories: string[];
  records: CampusRecord[];
}

export interface MigrationReport {
  checked: boolean;
  legacy_session_present: boolean;
  legacy_ai_key_present: boolean;
  dpapi_present: boolean;
  settings_merged: string[];
  notes: string[];
}

export interface BlockedFeatureStatus {
  feature: string;
  blocked: boolean;
  reason: string;
  alternatives: string[];
  ca_installed: boolean;
}

export interface CaptureResult {
  captured: boolean;
  valid: boolean;
  detail: string;
  persisted: boolean;
}

export interface BootstrapInfo {
  version: string;
  os: string;
  arch: string;
  secure_store: string;
  data_dir: string;
  log_dir: string;
  settings: AppSettings;
  session: SessionStatus;
  ai_key: AiKeyStatus;
  migration: MigrationReport;
  auth_capture: BlockedFeatureStatus;
}

export type TaskKind =
  | "fill"
  | "capture"
  | "check-session"
  | "test-ai"
  | "list-models"
  | "preview-ai"
  | "session-info";

export type TaskState = "running" | "cancelling" | "cancelled" | "done" | "error";

export interface TaskEvent {
  task_id: string;
  kind: TaskKind;
  state: TaskState;
  done: number;
  total: number;
  detail: string;
}

export interface LogEvent {
  ts: string;
  level: "TRACE" | "DEBUG" | "INFO" | "WARN" | "ERROR";
  message: string;
  target: string;
}

export interface FillPreviewEvent {
  task_id: string;
  seq: number;
  rq: string;
  category: string;
  xwjl: string;
  zjfs: string;
  source: "ai" | "material";
}

export interface DateMaterial {
  date: string;
  notes: string;
  reflection: string;
  category: string;
}

export interface FillOptions {
  start: string;
  end: string;
  category_mode: "rotate-all" | "fixed" | "rotate-subset";
  fixed_category: string;
  categories: string[];
  skip_weekend: boolean;
  force_override: boolean;
  confirm_each: boolean;
  exclude_dates: string[];
  submit_interval: number;
  retry: number;
  notes: string;
  reflections: string;
  per_date: DateMaterial[];
  ai_key: string;
}

export interface FillRequest {
  options: FillOptions;
}

export interface StartFillResult {
  task_id: string;
  total: number;
}

export interface FillDayResult {
  rq: string;
  category: string;
  status: "ok" | "fail" | "skip";
  action: string;
  message: string;
}

export interface FillSummary {
  ok: number;
  fail: number;
  skip: number;
  total: number;
  cancelled: boolean;
  days: FillDayResult[];
}

export interface GeneratedContent {
  xwjl: string;
  zjfs: string;
  source: "ai" | "material";
  warnings: string[];
}

export interface AiTestResult {
  connected: boolean;
  detail: string;
}

export interface AiModelsResult {
  models: string[];
  detail: string;
}

export interface AiPreviewInput {
  category: string;
  rq: string;
  material: string;
  reflection: string;
  ai_key: string;
}

export interface RecordUpdateInput {
  record_id: string;
  rq: string;
  category: string;
  xwjl: string;
  zjfs: string;
}

export interface UpdateCheckResult {
  status: "not_configured" | "up_to_date" | "available" | "installed";
  current_version: string;
  version: string | null;
  notes: string | null;
  date: string | null;
  message: string;
}

export interface UpdateProgressEvent {
  downloaded: number;
  total: number | null;
  phase: "downloading" | "installing" | "done";
}

export interface ApiError {
  code: string;
  message: string;
  retryable: boolean;
  detail?: string;
}

export function defaultSettings(): AppSettings {
  return {
    theme_mode: "system",
    ai_base: "",
    ai_model: "",
    ai_style: "正式",
    xwjl_min: 150,
    xwjl_max: 250,
    zjfs_min: 120,
    zjfs_max: 200,
    prompt_template: "",
    skip_weekend: false,
    force_override: false,
    confirm_each: true,
    exclude_dates: "",
    interval: 1,
    retry: 1,
    category_mode: "rotate-all",
    category_text: "",
    remember_ai_key: true,
    update_endpoint: "",
  };
}
