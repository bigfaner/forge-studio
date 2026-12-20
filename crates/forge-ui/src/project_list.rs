//! 项目切换清单读入口（studio-shell-common 3.1）：读模型 `list_projects`
//! 落地前过渡口径——枚举 forge 根下 projects/ 运行时目录（`project.runtime_dir`
//! 经 forge_dirs 解析，目录名即项目键），每项目三类计数与壳计数同口径。

use std::path::Path;
use std::sync::Arc;

use forge_infra::forge_dirs::{DirParams, DirSources, registry};
use forge_infra::ports::SystemClock;
use forge_mcp::db::open_forge_db;

use crate::shell_counts::project_counts;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectRow {
    pub key: String,
    pub title: String,
    pub pending: u64,
    pub bugs: u64,
    pub running: u64,
}

/// 项目清单读入口单一类型：读模型 `list_projects` 落地后整块替换实现。
pub type ProjectListSource = Arc<dyn Fn(&Path) -> Vec<ProjectRow> + Send + Sync>;

#[must_use]
pub fn list_projects(forge_root: &Path) -> Vec<ProjectRow> {
    let Some(keys) = runtime_project_keys(forge_root) else {
        return Vec::new();
    };
    let conn = open_forge_db(forge_root, &SystemClock).ok();
    let specs = conn
        .as_ref()
        .map(|conn| forge_spec::service::SpecService::from_shared(Arc::clone(conn)));
    keys.into_iter()
        .map(|key| {
            let mut row = ProjectRow {
                key: key.clone(),
                ..ProjectRow::default()
            };
            if let Some(specs) = &specs {
                let counts = project_counts(specs, &key);
                row.pending = counts.pending;
                row.bugs = counts.bugs;
                row.running = counts.running;
                row.title = project_title(specs, &key);
            }
            row
        })
        .collect()
}

fn runtime_project_keys(forge_root: &Path) -> Option<Vec<String>> {
    let root = forge_root.to_path_buf();
    let sources = DirSources {
        forge_home: root.clone(),
        workspace_root: root.clone(),
        project_root: root,
    };
    let dirs =
        forge_infra::forge_dirs::resolve(&registry(), &sources, &DirParams::default()).ok()?;
    let runtime = dirs.get("project.runtime_dir")?.dir.as_ref()?;
    let projects_root = runtime.parent()?;
    let mut keys: Vec<String> = subdirectories(projects_root);
    keys.sort();
    Some(keys)
}

fn subdirectories(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| dir.join(name).is_dir())
        .collect()
}

fn project_title(specs: &forge_spec::service::SpecService, project_key: &str) -> String {
    let shared = specs.shared_conn();
    let Ok(guard) = shared.lock() else {
        return String::new();
    };
    let Ok(mut statement) =
        guard.prepare("SELECT title FROM project_projects WHERE project_key = ?1")
    else {
        return String::new();
    };
    statement
        .query_row([project_key], |row| row.get::<_, String>(0))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use chrono::Utc;
    use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
    use forge_project::service::{BugService, RecordBugInput, SessionContext};
    use forge_spec::doc_writer::FsDocWriter;
    use forge_spec::machines::SpecStatus;
    use forge_spec::service::SpecService;
    use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};

    use super::*;

    struct TestClock;

    impl Clock for TestClock {
        fn now(&self) -> chrono::DateTime<Utc> {
            Utc::now()
        }
    }

    struct FailRunner;

    impl CommandRunner for FailRunner {
        fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
            Err(RunError {
                message: "test runner never runs".to_owned(),
            })
        }
    }

    fn runtime_dir(forge_root: &Path, key: &str) -> PathBuf {
        forge_root.join("projects").join(key)
    }

    fn seed_project_row(forge_root: &Path, key: &str, title: &str) {
        let conn = open_forge_db(forge_root, &TestClock).expect("建库");
        conn.lock()
            .expect("连接锁")
            .execute(
                "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                 VALUES (?1, ?1, ?2, '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                [key, title],
            )
            .expect("预置项目行");
    }

    #[test]
    fn empty_runtime_root_yields_no_rows() {
        let root = tempfile::tempdir().expect("临时根");
        assert_eq!(list_projects(root.path()).len(), 0);
    }

    #[test]
    fn rows_carry_title_and_counts_from_kernel_surfaces() {
        let root = tempfile::tempdir().expect("临时根");
        std::fs::create_dir_all(runtime_dir(root.path(), "proj-a")).expect("建项目目录");
        std::fs::create_dir_all(runtime_dir(root.path(), "proj-b")).expect("建项目目录");
        std::fs::write(root.path().join("projects").join("loose-file"), "").expect("杂文件不入选");
        seed_project_row(root.path(), "proj-a", "项目甲");
        seed_project_row(root.path(), "proj-b", "项目乙");

        let conn = open_forge_db(root.path(), &TestClock).expect("开库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: "proj-a".to_owned(),
                    slug: "pending-spec".to_owned(),
                    title: "待评审".to_owned(),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "G".to_owned(),
                        brief: None,
                        acs: vec!["AC".to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: None,
                },
                &FsDocWriter {
                    project_root: root.path().join("project"),
                },
                TestClock.now(),
            )
            .expect("建 spec");
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: "proj-a".to_owned(),
                    slug: "pending-spec".to_owned(),
                    to: SpecStatus::AwaitingApproval,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &FsDocWriter {
                    project_root: root.path().join("project"),
                },
                TestClock.now(),
            )
            .expect("流转 spec");
        let bugs =
            BugService::from_parts(Arc::clone(&conn), Arc::new(FailRunner), Arc::new(TestClock));
        bugs.record_bug(
            &RecordBugInput {
                project_key: "proj-b".to_owned(),
                summary: "开放缺陷".to_owned(),
                bug_desc: "描述".to_owned(),
                trigger_desc: "触发".to_owned(),
                expected: "预期".to_owned(),
                actual: "实际".to_owned(),
                suspected: None,
                error_type: None,
                recurrence_of: None,
                source_task_id: None,
                container_slug: None,
            },
            &SessionContext::default(),
        )
        .expect("记 bug");

        let rows = list_projects(root.path());
        assert_eq!(rows.len(), 2, "目录枚举按行给出，杂文件不入选");
        let a = rows
            .iter()
            .find(|row| row.key == "proj-a")
            .expect("proj-a 行");
        assert_eq!(a.title, "项目甲");
        assert_eq!(a.pending, 1, "待评审 spec 计入待裁决");
        assert_eq!(a.bugs, 0);
        assert_eq!(a.running, 0, "运行态读面未落地前恒 0");
        let b = rows
            .iter()
            .find(|row| row.key == "proj-b")
            .expect("proj-b 行");
        assert_eq!(b.title, "项目乙");
        assert_eq!(b.pending, 0);
        assert_eq!(b.bugs, 1, "开放 bug 计入红 pill");
    }

    #[test]
    fn rows_without_db_rows_keep_zero_counts_and_blank_title() {
        let root = tempfile::tempdir().expect("临时根");
        std::fs::create_dir_all(runtime_dir(root.path(), "orphan")).expect("建项目目录");
        let rows = list_projects(root.path());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, "orphan");
        assert_eq!(rows[0].title, "");
        assert_eq!(rows[0].pending, 0);
        assert_eq!(rows[0].bugs, 0);
    }
}
