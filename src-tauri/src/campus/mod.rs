pub mod client;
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

/// 鉴权后加载完整快照（含已填记录）。
pub async fn load_snapshot(student_session: &str) -> AppResult<(YangchengClient, CampusSnapshot)> {
    let client = authenticate(student_session).await?;
    let records: Vec<CampusRecord> = client.get_records().await?;
    let snapshot = CampusSnapshot {
        student: client.student_name(),
        term: client.xn_name.clone(),
        categories: client.categories.clone(),
        records,
    };
    Ok((client, snapshot))
}
