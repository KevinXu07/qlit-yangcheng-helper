pub mod client;
pub mod growth;
pub mod session;

use crate::campus::client::YangchengClient;
use crate::dto::{CampusRecord, CampusSnapshot};
use crate::error::AppResult;

/// 用 student JSESSIONID 走完整鉴权链，并加载学生/学期/类别。
pub async fn authenticate(student_session: &str) -> AppResult<YangchengClient> {
    let mut client = YangchengClient::new(student_session)?;
    client.auth().await?;
    client.load_student().await?;
    client.load_terms().await?;
    client.load_categories().await?;
    Ok(client)
}

/// 只走鉴权链并加载学期列表（养成教育线上模块写入类接口需要当前学期）。
/// 不拉学生/类别/记录，减少手动操作的请求数。
pub async fn authenticate_basic(student_session: &str) -> AppResult<YangchengClient> {
    let mut client = YangchengClient::new(student_session)?;
    client.auth().await?;
    client.load_terms().await?;
    Ok(client)
}

/// 鉴权后加载完整快照（含已填记录）。
pub async fn load_snapshot(student_session: &str) -> AppResult<(YangchengClient, CampusSnapshot)> {
    let client = authenticate(student_session).await?;
    let records: Vec<CampusRecord> = client.get_records().await?;
    let pairs: Vec<(String, String)> = records
        .iter()
        .map(|r| (r.category.clone(), r.rq.clone()))
        .collect();
    let stats = crate::studio::engine::summarize_term(&client.categories, &pairs)
        .into_iter()
        .map(|s| crate::dto::TermStatDto {
            category: s.category,
            count: s.count,
            dates: s.dates,
        })
        .collect();
    let snapshot = CampusSnapshot {
        student: client.student_name(),
        term: client.xn_name.clone(),
        term_name: client.xn_name.clone(),
        categories: client.categories.clone(),
        records,
        stats,
    };
    Ok((client, snapshot))
}
