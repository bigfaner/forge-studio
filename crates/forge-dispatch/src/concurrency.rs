//! 并发上限：占用数 = 容器内进行中行数，谓词由内核 `claim` 在领取事务内执行（design §2.3）。

use rusqlite::Connection;

use forge_task::errors::TaskError;

pub const CONCURRENCY_LIMIT: u32 = 1;

pub fn in_progress_count(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<u32, TaskError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM task_tasks \
         WHERE project_key = ?1 AND slug = ?2 AND task_status = 'in_progress'",
        rusqlite::params![project_key, slug],
        |row| row.get(0),
    )?;
    Ok(u32::try_from(count).unwrap_or(u32::MAX))
}

pub fn concurrency_predicate(
    project_key: String,
    slug: String,
    limit: u32,
) -> impl Fn(&Connection) -> Result<bool, TaskError> {
    move |conn| Ok(in_progress_count(conn, &project_key, &slug)? < limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_is_one_for_the_first_phase() {
        assert_eq!(CONCURRENCY_LIMIT, 1);
    }
}
