//! 调度域地基：forge-studio 域 `dispatch_events` 迁移、只追加事件日志与 `DispatchService` 外观（连接锁不跨 `.await`，借用只在同步闭包内存活）。

pub mod attempts;
pub mod brief;
pub mod claim;
pub mod concurrency;
pub mod errors;
pub mod escalations;
pub mod events;
pub mod hooks;
pub mod linkage;
pub mod migrations;
pub mod pending;
pub mod progress;
pub mod runs;
pub mod schedule;
pub mod session_identity;
pub mod settle;
pub mod stop;
pub mod studio_read;
pub mod timeline;
pub mod triage;

use std::sync::Arc;

pub use forge_infra::ports::{Clock, CommandRunner};
use rusqlite::Connection;

use crate::errors::DispatchError;

#[derive(Clone)]
pub struct DispatchService {
    conn: forge_db::SharedConn,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for DispatchService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DispatchService").finish_non_exhaustive()
    }
}

impl DispatchService {
    #[must_use]
    pub fn new(conn: forge_db::SharedConn, clock: Arc<dyn Clock>) -> Self {
        Self { conn, clock }
    }

    #[must_use]
    pub fn shared_conn(&self) -> forge_db::SharedConn {
        Arc::clone(&self.conn)
    }

    pub fn with_event_log<T>(
        &self,
        f: impl FnOnce(&Connection, &dyn Clock) -> Result<T, DispatchError>,
    ) -> Result<T, DispatchError> {
        let guard = self.conn.lock().map_err(|_| DispatchError::PoisonedLock)?;
        f(&guard, self.clock.as_ref())
    }
}
