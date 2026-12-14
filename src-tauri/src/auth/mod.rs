pub mod service;

use crate::dto::BlockedFeatureStatus;

/// 旧版“自动抓取凭据”功能的现状：因安全与合规原因被阻止。
pub fn capture_status() -> BlockedFeatureStatus {
    BlockedFeatureStatus {
        feature: "自动抓取登录凭据".into(),
        blocked: true,
        reason: "旧版通过安装根证书、改写系统代理并解密微信 OAuth 流量来获取 JSESSIONID，\
属于拦截第三方应用的敏感凭据。V2 不实现该机制，以避免 TLS 中间人风险与平台条款风险。"
            .into(),
        alternatives: vec![
            "手动导入：在你自己的浏览器中完成学校登录后，复制本人 JSESSIONID 并粘贴到“账号”页"
                .into(),
            "等待学校提供正式的 OAuth / 授权接口后再实现自动登录".into(),
        ],
    }
}
