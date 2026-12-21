//! list_projects 读面：登记项目字段（键 / 名称 / 主工作区工作目录）与稳定排序。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::path::Path;

use forge_project::migrations::open_project_db;
use forge_project::projects::list_projects;
use rusqlite::params;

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

    let projects = list_projects(&conn).expect("list projects");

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

    let projects = list_projects(&conn).expect("list projects");

    let keys: Vec<&str> = projects.iter().map(|p| p.project_key.as_str()).collect();
    assert_eq!(keys, vec!["proj-first", "proj-mid", "proj-unsorted"]);

    let again = list_projects(&conn).expect("list again");
    let keys_again: Vec<&str> = again.iter().map(|p| p.project_key.as_str()).collect();
    assert_eq!(keys_again, keys, "ordering is stable across reads");
}

#[test]
fn list_projects_empty_registry_returns_empty_vec() {
    let dir = tempfile::tempdir().expect("tempdir");
    let conn = open_db(dir.path());

    let projects = list_projects(&conn).expect("list projects");

    assert!(projects.is_empty(), "empty registry yields empty vec");
}
