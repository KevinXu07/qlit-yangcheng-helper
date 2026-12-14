//! 使用 mock HTTP 服务的集成测试：不依赖真实学校账号与外部网络。
//!
//! 覆盖：鉴权链、学期/类别/记录解析、提交与重复提交识别、AI 协议解析与取消。

use std::time::Duration;

use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use qlit_yangcheng_helper_lib::ai::client::{list_models, post_ai_completion};
use qlit_yangcheng_helper_lib::ai::generate::{generate_draft, DraftInput, DraftLimits};
use qlit_yangcheng_helper_lib::campus::client::{looks_like_duplicate, YangchengClient};
use qlit_yangcheng_helper_lib::campus::session::classify_session_response;
use qlit_yangcheng_helper_lib::dto::AiConfig;

const SSO_PAGE: &str = r#"<html><script>localStorage.setItem("Authorization", "eyJshort.token.value");</script></html>"#;

async fn mount_auth(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/student/mobile/sso_pt_yangchengjy/index.jsp"))
        .respond_with(ResponseTemplate::new(200).set_body_string(SSO_PAGE))
        .mount(server)
        .await;

    Mock::given(method("GET"))
        .and(path("/yangchengjiaoyu/RemoteAnswer.do"))
        .and(query_param("lk", "15461423"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("set-cookie", "JSESSIONID=ycj-session.tomcat1; Path=/")
                .set_body_string(r#"{"success":true,"message":"eyJlong.token.value"}"#),
        )
        .mount(server)
        .await;

    Mock::given(method("GET"))
        .and(path("/yangchengjiaoyu/SSOServerHelper.do"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"success":true,"message":"Bearer access-token"}"#),
        )
        .mount(server)
        .await;
}

async fn mount_catalog(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/yangchengjiaoyu/RemoteAnswer.do"))
        .and(query_param("lk", "73289327"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"success":true,"message":"{\"XM\":\"张三\",\"XH\":\"20240001\"}"}"#,
        ))
        .mount(server)
        .await;

    Mock::given(method("POST"))
        .and(path("/yangchengjiaoyu/RemoteAnswer.do"))
        .and(query_param("lk", "36335074"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"success":true,"message":"[{\"ID\":\"2025-2026-2\",\"NAME\":\"2025-2026 学年第二学期\",\"ISDQ\":\"T\"}]"}"#,
        ))
        .mount(server)
        .await;

    Mock::given(method("POST"))
        .and(path("/yangchengjiaoyu/RemoteAnswer.do"))
        .and(query_param("lk", "07605502"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"success":true,"message":"[\"爱党爱国\",\"勤奋学习\"]"}"#),
        )
        .mount(server)
        .await;

    Mock::given(method("POST"))
        .and(path("/yangchengjiaoyu/RemoteAnswer.do"))
        .and(query_param("lk", "99877259"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"success":true,"message":"[{\"ID\":\"r1\",\"RQ\":\"2026-06-01 00:00:00\",\"HXG\":\"爱党爱国\",\"XWJL\":\"旧记录\",\"ZJFS\":\"旧反思\"}]"}"#,
        ))
        .mount(server)
        .await;
}

#[tokio::test]
async fn auth_chain_and_catalog_parsing() {
    let server = MockServer::start().await;
    mount_auth(&server).await;
    mount_catalog(&server).await;

    let mut client = YangchengClient::with_base("student-session", &server.uri()).unwrap();
    client.auth().await.unwrap();
    client.load_student().await.unwrap();
    client.load_terms().await.unwrap();
    client.load_categories().await.unwrap();

    assert_eq!(client.student_name(), "张三");
    assert_eq!(client.xn, "2025-2026-2");
    assert_eq!(client.categories, vec!["爱党爱国", "勤奋学习"]);

    let records = client.get_records().await.unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].rq, "2026-06-01");
    assert_eq!(records[0].id, "r1");
}

#[tokio::test]
async fn expired_sso_page_is_reported_as_auth_expired() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/student/mobile/sso_pt_yangchengjy/index.jsp"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>登录</html>"))
        .mount(&server)
        .await;

    let mut client = YangchengClient::with_base("expired", &server.uri()).unwrap();
    let err = client.auth().await.unwrap_err();
    assert_eq!(
        err.code,
        qlit_yangcheng_helper_lib::error::ErrorCode::AuthExpired
    );
}

#[tokio::test]
async fn submit_success_and_business_rejection() {
    let server = MockServer::start().await;
    mount_auth(&server).await;
    mount_catalog(&server).await;

    Mock::given(method("POST"))
        .and(path("/yangchengjiaoyu/RemoteAnswer.do"))
        .and(query_param("lk", "01321027"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"success":true}"#))
        .mount(&server)
        .await;

    let mut client = YangchengClient::with_base("student-session", &server.uri()).unwrap();
    client.auth().await.unwrap();
    client.load_terms().await.unwrap();

    let (ok, reason) = client
        .submit("2026-06-02", "勤奋学习", "在图书馆自习", "复习效率更高")
        .await
        .unwrap();
    assert!(ok);
    assert!(reason.is_empty());

    // 重复提交识别（纯函数）
    assert!(looks_like_duplicate("当天已填写，请勿重复提交"));
    assert!(!looks_like_duplicate("服务器繁忙"));
}

#[tokio::test]
async fn duplicate_submission_is_identifiable_from_message() {
    let server = MockServer::start().await;
    mount_auth(&server).await;
    mount_catalog(&server).await;

    Mock::given(method("POST"))
        .and(path("/yangchengjiaoyu/RemoteAnswer.do"))
        .and(query_param("lk", "01321027"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"success":false,"message":"当天已填写"}"#),
        )
        .mount(&server)
        .await;

    let mut client = YangchengClient::with_base("student-session", &server.uri()).unwrap();
    client.auth().await.unwrap();
    client.load_terms().await.unwrap();
    let (ok, reason) = client
        .submit("2026-06-02", "勤奋学习", "素材", "反思")
        .await
        .unwrap();
    assert!(!ok);
    assert!(looks_like_duplicate(&reason));
}

#[tokio::test]
async fn session_classifier_keeps_legacy_edge_cases() {
    assert!(classify_session_response(200, "", "", SSO_PAGE).0);
    assert!(!classify_session_response(200, "", "", "call 110").0);
    assert!(!classify_session_response(302, "https://x/login", "", "").0);
}

fn ai_config(base: String) -> AiConfig {
    AiConfig {
        base,
        key: "sk-test-key".into(),
        model: "test-model".into(),
        style: "正式".into(),
        xwjl_min: 10,
        xwjl_max: 200,
        zjfs_min: 10,
        zjfs_max: 200,
        prompt_template: String::new(),
    }
}

#[tokio::test]
async fn ai_chat_completion_is_parsed_into_draft() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"choices":[{"message":{"content":"{\"XWJL\":\"今天在图书馆自习三小时。\",\"ZJFS\":\"复习效率比上周更高。\"}"}}]}"#,
        ))
        .mount(&server)
        .await;

    let ai = ai_config(format!("{}/v1", server.uri()));
    let token = CancellationToken::new();
    let draft = generate_draft(
        Some(&ai),
        DraftInput {
            category: "勤奋学习",
            rq: "2026-06-03",
            material: "在图书馆自习三小时",
            reflection: "复习效率比上周更高",
        },
        DraftLimits::default(),
        &token,
    )
    .await
    .unwrap();

    assert_eq!(draft.source, "ai");
    assert!(draft.xwjl.contains("图书馆"));
    assert!(draft.zjfs.contains("效率"));
}

#[tokio::test]
async fn ai_responses_api_fallback_works() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"output":[{"type":"message","content":[{"type":"output_text","text":"{\"XWJL\":\"参加了主题党日活动。\",\"ZJFS\":\"对党史有了更深理解。\"}"}]}]}"#,
        ))
        .mount(&server)
        .await;

    let ai = ai_config(format!("{}/v1", server.uri()));
    let messages = vec![serde_json::json!({"role": "user", "content": "ping"})];
    let token = CancellationToken::new();
    let response = post_ai_completion(&ai, &messages, 20, None, &token)
        .await
        .unwrap();
    assert_eq!(response.protocol.label(), "Responses API");
}

#[tokio::test]
async fn ai_request_can_be_cancelled() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(3))
                .set_body_string(r#"{"choices":[{"message":{"content":"ok"}}]}"#),
        )
        .mount(&server)
        .await;

    let ai = ai_config(format!("{}/v1", server.uri()));
    let messages = vec![serde_json::json!({"role": "user", "content": "ping"})];
    let token = CancellationToken::new();
    let clone = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        clone.cancel();
    });

    let started = std::time::Instant::now();
    let err = post_ai_completion(&ai, &messages, 30, None, &token)
        .await
        .unwrap_err();
    assert_eq!(
        err.code,
        qlit_yangcheng_helper_lib::error::ErrorCode::Cancelled
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn models_endpoint_is_sorted_and_deduplicated() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"data":[{"id":"m2"},{"id":"m1"},{"id":"m2"}]}"#),
        )
        .mount(&server)
        .await;

    let ai = ai_config(format!("{}/v1", server.uri()));
    let token = CancellationToken::new();
    let models = list_models(&ai, &token).await.unwrap();
    assert_eq!(models, vec!["m1", "m2"]);
}

#[tokio::test]
async fn ai_timeout_is_classified() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(5))
                .set_body_string(r#"{"choices":[]}"#),
        )
        .mount(&server)
        .await;

    let ai = ai_config(format!("{}/v1", server.uri()));
    let messages = vec![serde_json::json!({"role": "user", "content": "ping"})];
    let token = CancellationToken::new();
    let err = post_ai_completion(&ai, &messages, 1, None, &token)
        .await
        .unwrap_err();
    assert_eq!(
        err.code,
        qlit_yangcheng_helper_lib::error::ErrorCode::Timeout
    );
    assert!(err.is_retryable());
}

#[tokio::test]
async fn oversized_ai_body_is_rejected() {
    let server = MockServer::start().await;
    let huge = "x".repeat(2_500_000);
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_string(huge))
        .mount(&server)
        .await;

    let ai = ai_config(format!("{}/v1", server.uri()));
    let messages = vec![serde_json::json!({"role": "user", "content": "ping"})];
    let token = CancellationToken::new();
    let err = post_ai_completion(&ai, &messages, 20, None, &token)
        .await
        .unwrap_err();
    assert_eq!(
        err.code,
        qlit_yangcheng_helper_lib::error::ErrorCode::AiUpstream
    );
    assert!(err.message.contains("响应过大"), "实际：{}", err.message);
}
