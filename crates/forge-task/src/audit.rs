//! task_records 只追加审计：写入函数与记录表仓储。
//!
//! 行形状与动词面照 dsh-forge@91a4736d 的 `task_records`（v1 列面），
//! 时间戳同 `new Date().toISOString()` 口径（RFC 3339 毫秒 + Z）。

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use rusqlite::{Connection, params};

use crate::errors::TaskError;
use crate::new_id;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditActor {
    PluginTool,
    Ui,
    Core,
}

impl AuditActor {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PluginTool => "plugin-tool",
            Self::Ui => "ui",
            Self::Core => "core",
        }
    }
}

#[derive(Debug)]
pub struct AuditAppend<'a> {
    pub task_id: &'a str,
    pub verb: &'a str,
    pub from_status: Option<&'a str>,
    pub to_status: Option<&'a str>,
    pub note: Option<&'a str>,
    pub payload_json: Option<&'a str>,
    pub dispatch_digest: Option<&'a str>,
    pub loop_sourced: bool,
    pub actor: AuditActor,
    pub session_id: Option<&'a str>,
}

#[derive(Debug)]
pub struct AuditRecord {
    pub id: String,
    pub task_id: String,
    pub verb: String,
    pub from_status: Option<String>,
    pub to_status: Option<String>,
    pub note: Option<String>,
    pub payload_json: Option<String>,
    pub dispatch_digest: Option<String>,
    pub loop_sourced: bool,
    pub actor: String,
    pub session_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

const RECORD_COLUMNS: &str = "id, task_id, verb, from_status, to_status, note, payload_json, \
     dispatch_digest, loop_sourced, actor, session_id, created_at, updated_at";

pub struct TaskRecordRepo<'c> {
    conn: &'c Connection,
    clock: &'c dyn Clock,
}

impl std::fmt::Debug for TaskRecordRepo<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskRecordRepo").finish_non_exhaustive()
    }
}

impl<'c> TaskRecordRepo<'c> {
    #[must_use]
    pub fn new(conn: &'c Connection, clock: &'c dyn Clock) -> Self {
        Self { conn, clock }
    }

    pub fn append(&self, record: &AuditAppend<'_>) -> Result<(), TaskError> {
        let now = self
            .clock
            .now()
            .to_rfc3339_opts(SecondsFormat::Millis, true);
        self.conn.execute(
            "INSERT INTO task_records (id, task_id, verb, from_status, to_status, note, \
             payload_json, dispatch_digest, loop_sourced, actor, session_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)",
            params![
                new_id(),
                record.task_id,
                record.verb,
                record.from_status,
                record.to_status,
                record.note,
                record.payload_json,
                record.dispatch_digest,
                i64::from(record.loop_sourced),
                record.actor.as_str(),
                record.session_id,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn list_by_task(&self, task_id: &str) -> Result<Vec<AuditRecord>, TaskError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {RECORD_COLUMNS} FROM task_records WHERE task_id = ?1 ORDER BY created_at, id"
        ))?;
        let rows = statement.query_map(params![task_id], row_to_record)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }
}

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditRecord> {
    Ok(AuditRecord {
        id: row.get(0)?,
        task_id: row.get(1)?,
        verb: row.get(2)?,
        from_status: row.get(3)?,
        to_status: row.get(4)?,
        note: row.get(5)?,
        payload_json: row.get(6)?,
        dispatch_digest: row.get(7)?,
        loop_sourced: row.get::<_, i64>(8)? != 0,
        actor: row.get(9)?,
        session_id: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}
