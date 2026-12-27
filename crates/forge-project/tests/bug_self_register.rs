//! 台账自登记：MCP 首次为未在 Studio 登记的目录记账时，`record_bug_registering` 在同一事务内写项目行；
//! 不带登记数据的 `record_bug` 仍 fail-closed 报 `ERR_PROJECT_KEY_MISSING` 且零落库。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

mod support;

use forge_project::service::{ProjectRegistration, RecordBugInput};
use support::write_fixtures::{fx_record_input, fx_session, open_service};

const FRESH: &str = "unregistered-dir";

fn fresh_input(summary: &str) -> RecordBugInput {
    let mut input = fx_record_input(summary, None);
    input.project_key = String::from(FRESH);
    input
}

fn registration() -> ProjectRegistration {
    ProjectRegistration {
        title: "forge-studio".to_owned(),
        forge_dir: "/ws/forge-studio/.forge".to_owned(),
        worktree_dir: "/ws/forge-studio".to_owned(),
    }
}

fn count(service: &forge_project::service::BugService, table: &str) -> i64 {
    let conn = service.shared_conn();
    let guard = conn.lock().expect("conn");
    guard
        .query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE project_key = ?1"),
            [FRESH],
            |row| row.get(0),
        )
        .expect("count")
}

#[test]
fn recording_for_an_unregistered_dir_registers_the_project_row_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let session = fx_session("fx", "fx-1");

    service
        .record_bug_registering(&fresh_input("first"), &registration(), &session)
        .expect("first record registers the project");
    service
        .record_bug_registering(&fresh_input("second"), &registration(), &session)
        .expect("second record reuses the row");

    let conn = service.shared_conn();
    let guard = conn.lock().expect("conn");
    let (title, forge_dir, worktree_dir): (String, String, String) = guard
        .query_row(
            "SELECT title, forge_dir, worktree_dir FROM project_projects WHERE project_key = ?1",
            [FRESH],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("project row");
    assert_eq!(title, "forge-studio");
    assert_eq!(forge_dir, "/ws/forge-studio/.forge");
    assert_eq!(worktree_dir, "/ws/forge-studio");
    drop(guard);
    assert_eq!(count(&service, "project_projects"), 1, "重复登记只留一行");
    assert_eq!(count(&service, "project_bugs"), 2);
}

#[test]
fn recording_without_registration_data_stays_fail_closed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let error = service
        .record_bug(&fresh_input("no data"), &fx_session("fx", "fx-2"))
        .expect_err("unregistered project without registration data must be rejected");
    assert_eq!(error.code(), "ERR_PROJECT_KEY_MISSING");
    assert_eq!(count(&service, "project_bugs"), 0, "fail-closed 零落库");
}
