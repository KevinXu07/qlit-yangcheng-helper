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
use qlit_yangcheng_helper_lib::dto::{AiConfig, GrowthActivityInput};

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
    assert!(client.xn_is_current);
    assert_eq!(client.categories, vec!["爱党爱国", "勤奋学习"]);

    let records = client.get_records().await.unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].rq, "2026-06-01");
    assert_eq!(records[0].id, "r1");
}

#[tokio::test]
async fn unflagged_term_falls_back_but_is_not_current() {
    let server = MockServer::start().await;
    // 先挂且优先级更高：覆盖 mount_auth 里带 ISDQ=T 的学期列表。
    Mock::given(method("POST"))
        .and(path("/yangchengjiaoyu/RemoteAnswer.do"))
        .and(query_param("lk", "36335074"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"success":true,"message":"[{\"ID\":\"2025-2026-1\",\"NAME\":\"2025-2026 学年第一学期\",\"ISDQ\":\"F\"},{\"ID\":\"2024-2025-2\",\"NAME\":\"2024-2025 学年第二学期\"}]"}"#,
        ))
        .with_priority(1)
        .mount(&server)
        .await;
    mount_auth(&server).await;

    let mut client = YangchengClient::with_base("student-session", &server.uri()).unwrap();
    client.auth().await.unwrap();
    client.load_terms().await.unwrap();
    // 读数据仍退回第一项，但必须标明不是服务端认定的当前学期（写入据此拦截）。
    assert_eq!(client.xn, "2025-2026-1");
    assert!(!client.xn_is_current);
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

#[tokio::test]
async fn growth_modules_request_shapes_and_parsing() {
    let server = MockServer::start().await;
    mount_auth(&server).await;
    mount_catalog(&server).await;

    let mounts: Vec<(&str, &str)> = vec![
        (
            "65160245",
            r#"{"success":true,"message":"[{\"ID\":\"p1\",\"XNXQ\":\"2025-2026 学年第二学期\",\"CREATETIME\":\"2026-06-01 10:00:00\",\"SCORE\":\"4.50\",\"CONTENT\":\"每天早起\"}]"}"#,
        ),
        ("08667586", r#"{"success":true}"#),
        (
            "90538554",
            r#"{"success":true,"message":"[{\"ID\":\"a1\",\"XNXQ\":\"2025-2026 学年第二学期\",\"NUM\":2,\"SCORE\":\"8.00\",\"FLAG\":1}]"}"#,
        ),
        ("01737731", r#"{"success":true}"#),
        ("79654066", r#"{"success":true}"#),
        (
            "55672714",
            r#"{"success":true,"message":"[{\"ID\":\"s1\",\"XNXQID\":\"term-1\",\"STUID\":\"stu\",\"XNXQ\":\"2025-2026 学年第二学期\",\"SCORE\":\"67.62\"}]"}"#,
        ),
        (
            "03520278",
            r#"{"success":true,"message":"[{\"XH\":\"1\",\"NAME\":\"自觉选择\",\"SCORE\":\"10.00\"},{\"XH\":\"2\",\"NAME\":\"制定计划\",\"SCORE\":\"5.50\"}]"}"#,
        ),
    ];
    for (lk, body) in mounts {
        Mock::given(method("POST"))
            .and(path("/yangchengjiaoyu/RemoteAnswer.do"))
            .and(query_param("lk", lk))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
    }
    Mock::given(method("POST"))
        .and(path("/yangchengjiaoyu/uploadHuoDongImg"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"success":true,"message":"/files/2026/photo.png"}"#),
        )
        .mount(&server)
        .await;

    let mut client = YangchengClient::with_base("student-session", &server.uri()).unwrap();
    client.auth().await.unwrap();
    client.load_student().await.unwrap();
    client.load_terms().await.unwrap();
    client.load_categories().await.unwrap();

    let plans = client.growth_plans().await.unwrap();
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].term_name, "2025-2026 学年第二学期");
    assert_eq!(plans[0].score, "4.50");
    assert_eq!(plans[0].content, "每天早起");

    client.growth_create_plan("  每天早起  ").await.unwrap();

    let activities = client.growth_activities().await.unwrap();
    assert_eq!(activities.len(), 1);
    assert_eq!(activities[0].count, "2");
    assert_eq!(activities[0].score, "8.00");
    assert!(activities[0].flag);

    client
        .growth_create_activity(&GrowthActivityInput {
            activity_id: "act12345678".into(),
            content_html: "<p>参加志愿活动</p>".into(),
            images: vec!["a.png".into(), "b.jpg".into()],
        })
        .await
        .unwrap();

    let uploaded = client
        .growth_upload_activity_image("act12345678", "photo.png", "data:image/png;base64,aGVsbG8=")
        .await
        .unwrap();
    assert_eq!(uploaded.name, "photo.png");
    assert_eq!(
        uploaded.url,
        format!("{}/files/2026/photo.png", server.uri())
    );

    client.growth_submit_self_eval("95").await.unwrap();

    let scores = client.growth_score_records().await.unwrap();
    assert_eq!(scores.len(), 1);
    assert_eq!(scores[0].term_id, "term-1");
    let detail = client.growth_score_detail("term-1").await.unwrap();
    assert_eq!(detail.term_id, "term-1");
    assert_eq!(detail.items.len(), 2);
    assert_eq!(detail.total, "15.50");

    // 校验实际发出的请求体：签名键、字段结构与 XNXQID。
    let requests = server.received_requests().await.unwrap();
    let find_body = |lk: &str| -> serde_json::Value {
        let req = requests
            .iter()
            .find(|r| {
                r.url.path() == "/yangchengjiaoyu/RemoteAnswer.do"
                    && r.url
                        .query()
                        .map(|q| q.contains(&format!("lk={lk}")))
                        .unwrap_or(false)
            })
            .unwrap_or_else(|| panic!("缺少 lk={lk} 请求"));
        serde_json::from_slice(&req.body).unwrap()
    };
    let plan_body = find_body("08667586");
    assert_eq!(plan_body["CONTENT"], "每天早起");
    assert_eq!(plan_body["XNXQID"], "2025-2026-2");
    assert_eq!(plan_body["A"].as_str().unwrap().len(), 32);

    let activity_body = find_body("01737731");
    assert_eq!(activity_body["z"], "2025-2026-2");
    assert_eq!(activity_body["INFO"]["XNXQID"], "2025-2026-2");
    assert_eq!(activity_body["INFO"]["HDXQ"], "<p>参加志愿活动</p>");
    assert_eq!(activity_body["INFO"]["IMGS"], "a.png,b.jpg");
    assert_eq!(activity_body["INFO"]["ID"], "act12345678");
    assert_eq!(activity_body["A"].as_str().unwrap().len(), 32);

    let self_eval_body = find_body("79654066");
    assert_eq!(self_eval_body["SCORE"], "95");
    assert_eq!(self_eval_body["XNXQID"], "2025-2026-2");

    let detail_body = find_body("03520278");
    assert_eq!(detail_body["XNXQID"], "term-1");
    assert_eq!(detail_body["A"].as_str().unwrap().len(), 32);

    let upload_req = requests
        .iter()
        .find(|r| r.url.path() == "/yangchengjiaoyu/uploadHuoDongImg")
        .expect("缺少图片上传请求");
    let content_type = upload_req
        .headers
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(content_type.starts_with("multipart/form-data; boundary="));
    let upload_text = String::from_utf8_lossy(&upload_req.body).to_string();
    assert!(upload_text.contains("name=\"XNXQID\"\r\n\r\n2025-2026-2"));
    assert!(upload_text.contains("name=\"ID\"\r\n\r\nact12345678"));
    assert!(upload_text.contains("filename=\"photo.png\""));
    assert!(upload_text.contains("hello"));
}
