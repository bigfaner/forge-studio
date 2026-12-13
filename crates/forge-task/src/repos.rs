//! 任务行仓储：建卡写入（任务行、依赖边）与状态现值读/转移更新（转移 UPDATE 与审计行同事务，见 transition.rs）。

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
