//! project 行写径归 studio-read-faces 生产面、测试侧无 service 可经（项目登记与宿主校验互为前置），故经生产建库入口 open_forge_db 在此集中直插——全部测试侧种子 SQL 的单源。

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
