//! 任务行仓储：建卡写入（任务行、依赖边）与状态现值读/转移更新（转移 UPDATE 与审计行同事务，见 transition.rs）。
//! 结算行仓储（settlements 只追加写径与按任务链读面）见本文件下半部。

use rusqlite::ffi::ErrorCode;
use rusqlite::{Connection, Error as SqliteError, params};

use crate::errors::TaskError;
use crate::new_id;

#[derive(Debug)]
pub struct NewTask<'a> {
    pub slug: &'a str,
    pub local_id: &'a str,
    pub title: &'a str,
    pub brief: Option<&'a str>,
    pub ac_json: Option<&'a str>,
    pub priority: Option<&'a str>,
    pub tiers_json: Option<&'a str>,
    pub scope_json: Option<&'a str>,
    pub context_json: Option<&'a str>,
    pub fix_of_task_id: Option<&'a str>,
}

pub struct TaskRepo<'c> {
    conn: &'c Connection,
}

impl std::fmt::Debug for TaskRepo<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskRepo").finish_non_exhaustive()
    }
}

impl<'c> TaskRepo<'c> {
    #[must_use]
    pub fn new(conn: &'c Connection) -> Self {
        Self { conn }
    }

    pub fn status_of(&self, project_key: &str, task_id: &str) -> Result<Option<String>, TaskError> {
        let mut statement = self
            .conn
            .prepare("SELECT task_status FROM task_tasks WHERE id = ?1 AND project_key = ?2")?;
        let mut rows = statement.query(params![task_id, project_key])?;
        match rows.next()? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    pub fn set_status(
        &self,
        project_key: &str,
        task_id: &str,
        status: &str,
        now: &str,
    ) -> Result<(), TaskError> {
        self.conn.execute(
            "UPDATE task_tasks SET task_status = ?1, updated_at = ?2 WHERE id = ?3 AND project_key = ?4",
            params![status, now, task_id, project_key],
        )?;
        Ok(())
    }

    pub fn set_status_and_brief(
        &self,
        project_key: &str,
        task_id: &str,
        status: &str,
        brief: &str,
        now: &str,
    ) -> Result<(), TaskError> {
        self.conn.execute(
            "UPDATE task_tasks SET task_status = ?1, brief = ?2, updated_at = ?3 \
             WHERE id = ?4 AND project_key = ?5",
            params![status, brief, now, task_id, project_key],
        )?;
        Ok(())
    }

    pub fn local_ids_in_container(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<Vec<String>, TaskError> {
        let mut statement = self
            .conn
            .prepare("SELECT local_id FROM task_tasks WHERE project_key = ?1 AND slug = ?2")?;
        let rows = statement.query_map(params![project_key, slug], |row| row.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn container_task_id(
        &self,
        project_key: &str,
        slug: &str,
        local_id: &str,
    ) -> Result<Option<String>, TaskError> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
        )?;
        let mut rows = statement.query(params![project_key, slug, local_id])?;
        match rows.next()? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    pub fn insert_task(
        &self,
        project_key: &str,
        row: &NewTask<'_>,
        now: &str,
    ) -> Result<String, TaskError> {
        let task_id = new_id();
        let inserted = self.conn.execute(
            "INSERT INTO task_tasks (id, slug, local_id, title, task_type, task_status, brief, \
             ac_json, priority, scope_json, context_json, tiers, fix_of_task_id, complexity, \
             project_key, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, '', 'pending', ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'medium', ?12, ?13, ?13)",
            params![
                task_id,
                row.slug,
                row.local_id,
                row.title,
                row.brief,
                row.ac_json,
                row.priority,
                row.scope_json,
                row.context_json,
                row.tiers_json,
                row.fix_of_task_id,
                project_key,
                now,
            ],
        );
        if let Err(SqliteError::SqliteFailure(code, Some(ref message))) = inserted
            && code.code == ErrorCode::ConstraintViolation
            && message.contains("task_tasks.project_key, task_tasks.slug, task_tasks.local_id")
        {
            return Err(TaskError::TaskExists {
                project_key: project_key.to_owned(),
                slug: row.slug.to_owned(),
                local_id: row.local_id.to_owned(),
            });
        }
        inserted?;
        Ok(task_id)
    }

    pub fn insert_edge(
        &self,
        task_id: &str,
        prerequisite_id: &str,
        origin: &str,
        now: &str,
    ) -> Result<(), TaskError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO task_edges (task_id, prerequisite_id, origin, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![task_id, prerequisite_id, origin, now],
        )?;
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct SettlementInsert<'a> {
    pub task_id: &'a str,
    pub result: &'a str,
    pub ac_results_json: Option<&'a str>,
    pub commit_hash: Option<&'a str>,
    pub evidence_json: Option<&'a str>,
    pub fix_root_id: Option<&'a str>,
    pub created_at: &'a str,
}

#[derive(Debug, Clone)]
pub struct SettlementRow {
    pub id: String,
    pub task_id: String,
    pub seq: i64,
    pub fix_root_id: Option<String>,
    pub result: String,
    pub ac_results_json: String,
    pub commit_hash: Option<String>,
    pub evidence_json: Option<String>,
    pub created_at: String,
}

/// task_settlements 只追加仓储：append 唯一写径（seq 同 task_id 链内 max+1），
/// 排序锚 `ORDER BY created_at, seq, id`（禁按 id 单锚——UUID 无序）。
pub struct SettlementRepo<'c> {
    conn: &'c Connection,
}

impl std::fmt::Debug for SettlementRepo<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettlementRepo").finish_non_exhaustive()
    }
}

const SETTLEMENT_COLUMNS: &str = "id, task_id, seq, fix_root_id, result, ac_results_json, \
     commit_hash, evidence_json, created_at";

impl<'c> SettlementRepo<'c> {
    #[must_use]
    pub fn new(conn: &'c Connection) -> Self {
        Self { conn }
    }

    pub fn append(&self, row: &SettlementInsert<'_>) -> Result<SettlementRow, TaskError> {
        let seq: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM task_settlements WHERE task_id = ?1",
            params![row.task_id],
            |r| r.get(0),
        )?;
        let id = new_id();
        self.conn.execute(
            "INSERT INTO task_settlements (id, task_id, seq, fix_root_id, result, \
             ac_results_json, commit_hash, evidence_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                row.task_id,
                seq,
                row.fix_root_id,
                row.result,
                row.ac_results_json.unwrap_or("[]"),
                row.commit_hash,
                row.evidence_json,
                row.created_at,
            ],
        )?;
        self.find_by_id(&id)
    }

    pub fn find_by_id(&self, id: &str) -> Result<SettlementRow, TaskError> {
        self.conn
            .query_row(
                &format!("SELECT {SETTLEMENT_COLUMNS} FROM task_settlements WHERE id = ?1"),
                params![id],
                row_to_settlement,
            )
            .map_err(TaskError::from)
    }

    pub fn list_by_task(&self, task_id: &str) -> Result<Vec<SettlementRow>, TaskError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {SETTLEMENT_COLUMNS} FROM task_settlements WHERE task_id = ?1 \
             ORDER BY created_at, seq, id"
        ))?;
        let rows = statement.query_map(params![task_id], row_to_settlement)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }
}

fn row_to_settlement(row: &rusqlite::Row<'_>) -> rusqlite::Result<SettlementRow> {
    Ok(SettlementRow {
        id: row.get(0)?,
        task_id: row.get(1)?,
        seq: row.get(2)?,
        fix_root_id: row.get(3)?,
        result: row.get(4)?,
        ac_results_json: row.get(5)?,
        commit_hash: row.get(6)?,
        evidence_json: row.get(7)?,
        created_at: row.get(8)?,
    })
}
