//! project 行写径归 studio-read-faces 生产面、测试侧无 service 可经（项目登记与宿主校验互为前置），故经生产建库入口 open_forge_db 在此集中直插——全部测试侧种子 SQL 的单源。
#![allow(dead_code, reason = "多个集成测试经 #[path] 复用本模块并各取子集函数")]

use std::path::Path;

use chrono::Utc;
use forge_compose::open_forge_db;
use forge_infra::ports::Clock;

struct SeedClock;

impl Clock for SeedClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

pub(crate) fn seed_project_row(forge_root: &Path, id: &str, project_key: &str, title: &str) {
    let forge_dir = forge_root.join("project").join(".forge");
    seed_project_row_at(forge_root, id, project_key, title, &forge_dir);
}

#[expect(
    clippy::expect_used,
    reason = "测试种子装配失败应立即 panic 暴露，而非静默降级"
)]
pub(crate) fn seed_project_row_at(
    forge_root: &Path,
    id: &str,
    project_key: &str,
    title: &str,
    forge_dir: &Path,
) {
    open_forge_db(forge_root, &SeedClock)
        .expect("种子开库")
        .lock()
        .expect("连接锁")
        .execute(
            "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [id, project_key, title, forge_dir.to_string_lossy().as_ref()],
        )
        .expect("预置项目行");
}

#[expect(
    clippy::expect_used,
    reason = "测试种子更新失败应立即 panic 暴露，而非静默降级"
)]
pub(crate) fn set_project_forge_dir(forge_root: &Path, project_key: &str, forge_dir: &Path) {
    open_forge_db(forge_root, &SeedClock)
        .expect("种子开库")
        .lock()
        .expect("连接锁")
        .execute(
            "UPDATE project_projects SET forge_dir = ?1 WHERE project_key = ?2",
            [forge_dir.to_string_lossy().as_ref(), project_key],
        )
        .expect("锚定项目行 forge_dir");
}

#[expect(
    clippy::expect_used,
    reason = "测试种子替换失败应立即 panic 暴露，而非静默降级"
)]
pub(crate) fn replace_default_project_row(
    forge_root: &Path,
    id: &str,
    title: &str,
    forge_dir: &Path,
    worktree_dir: &Path,
) {
    let conn = open_forge_db(forge_root, &SeedClock).expect("种子开库");
    let guard = conn.lock().expect("连接锁");
    guard
        .execute("DELETE FROM project_projects WHERE project_key = ''", [])
        .expect("清空走查项目行");
    let forge_dir_text = forge_dir.to_string_lossy().into_owned();
    let worktree_text = worktree_dir.to_string_lossy().into_owned();
    guard
        .execute(
            "INSERT INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES (?1, '', ?2, ?3, 0, ?4, 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [id, title, forge_dir_text.as_str(), worktree_text.as_str()],
        )
        .expect("预置默认走查项目行");
}

#[expect(
    clippy::expect_used,
    reason = "测试种子清场失败应立即 panic 暴露，而非静默降级"
)]
pub(crate) fn archive_shared_spec_tree(forge_root: &Path, archive_key: &str, keep: &[&str]) {
    let conn = open_forge_db(forge_root, &SeedClock).expect("清场开库");
    let guard = conn.lock().expect("连接锁");
    let keep_clause = if keep.is_empty() {
        String::new()
    } else {
        let quoted = keep
            .iter()
            .map(|slug| format!("'{slug}'"))
            .collect::<Vec<_>>()
            .join(", ");
        format!(" AND slug NOT IN ({quoted})")
    };
    guard
        .execute(
            &format!(
                "UPDATE spec_specs SET project_key = ?1
                 WHERE project_key = ''{keep_clause}"
            ),
            [archive_key],
        )
        .expect("归档共享 spec 行");
    guard
        .execute(
            "UPDATE spec_roadmaps SET project_key = ?1 WHERE project_key = ''",
            [archive_key],
        )
        .expect("归档共享 roadmap 行");
}

#[expect(
    clippy::expect_used,
    reason = "测试种子回收失败应立即 panic 暴露，而非静默降级"
)]
pub(crate) fn reclaim_xr_spec_tree(forge_root: &Path) {
    let conn = open_forge_db(forge_root, &SeedClock).expect("临时库打开失败");
    let guard = conn.lock().expect("夹具连接锁中毒");
    guard
        .execute(
            "UPDATE spec_specs SET project_key = ''
             WHERE slug LIKE 'xr-spec-%' AND project_key != ''",
            [],
        )
        .expect("回收 xr spec 行");
    guard
        .execute(
            "UPDATE spec_roadmaps SET project_key = ''
             WHERE slug IN ('xr-rm', 'xr-rm-b') AND project_key != ''",
            [],
        )
        .expect("回收 xr roadmap 行");
}

#[expect(
    clippy::expect_used,
    reason = "测试种子装配失败应立即 panic 暴露，而非静默降级"
)]
pub(crate) fn seed_project_workspace(forge_root: &Path, project_id: &str, ws_path: &str) {
    let workspace_id = format!("{project_id}-ws-main");
    open_forge_db(forge_root, &SeedClock)
        .expect("种子开库")
        .lock()
        .expect("连接锁")
        .execute(
            "INSERT OR IGNORE INTO project_workspaces (project_id, workspace_id, ws_path, member_role, bound_at, created_at)
             VALUES (?1, ?2, ?3, 'main', '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [project_id, workspace_id.as_str(), ws_path],
        )
        .expect("预置项目主工作区行");
}

#[expect(
    clippy::expect_used,
    reason = "测试种子清空失败应立即 panic 暴露，而非静默降级"
)]
pub(crate) fn clear_project_rows(forge_root: &Path) {
    open_forge_db(forge_root, &SeedClock)
        .expect("清空项目行开库")
        .lock()
        .expect("连接锁")
        .execute("DELETE FROM project_projects", [])
        .expect("清空项目行");
}
