//! 装配断言（studio-read-faces 4.6）：生产组合根读连接独立只读——
//! 写事务持有期组合根读面照常出数（读不经 SharedConn）；库缺席时 fail-closed
//! 且不落 forge.db（只读打开不建库，读写打开的 `Connection::open` 会建空库）。

use std::path::Path;

use chrono::Utc;
use forge_dispatch::studio_read::{ProjectTreeInput, ShellStatusInput};
use forge_infra::ports::Clock;
use forge_ui::studio_read::{
    list_projects, load_shell_counts, production_reader, stderr_diag_sink,
};

struct WallClock;

impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

#[cfg(test)]
fn seed_project_row(root: &Path, key: &str) {
    forge_compose::open_forge_db(root, &WallClock)
        .expect("写径建库")
        .lock()
        .expect("连接锁")
        .execute(
            "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES (?1, ?1, '装配项目', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [key],
        )
        .expect("预置项目行");
}

#[test]
fn production_reads_work_while_write_connection_holds_a_transaction() {
    let root = tempfile::tempdir().expect("临时 FORGE_HOME");
    seed_project_row(root.path(), "assembly-a");

    let conn = forge_compose::open_forge_db(root.path(), &WallClock).expect("写径开库");
    let guard = conn.lock().expect("连接锁");
    guard.execute_batch("BEGIN IMMEDIATE").expect("开写事务");
    guard
        .execute(
            "INSERT INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES ('assembly-b', 'assembly-b', '事务内项目', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [],
        )
        .expect("事务内写入");

    let reader = production_reader(root.path());
    let counts = load_shell_counts(root.path(), &reader, stderr_diag_sink());
    assert_eq!(counts.counts.slots, 4, "读面在写事务持有期照常出数");
    assert!(
        counts.projects.iter().any(|(key, _)| key == "assembly-a"),
        "同一返回体携带按项目拆分的投影"
    );
    let rows = list_projects(root.path(), &reader, stderr_diag_sink());
    assert_eq!(rows.len(), 1, "读连接独立：只见已提交项目，不见事务内行");
    let tree = reader
        .project_tree(&ProjectTreeInput {
            project_key: "assembly-a".to_owned(),
        })
        .expect("门面读在写事务持有期成功");
    assert_eq!(tree.spec_total, 0);
    let status = reader
        .shell_status(&ShellStatusInput {
            project_keys: vec!["assembly-a".to_owned()],
        })
        .expect("shell_status 读成功");
    assert_eq!(status.pending_total, 0);

    drop(guard);
    conn.lock()
        .expect("连接锁")
        .execute_batch("ROLLBACK")
        .expect("回滚写事务");
}

#[test]
fn missing_database_fails_closed_without_creating_the_file() {
    let root = tempfile::tempdir().expect("临时 FORGE_HOME");
    let reader = production_reader(root.path());
    let error = reader
        .shell_status(&ShellStatusInput {
            project_keys: Vec::new(),
        })
        .expect_err("库文件缺席时读连接 fail-closed");
    assert_eq!(error.code(), "ERR_STUDIO_READ_INPUT_INVALID");
    let db_file = root.path().join("db").join("forge").join("forge.db");
    assert!(
        !db_file.exists(),
        "读面不在共享库落点创建文件：只读打开（读写打开会建空库）"
    );
}
