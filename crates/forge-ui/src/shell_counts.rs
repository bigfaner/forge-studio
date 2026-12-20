//! 壳级聚合计数（徽标 / 状态栏）：单一 `load_shell_counts` 入口，读模型
//! `shell_status` 落地后整块替换（studio-shell-common 2.3）。
//!
//! 过渡口径：待裁决 = spec（待评审 + 待验收）+ task（阻塞）+ bug（开放）逐项目求和；
//! 工人 / 槽位在 forge-dispatch 运行态读面落地前取静态槽位容量。

use std::path::Path;
use std::sync::Arc;

use forge_infra::ports::{SystemClock, SystemRunner};
use forge_project::repos::BugStatus;
use forge_project::service::{BugService, BugStatsInput};
use forge_spec::machines::SpecStatus;
use forge_spec::service::SpecService;
use forge_task::list::{TaskStatsInput, task_stats};

/// 调度槽位读面未落地前的静态容量（写进状态栏「M 槽位」）。
pub const SHELL_SLOT_CAPACITY: u64 = 4;

/// 写径失效令牌：内核写径完成后经 `Studio::invalidate` 上报的计数面。
/// 壳收到任一令牌都整份重读一次（读模型 `shell_status` 落地前无分面读）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellStatus {
    Pending,
    Workers,
}

/// 单项目三类计数（弹层行）：待裁决 = spec 待评审/待验收 + task 阻塞（不含
/// bug，bug 单独红 pill）；运行中在 forge-dispatch 运行态读面落地前恒 0。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProjectCounts {
    pub pending: u64,
    pub bugs: u64,
    pub running: u64,
}

/// 弹层行与壳聚合共用同一口径：壳的 pending = 单项目 pending + bugs 求和。
/// 连接经 `SpecService` 传递（forge-ui 不直依赖 forge-db，锁不跨调用持有）。
#[must_use]
pub fn project_counts(specs: &SpecService, project_key: &str) -> ProjectCounts {
    let shared = specs.shared_conn();
    let bugs = BugService::from_parts(
        Arc::clone(&shared),
        Arc::new(SystemRunner),
        Arc::new(SystemClock),
    );
    ProjectCounts {
        pending: spec_pending(specs, project_key) + blocked_tasks(specs, project_key),
        bugs: bug_open(&bugs, project_key),
        running: 0,
    }
}

fn blocked_tasks(specs: &SpecService, project_key: &str) -> u64 {
    let shared = specs.shared_conn();
    let Ok(guard) = shared.lock() else {
        return 0;
    };
    task_stats(
        &guard,
        &TaskStatsInput {
            project_key,
            slug: None,
        },
    )
    .map_or(0, |stats| {
        stats.by_status.get("blocked").copied().unwrap_or(0)
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShellCounts {
    pub pending: u64,
    pub workers: u64,
    pub slots: u64,
}

/// 逐项目分项求和：spec 待评审/待验收 + task 阻塞 + bug 开放。
/// 任一分项读失败按 0 收敛（壳级计数只装饰，不阻断首屏）。
#[must_use]
pub fn load_shell_counts(forge_root: &Path) -> ShellCounts {
    let zero = ShellCounts {
        pending: 0,
        workers: 0,
        slots: SHELL_SLOT_CAPACITY,
    };
    let Ok(conn) = forge_mcp::db::open_forge_db(forge_root, &SystemClock) else {
        return zero;
    };
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let keys = match conn.lock() {
        Ok(guard) => {
            let Ok(mut statement) =
                guard.prepare("SELECT project_key FROM project_projects WHERE archived = 0")
            else {
                return zero;
            };
            let Ok(keys) = statement
                .query_map([], |row| row.get::<_, String>(0))
                .map(|rows| rows.filter_map(Result::ok).collect::<Vec<String>>())
            else {
                return zero;
            };
            keys
        }
        Err(_) => return zero,
    };
    let mut pending = 0;
    for key in &keys {
        let counts = project_counts(&specs, key);
        pending += counts.pending + counts.bugs;
    }
    ShellCounts {
        pending,
        workers: 0,
        slots: SHELL_SLOT_CAPACITY,
    }
}

fn spec_pending(specs: &SpecService, project_key: &str) -> u64 {
    specs
        .list_specs(
            project_key,
            Some(&[SpecStatus::AwaitingApproval, SpecStatus::AwaitingAcceptance]),
        )
        .map_or(0, |rows| rows.len() as u64)
}

fn bug_open(bugs: &BugService, project_key: &str) -> u64 {
    let statuses = [BugStatus::Open];
    bugs.bug_stats(&BugStatsInput {
        project_key,
        status: &statuses,
        search: None,
        error_types: &[],
        recurrence_only: None,
    })
    .map_or(0, |stats| stats.by_status.values().sum())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
    use forge_spec::doc_writer::FsDocWriter;
    use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
    use forge_task::add::{BatchAddTaskItem, BatchAddTasksInput, batch_add_tasks};
    use forge_task::audit::AuditActor;
    use forge_task::machines::TaskStatus;
    use forge_task::transition::{TransitionInput, transition_human};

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

    fn create_spec(specs: &SpecService, writer: &FsDocWriter, key: &str, slug: &str) {
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: key.to_owned(),
                    slug: slug.to_owned(),
                    title: "计数夹具".to_owned(),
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
                writer,
                TestClock.now(),
            )
            .expect("建 spec");
    }

    fn transition_spec(
        specs: &SpecService,
        writer: &FsDocWriter,
        key: &str,
        slug: &str,
        to: SpecStatus,
    ) {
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

    #[test]
    fn empty_database_loads_zero_counts_with_static_slots() {
        let root = tempfile::tempdir().expect("临时根");
        forge_mcp::db::open_forge_db(root.path(), &TestClock).expect("建库");
        let counts = load_shell_counts(root.path());
        assert_eq!(
            counts,
            ShellCounts {
                pending: 0,
                workers: 0,
                slots: SHELL_SLOT_CAPACITY
            }
        );
    }

    #[test]
    fn pending_sums_spec_task_and_bug_across_projects() {
        let root = tempfile::tempdir().expect("临时根");
        let conn = forge_mcp::db::open_forge_db(root.path(), &TestClock).expect("建库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        seed_projects(&specs, &["proj-a", "proj-b"]);
        let writer = FsDocWriter {
            project_root: root.path().join("project"),
        };

        create_spec(&specs, &writer, "proj-a", "spec-approval");
        transition_spec(
            &specs,
            &writer,
            "proj-a",
            "spec-approval",
            SpecStatus::AwaitingApproval,
        );
        create_spec(&specs, &writer, "proj-b", "spec-draft");

        let guard = conn.lock().expect("连接锁");
        batch_add_tasks(
            &guard,
            &TestClock,
            &BatchAddTasksInput {
                project_key: "proj-a",
                slug: "tasks",
                spec_tiers: None,
                tasks: &[BatchAddTaskItem {
                    local_id: "blocked-1",
                    title: "阻塞卡",
                    brief: None,
                    acceptance_criteria_json: Some(r#"["计数夹具 AC"]"#),
                    priority: None,
                    tiers_json: Some(r#"["function"]"#),
                    scope_json: None,
                    context_json: None,
                    depends_on: &[],
                    before: &[],
                }],
            },
        )
        .expect("建任务");
        let mut cards = forge_task::list::list_tasks(
            &guard,
            &forge_task::list::ListTasksInput {
                project_key: "proj-a",
                slug: Some("tasks"),
                status_filter: &[],
                search: None,
                sort: forge_task::list::ListSort::Created,
            },
        )
        .expect("读任务");
        let task_id = cards.remove(0).task_id;
        transition_human(
            &guard,
            &TestClock,
            &TransitionInput {
                project_key: "proj-a",
                task_id: &task_id,
                to_status: TaskStatus::Blocked,
                reason: "夹具阻塞",
            },
            AuditActor::Core,
        )
        .expect("流转任务");
        drop(guard);

        let bugs =
            BugService::from_parts(Arc::clone(&conn), Arc::new(FailRunner), Arc::new(TestClock));
        bugs.record_bug(
            &forge_project::service::RecordBugInput {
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
            &forge_project::service::SessionContext::default(),
        )
        .expect("记 bug");

        let counts = load_shell_counts(root.path());
        assert_eq!(
            counts.pending, 3,
            "待评审 spec + 阻塞任务 + 开放 bug 计入，草稿 spec 不计入"
        );
    }
}
