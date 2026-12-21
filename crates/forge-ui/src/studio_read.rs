//! `StudioReader` 生产组合根（studio-read-faces 4.6）：生产读面的唯一构造点，
//! 壳与页面经构造参数注入 `SharedReader`，读走 `SqliteStudioReader` 的独立只读
//! 连接池（`forge_db::open_readonly`），不经 SharedConn、不与写事务共用连接。
//! 本文件是 forge-ui `src/` 内唯一允许 `open_forge_db` / `shared_conn()` 的组合根
//! （lint `forge-ui-no-shared-conn-read`）。

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use forge_compose::open_forge_db;
use forge_dispatch::studio_read::{ShellStatusInput, SqliteStudioReader, StudioReader};
use forge_infra::ports::SystemClock;
use forge_project::{ProjectCounters, ProjectSummary, list_projects as kernel_list_projects};

use crate::pages::project::tree_source::forge_db_path;
use crate::project_list::ProjectRow;
use crate::shell_counts::ShellCounts;

/// 壳级计数按项目粒度拆分的投影（spec G5：ShellStatus 按项目拆 key 缓存）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProjectCounts {
    pub pending: u64,
    pub open_bugs: u64,
    pub running_workers: u64,
}

/// 壳级计数一次读的完整结果：聚合计数 + 按项目拆分的同源投影（同一 `shell_status`
/// 调用返回，装配请求数仍为 1），页面实体据此把各项目逐个入缓存。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellCountsLoad {
    pub counts: ShellCounts,
    pub projects: Vec<(String, ProjectCounts)>,
}

/// 构造注入的读面句柄：页面与壳一律持有此 Arc，不自建连接。
pub type SharedReader = Arc<dyn StudioReader + Send + Sync>;

/// 组合根读面句柄（gpui Global）：壳组合根构造时登记一次，页面 build 经此取用，
/// 页面 build 期不能回读壳实体（gpui 禁止 update 中 read），故经全局句柄传递。
pub struct StudioReaderHandle(pub SharedReader);

impl gpui_kit::Global for StudioReaderHandle {}

impl std::fmt::Debug for StudioReaderHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StudioReaderHandle").finish_non_exhaustive()
    }
}

/// 生产读面单一构造点：独立只读连接池，与写径 SharedConn 无关。
#[must_use]
pub fn production_reader(forge_root: &Path) -> SharedReader {
    Arc::new(SqliteStudioReader::new(forge_db_path(forge_root)))
}

/// 降级诊断出口：一行一条结构化诊断文本（forge-mcp / forge-cli 的 stderr 缝同形）。
pub type ReadDiagSink = Arc<dyn Fn(&str) + Send + Sync>;

#[must_use]
pub fn stderr_diag_sink() -> &'static ReadDiagSink {
    static SINK: OnceLock<ReadDiagSink> = OnceLock::new();
    SINK.get_or_init(|| Arc::new(print_diag))
}

#[expect(
    clippy::print_stderr,
    reason = "结构化降级诊断按仓库惯例写标准错误（forge-mcp/forge-cli 同形）"
)]
fn print_diag(line: &str) {
    eprintln!("{line}");
}

/// 降级诊断行：读面名 + 项目键 + 错误码 + 明细；`none` 表示该失败点无 typed 错误码。
pub(crate) fn report_degraded(
    sink: &ReadDiagSink,
    face: &str,
    project_key: &str,
    code: &str,
    detail: &str,
) {
    sink(&format!(
        "studio-read degraded: face={face} project={project_key} code={code} detail={detail}\n"
    ));
}

/// 壳级读前置三步：任一失败记一条降级诊断后返回 None。
fn registered_projects(
    forge_root: &Path,
    face: &str,
    sink: &ReadDiagSink,
) -> Option<Vec<ProjectSummary>> {
    let conn = open_forge_db(forge_root, &SystemClock)
        .inspect_err(|error| report_degraded(sink, face, "-", "none", &error.to_string()))
        .ok()?;
    let guard = conn
        .lock()
        .inspect_err(|error| report_degraded(sink, face, "-", "none", &error.to_string()))
        .ok()?;
    let projects = kernel_list_projects(&guard, &ProjectCounters::default())
        .inspect_err(|error| report_degraded(sink, face, "-", "none", &error.to_string()))
        .ok()?;
    drop(guard);
    Some(projects)
}

/// 壳级计数读入口：登记项目走内核读面，聚合计数走读模型 `shell_status` 一次调用
/// （studio-shell-common 2.3），同一次返回按项目粒度拆成投影供缓存种子。
/// 失败按零收敛（壳级计数只装饰，不阻断首屏），失败分支经 sink 记结构化诊断。
#[must_use]
pub fn load_shell_counts(
    forge_root: &Path,
    reader: &SharedReader,
    sink: &ReadDiagSink,
) -> ShellCountsLoad {
    let zero = ShellCountsLoad::default();
    let Some(projects) = registered_projects(forge_root, "load_shell_counts", sink) else {
        return zero;
    };
    let project_keys: Vec<String> = projects.into_iter().map(|p| p.project_key).collect();
    let project_field = if project_keys.is_empty() {
        "-".to_owned()
    } else {
        project_keys.join(",")
    };
    reader
        .shell_status(&ShellStatusInput { project_keys })
        .map_or_else(
            |error| {
                report_degraded(
                    sink,
                    "load_shell_counts",
                    &project_field,
                    error.code(),
                    &error.to_string(),
                );
                zero
            },
            |status| ShellCountsLoad {
                counts: ShellCounts {
                    pending: status.pending_total,
                    workers: status.workers_running,
                    slots: status.max_slots,
                },
                projects: status
                    .projects
                    .into_iter()
                    .map(|project| {
                        (
                            project.project_key.clone(),
                            ProjectCounts {
                                pending: project.pending,
                                open_bugs: project.open_bugs,
                                running_workers: project.running_workers,
                            },
                        )
                    })
                    .collect(),
            },
        )
}

/// 单项目壳计数读入口（spec G5：按 (kind=ShellStatus, key=project) 精确重读）。
/// 失败按零收敛，与 `load_shell_counts` 同口径。
#[must_use]
pub fn shell_project_counts(reader: &SharedReader, project_key: &str) -> ProjectCounts {
    reader
        .shell_status(&ShellStatusInput {
            project_keys: vec![project_key.to_owned()],
        })
        .ok()
        .and_then(|status| {
            status
                .projects
                .into_iter()
                .find(|project| project.project_key == project_key)
        })
        .map_or(ProjectCounts::default(), |project| ProjectCounts {
            pending: project.pending,
            open_bugs: project.open_bugs,
            running_workers: project.running_workers,
        })
}

/// 项目清单读入口：登记项目走 forge-project `list_projects` 读面（键 / 名称 /
/// 主工作区），三类计数走读模型 `shell_status` 同一投影，与壳徽标同值
/// （studio-shell-common 3.1）。失败按空清单收敛（弹层只装饰，不阻断首屏），
/// 失败分支经 sink 记结构化诊断。
#[must_use]
pub fn list_projects(
    forge_root: &Path,
    reader: &SharedReader,
    sink: &ReadDiagSink,
) -> Vec<ProjectRow> {
    let Some(summaries) = registered_projects(forge_root, "list_projects", sink) else {
        return Vec::new();
    };
    let project_field = if summaries.is_empty() {
        "-".to_owned()
    } else {
        summaries
            .iter()
            .map(|s| s.project_key.clone())
            .collect::<Vec<_>>()
            .join(",")
    };
    let project_keys = summaries.iter().map(|s| s.project_key.clone()).collect();
    let by_key: HashMap<String, forge_dispatch::studio_read::ProjectStatus> =
        match reader.shell_status(&ShellStatusInput { project_keys }) {
            Ok(status) => status
                .projects
                .into_iter()
                .map(|project| (project.project_key.clone(), project))
                .collect(),
            Err(error) => {
                report_degraded(
                    sink,
                    "list_projects",
                    &project_field,
                    error.code(),
                    &error.to_string(),
                );
                HashMap::new()
            }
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
    use std::path::Path;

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

    fn reader_of(root: &Path) -> SharedReader {
        production_reader(root)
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
        let counts = load_shell_counts(root.path(), &reader_of(root.path()), stderr_diag_sink());
        assert_eq!(
            counts.counts,
            ShellCounts {
                pending: 0,
                workers: 0,
                slots: 4
            }
        );
        assert!(counts.projects.is_empty(), "空登记清单无按项目拆分投影");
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

        let counts = load_shell_counts(root.path(), &reader_of(root.path()), stderr_diag_sink());
        assert_eq!(
            counts.counts.pending, 1,
            "待验收 spec 计入待裁决，开放 bug 不入徽标和"
        );
        assert_eq!(counts.counts.workers, 0);
        assert_eq!(counts.counts.slots, 4);
        let b = counts
            .projects
            .iter()
            .find(|(key, _)| key == "proj-b")
            .expect("proj-b 投影");
        assert_eq!(b.1.pending, 0, "开放 bug 不入 pending");
        let a = counts
            .projects
            .iter()
            .find(|(key, _)| key == "proj-a")
            .expect("proj-a 投影");
        assert_eq!(a.1.pending, 1, "按项目拆 key：proj-a 持有自身待裁决数");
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
        assert_eq!(
            list_projects(root.path(), &reader_of(root.path()), stderr_diag_sink()),
            Vec::new()
        );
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

        let rows = list_projects(root.path(), &reader_of(root.path()), stderr_diag_sink());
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
