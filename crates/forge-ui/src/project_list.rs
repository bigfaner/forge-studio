//! 项目切换清单读入口（studio-shell-common 3.1）：登记项目走 forge-project
//! `list_projects` 读面（键 / 名称 / 主工作区），三类计数走读模型 `shell_status`
//! 同一投影，与壳徽标同值（studio-read-faces G4）。
//! 失败按空清单收敛（弹层只装饰，不阻断首屏）。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use forge_dispatch::studio_read::{ShellStatusInput, SqliteStudioReader, StudioReader};
use forge_infra::ports::SystemClock;
use forge_mcp::db::open_forge_db;
use forge_project::{ProjectCounters, list_projects as kernel_list_projects};

use crate::pages::project::tree_source::forge_db_path;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectRow {
    pub key: String,
    pub title: String,
    pub pending: u64,
    pub bugs: u64,
    pub running: u64,
}

/// 项目清单读入口单一类型：壳组合根经 `ProjectListSource` 注入。
pub type ProjectListSource = Arc<dyn Fn(&Path) -> Vec<ProjectRow> + Send + Sync>;

#[must_use]
pub fn list_projects(forge_root: &Path) -> Vec<ProjectRow> {
    let Ok(conn) = open_forge_db(forge_root, &SystemClock) else {
        return Vec::new();
    };
    let Ok(guard) = conn.lock() else {
        return Vec::new();
    };
    let Ok(summaries) = kernel_list_projects(&guard, &ProjectCounters::default()) else {
        return Vec::new();
    };
    drop(guard);
    let project_keys = summaries.iter().map(|s| s.project_key.clone()).collect();
    let reader = SqliteStudioReader::new(forge_db_path(forge_root));
    let by_key: HashMap<String, forge_dispatch::studio_read::ProjectStatus> =
        match reader.shell_status(&ShellStatusInput { project_keys }) {
            Ok(status) => status
                .projects
                .into_iter()
                .map(|project| (project.project_key.clone(), project))
                .collect(),
            Err(_) => HashMap::new(),
        };
    summaries
        .into_iter()
        .map(|summary| {
            let status = by_key.get(&summary.project_key);
            ProjectRow {
                key: summary.project_key,
                title: summary.title,
                pending: status.map_or(0, |s| s.pending),
                bugs: status.map_or(0, |s| s.open_bugs),
                running: status.map_or(0, |s| s.running_workers),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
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

    fn seed_project_row(root: &Path, key: &str, title: &str) {
        open_forge_db(root, &TestClock)
            .expect("建库")
            .lock()
            .expect("连接锁")
            .execute(
                "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                 VALUES (?1, ?1, ?2, '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                [key, title],
            )
            .expect("预置项目行");
    }

    #[test]
    fn empty_registry_yields_no_rows() {
        let root = tempfile::tempdir().expect("临时根");
        assert_eq!(list_projects(root.path()).len(), 0);
    }

    #[test]
    fn rows_carry_title_and_counts_from_read_faces() {
        let root = tempfile::tempdir().expect("临时根");
        seed_project_row(root.path(), "proj-a", "项目甲");
        seed_project_row(root.path(), "proj-b", "项目乙");
        let conn = open_forge_db(root.path(), &TestClock).expect("开库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        let writer = FsDocWriter {
            project_root: root.path().join("project"),
        };
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: "proj-a".to_owned(),
                    slug: "awaiting-spec".to_owned(),
                    title: "待验收".to_owned(),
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
                &writer,
                TestClock.now(),
            )
            .expect("建 spec");
        for to in [
            SpecStatus::AwaitingApproval,
            SpecStatus::Approved,
            SpecStatus::InProgress,
            SpecStatus::AwaitingAcceptance,
        ] {
            specs
                .transition_spec(
                    &TransitionSpecInput {
                        project_key: "proj-a".to_owned(),
                        slug: "awaiting-spec".to_owned(),
                        to,
                        note: None,
                        actor: TransitionActor::PluginTool,
                    },
                    &writer,
                    TestClock.now(),
                )
                .expect("流转 spec");
        }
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
        assert_eq!(rows.len(), 2, "登记项目按行给出");
        let a = rows
            .iter()
            .find(|row| row.key == "proj-a")
            .expect("proj-a 行");
        assert_eq!(a.title, "项目甲");
        assert_eq!(a.pending, 1, "待验收 spec 计入待裁决");
        assert_eq!(a.bugs, 0);
        assert_eq!(a.running, 0, "夹具无派发事件，运行中恒 0");
        let b = rows
            .iter()
            .find(|row| row.key == "proj-b")
            .expect("proj-b 行");
        assert_eq!(b.title, "项目乙");
        assert_eq!(b.pending, 0);
        assert_eq!(b.bugs, 1, "开放 bug 计入红 pill");
    }
}
