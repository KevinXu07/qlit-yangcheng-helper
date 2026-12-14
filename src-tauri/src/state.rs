//! 应用共享状态。
//!
//! 只存放线程安全、生命周期与进程一致的对象；网络客户端按操作构建，
//! 避免长期持有 session 副本。

use std::path::PathBuf;

use parking_lot::RwLock;

use crate::auth::service::AuthService;
use crate::dto::{AppSettings, MigrationReport};
use crate::secrets::SecretVault;
use crate::storage::Storage;
use crate::tasks::{PreviewGate, TaskRegistry};

pub struct AppState {
    pub vault: SecretVault,
    pub auth: AuthService,
    pub storage: Storage,
    pub settings: RwLock<AppSettings>,
    pub migration: RwLock<MigrationReport>,
    pub tasks: TaskRegistry,
    pub gate: PreviewGate,
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
    /// 防止并发执行更新下载。
    pub update_lock: tokio::sync::Mutex<()>,
}

impl AppState {
    pub fn new(
        data_dir: PathBuf,
        log_dir: PathBuf,
        vault: SecretVault,
        storage: Storage,
        settings: AppSettings,
        migration: MigrationReport,
    ) -> Self {
        Self {
            auth: AuthService::new(vault.clone()),
            vault,
            storage,
            settings: RwLock::new(settings),
            migration: RwLock::new(migration),
            tasks: TaskRegistry::new(),
            gate: PreviewGate::new(),
            data_dir,
            log_dir,
            update_lock: tokio::sync::Mutex::new(()),
        }
    }

    pub fn settings_snapshot(&self) -> AppSettings {
        self.settings.read().clone()
    }
}
