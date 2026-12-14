//! 后台任务注册表 — 使用 tokio-util 的 CancellationToken 实现协作式取消。
//!
//! 对应旧版“stdin cancel 命令 + 8 秒后强杀子进程树”的策略：
//! Rust 任务与网络请求同进程同运行时，取消通过 `token.cancelled()`
//! 在循环、等待与 select! 中即时生效，无需强杀。

use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

use crate::dto::{TaskEvent, TaskKind, TaskState};

static NEXT_TASK_SEQ: AtomicU64 = AtomicU64::new(1);

pub struct TaskEntry {
    pub id: String,
    pub kind: TaskKind,
    pub state: TaskState,
    pub token: CancellationToken,
    pub done: u32,
    pub total: u32,
    pub detail: String,
}

#[derive(Clone)]
pub struct TaskRegistry {
    inner: Arc<Mutex<HashMap<String, TaskEntry>>>,
}

impl Default for TaskRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskRegistry {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 同类型任务是否已有运行中的实例（fill 需要排他）。
    pub fn has_running(&self, kind: TaskKind) -> bool {
        self.inner.lock().values().any(|entry| {
            entry.kind == kind && matches!(entry.state, TaskState::Running | TaskState::Cancelling)
        })
    }

    pub fn spawn_token(&self, kind: TaskKind, total: u32) -> (String, CancellationToken) {
        let seq = NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed);
        let id = format!("{}-{}", kind_slug(kind), seq);
        let token = CancellationToken::new();
        let entry = TaskEntry {
            id: id.clone(),
            kind,
            state: TaskState::Running,
            token: token.clone(),
            done: 0,
            total,
            detail: String::new(),
        };
        self.inner.lock().insert(id.clone(), entry);
        (id, token)
    }

    /// 原子地检查排他性并创建任务；同类型已有运行中任务时返回 None。
    pub fn try_spawn(&self, kind: TaskKind, total: u32) -> Option<(String, CancellationToken)> {
        let mut inner = self.inner.lock();
        let busy = inner.values().any(|entry| {
            entry.kind == kind && matches!(entry.state, TaskState::Running | TaskState::Cancelling)
        });
        if busy {
            return None;
        }
        let seq = NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed);
        let id = format!("{}-{}", kind_slug(kind), seq);
        let token = CancellationToken::new();
        inner.insert(
            id.clone(),
            TaskEntry {
                id: id.clone(),
                kind,
                state: TaskState::Running,
                token: token.clone(),
                done: 0,
                total,
                detail: String::new(),
            },
        );
        Some((id, token))
    }

    /// 请求取消：只触发 token，状态置为 cancelling。
    pub fn cancel(&self, task_id: &str) -> bool {
        let mut inner = self.inner.lock();
        if let Some(entry) = inner.get_mut(task_id) {
            if matches!(entry.state, TaskState::Running | TaskState::Cancelling) {
                entry.token.cancel();
                entry.state = TaskState::Cancelling;
                return true;
            }
        }
        false
    }

    pub fn cancel_all(&self) {
        let mut inner = self.inner.lock();
        for entry in inner.values_mut() {
            if matches!(entry.state, TaskState::Running | TaskState::Cancelling) {
                entry.token.cancel();
                entry.state = TaskState::Cancelling;
            }
        }
    }

    pub fn progress(&self, task_id: &str, done: u32, total: u32) {
        if let Some(entry) = self.inner.lock().get_mut(task_id) {
            entry.done = done;
            entry.total = total;
        }
    }

    pub fn finish(&self, task_id: &str, state: TaskState, detail: &str) {
        if let Some(entry) = self.inner.lock().get_mut(task_id) {
            entry.state = state;
            entry.detail = detail.to_string();
        }
    }

    pub fn snapshot(&self, task_id: &str) -> Option<TaskEvent> {
        self.inner.lock().get(task_id).map(|entry| TaskEvent {
            task_id: entry.id.clone(),
            kind: entry.kind,
            state: entry.state,
            done: entry.done,
            total: entry.total,
            detail: entry.detail.clone(),
        })
    }

    pub fn list(&self) -> Vec<TaskEvent> {
        self.inner
            .lock()
            .values()
            .map(|entry| TaskEvent {
                task_id: entry.id.clone(),
                kind: entry.kind,
                state: entry.state,
                done: entry.done,
                total: entry.total,
                detail: entry.detail.clone(),
            })
            .collect()
    }

    /// 清理已终结的任务记录，避免无限增长。
    pub fn gc(&self) {
        self.inner
            .lock()
            .retain(|_, entry| matches!(entry.state, TaskState::Running | TaskState::Cancelling));
    }

    /// 发射任务事件到前端。失败只意味着窗口已关闭，不影响任务。
    pub fn emit(&self, app: &AppHandle, task_id: &str) {
        if let Some(event) = self.snapshot(task_id) {
            let _ = app.emit("qlit://task", event);
        }
    }
}

fn kind_slug(kind: TaskKind) -> &'static str {
    match kind {
        TaskKind::Fill => "fill",
        TaskKind::CheckSession => "check-session",
        TaskKind::TestAi => "test-ai",
        TaskKind::ListModels => "list-models",
        TaskKind::PreviewAi => "preview-ai",
        TaskKind::SessionInfo => "session-info",
    }
}

/// 前端对一条预览的处理决定（可携带用户编辑后的文本）。
#[derive(Debug, Clone)]
pub struct PreviewDecision {
    pub approved: bool,
    pub xwjl: Option<String>,
    pub zjfs: Option<String>,
}

/// 待确认预览：(序号, 回执发送端)。
type PendingPreview = (u64, tokio::sync::oneshot::Sender<PreviewDecision>);

/// 等待前端确认的预览门控。同一时间只允许一个待确认条目。
#[derive(Default, Clone)]
pub struct PreviewGate {
    inner: Arc<Mutex<Option<PendingPreview>>>,
}

impl PreviewGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册一条待确认预览；旧的未决条目会被丢弃（接收端得到错误）。
    pub fn register(&self, seq: u64) -> tokio::sync::oneshot::Receiver<PreviewDecision> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        *self.inner.lock() = Some((seq, tx));
        rx
    }

    /// 前端回执；seq 不匹配时返回 false。
    pub fn resolve(&self, seq: u64, decision: PreviewDecision) -> bool {
        let mut guard = self.inner.lock();
        if let Some((pending_seq, _)) = guard.as_ref() {
            if *pending_seq == seq {
                if let Some((_, tx)) = guard.take() {
                    let _ = tx.send(decision);
                }
                return true;
            }
        }
        false
    }

    /// 任务结束时清理未决条目。
    pub fn clear(&self) {
        *self.inner.lock() = None;
    }
}

/// 在可取消的睡眠上等待：取消立即返回 false，正常睡完返回 true。
pub async fn interruptible_sleep(token: &CancellationToken, duration: std::time::Duration) -> bool {
    tokio::select! {
        _ = token.cancelled() => false,
        _ = tokio::time::sleep(duration) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_and_cancel_flow() {
        let registry = TaskRegistry::new();
        let (id, token) = registry.spawn_token(TaskKind::Fill, 5);
        assert!(!token.is_cancelled());
        assert!(registry.has_running(TaskKind::Fill));
        assert!(registry.cancel(&id));
        assert!(token.is_cancelled());
        let snap = registry.snapshot(&id).unwrap();
        assert_eq!(snap.state, TaskState::Cancelling);
        registry.finish(&id, TaskState::Cancelled, "已取消");
        assert!(!registry.cancel(&id), "已终结的任务不能重复取消");
    }

    #[test]
    fn fill_exclusivity_detected() {
        let registry = TaskRegistry::new();
        let (_id, _token) = registry.spawn_token(TaskKind::Fill, 1);
        assert!(registry.has_running(TaskKind::Fill));
        assert!(!registry.has_running(TaskKind::TestAi));
    }

    #[tokio::test]
    async fn interruptible_sleep_returns_false_on_cancel() {
        let token = CancellationToken::new();
        let clone = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            clone.cancel();
        });
        assert!(!interruptible_sleep(&token, std::time::Duration::from_secs(10)).await);
    }

    #[tokio::test]
    async fn interruptible_sleep_completes_normally() {
        let token = CancellationToken::new();
        assert!(interruptible_sleep(&token, std::time::Duration::from_millis(5)).await);
    }

    #[tokio::test]
    async fn preview_gate_resolves_only_matching_seq() {
        let gate = PreviewGate::new();
        let rx = gate.register(7);
        let approve = || PreviewDecision {
            approved: true,
            xwjl: None,
            zjfs: None,
        };
        assert!(!gate.resolve(8, approve()), "seq 不匹配不能误确认");
        assert!(gate.resolve(7, approve()));
        assert!(rx.await.unwrap().approved);
        // 重复回执无效
        assert!(!gate.resolve(
            7,
            PreviewDecision {
                approved: false,
                xwjl: None,
                zjfs: None
            }
        ));
    }

    #[tokio::test]
    async fn preview_gate_new_registration_drops_previous() {
        let gate = PreviewGate::new();
        let first = gate.register(1);
        let _second = gate.register(2);
        assert!(first.await.is_err(), "被替换的待确认条目应收到错误");
    }
}
