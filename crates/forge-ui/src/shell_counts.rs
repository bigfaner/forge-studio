//! 壳级聚合计数（徽标 / 状态栏）：读模型 `shell_status` 一次调用装配
//! （studio-shell-common 2.3 / studio-read-faces G4）。
//! 失败按零收敛（壳级计数只装饰，不阻断首屏）。

use std::path::Path;

use forge_dispatch::studio_read::{ShellStatusInput, SqliteStudioReader, StudioReader};
use forge_infra::ports::SystemClock;
use forge_mcp::db::open_forge_db;
use forge_project::{ProjectCounters, list_projects as kernel_list_projects};

use crate::pages::project::tree_source::forge_db_path;

/// 写径失效令牌：内核写径完成后经 `Studio::invalidate` 上报的计数面。
/// 壳收到任一令牌都整份重读一次。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellStatus {
    Pending,
    Workers,
}

/// 壳级聚合：pending = 全项目待裁决四行之和（不含 bug，bug 为弹层行红 pill）；
/// workers / slots 与每项目计数同源于一次 `shell_status`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShellCounts {
    pub pending: u64,
    pub workers: u64,
    pub slots: u64,
}

/// 壳计数读入口单一类型（`CountsLoader` 注入缝）。
#[must_use]
pub fn load_shell_counts(forge_root: &Path) -> ShellCounts {
    let zero = ShellCounts::default();
    let Ok(conn) = open_forge_db(forge_root, &SystemClock) else {
        return zero;
    };
    let Ok(guard) = conn.lock() else {
        return zero;
    };
    let Ok(projects) = kernel_list_projects(&guard, &ProjectCounters::default()) else {
        return zero;
    };
    drop(guard);
    let project_keys = projects.into_iter().map(|p| p.project_key).collect();
    let reader = SqliteStudioReader::new(forge_db_path(forge_root));
    reader
        .shell_status(&ShellStatusInput { project_keys })
        .map_or(zero, |status| ShellCounts {
            pending: status.pending_total,
            workers: status.workers_running,
            slots: status.max_slots,
        })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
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
            Utc.with_ymd_and_hms(2026, 1, 15, 8, 0, 0)
                .single()
                .expect("固定时刻非法")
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

    fn seed_projects(specs: &SpecService, keys: &[&str]) {
        for key in keys {
            specs
                .shared_conn()
                .lock()
                .expect("连接锁")
                .execute(
                    "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                     VALUES ('p-' || ?1, ?1, '项目', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                    [key],
                )
                .expect("预置项目行");
        }
    }

    fn spec_to_awaiting_acceptance(
        specs: &SpecService,
        writer: &FsDocWriter,
        key: &str,
        slug: &str,
    ) {
        for to in [
            SpecStatus::AwaitingApproval,
            SpecStatus::Approved,
            SpecStatus::InProgress,
            SpecStatus::AwaitingAcceptance,
        ] {
            specs
                .transition_spec(
                    &TransitionSpecInput {
                        project_key: key.to_owned(),
                        slug: slug.to_owned(),
                        to,
                        note: None,
                        actor: TransitionActor::PluginTool,
                    },
                    writer,
                    TestClock.now(),
                )
                .expect("流转 spec");
        }
    }

    #[test]
    fn empty_database_loads_zero_counts_with_kernel_slots() {
        let root = tempfile::tempdir().expect("临时根");
        open_forge_db(root.path(), &TestClock).expect("建库");
        let counts = load_shell_counts(root.path());
        assert_eq!(
            counts,
            ShellCounts {
                pending: 0,
                workers: 0,
                slots: 4
            }
        );
    }

    #[test]
    fn pending_counts_awaiting_acceptance_spec_bug_stays_out_of_badge() {
        let root = tempfile::tempdir().expect("临时根");
        let conn = open_forge_db(root.path(), &TestClock).expect("建库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        seed_projects(&specs, &["proj-a", "proj-b"]);
        let writer = FsDocWriter {
            project_root: root.path().join("project"),
        };
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: "proj-a".to_owned(),
                    slug: "spec-awaiting".to_owned(),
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
        spec_to_awaiting_acceptance(&specs, &writer, "proj-a", "spec-awaiting");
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

        let counts = load_shell_counts(root.path());
        assert_eq!(
            counts.pending, 1,
            "待验收 spec 计入待裁决，开放 bug 不入徽标和"
        );
        assert_eq!(counts.workers, 0);
        assert_eq!(counts.slots, 4);
    }
}
