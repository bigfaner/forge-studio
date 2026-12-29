//! list_projects 读面：登记项目字段（键 / 名称 / 主工作区工作目录）、稳定排序与三类计数装配。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

mod support;

use std::path::Path;
use std::sync::Arc;

use forge_project::migrations::open_project_db;
use forge_project::projects::{CountsSource, ProjectCounters, list_projects};
use forge_project::service::{BugOutcome, BugService, RecordBugInput, ResolveBugInput};
use rusqlite::params;
use support::write_fixtures::{FixedClock, GitlessRunner, fx_session};

fn open_db(dir: &Path) -> rusqlite::Connection {
    let file = dir.join("db").join("forge").join("forge.db");
    std::fs::create_dir_all(file.parent().expect("db parent dir")).expect("create db dir");
    open_project_db(&file, "2026-01-01").expect("open project db")
}

fn register_project(
    conn: &rusqlite::Connection,
    key: &str,
    title: &str,
    sort_order: Option<i64>,
    workdirs: &[&str],
) {
    conn.execute(
        "INSERT INTO project_projects (
            id, project_key, title, forge_dir, forge_dir_external,
            worktree_dir, sort_order, archived, created_at, updated_at
        ) VALUES (?1, ?1, ?2, '', 0, '', ?3, 0,
                  '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00')",
        params![key, title, sort_order],
    )
    .expect("insert project row");
    for (index, ws_path) in workdirs.iter().enumerate() {
        let role = if index == 0 { "main" } else { "worktree" };
        conn.execute(
            "INSERT INTO project_workspaces (
                project_id, workspace_id, ws_path, member_role, bound_at, created_at
            ) VALUES (?1, ?2, ?3, ?4, '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00')",
            params![key, format!("{key}-ws-{index}"), ws_path, role],
        )
        .expect("insert workspace row");
    }
}

fn record_open_bug(service: &BugService, project_key: &str, summary: &str) -> String {
    let input = RecordBugInput {
        branch: None,
        commit_hash: None,
        project_key: project_key.to_owned(),
        summary: summary.to_owned(),
        bug_desc: format!("desc of {summary}"),
        trigger_desc: format!("trigger of {summary}"),
        expected: format!("expected of {summary}"),
        actual: format!("actual of {summary}"),
        suspected: None,
        error_type: None,
        recurrence_of: None,
        source_task_id: None,
        container_slug: None,
    };
    service
        .record_bug(&input, &fx_session("count-test", "count-session"))
        .expect("record fixture bug")
        .card
        .row
        .id
}

fn resolve_fixed(service: &BugService, project_key: &str, bug_id: &str) {
    service
        .resolve_bug(
            &ResolveBugInput {
                project_key: project_key.to_owned(),
                bug_id: bug_id.to_owned(),
                outcome: BugOutcome::Fixed,
                commit_hash: Some("0".repeat(40)),
                fix_approach: Some("minimal patch".to_owned()),
                unresolved_reason: None,
                close_kind: None,
                close_reason: None,
                duplicate_of: None,
            },
            &fx_session("count-test", "count-fixer"),
        )
        .expect("resolve fixture bug as fixed");
}

fn bug_service(dir: &Path) -> BugService {
    BugService::open(dir, Arc::new(GitlessRunner), Arc::new(FixedClock)).expect("open bug service")
}

#[test]
fn list_projects_returns_registered_fields_and_main_workspace_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let conn = open_db(dir.path());
    register_project(
        &conn,
        "proj-a",
        "Project A",
        Some(1),
        &["Z:\\ws\\a-main", "Z:\\ws\\a-wt"],
    );
    register_project(&conn, "proj-b", "Project B", Some(2), &[]);

    let projects = list_projects(&conn, &ProjectCounters::default()).expect("list projects");

    assert_eq!(projects.len(), 2);
    assert_eq!(projects[0].project_key, "proj-a");
    assert_eq!(projects[0].title, "Project A");
    assert_eq!(
        projects[0].workdir.as_deref(),
        Some("Z:\\ws\\a-main"),
        "workdir comes from the main workspace, not worktree members"
    );
    assert_eq!(projects[1].project_key, "proj-b");
    assert_eq!(projects[1].title, "Project B");
    assert_eq!(projects[1].workdir, None, "no workspace bound yet");
}

#[test]
fn list_projects_orders_by_sort_order_then_key_with_nulls_last() {
    let dir = tempfile::tempdir().expect("tempdir");
    let conn = open_db(dir.path());
    register_project(&conn, "proj-mid", "Mid", Some(2), &[]);
    register_project(&conn, "proj-unsorted", "Unsorted", None, &[]);
    register_project(&conn, "proj-first", "First", Some(1), &[]);

    let projects = list_projects(&conn, &ProjectCounters::default()).expect("list projects");

    let keys: Vec<&str> = projects.iter().map(|p| p.project_key.as_str()).collect();
    assert_eq!(keys, vec!["proj-first", "proj-mid", "proj-unsorted"]);

    let again = list_projects(&conn, &ProjectCounters::default()).expect("list again");
    let keys_again: Vec<&str> = again.iter().map(|p| p.project_key.as_str()).collect();
    assert_eq!(keys_again, keys, "ordering is stable across reads");
}

#[test]
fn list_projects_empty_registry_returns_empty_vec() {
    let dir = tempfile::tempdir().expect("tempdir");
    let conn = open_db(dir.path());

    let projects = list_projects(&conn, &ProjectCounters::default()).expect("list projects");

    assert!(projects.is_empty(), "empty registry yields empty vec");
}

#[test]
fn list_projects_assembles_counts_from_injected_closures_and_bug_kernel() {
    let dir = tempfile::tempdir().expect("tempdir");
    let conn = open_db(dir.path());
    register_project(&conn, "proj-a", "Project A", Some(1), &[]);
    register_project(&conn, "proj-b", "Project B", Some(2), &[]);
    let service = bug_service(dir.path());
    let resolved = record_open_bug(&service, "proj-a", "resolved bug");
    record_open_bug(&service, "proj-a", "still open");
    resolve_fixed(&service, "proj-a", &resolved);

    let pending: &dyn Fn(&str) -> u64 = &|key| u64::from(key == "proj-a") * 3;
    let workers: &dyn Fn(&str) -> u64 = &|key| u64::from(key == "proj-b");
    let counters = ProjectCounters {
        pending_counts: Some(pending),
        open_bugs: Some(&service),
        worker_counts: Some(workers),
    };

    let projects = list_projects(&conn, &counters).expect("list projects");

    assert_eq!(projects.len(), 2);
    assert_eq!(projects[0].project_key, "proj-a");
    assert_eq!(projects[0].pending_decisions, 3, "pending closure is keyed");
    assert_eq!(projects[0].open_bugs, 1, "only open bugs are counted");
    assert_eq!(projects[0].open_bugs_source, CountsSource::BugKernel);
    assert_eq!(projects[0].running_workers, 0);
    assert_eq!(projects[1].project_key, "proj-b");
    assert_eq!(projects[1].pending_decisions, 0);
    assert_eq!(projects[1].open_bugs, 0);
    assert_eq!(projects[1].open_bugs_source, CountsSource::BugKernel);
    assert_eq!(projects[1].running_workers, 1);
}

#[test]
fn list_projects_without_counters_yields_zero_counts_and_unavailable_bug_source() {
    let dir = tempfile::tempdir().expect("tempdir");
    let conn = open_db(dir.path());
    register_project(&conn, "proj-a", "Project A", Some(1), &[]);

    let projects = list_projects(&conn, &ProjectCounters::default()).expect("list projects");

    let project = &projects[0];
    assert_eq!(project.pending_decisions, 0);
    assert_eq!(project.open_bugs, 0, "bug kernel not wired counts as zero");
    assert_eq!(project.open_bugs_source, CountsSource::Unavailable);
    assert_eq!(project.running_workers, 0);
}
