//! 养成教育线上模块命令：制定计划 / 养成活动 / 学生自评 / 养成成绩。
//!
//! 薄命令层：鉴权、错误归类与会话清理在这里统一处理，业务逻辑在
//! `campus::client` 与 `campus::growth`。所有接口只使用本人校园账号会话。

use std::sync::atomic::Ordering;

use tauri::State;
use tokio_util::sync::CancellationToken;

use crate::ai::plan::{fill_result, generate_plan_draft, hydrate_record_details, PlanPromptInput};
use crate::campus::{self, client::YangchengClient};
use crate::dto::{
    AiConfig, GrowthActivity, GrowthActivityInput, GrowthContext, GrowthPlan, GrowthPlanFillResult,
    GrowthScoreDetail, GrowthScoreRecord, GrowthUploadedImage,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::AppState;

const DEMO_BLOCKED_MESSAGE: &str =
    "示例模式不连接校园平台，请先退出示例模式并连接本人校园账号后再使用养成教育功能。";

/// 示例模式不允许访问/提交校园线上模块（避免演示数据看起来像真实提交）。
fn demo_blocked(state: &AppState) -> Option<AppError> {
    if state.demo.load(Ordering::Relaxed) {
        Some(AppError::new(ErrorCode::Blocked, DEMO_BLOCKED_MESSAGE))
    } else {
        None
    }
}

/// 只有真正的 AUTH_EXPIRED（SSO/JWT 失败、HTTP 401/403）才清会话。
/// 不按文案关键词改判：业务拒绝如“自评时间已过期”“填报已过期”不是登录失效，
/// 误判会删掉用户保存的凭据。每个命令都先走 authenticate_basic，会话真失效会在那一步报出。
fn normalize_error(state: &AppState, err: AppError) -> AppError {
    state.auth.clear_if_expired(&err);
    err
}

async fn growth_client(state: &AppState) -> AppResult<YangchengClient> {
    if let Some(err) = demo_blocked(state) {
        return Err(err);
    }
    let session = state.auth.session()?;
    match campus::authenticate_basic(&session).await {
        Ok(client) => Ok(client),
        Err(err) => Err(normalize_error(state, err)),
    }
}

/// 写入（计划/活动/自评）前要求服务端明确标记了当前学期：
/// 未标记时 load_terms 会退回列表第一项，读数据可以，但写入可能落到错误学期且不可撤销。
fn ensure_current_term(client: &YangchengClient) -> AppResult<()> {
    if client.xn_is_current {
        Ok(())
    } else {
        Err(AppError::campus(format!(
            "校园平台未标记当前学期（最近学期为「{}」），为避免提交到错误学期，暂不允许提交",
            client.xn_name
        )))
    }
}

/// 养成页显示的“提交目标学期”：与写入时实际使用的学期同源（同一次 load_terms）。
#[tauri::command]
pub async fn growth_context(state: State<'_, AppState>) -> AppResult<GrowthContext> {
    let state = state.inner();
    let client = growth_client(state).await?;
    Ok(GrowthContext {
        term_id: client.xn.clone(),
        term_name: client.xn_name.clone(),
        is_current: client.xn_is_current,
    })
}

#[tauri::command]
pub async fn growth_list_plans(state: State<'_, AppState>) -> AppResult<Vec<GrowthPlan>> {
    let state = state.inner();
    let client = growth_client(state).await?;
    let plans = client
        .growth_plans()
        .await
        .map_err(|err| normalize_error(state, err))?;
    tracing::info!(target: "growth", "已加载计划记录 {} 条", plans.len());
    Ok(plans)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn growth_create_plan(state: State<'_, AppState>, content: String) -> AppResult<()> {
    let state = state.inner();
    let client = growth_client(state).await?;
    ensure_current_term(&client)?;
    client
        .growth_create_plan(&content)
        .await
        .map_err(|err| normalize_error(state, err))?;
    tracing::info!(target: "growth", "制定计划已提交");
    Ok(())
}

/// 根据当前学期自选好习惯与已填行为记录生成计划草稿，不提交。
#[tauri::command(rename_all = "snake_case")]
pub async fn growth_fill_plan(
    state: State<'_, AppState>,
    draft: Option<String>,
) -> AppResult<GrowthPlanFillResult> {
    let state = state.inner();
    if let Some(err) = demo_blocked(state) {
        return Err(err);
    }
    let settings = state.settings_snapshot();
    let key = state.vault.ai_key().unwrap_or_default();
    let ai = AiConfig::from_settings(&settings, &key);
    if !ai.enabled() {
        return Err(AppError::ai(
            ErrorCode::AiNotConfigured,
            "请先在设置中配置 AI 接口、模型和 Key",
        ));
    }
    ai.validate()?;

    let session = state.auth.session()?;
    let client = match campus::authenticate(&session).await {
        Ok(client) => client,
        Err(err) => return Err(normalize_error(state, err)),
    };
    if client
        .categories
        .iter()
        .all(|habit| habit.trim().is_empty())
    {
        return Err(AppError::ai(
            ErrorCode::AiNoMaterial,
            "未获取到自选好习惯，无法填写计划",
        ));
    }

    let mut records = client
        .get_records()
        .await
        .map_err(|err| normalize_error(state, err))?;
    let mut warnings = hydrate_record_details(&client, &mut records).await;
    let habits = client.categories.clone();
    let record_count = records.len();
    let draft_text = draft.unwrap_or_default();
    let token = CancellationToken::new();
    let (content, gen_warnings) = generate_plan_draft(
        &ai,
        PlanPromptInput {
            term_name: &client.xn_name,
            habits: &habits,
            records: &records,
            total_records: record_count,
            style: &ai.style,
            draft: &draft_text,
        },
        &token,
    )
    .await?;
    warnings.extend(gen_warnings);
    tracing::info!(
        target: "growth",
        "计划草稿已生成（好习惯 {} 项，行为记录 {} 条）",
        habits.len(),
        record_count
    );
    Ok(fill_result(content, &habits, record_count, warnings))
}

#[tauri::command]
pub async fn growth_list_activities(state: State<'_, AppState>) -> AppResult<Vec<GrowthActivity>> {
    let state = state.inner();
    let client = growth_client(state).await?;
    let items = client
        .growth_activities()
        .await
        .map_err(|err| normalize_error(state, err))?;
    tracing::info!(target: "growth", "已加载活动记录 {} 条", items.len());
    Ok(items)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn growth_create_activity(
    state: State<'_, AppState>,
    input: GrowthActivityInput,
) -> AppResult<()> {
    let state = state.inner();
    let client = growth_client(state).await?;
    ensure_current_term(&client)?;
    client
        .growth_create_activity(&input)
        .await
        .map_err(|err| normalize_error(state, err))?;
    tracing::info!(target: "growth", "养成活动已提交");
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn growth_upload_activity_image(
    state: State<'_, AppState>,
    activity_id: String,
    file_name: String,
    data_base64: String,
) -> AppResult<GrowthUploadedImage> {
    let state = state.inner();
    let client = growth_client(state).await?;
    ensure_current_term(&client)?;
    let uploaded = client
        .growth_upload_activity_image(&activity_id, &file_name, &data_base64)
        .await
        .map_err(|err| normalize_error(state, err))?;
    tracing::info!(target: "growth", "活动图片已上传");
    Ok(uploaded)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn growth_submit_self_eval(state: State<'_, AppState>, score: String) -> AppResult<()> {
    let state = state.inner();
    let client = growth_client(state).await?;
    ensure_current_term(&client)?;
    client
        .growth_submit_self_eval(&score)
        .await
        .map_err(|err| normalize_error(state, err))?;
    tracing::info!(target: "growth", "学生自评成绩已提交");
    Ok(())
}

#[tauri::command]
pub async fn growth_list_scores(state: State<'_, AppState>) -> AppResult<Vec<GrowthScoreRecord>> {
    let state = state.inner();
    let client = growth_client(state).await?;
    let records = client
        .growth_score_records()
        .await
        .map_err(|err| normalize_error(state, err))?;
    tracing::info!(target: "growth", "已加载养成成绩 {} 条", records.len());
    Ok(records)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn growth_score_detail(
    state: State<'_, AppState>,
    term_id: String,
) -> AppResult<GrowthScoreDetail> {
    let state = state.inner();
    let client = growth_client(state).await?;
    let detail = client
        .growth_score_detail(&term_id)
        .await
        .map_err(|err| normalize_error(state, err))?;
    tracing::info!(
        target: "growth",
        "已加载养成成绩明细：{} 项，合计 {}",
        detail.items.len(),
        detail.total
    );
    Ok(detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_require_server_flagged_current_term() {
        let mut client = YangchengClient::new("unit-test-session").unwrap();
        client.xn = "2026-1".into();
        client.xn_name = "2025-2026学年第二学期".into();
        client.xn_is_current = false;
        let err = ensure_current_term(&client).unwrap_err();
        assert_eq!(err.code, ErrorCode::CampusRejected);
        assert!(err.message.contains("2025-2026学年第二学期"));
        client.xn_is_current = true;
        assert!(ensure_current_term(&client).is_ok());
    }
}
