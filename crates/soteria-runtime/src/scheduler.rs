//! Bounded ExecutionScheduler preserving physical slot occupancy until underlying futures settle.

use serde::{Deserialize, Serialize};
use soteria_core::events::ExecutionPhase;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex};
use thiserror::Error;
use tokio::sync::{Notify, oneshot};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum SchedulerError {
    #[error("Execution queue saturated ({queued}/{max_queue}) for provider \"{provider}\"")]
    Backpressure {
        queued: usize,
        max_queue: usize,
        provider: String,
    },
    #[error("ExecutionScheduler is shutting down")]
    ShuttingDown,
    #[error("Operation \"{0}\" aborted")]
    Aborted(String),
    #[error("Operation \"{label}\" timed out after {timeout_ms}ms")]
    TimedOut { label: String, timeout_ms: u64 },
}

#[derive(Debug, Clone, Copy)]
pub struct SchedulerConfig {
    pub max_global_concurrent: usize,
    pub max_per_provider_concurrent: usize,
    pub max_queue_size: usize,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            max_global_concurrent: 8,
            max_per_provider_concurrent: 4,
            max_queue_size: 64,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveExecutionInfo {
    pub id: String,
    pub provider: String,
    pub label: String,
    pub phase: ExecutionPhase,
    pub started_at_ms: i64,
    pub logically_cancelled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SchedulerDiagnostics {
    pub max_global_concurrent: usize,
    pub max_per_provider_concurrent: usize,
    pub max_queue_size: usize,
    pub active_physical: usize,
    pub logically_cancelled_running: usize,
    pub queued: usize,
    pub completed_count: u64,
    pub rejected_backpressure_count: u64,
    pub cancelled_logical_count: u64,
}

struct WaitingEntry {
    id: String,
    provider: String,
    grant_tx: oneshot::Sender<()>,
}

struct SchedulerInner {
    cfg: SchedulerConfig,
    active: HashMap<String, ActiveExecutionInfo>,
    active_by_provider: HashMap<String, usize>,
    queue: VecDeque<WaitingEntry>,
    completed_count: u64,
    rejected_backpressure_count: u64,
    cancelled_logical_count: u64,
    shutting_down: bool,
}

#[derive(Clone)]
pub struct ExecutionScheduler {
    inner: Arc<Mutex<SchedulerInner>>,
    settled_notify: Arc<Notify>,
}

impl ExecutionScheduler {
    pub fn new(cfg: SchedulerConfig) -> Self {
        Self {
            inner: Arc::new(Mutex::new(SchedulerInner {
                cfg: SchedulerConfig {
                    max_global_concurrent: cfg.max_global_concurrent.max(1),
                    max_per_provider_concurrent: cfg
                        .max_per_provider_concurrent
                        .max(1)
                        .min(cfg.max_global_concurrent.max(1)),
                    max_queue_size: cfg.max_queue_size,
                },
                active: HashMap::new(),
                active_by_provider: HashMap::new(),
                queue: VecDeque::new(),
                completed_count: 0,
                rejected_backpressure_count: 0,
                cancelled_logical_count: 0,
                shutting_down: false,
            })),
            settled_notify: Arc::new(Notify::new()),
        }
    }

    pub fn diagnostics(&self) -> SchedulerDiagnostics {
        let g = self.inner.lock().expect("scheduler mutex");
        let logically_cancelled_running =
            g.active.values().filter(|v| v.logically_cancelled).count();
        SchedulerDiagnostics {
            max_global_concurrent: g.cfg.max_global_concurrent,
            max_per_provider_concurrent: g.cfg.max_per_provider_concurrent,
            max_queue_size: g.cfg.max_queue_size,
            active_physical: g.active.len(),
            logically_cancelled_running,
            queued: g.queue.len(),
            completed_count: g.completed_count,
            rejected_backpressure_count: g.rejected_backpressure_count,
            cancelled_logical_count: g.cancelled_logical_count,
        }
    }

    pub fn active_executions(&self) -> Vec<ActiveExecutionInfo> {
        let g = self.inner.lock().expect("scheduler mutex");
        g.active.values().cloned().collect()
    }

    pub fn set_phase(&self, exec_id: &str, phase: ExecutionPhase) {
        let mut g = self.inner.lock().expect("scheduler mutex");
        if let Some(info) = g.active.get_mut(exec_id)
            && !info.logically_cancelled
        {
            info.phase = phase;
        }
    }

    /// Executes `task_fn(exec_id, slot_cancel)` with bounded concurrency.
    /// Critical invariant: if `caller_cancel` fires while running, the caller
    /// settles immediately with `SchedulerError::Aborted` while the spawned
    /// physical slot stays occupied until the underlying future settles.
    pub async fn execute<F, Fut, T>(
        &self,
        provider: &str,
        label: &str,
        caller_cancel: CancellationToken,
        task_fn: F,
    ) -> Result<T, SchedulerError>
    where
        F: FnOnce(String, CancellationToken) -> Fut + Send + 'static,
        Fut: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        if caller_cancel.is_cancelled() {
            return Err(SchedulerError::Aborted(label.to_string()));
        }

        let exec_id = Uuid::new_v4().to_string();
        let maybe_wait_rx = {
            let mut g = self.inner.lock().expect("scheduler mutex");
            if g.shutting_down {
                return Err(SchedulerError::ShuttingDown);
            }
            if Self::can_start_locked(&g, provider) {
                Self::insert_active_locked(&mut g, &exec_id, provider, label);
                None
            } else if g.queue.len() >= g.cfg.max_queue_size {
                g.rejected_backpressure_count += 1;
                return Err(SchedulerError::Backpressure {
                    queued: g.queue.len(),
                    max_queue: g.cfg.max_queue_size,
                    provider: provider.to_string(),
                });
            } else {
                let (tx, rx) = oneshot::channel();
                g.queue.push_back(WaitingEntry {
                    id: exec_id.clone(),
                    provider: provider.to_string(),
                    grant_tx: tx,
                });
                Some(rx)
            }
        };

        if let Some(wait_rx) = maybe_wait_rx {
            tokio::select! {
                _ = caller_cancel.cancelled() => {
                    let mut g = self.inner.lock().expect("scheduler mutex");
                    g.queue.retain(|e| e.id != exec_id);
                    return Err(SchedulerError::Aborted(label.to_string()));
                }
                granted = wait_rx => {
                    if granted.is_err() {
                        return Err(SchedulerError::ShuttingDown);
                    }
                    let mut g = self.inner.lock().expect("scheduler mutex");
                    Self::insert_active_locked(&mut g, &exec_id, provider, label);
                }
            }
        }

        let slot_cancel = caller_cancel.child_token();
        let (done_tx, done_rx) = oneshot::channel::<T>();
        let sched = self.clone();
        let exec_id_clone = exec_id.clone();
        let provider_own = provider.to_string();

        tokio::spawn(async move {
            let res = task_fn(exec_id_clone.clone(), slot_cancel).await;
            let _ = done_tx.send(res);
            sched.release_slot(&exec_id_clone, &provider_own, true);
        });

        tokio::select! {
            _ = caller_cancel.cancelled() => {
                let mut g = self.inner.lock().expect("scheduler mutex");
                if let Some(info) = g.active.get_mut(&exec_id)
                    && !info.logically_cancelled
                {
                    info.logically_cancelled = true;
                    info.phase = ExecutionPhase::Cancelled;
                    g.cancelled_logical_count += 1;
                }
                Err(SchedulerError::Aborted(label.to_string()))
            }
            res = done_rx => {
                res.map_err(|_| SchedulerError::Aborted(label.to_string()))
            }
        }
    }

    fn can_start_locked(g: &SchedulerInner, provider: &str) -> bool {
        if g.shutting_down || g.active.len() >= g.cfg.max_global_concurrent {
            return false;
        }
        g.active_by_provider.get(provider).copied().unwrap_or(0) < g.cfg.max_per_provider_concurrent
    }

    fn insert_active_locked(g: &mut SchedulerInner, id: &str, provider: &str, label: &str) {
        g.active.insert(
            id.to_string(),
            ActiveExecutionInfo {
                id: id.to_string(),
                provider: provider.to_string(),
                label: label.to_string(),
                phase: ExecutionPhase::Preparation,
                started_at_ms: chrono::Utc::now().timestamp_millis(),
                logically_cancelled: false,
            },
        );
        *g.active_by_provider
            .entry(provider.to_string())
            .or_insert(0) += 1;
    }

    fn release_slot(&self, exec_id: &str, provider: &str, mark_completed: bool) {
        let mut g = self.inner.lock().expect("scheduler mutex");
        let removed = g.active.remove(exec_id);
        if let Some(cnt) = g.active_by_provider.get_mut(provider) {
            if *cnt <= 1 {
                g.active_by_provider.remove(provider);
            } else {
                *cnt -= 1;
            }
        }
        if mark_completed && removed.as_ref().is_some_and(|r| !r.logically_cancelled) {
            g.completed_count += 1;
        }

        // Drain waiting entries that now fit capacity.
        let mut idx = 0;
        while idx < g.queue.len() && g.active.len() < g.cfg.max_global_concurrent {
            let can = {
                let p = &g.queue[idx].provider;
                g.active_by_provider.get(p).copied().unwrap_or(0)
                    < g.cfg.max_per_provider_concurrent
            };
            if can {
                if let Some(entry) = g.queue.remove(idx) {
                    let _ = entry.grant_tx.send(());
                }
            } else {
                idx += 1;
            }
        }
        if g.active.is_empty() {
            self.settled_notify.notify_waiters();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn logical_cancellation_retains_physical_slot_until_uncooperative_task_settles() {
        let sched = ExecutionScheduler::new(SchedulerConfig {
            max_global_concurrent: 1,
            max_per_provider_concurrent: 1,
            max_queue_size: 0,
        });

        let cancel = CancellationToken::new();
        let cancel_trigger = cancel.clone();
        let (release_tx, release_rx) = oneshot::channel::<()>();

        let h1 = tokio::spawn({
            let sched = sched.clone();
            async move {
                sched
                    .execute("openai", "hung-task", cancel, move |_, _| async move {
                        let _ = release_rx.await;
                        42
                    })
                    .await
            }
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        cancel_trigger.cancel();
        let res1 = h1.await.unwrap();
        assert!(matches!(res1, Err(SchedulerError::Aborted(_))));

        // Physical slot MUST still be occupied (cannot oversubscribe).
        let diag = sched.diagnostics();
        assert_eq!(diag.active_physical, 1);
        assert_eq!(diag.logically_cancelled_running, 1);

        let res2 = sched
            .execute(
                "openai",
                "second-task",
                CancellationToken::new(),
                |_, _| async { 99 },
            )
            .await;
        assert!(matches!(res2, Err(SchedulerError::Backpressure { .. })));

        let _ = release_tx.send(());
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(sched.diagnostics().active_physical, 0);
    }
}
