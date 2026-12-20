//! 养成教育线上模块命令：制定计划 / 养成活动 / 学生自评 / 养成成绩。
//!
//! 薄命令层：鉴权、错误归类与会话清理在这里统一处理，业务逻辑在
//! `campus::client` 与 `campus::growth`。所有接口只使用本人校园账号会话。

use std::sync::atomic::Ordering;

use tauri::State;

use crate::campus::{self, client::YangchengClient};
use crate::dto::{
    GrowthActivity, GrowthActivityInput, GrowthPlan, GrowthScoreDetail, GrowthScoreRecord,
    GrowthUploadedImage,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::AppState;
use crate::studio::service::is_auth_error;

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

/// 服务端以业务失败文案返回“登录/鉴权过期”时归为 AUTH_EXPIRED，便于前端提示重连。
pub fn classify_growth_error(err: AppError) -> AppError {
    if err.code == ErrorCode::CampusRejected && is_auth_error(&err.message) {
        AppError::auth_expired().with_detail(err.message)
    } else {
        err
    }
}

fn normalize_error(state: &AppState, err: AppError) -> AppError {
    let mapped = classify_growth_error(err);
    state.auth.clear_if_expired(&mapped);
    mapped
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
    client
        .growth_create_plan(&content)
        .await
        .map_err(|err| normalize_error(state, err))?;
    tracing::info!(target: "growth", "制定计划已保存");
    Ok(())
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
    client
        .growth_create_activity(&input)
        .await
        .map_err(|err| normalize_error(state, err))?;
    tracing::info!(target: "growth", "养成活动已保存");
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
    client
        .growth_submit_self_eval(&score)
        .await
        .map_err(|err| normalize_error(state, err))?;
    tracing::info!(target: "growth", "学生自评成绩已保存");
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
    fn business_auth_failure_maps_to_auth_expired() {
        let err = AppError::campus("保存计划失败：登录已过期");
        let mapped = classify_growth_error(err);
        assert_eq!(mapped.code, ErrorCode::AuthExpired);
    }

    #[test]
    fn non_auth_rejections_keep_original_code() {
        let err = AppError::campus("保存自评成绩失败：该学期已提交");
        assert_eq!(classify_growth_error(err).code, ErrorCode::CampusRejected);
        let err = AppError::validation("score", "自评成绩请输入 0–100 之间的数值");
        assert_eq!(classify_growth_error(err).code, ErrorCode::Validation);
    }
}
