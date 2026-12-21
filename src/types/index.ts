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
  // 济南版工作台设置
  persona: string;
  extra_rules: string;
  creativity: number;
  batch_size: number;
  workers: number;
  sim_threshold: number;
  auto_goto_studio: boolean;
  reduce_motion: boolean;
  ai_preset: string;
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

export interface TermStat {
  category: string;
  count: number;
  dates: string[];
}

export interface CampusSnapshot {
  student: string;
  term: string;
  term_name: string;
  categories: string[];
  records: CampusRecord[];
  stats: TermStat[];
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
  /** 抓取校验通过时带回凭据原文，供连接页自动填入确认；其余为空。 */
  session: string;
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
  demo: boolean;
}

// ── 工作台（济南版状态机）──

export type StudioStage = "config" | "generating" | "review" | "submitting" | "done";

export interface StudioInputs {
  start: string;
  end: string;
  skip_weekend: boolean;
  override_existing: boolean;
  strategy: string;
  chosen: string[];
  manual_overrides: Record<string, string>;
  excluded: string[];
  reseed: number;
}

export interface StudioPlanItem {
  date: string;
  category: string;
  weekday: string;
  manual_category: boolean;
  overwrite: boolean;
}

export interface StudioEntry {
  index: number;
  date: string;
  category: string;
  xwjl: string;
  zjfs: string;
  source: string;
  similarity: number;
  notes: string[];
  skip: boolean;
  edited: boolean;
  status: string;
  error: string;
}

export interface StudioSummary {
  ok: number;
  fail: number;
  skip: number;
}

export interface StudioView {
  stage: StudioStage;
  demo: boolean;
  inputs: StudioInputs;
  validation_error: string | null;
  plan: StudioPlanItem[];
  entries: StudioEntry[];
  summary: StudioSummary | null;
  attention: number[];
  has_api_key: boolean;
  rewriting: number[];
}

export interface StudioEvent {
  type: string;
  stage: string | null;
  index: number | null;
  done: number | null;
  total: number | null;
  text: string | null;
  error: string | null;
  summary: StudioSummary | null;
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
    xwjl_min: 120,
    xwjl_max: 220,
    zjfs_min: 80,
    zjfs_max: 160,
    prompt_template: "",
    skip_weekend: true,
    force_override: false,
    confirm_each: true,
    exclude_dates: "",
    interval: 2,
    retry: 2,
    category_mode: "rotate-all",
    category_text: "",
    remember_ai_key: true,
    update_endpoint: "",
    persona: "",
    extra_rules: "",
    creativity: 0.5,
    batch_size: 4,
    workers: 2,
    sim_threshold: 0.34,
    auto_goto_studio: true,
    reduce_motion: false,
    ai_preset: "智谱 GLM",
  };
}
// ── 养成教育线上模块（制定计划 / 养成活动 / 学生自评 / 养成成绩）──

export interface GrowthPlan {
  id: string;
  term_name: string;
  created_at: string;
  score: string;
  content: string;
}

/** AI 填写计划的草稿；只回填输入框，不提交。 */
export interface GrowthPlanFillResult {
  content: string;
  source: "habits" | "habits_and_records" | string;
  habit_count: number;
  record_count: number;
  warnings: string[];
}

export interface GrowthActivity {
  id: string;
  term_name: string;
  count: string;
  score: string;
  flag: boolean;
}

export interface GrowthActivityInput {
  activity_id: string;
  content_html: string;
  images: string[];
}

export interface GrowthUploadedImage {
  url: string;
  name: string;
}

export interface GrowthScoreRecord {
  id: string;
  term_id: string;
  term_name: string;
  score: string;
}

export interface GrowthScoreItem {
  code: string;
  name: string;
  score: string;
}

export interface GrowthScoreDetail {
  term_id: string;
  items: GrowthScoreItem[];
  total: string;
}

/** 写入目标学期；is_current=false 表示服务端未标记当前学期，后端会拒绝写入。 */
export interface GrowthContext {
  term_id: string;
  term_name: string;
  is_current: boolean;
}
