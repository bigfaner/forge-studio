//! 任务行仓储：状态现值读与转移更新（转移 UPDATE 与审计行同事务，见 transition.rs）。

use rusqlite::{Connection, params};

use crate::errors::TaskError;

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
}
