//! AuthService：登录态、session 校验与凭据生命周期。
//!
//! 凭据来源只有一种：用户粘贴本人的 JSESSIONID。应用不做任何流量拦截。

use crate::campus::session::check_session;
use crate::dto::{SessionCheckResult, SessionStatus};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::secrets::{mask_secret, normalize_session_input, SecretVault};

#[derive(Clone)]
pub struct AuthService {
    vault: SecretVault,
}

impl AuthService {
    pub fn new(vault: SecretVault) -> Self {
        Self { vault }
    }

    pub fn status(&self) -> SessionStatus {
        let session = self.vault.campus_session();
        let stored = session.is_some();
        SessionStatus {
            stored,
            masked: session.as_deref().map(mask_secret),
            persisted: self.vault.campus_session_persisted(),
            backend: self.vault.backend_name().to_string(),
        }
    }

    /// 已保存的 session；没有时返回 AUTH_REQUIRED。
    pub fn session(&self) -> AppResult<String> {
        self.vault
            .campus_session()
            .ok_or_else(AppError::auth_required)
    }

    /// 导入用户粘贴的 session：先校验，通过后才写入安全存储。
    pub async fn import_session(&self, raw: &str) -> AppResult<SessionCheckResult> {
        let session = normalize_session_input(raw);
        if session.is_empty() {
            return Err(AppError::new(
                ErrorCode::AuthInvalid,
                "没有识别到 JSESSIONID，请粘贴完整的 Cookie 值",
            ));
        }
        if session.chars().count() < 8 {
            return Err(AppError::new(
                ErrorCode::AuthInvalid,
                "JSESSIONID 长度异常，请确认复制的是完整值",
            ));
        }

        let (valid, detail) = check_session(&session).await?;
        if !valid {
            return Ok(SessionCheckResult {
                valid: false,
                detail,
                persisted: false,
            });
        }

        let persisted = self.vault.set_campus_session(&session);
        let detail = if persisted {
            detail
        } else {
            format!("{detail}（系统安全存储不可用，凭据仅本次运行有效）")
        };
        Ok(SessionCheckResult {
            valid: true,
            detail,
            persisted,
        })
    }

    /// 校验当前保存的 session。
    pub async fn check(&self) -> AppResult<(bool, String)> {
        let session = self.session()?;
        check_session(&session).await
    }

    pub fn clear(&self) -> AppResult<()> {
        self.vault.clear_campus_session()
    }

    /// 仅供“显式迁移旧版明文 session”使用：调用方必须先完成校验。
    pub fn adopt_verified_session(&self, session: &str) -> bool {
        self.vault.set_campus_session(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemorySecretStore;
    use std::sync::Arc;

    fn service() -> AuthService {
        AuthService::new(SecretVault::new(Arc::new(MemorySecretStore::new())))
    }

    #[test]
    fn empty_status_before_import() {
        let status = service().status();
        assert!(!status.stored);
        assert!(status.masked.is_none());
        assert!(!status.persisted);
    }

    #[test]
    fn session_requires_import() {
        let err = service().session().unwrap_err();
        assert_eq!(err.code, ErrorCode::AuthRequired);
    }

    #[test]
    fn adopt_verified_session_persists_and_masks() {
        let auth = service();
        assert!(auth.adopt_verified_session("ABCDEF0123456789.tomcat1"));
        let status = auth.status();
        assert!(status.stored);
        assert!(status.persisted);
        let masked = status.masked.unwrap();
        assert!(!masked.contains("0123456789"));
        assert_eq!(auth.session().unwrap(), "ABCDEF0123456789.tomcat1");
    }

    #[test]
    fn clear_removes_session() {
        let auth = service();
        auth.adopt_verified_session("ABCDEF0123456789.tomcat1");
        auth.clear().unwrap();
        assert!(!auth.status().stored);
        assert_eq!(auth.session().unwrap_err().code, ErrorCode::AuthRequired);
    }
}
