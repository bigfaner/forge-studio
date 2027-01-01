//! studio_read 十三读模型集成测：真实临时库（五域）+ 小规模夹具，逐读模型断言
//! 字段齐全、固定排序与分页 total；attempt 流经生产写径造数（claim_step →
//! worker_started → submit），既有 Bug 行夹具沿用直插先例，bug 台账三面
//! 经 BugService 写径（record_bug / resolve_bug）造数并与同库同参读面对齐。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]
#![expect(clippy::panic, reason = "集成测试断言失败以 panic 表达")]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::events::{DispatchAppend, EventLog, EventType};
use forge_dispatch::studio_read::{
    AttemptPageInput, BugCard, BugIdInput, BugSort, BugStatsInput, ListBugsInput, OverviewInput,
    ProjectInput, ProjectTreeInput, ReadError, RoadmapXrayInput, ShellStatusInput, SpecCardsInput,
    SpecDetailInput, SqliteStudioReader, StudioReadInput, StudioReader, TaskDetailCardInput,
    WorkerDetailInput, awaiting_items,
};
use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::{ObjectiveStatus, SpecStatus};
use forge_spec::milestone::{AcEntryInput, CreateMilestoneInput, TransitionMilestoneInput};
use forge_spec::roadmap::{CreateRoadmapInput, TransitionRoadmapInput};
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_task::add::{AddTaskInput, add_task};
use forge_task::submit::RuntimeEvidence;

mod support;

use support::{FixedClock, open_forge_db};

const KEY: &str = "proj-a";
const OTHER_KEY: &str = "proj-b";
const SESSION: &str = "claude-code:session-42";
const COMMIT: &str = "abc1234567890";

fn clock_at(rfc3339: &str) -> FixedClock {
    FixedClock(
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("fixed instant")
            .with_timezone(&Utc),
    )
}

struct Harness {
    dir: tempfile::TempDir,
    shared: forge_db::SharedConn,
    reader: SqliteStudioReader,
    running_task_id: String,
}

fn lock(shared: &forge_db::SharedConn) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
    shared.lock().expect("conn lock")
}

/// project_bugs 列清单单一来源：建表 DDL、PRAGMA 守卫断言与全列回读夹具都从
/// 这份清单生成，测试内不再有第二份 schema 手抄。列名与列序镜像 forge-project
/// `project_bugs` 迁移的 v2 形制（布尔位 = NOT NULL）；schema 权威在
/// forge-project 迁移本身，读模型镜像漂移由 parity 测试拦截。
const PROJECT_BUGS_COLUMNS: [(&str, bool); 27] = [
    ("id", true),
    ("project_key", true),
    ("summary", true),
    ("bug_desc", true),
    ("trigger_desc", true),
    ("expected", true),
    ("actual", true),
    ("suspected", false),
    ("error_type", false),
    ("bug_status", true),
    ("commit_hash", false),
    ("worktree", false),
    ("branch", false),
    ("unresolved_reason", false),
    ("fix_approach", false),
    ("close_reason", false),
    ("close_kind", false),
    ("duplicate_of", false),
    ("source_task_id", false),
    ("recurrence_of", false),
    ("container_slug", false),
    ("report_session_id", false),
    ("fix_session_id", false),
    ("fixer", false),
    ("reporter", true),
    ("created_at", true),
    ("updated_at", true),
];

/// project 域表在 forge-dispatch 无 service 面（bug 三面经 forge-project 读函数），
/// 建表 DDL 由 PROJECT_BUGS_COLUMNS 生成（tree_source seed_project_row 同先例）。
fn seed_bug_table(conn: &rusqlite::Connection) {
    let columns = PROJECT_BUGS_COLUMNS
        .iter()
        .map(|(name, required)| {
            if *required {
                format!("{name} TEXT NOT NULL")
            } else {
                format!("{name} TEXT")
            }
        })
        .collect::<Vec<_>>()
        .join(",\n            ");
    conn.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS project_bugs (\n            {columns}\n        );"
    ))
    .expect("seed project_bugs table");
}

fn fixture_bug_value(name: &str) -> String {
    match name {
        "id" => "bug-full".to_owned(),
        "project_key" => KEY.to_owned(),
        "bug_status" => "open".to_owned(),
        "container_slug" => "spec-linked-a".to_owned(),
        "reporter" => "tester".to_owned(),
        "created_at" | "updated_at" => "2026-06-01T08:05:00.000Z".to_owned(),
        other => format!("{other}-值"),
    }
}

/// 全列回读夹具：按清单逐列喂哨兵值，任何一列在读模型链路上丢失都会红。
fn seed_bug_full(conn: &rusqlite::Connection) -> HashMap<&'static str, String> {
    let values: HashMap<&'static str, String> = PROJECT_BUGS_COLUMNS
        .iter()
        .map(|(name, _)| (*name, fixture_bug_value(name)))
        .collect();
    let columns = PROJECT_BUGS_COLUMNS
        .iter()
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(", ");
    let slots = (1..=PROJECT_BUGS_COLUMNS.len())
        .map(|slot| format!("?{slot}"))
        .collect::<Vec<_>>()
        .join(", ");
    let bind: Vec<&str> = PROJECT_BUGS_COLUMNS
        .iter()
        .map(|(name, _)| values[name].as_str())
        .collect();
    conn.execute(
        &format!("INSERT INTO project_bugs ({columns}) VALUES ({slots})"),
        rusqlite::params_from_iter(bind),
    )
    .expect("seed full bug row");
    values
}

fn seed_bug(
    conn: &rusqlite::Connection,
    project_key: &str,
    bug_id: &str,
    status: &str,
    container_slug: &str,
) {
    conn.execute(
        "INSERT INTO project_bugs (id, project_key, summary, bug_desc, trigger_desc, expected, actual, bug_status, container_slug, reporter, created_at, updated_at)
         VALUES (?1, ?2, '摘要', '描述', '触发', '预期', '实际', ?3, ?4, 'tester', '2026-06-01T08:00:00.000Z', '2026-06-01T08:00:00.000Z')",
        rusqlite::params![bug_id, project_key, status, container_slug],
    )
    .expect("seed bug row");
}

fn fixture() -> Harness {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("forge.db");
    let shared = open_forge_db(&db_path);
    {
        let conn = lock(&shared);
        seed_bug_table(&conn);
        seed_bug(&conn, KEY, "bug-1", "open", "spec-linked-a");
    }
    let writer = FsDocWriter {
        project_root: dir.path().to_path_buf(),
    };
    build_spec_chain(&shared, &writer);
    let running_task_id = build_task_chain(&shared);
    let reader = SqliteStudioReader::new(&db_path);
    Harness {
        dir,
        shared,
        reader,
        running_task_id,
    }
}

fn build_spec_chain(shared: &forge_db::SharedConn, writer: &FsDocWriter) {
    let specs = SpecService::from_shared(Arc::clone(shared));
    let at = |t: &str| clock_at(t).now();
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: KEY.to_owned(),
                slug: "roadmap-a".to_owned(),
                title: "路线图甲".to_owned(),
                brief: None,
                ac_entries: Some(vec![roadmap_ac_entry("判据甲一")]),
            },
            at("2026-06-01T07:00:00.000Z"),
        )
        .expect("create roadmap");
    let milestone = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: "里程碑甲一".to_owned(),
                brief: Some("里程碑简报".to_owned()),
                ac_entries: Some(vec![milestone_ac_entry("判据甲一")]),
            },
            at("2026-06-01T07:10:00.000Z"),
        )
        .expect("create milestone");
    for (slug, milestone_id) in [
        ("spec-linked-a", Some(&milestone.id)),
        ("spec-linked-b", Some(&milestone.id)),
        ("spec-standalone", None),
    ] {
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: KEY.to_owned(),
                    slug: slug.to_owned(),
                    title: format!("规格 {slug}"),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "G1".to_owned(),
                        brief: None,
                        acs: vec![ac_criterion(slug)],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: milestone_id.cloned(),
                },
                writer,
                at("2026-06-01T07:20:00.000Z"),
            )
            .expect("create spec");
    }
    specs
        .transition_spec(
            &TransitionSpecInput {
                project_key: KEY.to_owned(),
                slug: "spec-linked-a".to_owned(),
                to: SpecStatus::AwaitingApproval,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            writer,
            at("2026-06-01T07:30:00.000Z"),
        )
        .expect("transition spec");
}

/// 同级夹具：同路线图下追加兄弟里程碑甲二及其下属 spec 并带 note 流转，
/// 用于修订记录读面的本级收窄与 note 列断言，不影响共享 fixture 的其他计数。
fn build_sibling_history(fx: &Harness) {
    let specs = SpecService::from_shared(Arc::clone(&fx.shared));
    let writer = FsDocWriter {
        project_root: fx.dir.path().to_path_buf(),
    };
    let at = |t: &str| clock_at(t).now();
    specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap_id(fx),
                title: "里程碑甲二".to_owned(),
                brief: None,
                ac_entries: None,
            },
            at("2026-06-01T08:00:00.000Z"),
        )
        .expect("create sibling milestone");
    let sibling_milestone_id: String = {
        let guard = lock(&fx.shared);
        guard
            .query_row(
                "SELECT id FROM spec_milestones WHERE title = '里程碑甲二'",
                [],
                |row| row.get(0),
            )
            .expect("sibling milestone id")
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: KEY.to_owned(),
                slug: "spec-sibling".to_owned(),
                title: "规格 spec-sibling".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec!["判据兄一".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: Some(sibling_milestone_id),
            },
            &writer,
            at("2026-06-01T08:10:00.000Z"),
        )
        .expect("create sibling spec");
    specs
        .transition_spec(
            &TransitionSpecInput {
                project_key: KEY.to_owned(),
                slug: "spec-sibling".to_owned(),
                to: SpecStatus::AwaitingApproval,
                note: Some("审核备注".to_owned()),
                actor: TransitionActor::PluginTool,
            },
            &writer,
            at("2026-06-01T08:20:00.000Z"),
        )
        .expect("transition sibling spec with note");
}

fn roadmap_ac_entry(criterion: &str) -> forge_spec::roadmap::AcEntryInput {
    forge_spec::roadmap::AcEntryInput {
        id: None,
        criterion: criterion.to_owned(),
        address: None,
    }
}

fn milestone_ac_entry(criterion: &str) -> AcEntryInput {
    AcEntryInput {
        id: None,
        criterion: criterion.to_owned(),
        address: None,
    }
}

fn ac_criterion(slug: &str) -> String {
    match slug {
        "spec-linked-a" => "判据甲一".to_owned(),
        "spec-linked-b" => "判据乙一".to_owned(),
        _ => "判据独一".to_owned(),
    }
}

fn add_task_at(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
    slug: &str,
    local_title: &str,
    criterion: Option<&str>,
) -> forge_task::add::AddTaskResult {
    let guard = lock(shared);
    let ac_json = criterion.map(|criterion| serde_json::json!([criterion]).to_string());
    add_task(
        &guard,
        clock,
        &AddTaskInput {
            project_key: KEY,
            slug,
            title: local_title,
            brief: Some("夹具简报"),
            acceptance_criteria_json: ac_json.as_deref(),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("add fixture task")
}

fn add_task_with_deps(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
    slug: &str,
    local_title: &str,
    depends_on: &[&str],
) -> forge_task::add::AddTaskResult {
    let guard = lock(shared);
    add_task(
        &guard,
        clock,
        &AddTaskInput {
            project_key: KEY,
            slug,
            title: local_title,
            brief: Some("夹具简报"),
            acceptance_criteria_json: None,
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on,
            source_task: None,
            block_source: false,
        },
    )
    .expect("add fixture task with deps")
}

fn claim(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
    slug: &str,
) -> forge_dispatch::claim::ClaimedReceipt {
    let mut guard = lock(shared);
    let receipt = claim_step(
        &mut guard,
        clock,
        &ClaimStepInput {
            project_key: KEY,
            slug,
            session_id: SESSION,
            worktree: None,
        },
    )
    .expect("claim step");
    match receipt {
        ClaimReceipt::Claimed(claimed) => claimed,
        other => panic!("expected Claimed, got {other:?}"),
    }
}

fn settled_event(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
    attempt_id: &str,
    local_id: &str,
) {
    let guard = lock(shared);
    EventLog::new(&guard, clock)
        .append(&DispatchAppend {
            project_key: KEY.to_owned(),
            slug: Some("spec-linked-a".to_owned()),
            event_type: EventType::AttemptSettled,
            entity_id: Some(attempt_id.to_owned()),
            session_id: Some(SESSION.to_owned()),
            payload: serde_json::json!({
                "task_id": attempt_id,
                "local_id": local_id,
                "terminal_status": "completed"
            }),
        })
        .expect("append attempt.settled");
}

fn worker_started(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
    attempt_id: &str,
    worker: &str,
) {
    let guard = lock(shared);
    EventLog::new(&guard, clock)
        .append(&DispatchAppend {
            project_key: KEY.to_owned(),
            slug: Some("spec-linked-a".to_owned()),
            event_type: EventType::AttemptWorkerStarted,
            entity_id: Some(attempt_id.to_owned()),
            session_id: Some(SESSION.to_owned()),
            payload: serde_json::json!({ "worker_id": worker }),
        })
        .expect("append worker_started");
}

fn submit_success(shared: &forge_db::SharedConn, clock: &FixedClock, slug: &str, local_id: &str) {
    settle(shared, clock, slug, local_id, true, &[], None);
}

/// 结算夹具：met 可变；`artifacts` 非空时按 internal-api 档带真机证据
/// （产物文件须先落在 `checkout_root` 下，过结算门的盘上存在性核验）。
fn settle(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
    slug: &str,
    local_id: &str,
    met: bool,
    artifacts: &[&str],
    checkout_root: Option<&std::path::Path>,
) {
    let mut guard = lock(shared);
    let ac_json: String = guard
        .query_row(
            "SELECT IFNULL(ac_json, '[]') FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
            rusqlite::params![KEY, slug, local_id],
            |row| row.get(0),
        )
        .expect("task ac_json");
    let criteria: Vec<String> = serde_json::from_str(&ac_json).expect("ac_json shape");
    let ac_results = serde_json::json!(
        criteria
            .iter()
            .map(|criterion| serde_json::json!({ "criterion": criterion, "met": met }))
            .collect::<Vec<_>>()
    )
    .to_string();
    let evidence = (!artifacts.is_empty()).then_some(RuntimeEvidence {
        face: "internal-api",
        artifacts,
        integration: artifacts,
        unit: &[],
        note: None,
    });
    forge_task::submit::submit(
        &mut guard,
        clock,
        &forge_task::submit::SubmitInput {
            project_key: KEY,
            slug,
            local_id,
            result: forge_task::submit::SubmitResult::Success,
            summary: Some("夹具结算"),
            blocked: None,
            ac_results_json: Some(&ac_results),
            commit_hash: Some(COMMIT),
            files: None,
            file_groups: None,
            gates: Some(forge_task::submit::SettlementGates {
                compile: Some(true),
                fmt: Some(true),
                lint: Some(true),
                test: Some(true),
                coverage: None,
            }),
            evidence,
            evidence_debt: None,
            checkout_root: checkout_root.map(|root| root.to_str().expect("utf8 root")),
            session_id: Some(SESSION),
            key_decisions: &[],
            notes: None,
        },
    )
    .expect("submit fixture task");
}

fn settle_blocked(shared: &forge_db::SharedConn, clock: &FixedClock, slug: &str, local_id: &str) {
    let mut guard = lock(shared);
    forge_task::submit::submit(
        &mut guard,
        clock,
        &forge_task::submit::SubmitInput {
            project_key: KEY,
            slug,
            local_id,
            result: forge_task::submit::SubmitResult::Blocked,
            summary: None,
            blocked: Some(forge_task::submit::BlockedInfo {
                reason: "夹具受阻",
                kind: None,
                recurrence_of: None,
            }),
            ac_results_json: None,
            commit_hash: None,
            files: None,
            file_groups: None,
            gates: None,
            evidence: None,
            evidence_debt: None,
            checkout_root: None,
            session_id: Some(SESSION),
            key_decisions: &[],
            notes: None,
        },
    )
    .expect("blocked submit fixture task");
}

/// 复用结算生命周期：completed → interrupted（人工面）→ pending（工具面）。
fn reopen_completed_task(shared: &forge_db::SharedConn, clock: &FixedClock, task_id: &str) {
    let guard = lock(shared);
    for (to, reason) in [
        (forge_task::machines::TaskStatus::Interrupted, "复核重开"),
        (forge_task::machines::TaskStatus::Pending, "重排队列"),
    ] {
        forge_task::transition::transition_human(
            &guard,
            clock,
            &forge_task::transition::TransitionInput {
                project_key: KEY,
                task_id,
                to_status: to,
                reason,
            },
            forge_task::audit::AuditActor::PluginTool,
        )
        .expect("reopen transition");
    }
}

fn local_id_of(shared: &forge_db::SharedConn, title: &str) -> String {
    lock(shared)
        .query_row(
            "SELECT local_id FROM task_tasks WHERE project_key = ?1 AND title = ?2",
            rusqlite::params![KEY, title],
            |row| row.get(0),
        )
        .expect("fixture local id")
}

fn task_id_of_local(shared: &forge_db::SharedConn, slug: &str, local_id: &str) -> String {
    lock(shared)
        .query_row(
            "SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
            rusqlite::params![KEY, slug, local_id],
            |row| row.get(0),
        )
        .expect("fixture task id")
}

fn goal_status_of(shared: &forge_db::SharedConn, slug: &str) -> String {
    lock(shared)
        .query_row(
            "SELECT g.goal_status FROM spec_goals g JOIN spec_specs s ON s.id = g.spec_id
             WHERE s.project_key = ?1 AND s.slug = ?2",
            rusqlite::params![KEY, slug],
            |row| row.get(0),
        )
        .expect("goal status")
}

/// 生产中由结算钩子（forge_dispatch::settle）触发；夹具直呼同一公开入口，
/// 以 goal 推进 / 回退旁证 `project_criterion` 与读面 AC 投影同口径。
fn run_settlement_linkage(shared: &forge_db::SharedConn, clock: &FixedClock, slug: &str) {
    let guard = lock(shared);
    forge_dispatch::linkage::advance_on_settlement(&guard, clock, KEY, slug)
        .expect("advance on settlement");
}

fn build_task_chain(shared: &forge_db::SharedConn) -> String {
    let t1 = clock_at("2026-06-01T08:00:00.000Z");
    let t2 = clock_at("2026-06-01T09:00:00.000Z");
    let t3 = clock_at("2026-06-01T10:00:00.000Z");
    let t4 = clock_at("2026-06-01T11:00:00.000Z");
    let t5 = clock_at("2026-06-01T12:00:00.000Z");
    let t6 = clock_at("2026-06-01T13:00:00.000Z");
    add_task_at(shared, &t1, "spec-linked-a", "任务甲一", Some("判据甲一"));
    add_task_at(shared, &t2, "spec-linked-a", "任务甲二", None);
    add_task_at(shared, &t3, "spec-linked-b", "任务乙一", Some("判据乙一"));

    let attempt_1 = claim(shared, &t4, "spec-linked-a");
    worker_started(shared, &t4, attempt_1.attempt_id.as_str(), "w1");
    submit_success(shared, &t5, "spec-linked-a", "1.1");
    settled_event(shared, &t5, attempt_1.attempt_id.as_str(), "1.1");

    let attempt_2 = claim(shared, &t6, "spec-linked-a");
    worker_started(shared, &t6, attempt_2.attempt_id.as_str(), "w2");
    attempt_2.task_id
}

#[test]
fn shell_status_aggregates_counts_per_project() {
    let fx = fixture();
    let status = fx
        .reader
        .shell_status(&ShellStatusInput {
            project_keys: vec![KEY.to_owned(), OTHER_KEY.to_owned()],
        })
        .expect("shell_status");
    assert_eq!(status.projects.len(), 2);
    assert_eq!(status.projects[0].project_key, KEY);
    assert_eq!(status.projects[0].open_bugs, 1);
    assert_eq!(status.projects[0].running_workers, 1);
    assert_eq!(status.projects[0].pending, 1);
    assert_eq!(status.projects[1].open_bugs, 0);
    assert_eq!(status.pending_total, 1);
    assert_eq!(status.workers_running, 1);
    assert_eq!(status.max_slots, 4);
}

/// 负向用例（家族守卫）：有待验收 spec 与已结算任务、无运行工人
/// 会话时，workers 计数必须为 0——运行工人只认「open attempt + worker 启动信号
/// + 任务 in_progress」三者齐备。
#[test]
fn shell_workers_zero_with_awaiting_spec_and_no_running_session() {
    let fx = fixture();
    let at = clock_at("2026-06-01T14:00:00.000Z");
    let writer = FsDocWriter {
        project_root: fx.dir.path().to_path_buf(),
    };
    let (attempt_id, running_local_id): (String, String) = {
        let guard = lock(&fx.shared);
        let attempt = guard
            .query_row(
                "SELECT entity_id FROM dispatch_events
                 WHERE stream = 'attempt' AND event_type = 'attempt.claimed'
                   AND json_extract(payload_json, '$.task_id') = ?1
                 ORDER BY seq DESC LIMIT 1",
                rusqlite::params![fx.running_task_id],
                |row| row.get(0),
            )
            .expect("运行尝试 id");
        let local = guard
            .query_row(
                "SELECT local_id FROM task_tasks WHERE id = ?1",
                rusqlite::params![fx.running_task_id],
                |row| row.get(0),
            )
            .expect("运行任务 local_id");
        (attempt, local)
    };
    submit_success(&fx.shared, &at, "spec-linked-a", &running_local_id);
    settled_event(&fx.shared, &at, &attempt_id, &running_local_id);
    let specs = SpecService::from_shared(Arc::clone(&fx.shared));
    for to in [
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
    ] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: KEY.to_owned(),
                    slug: "spec-standalone".to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                at.now(),
            )
            .expect("流转待验收 spec");
    }

    let status = fx
        .reader
        .shell_status(&ShellStatusInput {
            project_keys: vec![KEY.to_owned()],
        })
        .expect("shell_status");
    assert_eq!(
        status.pending_total, 2,
        "待评审 spec 与待验收 spec 均计入待裁决"
    );
    assert_eq!(status.workers_running, 0, "无运行工人会话，workers 为 0");
    assert_eq!(status.projects[0].running_workers, 0);
}

#[test]
fn shell_pending_matches_spec_service_awaiting_items() {
    let fx = fixture();
    {
        let specs = SpecService::from_shared(Arc::clone(&fx.shared));
        let at = |t: &str| clock_at(t).now();
        specs
            .transition_milestone(
                &TransitionMilestoneInput {
                    milestone_id: milestone_id(&fx),
                    to: ObjectiveStatus::AwaitingAcceptance,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                at("2026-06-01T14:00:00.000Z"),
            )
            .expect("acceptance milestone");
    }
    let status = fx
        .reader
        .shell_status(&ShellStatusInput {
            project_keys: vec![KEY.to_owned()],
        })
        .expect("shell_status");
    let specs = SpecService::from_shared(Arc::clone(&fx.shared));
    let awaiting = specs.list_awaiting_acceptance(KEY).expect("awaiting items");
    let approval = specs.list_awaiting_approval(KEY).expect("approval items");
    assert_eq!(
        u64::try_from(awaiting.len() + approval.len()).unwrap_or(u64::MAX),
        status.pending_total
    );
    assert_eq!(awaiting.len(), 1);
    assert_eq!(approval.len(), 1);
}

fn milestone_id(fx: &Harness) -> String {
    let guard = lock(&fx.shared);
    guard
        .query_row(
            "SELECT id FROM spec_milestones WHERE title = '里程碑甲一'",
            [],
            |row| row.get::<_, String>(0),
        )
        .expect("milestone id")
}

/// 列清单 parity：PRAGMA table_info 的列名、列序与 NOT NULL 形制必须与
/// studio_read 镜像清单逐一相等；再经全列哨兵回读证明读模型链
/// （BUG_COLUMNS → map_bug_row → BugCard）覆盖清单全部列。
#[test]
fn project_bugs_columns_parity_with_read_mirror() {
    let fx = fixture();
    let expected_card = expected_full_bug_card(&seed_bug_full(&lock(&fx.shared)));
    let view = fx
        .reader
        .milestone_view(&fx_reader_milestone_input(&fx))
        .expect("milestone_view");
    let card = view
        .bugs
        .iter()
        .find(|bug| bug.id == "bug-full")
        .expect("full bug in milestone view");
    assert_eq!(card, &expected_card);

    let guard = lock(&fx.shared);
    let mut statement = guard
        .prepare("PRAGMA table_info(project_bugs)")
        .expect("pragma table_info");
    let columns = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(1)?, row.get::<_, i64>(3)?))
        })
        .expect("query pragma")
        .collect::<Result<Vec<_>, _>>()
        .expect("pragma rows");
    let expected = PROJECT_BUGS_COLUMNS
        .iter()
        .map(|(name, required)| ((*name).to_owned(), i64::from(*required)))
        .collect::<Vec<_>>();
    assert_eq!(columns, expected, "project_bugs 列清单与镜像守卫漂移");
}

fn expected_full_bug_card(values: &HashMap<&'static str, String>) -> BugCard {
    let value = |name: &str| values[name].clone();
    let optional = |name: &str| Some(values[name].clone());
    BugCard {
        id: value("id"),
        project_key: value("project_key"),
        summary: value("summary"),
        bug_desc: value("bug_desc"),
        trigger_desc: value("trigger_desc"),
        expected: value("expected"),
        actual: value("actual"),
        suspected: optional("suspected"),
        error_type: optional("error_type"),
        bug_status: value("bug_status"),
        commit_hash: optional("commit_hash"),
        worktree: optional("worktree"),
        branch: optional("branch"),
        unresolved_reason: optional("unresolved_reason"),
        fix_approach: optional("fix_approach"),
        close_kind: optional("close_kind"),
        close_reason: optional("close_reason"),
        duplicate_of: optional("duplicate_of"),
        source_task_id: optional("source_task_id"),
        recurrence_of: optional("recurrence_of"),
        container_slug: optional("container_slug"),
        report_session_id: optional("report_session_id"),
        fix_session_id: optional("fix_session_id"),
        fixer: optional("fixer"),
        reporter: value("reporter"),
        created_at: value("created_at"),
        updated_at: value("updated_at"),
    }
}

/// awaiting 谓词 parity：镜像 `awaiting_items` 与 forge-spec 权威实现
/// `list_awaiting_acceptance` 在同一夹具上逐项相等（含 kind/id/title/created_at
/// 与排序），三实体 kind 全覆盖。
#[test]
fn awaiting_items_parity_with_spec_service_awaiting_acceptance() {
    let fx = fixture();
    let specs = SpecService::from_shared(Arc::clone(&fx.shared));
    let writer = FsDocWriter {
        project_root: fx.dir.path().to_path_buf(),
    };
    let at = |t: &str| clock_at(t).now();
    for to in [
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
    ] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: KEY.to_owned(),
                    slug: "spec-linked-a".to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                at("2026-06-01T07:40:00.000Z"),
            )
            .expect("spec to awaiting_acceptance");
    }
    specs
        .transition_roadmap(
            &TransitionRoadmapInput {
                roadmap_id: roadmap_id(&fx),
                to: ObjectiveStatus::AwaitingAcceptance,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            at("2026-06-01T14:00:00.000Z"),
        )
        .expect("roadmap awaiting_acceptance");
    specs
        .transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: milestone_id(&fx),
                to: ObjectiveStatus::AwaitingAcceptance,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            at("2026-06-01T14:10:00.000Z"),
        )
        .expect("milestone awaiting_acceptance");

    let mirror = awaiting_items(&lock(&fx.shared), &[KEY.to_owned()]).expect("awaiting items");
    let reference = specs
        .list_awaiting_acceptance(KEY)
        .expect("list_awaiting_acceptance");
    assert_eq!(
        mirror.get(KEY).cloned().unwrap_or_default(),
        reference,
        "awaiting 谓词镜像与 forge-spec 权威实现漂移"
    );
    let kinds: Vec<&str> = reference.iter().map(|item| item.kind).collect();
    assert_eq!(kinds, ["spec", "milestone", "roadmap"]);
}

fn roadmap_id(fx: &Harness) -> String {
    let guard = lock(&fx.shared);
    guard
        .query_row(
            "SELECT id FROM spec_roadmaps WHERE slug = 'roadmap-a'",
            [],
            |row| row.get::<_, String>(0),
        )
        .expect("roadmap id")
}

#[test]
fn overview_summary_assembles_five_kpis_in_one_call() {
    let fx = fixture();
    let summary = fx
        .reader
        .overview_summary(&OverviewInput {
            project_key: KEY.to_owned(),
        })
        .expect("overview_summary");
    assert_eq!(summary.pending_decisions, 1);
    assert_eq!(summary.awaiting_acceptance_specs, 0);
    assert_eq!(summary.active_specs, 3);
    assert_eq!(summary.ac_met, 1);
    assert_eq!(summary.ac_total, 3);
    assert_eq!(summary.open_bugs, 1);
    assert_eq!(summary.running_workers, 1);
    assert_eq!(summary.max_slots, 4);
}

#[test]
fn spec_cards_page_sorts_unfinished_first_with_totals() {
    let fx = fixture();
    let page = fx
        .reader
        .spec_cards(&SpecCardsInput {
            project_key: KEY.to_owned(),
            milestone_id: None,
            offset: 0,
            limit: 10,
        })
        .expect("spec_cards");
    assert_eq!(page.total, 3);
    assert_eq!(page.rows[0].slug, "spec-linked-a");
    assert_eq!(page.rows[0].status, "awaiting_approval");
    assert_eq!(page.rows[0].roadmap_slug.as_deref(), Some("roadmap-a"));
    assert_eq!(page.rows[0].milestone_title.as_deref(), Some("里程碑甲一"));
    assert_eq!(page.rows[0].tasks_done, 1);
    assert_eq!(page.rows[0].tasks_total, 2);
    assert_eq!(page.rows[0].ac_met, 1);
    assert_eq!(page.rows[0].ac_total, 1);
    assert_eq!(page.rows[1].status, "draft");

    let filtered = fx
        .reader
        .spec_cards(&SpecCardsInput {
            project_key: KEY.to_owned(),
            milestone_id: Some(milestone_id(&fx)),
            offset: 0,
            limit: 10,
        })
        .expect("spec_cards filtered");
    assert_eq!(filtered.total, 2);

    let window = fx
        .reader
        .spec_cards(&SpecCardsInput {
            project_key: KEY.to_owned(),
            milestone_id: None,
            offset: 2,
            limit: 10,
        })
        .expect("spec_cards window");
    assert_eq!(window.total, 3);
    assert_eq!(window.rows.len(), 1);
}

#[test]
fn project_tree_returns_full_tree_with_counts() {
    let fx = fixture();
    let tree = fx
        .reader
        .project_tree(&ProjectTreeInput {
            project_key: KEY.to_owned(),
        })
        .expect("project_tree");
    assert_eq!(tree.pending_count, 1);
    assert_eq!(tree.open_bug_count, 1);
    assert_eq!(tree.bug_total, 1);
    assert_eq!(tree.spec_total, 3);
    assert_eq!(tree.roadmaps.len(), 1);
    let roadmap = &tree.roadmaps[0];
    assert_eq!(roadmap.slug, "roadmap-a");
    assert_eq!(roadmap.milestones.len(), 1);
    let milestone = &roadmap.milestones[0];
    assert_eq!(milestone.ac_done, 1);
    assert_eq!(milestone.ac_total, 2);
    assert_eq!(
        milestone
            .specs
            .iter()
            .map(|spec| spec.slug.as_str())
            .collect::<Vec<_>>(),
        ["spec-linked-a", "spec-linked-b"]
    );
    assert_eq!(milestone.specs[0].title, "规格 spec-linked-a");
    assert_eq!(milestone.specs[0].ac_total, 1);
    assert_eq!(milestone.specs[0].ac_done, 1);
    assert_eq!(milestone.specs[1].title, "规格 spec-linked-b");
    assert_eq!(milestone.specs[1].ac_done, 0);
    assert_eq!(tree.standalone_specs.len(), 1);
    assert_eq!(tree.standalone_specs[0].slug, "spec-standalone");
    assert_eq!(tree.standalone_specs[0].title, "规格 spec-standalone");
}

fn assert_specs_carry_milestone_id(xray: &forge_dispatch::studio_read::RoadmapXray) {
    for spec in &xray.specs {
        assert_eq!(
            spec.milestone_id.as_deref(),
            Some(xray.milestones[0].id.as_str()),
            "Spec 行应携带里程碑归属往返"
        );
    }
}

#[test]
fn roadmap_xray_assembles_acs_specs_tasks_and_history() {
    let fx = fixture();
    let xray = fx
        .reader
        .roadmap_xray(&RoadmapXrayInput {
            roadmap_slug: "roadmap-a".to_owned(),
        })
        .expect("roadmap_xray");
    assert_eq!(xray.roadmap.slug, "roadmap-a");
    assert_eq!(xray.roadmap.product_acs.len(), 1);
    assert!(xray.roadmap.product_acs[0].met);
    assert_eq!(xray.milestones.len(), 1);
    let module = &xray.milestones[0].module_acs[0];
    assert!(module.met);
    assert_eq!(module.spec_slugs, vec!["spec-linked-a".to_owned()]);
    assert_eq!(xray.specs.len(), 2);
    assert_eq!(xray.specs[0].slug, "spec-linked-a");
    assert!(xray.specs[0].acs[0].met);
    assert!(!xray.specs[1].acs[0].met);
    assert_specs_carry_milestone_id(&xray);
    assert_eq!(xray.tasks.len(), 3);
    assert_eq!(xray.tasks[0].status, "in_progress");
    assert_eq!(
        xray.tasks
            .iter()
            .filter(|task| task.ac_ids.len() == 1)
            .count(),
        2
    );
    assert_eq!(xray.counts.product_acs, 1);
    assert_eq!(xray.counts.milestones, 1);
    assert_eq!(xray.counts.specs, 2);
    assert_eq!(xray.counts.tasks, 3);
    assert!(
        xray.history.iter().all(|row| row.entity_kind == "roadmap"),
        "Roadmap 页修订记录只含本级实体流转"
    );
}

#[test]
fn history_reads_are_scoped_to_own_level_and_carry_note() {
    let fx = fixture();
    build_sibling_history(&fx);
    let xray = fx
        .reader
        .roadmap_xray(&RoadmapXrayInput {
            roadmap_slug: "roadmap-a".to_owned(),
        })
        .expect("roadmap_xray");
    assert!(
        xray.history.iter().all(|row| row.entity_kind == "roadmap"),
        "Roadmap 页修订记录不含下属里程碑/规格流转"
    );

    let view = fx
        .reader
        .milestone_view(&fx_reader_milestone_input(&fx))
        .expect("milestone_view");
    assert!(
        view.history
            .iter()
            .all(|row| row.entity_kind == "milestone"),
        "Milestone 页修订记录只含本级，不含下属 spec 与兄弟里程碑流转"
    );

    let card = fx
        .reader
        .spec_detail_card(&SpecDetailInput {
            slug: "spec-sibling".to_owned(),
        })
        .expect("spec_detail_card");
    assert!(
        card.history.iter().all(|row| row.entity_kind == "spec"),
        "Spec 页修订记录只含本级实体流转"
    );
    let noted = card
        .history
        .iter()
        .find(|row| row.to_status == "awaiting_approval");
    assert_eq!(
        noted.map(|row| row.note.as_str()),
        Some("审核备注"),
        "note 列随读面往返"
    );

    let empty_note_card = fx
        .reader
        .spec_detail_card(&SpecDetailInput {
            slug: "spec-linked-a".to_owned(),
        })
        .expect("spec_detail_card");
    assert!(
        empty_note_card
            .history
            .iter()
            .all(|row| row.note.is_empty()),
        "空 note 读面为空串且不抛错"
    );
}

#[test]
fn milestone_view_bundles_bugs_and_progress() {
    let fx = fixture();
    let view = fx
        .reader
        .milestone_view(&fx_reader_milestone_input(&fx))
        .expect("milestone_view");
    assert_eq!(view.milestone.title, "里程碑甲一");
    assert_eq!(view.milestone.note.as_deref(), Some("里程碑简报"));
    assert_eq!(view.milestone.roadmap_slug, "roadmap-a");
    assert_eq!(view.milestone.ac_done, 1);
    assert_eq!(view.milestone.ac_total, 1);
    assert!(view.product_acs[0].met);
    assert!(view.module_acs[0].met);
    let progress = &view.module_acs[0].spec_progress[0];
    assert_eq!(progress.slug, "spec-linked-a");
    assert_eq!(progress.ac_met, 1);
    assert_eq!(progress.tasks_done, 1);
    assert_eq!(progress.tasks_total, 2);
    assert_eq!(view.bugs.len(), 1);
    assert_eq!(view.bugs[0].id, "bug-1");
    assert_eq!(view.bugs[0].bug_status, "open");
    assert_eq!(
        view.bugs[0].container_slug.as_deref(),
        Some("spec-linked-a")
    );
    assert_eq!(view.history.len(), 1, "本级收窄后只剩链式开工的里程碑行");
    assert!(
        view.history
            .iter()
            .all(|row| row.entity_kind == "milestone" && row.to_status == "in_progress")
    );
}

fn fx_reader_milestone_input(fx: &Harness) -> forge_dispatch::studio_read::MilestoneViewInput {
    forge_dispatch::studio_read::MilestoneViewInput {
        milestone_id: milestone_id(fx),
    }
}

#[expect(
    clippy::cognitive_complexity,
    reason = "规格详情断言是连续的字段核对序列，拆小反而丢上下文"
)]
#[test]
fn spec_detail_card_carries_evidence_dag_and_inspector() {
    let fx = fixture();
    let card = fx
        .reader
        .spec_detail_card(&SpecDetailInput {
            slug: "spec-linked-a".to_owned(),
        })
        .expect("spec_detail_card");
    assert_eq!(card.head.slug, "spec-linked-a");
    assert_eq!(card.head.roadmap_slug.as_deref(), Some("roadmap-a"));
    assert_eq!(card.head.milestone_title.as_deref(), Some("里程碑甲一"));
    assert_eq!(card.head.status, "awaiting_approval");
    assert_eq!(card.kpi.tasks_total, 2);
    assert_eq!(card.kpi.tasks_done, 1);
    assert_eq!(card.kpi.in_progress, 1);
    assert_eq!(card.kpi.blocked, 0);
    assert_eq!(card.kpi.ac_met, 1);
    assert_eq!(card.kpi.ac_total, 1);
    assert_eq!(card.goals.len(), 1);
    assert_eq!(card.goals[0].title, "G1");
    let evidence = &card.goals[0].acs[0];
    assert_eq!(evidence.status, "met");
    assert_eq!(evidence.tasks.len(), 1);
    let task_ref = &evidence.tasks[0];
    assert_eq!(task_ref.commit.as_deref(), Some(COMMIT));
    assert_eq!(task_ref.settlement_seq, 1);
    assert_eq!(
        task_ref.gate.as_deref(),
        Some("compile:1 fmt:1 lint:1 test:1")
    );
    assert_eq!(card.tasks.len(), 2);
    assert_eq!(card.tasks[0].status, "in_progress");
    assert_eq!(card.tasks[0].deps, Vec::<String>::new());
    assert_eq!(card.tasks[0].waiting_on_me, Vec::<String>::new());
    assert_eq!(card.bugs.len(), 1);
    assert_eq!(card.history.len(), 1);
    assert_eq!(card.history[0].to_status, "awaiting_approval");
    assert_eq!(card.history[0].note, "", "空 note 读面为空串");
    assert_eq!(card.inspector.checkpoints.total, 0);
    assert_eq!(card.inspector.docs.len(), 1);
    assert_eq!(card.inspector.docs[0].name, "spec.md");
}

/// 容器内依赖边双向两条 SQL 拼接后必须去重：每条边恰一条（≥2 条边时行序交错，
/// 仅删相邻重复会留下成对副本）。
#[test]
fn spec_detail_edges_dedup_across_bidirectional_reads() {
    let fx = fixture();
    let at = clock_at("2026-06-01T07:40:00.000Z");
    let first = local_id_of(&fx.shared, "任务乙一");
    let second =
        add_task_with_deps(&fx.shared, &at, "spec-linked-b", "任务乙二", &[&first]).local_id;
    let third =
        add_task_with_deps(&fx.shared, &at, "spec-linked-b", "任务乙三", &[&second]).local_id;
    let card = fx
        .reader
        .spec_detail_card(&SpecDetailInput {
            slug: "spec-linked-b".to_owned(),
        })
        .expect("spec_detail_card");
    let deps_of = |local_id: &str| {
        card.tasks
            .iter()
            .find(|task| task.local_id == local_id)
            .expect("container task")
            .deps
            .clone()
    };
    let waiting_on_me_of = |local_id: &str| {
        card.tasks
            .iter()
            .find(|task| task.local_id == local_id)
            .expect("container task")
            .waiting_on_me
            .clone()
    };
    assert_eq!(deps_of(&second).len(), 1);
    assert_eq!(deps_of(&third).len(), 1);
    assert_eq!(waiting_on_me_of(&first).len(), 1);
    assert_eq!(waiting_on_me_of(&second).len(), 1);
}

#[test]
fn spec_detail_card_rejects_unknown_slug() {
    let fx = fixture();
    let error = fx
        .reader
        .spec_detail_card(&SpecDetailInput {
            slug: "missing".to_owned(),
        })
        .expect_err("unknown slug");
    assert!(matches!(error, ReadError::InvalidField { .. }));
}

#[test]
fn task_detail_card_carries_kernel_detail_and_latest_settlement() {
    let fx = fixture();
    let card = fx
        .reader
        .task_detail_card(&TaskDetailCardInput {
            slug: "spec-linked-a".to_owned(),
            local_id: "1.1".to_owned(),
        })
        .expect("task_detail_card");
    assert_eq!(card.query.container_slug, "spec-linked-a");
    assert_eq!(card.query.task.local_id, "1.1");
    assert_eq!(card.query.task.brief.as_deref(), Some("夹具简报"));
    assert_eq!(card.query.task.acceptance_criteria, ["判据甲一"]);
    assert_eq!(card.query.task.expert, None);
    assert_eq!(card.query.task.fix_of_task_id, None);
    assert_eq!(
        card.query.prerequisites.expect("include 四节全开"),
        Vec::new()
    );
    assert_eq!(
        card.query.waiting_on_me.expect("include 四节全开"),
        Vec::new()
    );
    let records = card.query.records.expect("include 四节全开");
    assert_eq!(
        records.last().map(|record| record.verb.as_str()),
        Some("submit")
    );
    let sessions = card.query.sessions.expect("include 四节全开");
    assert!(
        sessions.iter().any(|session| session.session_id == SESSION),
        "挂接会话含结算会话"
    );
    assert_eq!(card.detail.brief.as_deref(), Some("夹具简报"));
    assert_eq!(card.detail.records.len(), records.len());
    assert!(
        card.detail
            .allowed_transitions
            .contains(&forge_task::machines::TaskStatus::Interrupted),
        "人工面可达态含 completed → interrupted"
    );
    let settlement = card.settlement.expect("已结算任务有最新结算");
    assert_eq!(settlement.seq, 1);
    assert_eq!(settlement.result, "success");
    assert_eq!(settlement.commit_hash.as_deref(), Some(COMMIT));
}

#[test]
fn task_detail_card_takes_latest_settlement_over_blocked_one() {
    let fx = fixture();
    add_task_at(
        &fx.shared,
        &clock_at("2026-06-01T08:30:00.000Z"),
        "spec-linked-a",
        "任务甲三",
        None,
    );
    submit_success(
        &fx.shared,
        &clock_at("2026-06-01T09:00:00.000Z"),
        "spec-linked-a",
        "1.2",
    );
    claim(
        &fx.shared,
        &clock_at("2026-06-01T09:10:00.000Z"),
        "spec-linked-a",
    );
    settle_blocked(
        &fx.shared,
        &clock_at("2026-06-01T09:20:00.000Z"),
        "spec-linked-a",
        "1.3",
    );
    let task_3 = task_id_of_local(&fx.shared, "spec-linked-a", "1.3");
    {
        let guard = lock(&fx.shared);
        forge_task::transition::transition_human(
            &guard,
            &clock_at("2026-06-01T09:25:00.000Z"),
            &forge_task::transition::TransitionInput {
                project_key: KEY,
                task_id: &task_3,
                to_status: forge_task::machines::TaskStatus::Pending,
                reason: "解除受阻重派",
            },
            forge_task::audit::AuditActor::PluginTool,
        )
        .expect("blocked to pending");
    }
    // 阻塞结算派生的修复卡成为重派前置；生产修复链路：先结算修复卡再重派本体，
    // 由此得到同一任务的双结算序列（seq 1 blocked → seq 2 success）。
    {
        let mut guard = lock(&fx.shared);
        forge_task::claim::claim(
            &mut guard,
            &clock_at("2026-06-01T09:30:00.000Z"),
            &forge_task::claim::ClaimInput {
                project_key: KEY,
                slug: "spec-linked-a",
                local_id: Some("fix-1"),
                session_id: SESSION,
                predicate: None,
            },
        )
        .expect("claim fix-1");
    }
    submit_success(
        &fx.shared,
        &clock_at("2026-06-01T09:35:00.000Z"),
        "spec-linked-a",
        "fix-1",
    );
    {
        let mut guard = lock(&fx.shared);
        forge_task::claim::claim(
            &mut guard,
            &clock_at("2026-06-01T09:36:00.000Z"),
            &forge_task::claim::ClaimInput {
                project_key: KEY,
                slug: "spec-linked-a",
                local_id: Some("1.3"),
                session_id: SESSION,
                predicate: None,
            },
        )
        .expect("re-claim 1.3");
    }
    submit_success(
        &fx.shared,
        &clock_at("2026-06-01T09:40:00.000Z"),
        "spec-linked-a",
        "1.3",
    );

    let card = fx
        .reader
        .task_detail_card(&TaskDetailCardInput {
            slug: "spec-linked-a".to_owned(),
            local_id: "1.3".to_owned(),
        })
        .expect("task_detail_card");
    let settlement = card.settlement.expect("双结算取 seq 大者");
    assert_eq!(settlement.seq, 2);
    assert_eq!(settlement.result, "success");
}

#[test]
fn task_detail_card_rejects_unknown_slug_and_task() {
    let fx = fixture();
    let unknown_spec = fx
        .reader
        .task_detail_card(&TaskDetailCardInput {
            slug: "missing".to_owned(),
            local_id: "1.1".to_owned(),
        })
        .expect_err("unknown spec slug");
    assert!(matches!(unknown_spec, ReadError::InvalidField { .. }));
    let unknown_task = fx
        .reader
        .task_detail_card(&TaskDetailCardInput {
            slug: "spec-linked-a".to_owned(),
            local_id: "9.9".to_owned(),
        })
        .expect_err("unknown local_id");
    assert!(matches!(unknown_task, ReadError::InvalidField { .. }));
}

/// 检查点四快照投影：append_checkpoint 写径后读面取 created_at 最大行；
/// 无检查点时 snapshots 为 None（右栏整盒空态由页面承担）。
#[test]
fn spec_detail_inspector_projects_latest_checkpoint_snapshots() {
    use forge_task::checkpoints::{
        AppendCheckpointInput, CheckpointMark, CheckpointSnapshots, append_checkpoint,
    };

    let fx = fixture();
    let none = fx
        .reader
        .spec_detail_card(&SpecDetailInput {
            slug: "spec-linked-a".to_owned(),
        })
        .expect("spec_detail_card");
    assert_eq!(none.inspector.checkpoints.snapshots, None);

    let checkpoint = |clock: &FixedClock, snapshots: CheckpointSnapshots, mark: CheckpointMark| {
        let guard = lock(&fx.shared);
        append_checkpoint(
            &guard,
            clock,
            &AppendCheckpointInput {
                project_key: KEY,
                slug: "spec-linked-a",
                mark,
                wave_seq: None,
                base_commit_hash: COMMIT,
                snapshots,
            },
        )
        .expect("append checkpoint");
    };
    checkpoint(
        &clock_at("2026-06-01T12:30:00.000Z"),
        CheckpointSnapshots {
            tasks_total: 2,
            commits_total: 1,
            fixes_total: 0,
            evidence_debts_total: 0,
        },
        CheckpointMark::Stabilized,
    );
    checkpoint(
        &clock_at("2026-06-01T12:40:00.000Z"),
        CheckpointSnapshots {
            tasks_total: 3,
            commits_total: 2,
            fixes_total: 1,
            evidence_debts_total: 1,
        },
        CheckpointMark::DerivedToChild,
    );

    let card = fx
        .reader
        .spec_detail_card(&SpecDetailInput {
            slug: "spec-linked-a".to_owned(),
        })
        .expect("spec_detail_card");
    let snapshots = card.inspector.checkpoints.snapshots.expect("四快照投影");
    assert_eq!(snapshots.tasks_total, 3);
    assert_eq!(snapshots.commits_total, 2);
    assert_eq!(snapshots.fixes_total, 1);
    assert_eq!(snapshots.evidence_debts_total, 1);
    assert_eq!(card.inspector.checkpoints.total, 2);
}

/// 同毫秒并列负向用例：两行 created_at 相同、UUID 字典序与写入序相反，
/// 读面必须取写入序较大（后落库）的一行，不得靠 UUID tiebreak。
#[test]
fn spec_detail_inspector_same_millisecond_takes_later_row_not_uuid_order() {
    let fx = fixture();
    let created_at = "2026-06-01T12:30:00.000Z";
    let seed = |id: &str, snapshots: (i64, i64, i64, i64), mark: &str| {
        let conn = lock(&fx.shared);
        conn.execute(
            "INSERT INTO task_checkpoints (id, project_key, slug, mark, wave_seq, created_at, \
             base_commit_hash, tasks_total, commits_total, fixes_total, evidence_debts_total)
             VALUES (?1, ?2, 'spec-linked-a', ?3, NULL, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                id,
                KEY,
                mark,
                created_at,
                COMMIT,
                snapshots.0,
                snapshots.1,
                snapshots.2,
                snapshots.3,
            ],
        )
        .expect("seed checkpoint row");
    };
    seed(
        "fffff000-0000-0000-0000-000000000000",
        (2, 1, 0, 0),
        "stabilized",
    );
    seed(
        "00000fff-ffff-ffff-ffff-ffffffffffff",
        (3, 2, 1, 1),
        "merged",
    );

    let card = fx
        .reader
        .spec_detail_card(&SpecDetailInput {
            slug: "spec-linked-a".to_owned(),
        })
        .expect("spec_detail_card");
    let snapshots = card
        .inspector
        .checkpoints
        .snapshots
        .expect("同毫秒并列取后落库行");
    assert_eq!(snapshots.tasks_total, 3);
    assert_eq!(snapshots.commits_total, 2);
    assert_eq!(snapshots.fixes_total, 1);
    assert_eq!(snapshots.evidence_debts_total, 1);
}

/// 三情形生命周期：一 AC 多任务、AC 复核未达成的新结算覆盖任务旧 met 结算、
/// 命中任务 blocked。达标判定与 `project_criterion` 逐项一致由 goal 联动旁证：
/// 每次结算触发的 `advance_on_settlement` 以同一口径推进 / 回退 goal，
/// 读面 ac_met 与 goal 现态同向。
#[expect(
    clippy::cognitive_complexity,
    reason = "三情形按时间线连续断言，拆函数反而割裂结算→联动→读面的对应"
)]
#[expect(clippy::too_many_lines, reason = "同上：生命周期断言序列整体可读")]
#[test]
fn spec_detail_ac_projection_tracks_latest_settlement_and_blocked() {
    let fx = fixture();
    let specs = SpecService::from_shared(Arc::clone(&fx.shared));
    let writer = FsDocWriter {
        project_root: fx.dir.path().to_path_buf(),
    };
    let at = |t: &str| clock_at(t).now();
    for to in [SpecStatus::Approved, SpecStatus::InProgress] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: KEY.to_owned(),
                    slug: "spec-linked-a".to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                at("2026-06-01T07:40:00.000Z"),
            )
            .expect("spec to in_progress");
    }
    let artifact_root = fx.dir.path().to_path_buf();
    std::fs::create_dir_all(artifact_root.join("evidence")).expect("evidence dir");
    std::fs::write(artifact_root.join("evidence/shot.txt"), "proof").expect("artifact file");

    add_task_at(
        &fx.shared,
        &clock_at("2026-06-01T08:30:00.000Z"),
        "spec-linked-a",
        "任务甲三",
        Some("判据甲一"),
    );

    let card = |fx: &Harness| {
        fx.reader
            .spec_detail_card(&SpecDetailInput {
                slug: "spec-linked-a".to_owned(),
            })
            .expect("spec_detail_card")
    };
    let evidence_ref = |fx: &Harness| {
        card(fx)
            .goals
            .into_iter()
            .next()
            .expect("goal")
            .acs
            .into_iter()
            .next()
            .expect("ac")
    };

    // 情形一：判据甲一命中任务甲一(met)与任务甲三(未结算)，多任务任一未达 → unmet。
    submit_success(
        &fx.shared,
        &clock_at("2026-06-01T09:00:00.000Z"),
        "spec-linked-a",
        "1.2",
    );
    run_settlement_linkage(
        &fx.shared,
        &clock_at("2026-06-01T09:01:00.000Z"),
        "spec-linked-a",
    );
    assert_eq!(goal_status_of(&fx.shared, "spec-linked-a"), "in_progress");
    assert_eq!(evidence_ref(&fx).status, "unmet");
    assert_eq!(card(&fx).kpi.ac_met, 0);

    // 任务甲三结算 met（带 commit / gate / artifacts）→ 命中任务全 met → 达标，
    // project_criterion 同口径把 goal 推进到 auto_reviewing。
    let claimed = claim(
        &fx.shared,
        &clock_at("2026-06-01T09:10:00.000Z"),
        "spec-linked-a",
    );
    assert_eq!(claimed.local_id, "1.3");
    settle(
        &fx.shared,
        &clock_at("2026-06-01T09:20:00.000Z"),
        "spec-linked-a",
        "1.3",
        true,
        &["evidence/shot.txt"],
        Some(&artifact_root),
    );
    run_settlement_linkage(
        &fx.shared,
        &clock_at("2026-06-01T09:21:00.000Z"),
        "spec-linked-a",
    );
    assert_eq!(
        goal_status_of(&fx.shared, "spec-linked-a"),
        "auto_reviewing"
    );
    let evidence = evidence_ref(&fx);
    assert_eq!(evidence.status, "met");
    assert_eq!(evidence.tasks.len(), 2);
    assert_eq!(evidence.tasks[0].commit.as_deref(), Some(COMMIT));
    assert_eq!(evidence.tasks[0].settlement_seq, 1);
    let settled_ref = &evidence.tasks[1];
    assert_eq!(settled_ref.commit.as_deref(), Some(COMMIT));
    assert_eq!(settled_ref.settlement_seq, 1);
    assert_eq!(
        settled_ref.gate.as_deref(),
        Some("compile:1 fmt:1 lint:1 test:1")
    );
    assert_eq!(settled_ref.artifacts, ["evidence/shot.txt".to_owned()]);
    assert_eq!(card(&fx).kpi.ac_met, 1);
    assert_eq!(card(&fx).kpi.ac_total, 1);

    // 情形三：命中任务 blocked → 未达标且 kpi 计入 blocked，goal 同口径回退。
    let task_3 = task_id_of_local(&fx.shared, "spec-linked-a", "1.3");
    reopen_completed_task(&fx.shared, &clock_at("2026-06-01T09:30:00.000Z"), &task_3);
    claim(
        &fx.shared,
        &clock_at("2026-06-01T09:40:00.000Z"),
        "spec-linked-a",
    );
    settle_blocked(
        &fx.shared,
        &clock_at("2026-06-01T09:50:00.000Z"),
        "spec-linked-a",
        "1.3",
    );
    run_settlement_linkage(
        &fx.shared,
        &clock_at("2026-06-01T09:51:00.000Z"),
        "spec-linked-a",
    );
    assert_eq!(goal_status_of(&fx.shared, "spec-linked-a"), "in_progress");
    let blocked_card = card(&fx);
    assert_eq!(blocked_card.kpi.blocked, 1);
    assert_eq!(blocked_card.kpi.ac_met, 0);
    assert_eq!(blocked_card.goals[0].acs[0].status, "unmet");
    assert_eq!(blocked_card.goals[0].acs[0].tasks[1].commit, None);

    // 情形二：AC 复核未达成 → 新结算（blocked 结果）覆盖任务甲一的旧 met 结算，
    // 最新结算不再 success → 未达标。任务转 interrupted，另派生修复卡（不取池）。
    let mut guard = lock(&fx.shared);
    forge_task::review::review_task_ac(
        &mut guard,
        &clock_at("2026-06-01T10:00:00.000Z"),
        &forge_task::review::ReviewInput {
            project_key: KEY,
            slug: "spec-linked-a",
            local_id: "1.1",
            results: &[forge_task::review::ReviewVerdictItem {
                criterion: "判据甲一",
                met: false,
                evidence: "复核取证未达成",
                sources: &["判据甲一"],
            }],
            note: None,
            caller: forge_task::review::ReviewCaller::MainAgent,
        },
    )
    .expect("review unmet");
    drop(guard);
    run_settlement_linkage(
        &fx.shared,
        &clock_at("2026-06-01T10:01:00.000Z"),
        "spec-linked-a",
    );
    assert_eq!(goal_status_of(&fx.shared, "spec-linked-a"), "in_progress");
    let evidence = evidence_ref(&fx);
    assert_eq!(evidence.status, "unmet");
    assert_eq!(evidence.tasks[0].settlement_seq, 2);
    assert_eq!(evidence.tasks[0].commit, None);
    assert_eq!(card(&fx).kpi.ac_met, 0);
}

#[test]
fn active_workers_worker_detail_and_attempts_project_attempt_stream() {
    let fx = fixture();
    let workers = fx
        .reader
        .active_workers(&ProjectInput {
            project_key: KEY.to_owned(),
        })
        .expect("active_workers");
    assert_eq!(workers.len(), 1);
    assert_eq!(workers[0].session_id, SESSION);
    assert_eq!(workers[0].status, "running");
    assert_eq!(workers[0].task_title, "任务甲二");

    let detail = fx
        .reader
        .worker_detail(&WorkerDetailInput {
            session_id: SESSION.to_owned(),
        })
        .expect("worker_detail");
    assert_eq!(detail.status, "running");
    assert_eq!(detail.task_id, fx.running_task_id);
    assert!(detail.events.len() >= 4);
    assert!(
        detail
            .events
            .iter()
            .all(|event| event.tool.starts_with("attempt."))
    );

    let page = fx
        .reader
        .list_attempts(&AttemptPageInput {
            project_key: KEY.to_owned(),
            offset: 0,
            limit: 10,
        })
        .expect("list_attempts");
    assert_eq!(page.total, 2);
    assert_eq!(page.rows[0].status, "running");
    assert_eq!(page.rows[0].worker_id, "w2");
    assert_eq!(page.rows[1].status, "settled");
    assert_eq!(page.rows[1].result, "completed");
    assert_eq!(page.rows[1].worker_id, "w1");
    assert_eq!(page.rows[1].expert, "");

    let window = fx
        .reader
        .list_attempts(&AttemptPageInput {
            project_key: KEY.to_owned(),
            offset: 1,
            limit: 1,
        })
        .expect("list_attempts window");
    assert_eq!(window.total, 2);
    assert_eq!(window.rows.len(), 1);
    let empty = fx
        .reader
        .list_attempts(&AttemptPageInput {
            project_key: KEY.to_owned(),
            offset: 9,
            limit: 1,
        })
        .expect("list_attempts overflow");
    assert_eq!(empty.total, 2);
    assert_eq!(empty.rows.len(), 0);
}

#[test]
fn counting_reader_proves_one_call_per_block() {
    let fx = fixture();
    let counting = CountingReader::new(Arc::new(fx.reader));
    let reader: Arc<dyn StudioReader> = Arc::new(counting.clone());
    reader
        .spec_detail_card(&SpecDetailInput {
            slug: "spec-linked-a".to_owned(),
        })
        .expect("spec_detail_card");
    reader
        .roadmap_xray(&RoadmapXrayInput {
            roadmap_slug: "roadmap-a".to_owned(),
        })
        .expect("roadmap_xray");
    reader
        .active_workers(&ProjectInput {
            project_key: KEY.to_owned(),
        })
        .expect("active_workers");
    let calls = counting.snapshot();
    assert_eq!(calls.get("SpecDetailInput"), Some(&1));
    assert_eq!(calls.get("RoadmapXrayInput"), Some(&1));
    assert_eq!(calls.get("ProjectInput"), Some(&1));
    assert_eq!(calls.get("ShellStatusInput"), None);
    assert_eq!(
        calls.get("TaskDetailCardInput"),
        None,
        "装配期零 query_task：spec_detail_card 不触发任务详情读面"
    );
    reader
        .task_detail_card(&TaskDetailCardInput {
            slug: "spec-linked-a".to_owned(),
            local_id: "1.1".to_owned(),
        })
        .expect("task_detail_card");
    let calls = counting.snapshot();
    assert_eq!(calls.get("TaskDetailCardInput"), Some(&1));
}

#[derive(Clone)]
struct CountingReader {
    inner: Arc<SqliteStudioReader>,
    calls: Arc<Mutex<HashMap<&'static str, u64>>>,
}

impl CountingReader {
    fn new(inner: Arc<SqliteStudioReader>) -> Self {
        Self {
            inner,
            calls: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn record(&self, name: &'static str) {
        *self
            .calls
            .lock()
            .expect("calls lock")
            .entry(name)
            .or_insert(0) += 1;
    }

    fn snapshot(&self) -> HashMap<&'static str, u64> {
        self.calls.lock().expect("calls lock").clone()
    }
}

impl StudioReader for CountingReader {
    fn shell_status(
        &self,
        input: &ShellStatusInput,
    ) -> Result<forge_dispatch::studio_read::ShellStatus, ReadError> {
        self.record(ShellStatusInput::NAME);
        self.inner.shell_status(input)
    }

    fn overview_summary(
        &self,
        input: &OverviewInput,
    ) -> Result<forge_dispatch::studio_read::OverviewSummary, ReadError> {
        self.record(OverviewInput::NAME);
        self.inner.overview_summary(input)
    }

    fn spec_cards(
        &self,
        input: &SpecCardsInput,
    ) -> Result<forge_dispatch::studio_read::SpecCardPage, ReadError> {
        self.record(SpecCardsInput::NAME);
        self.inner.spec_cards(input)
    }

    fn project_tree(
        &self,
        input: &ProjectTreeInput,
    ) -> Result<forge_dispatch::studio_read::ProjectTree, ReadError> {
        self.record(ProjectTreeInput::NAME);
        self.inner.project_tree(input)
    }

    fn roadmap_xray(
        &self,
        input: &RoadmapXrayInput,
    ) -> Result<forge_dispatch::studio_read::RoadmapXray, ReadError> {
        self.record(RoadmapXrayInput::NAME);
        self.inner.roadmap_xray(input)
    }

    fn milestone_view(
        &self,
        input: &forge_dispatch::studio_read::MilestoneViewInput,
    ) -> Result<forge_dispatch::studio_read::MilestoneView, ReadError> {
        self.record(forge_dispatch::studio_read::MilestoneViewInput::NAME);
        self.inner.milestone_view(input)
    }

    fn spec_detail_card(
        &self,
        input: &SpecDetailInput,
    ) -> Result<forge_dispatch::studio_read::SpecDetailCard, ReadError> {
        self.record(SpecDetailInput::NAME);
        self.inner.spec_detail_card(input)
    }

    fn task_detail_card(
        &self,
        input: &TaskDetailCardInput,
    ) -> Result<forge_dispatch::studio_read::TaskDetailCard, ReadError> {
        self.record(TaskDetailCardInput::NAME);
        self.inner.task_detail_card(input)
    }

    fn active_workers(
        &self,
        input: &ProjectInput,
    ) -> Result<Vec<forge_dispatch::studio_read::WorkerCard>, ReadError> {
        self.record(ProjectInput::NAME);
        self.inner.active_workers(input)
    }

    fn worker_detail(
        &self,
        input: &WorkerDetailInput,
    ) -> Result<forge_dispatch::studio_read::WorkerDetail, ReadError> {
        self.record(WorkerDetailInput::NAME);
        self.inner.worker_detail(input)
    }

    fn list_attempts(
        &self,
        input: &AttemptPageInput,
    ) -> Result<forge_dispatch::studio_read::AttemptPage, ReadError> {
        self.record(AttemptPageInput::NAME);
        self.inner.list_attempts(input)
    }

    fn bug_stats(
        &self,
        input: &BugStatsInput,
    ) -> Result<forge_dispatch::studio_read::BugStats, ReadError> {
        self.record(BugStatsInput::NAME);
        self.inner.bug_stats(input)
    }

    fn bug_list(
        &self,
        input: &ListBugsInput,
    ) -> Result<forge_dispatch::studio_read::BugListPage, ReadError> {
        self.record(ListBugsInput::NAME);
        self.inner.bug_list(input)
    }

    fn bug_detail(
        &self,
        input: &BugIdInput,
    ) -> Result<forge_dispatch::studio_read::GetBugResponse, ReadError> {
        self.record(BugIdInput::NAME);
        self.inner.bug_detail(input)
    }
}

struct GitlessRunner;

impl forge_infra::ports::CommandRunner for GitlessRunner {
    fn run(
        &self,
        _program: &str,
        _args: &[&str],
        _cwd: Option<&std::path::Path>,
    ) -> Result<forge_infra::ports::RunOutput, forge_infra::ports::RunError> {
        Err(forge_infra::ports::RunError {
            message: "git unavailable in bug-face fixture".to_owned(),
            timed_out: false,
        })
    }
}

/// 步进时钟：每次 `now()` 前进一分钟，让 record_bug / resolve_bug 落出可排序的
/// 时间戳序列（不依赖真实时钟，也避免同刻并列）。
struct StepClock {
    step: Mutex<u32>,
}

impl StepClock {
    fn new() -> Self {
        Self {
            step: Mutex::new(0),
        }
    }
}

impl Clock for StepClock {
    fn now(&self) -> DateTime<Utc> {
        let mut step = self.step.lock().expect("clock step lock");
        *step += 1;
        chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 6, 2, 0, 0, 0)
            .single()
            .expect("base instant")
            + chrono::Duration::minutes(i64::from(*step))
    }
}

fn open_bug_face_db(file: &std::path::Path) -> forge_db::SharedConn {
    forge_db::open_shared(
        file,
        &[
            (
                forge_spec::migrations::SPEC_DOMAIN,
                forge_spec::migrations::spec_migrations().as_slice(),
            ),
            (
                forge_task::migrations::TASK_DOMAIN,
                forge_task::migrations::task_migrations().as_slice(),
            ),
            (
                forge_dispatch::migrations::STUDIO_DOMAIN,
                forge_dispatch::migrations::dispatch_migrations().as_slice(),
            ),
            (
                forge_project::migrations::PROJECT_DOMAIN,
                forge_project::migrations::project_migrations().as_slice(),
            ),
        ],
        "2026-01-01",
    )
    .expect("open forge db with project domain")
}

fn fx_session() -> forge_project::service::SessionContext {
    forge_project::service::SessionContext {
        reporter_override: Some("tester".to_owned()),
        session_id: Some("bug-face-fixture".to_owned()),
    }
}

fn fx_record_input(summary: &str, error_type: Option<&str>) -> forge_project::RecordBugInput {
    forge_project::RecordBugInput {
        branch: None,
        commit_hash: None,
        project_key: KEY.to_owned(),
        summary: summary.to_owned(),
        bug_desc: format!("desc of {summary}"),
        trigger_desc: format!("trigger of {summary}"),
        expected: format!("expected of {summary}"),
        actual: format!("actual of {summary}"),
        suspected: None,
        error_type: error_type.map(str::to_owned),
        recurrence_of: None,
        source_task_id: None,
        container_slug: None,
    }
}

fn record(service: &forge_project::BugService, input: &forge_project::RecordBugInput) -> String {
    service
        .record_bug(input, &fx_session())
        .expect("fixture record_bug")
        .card
        .row
        .id
}

/// 三终态各一条（fixed / unresolved / closed）。
fn resolve_states(service: &forge_project::BugService) {
    use forge_project::repos::CloseKind;
    use forge_project::service::{BugOutcome, ResolveBugInput};

    let base = ResolveBugInput {
        project_key: KEY.to_owned(),
        bug_id: String::new(),
        outcome: BugOutcome::Fixed,
        commit_hash: None,
        fix_approach: None,
        unresolved_reason: None,
        close_kind: None,
        close_reason: None,
        duplicate_of: None,
    };
    let fixed = record(service, &fx_record_input("state fixed", Some("state")));
    service
        .resolve_bug(
            &ResolveBugInput {
                bug_id: fixed,
                commit_hash: Some("0".repeat(40)),
                fix_approach: Some("minimal patch".to_owned()),
                ..base.clone()
            },
            &fx_session(),
        )
        .expect("resolve fixed");
    let unresolved = record(service, &fx_record_input("state unresolved", Some("state")));
    service
        .resolve_bug(
            &ResolveBugInput {
                bug_id: unresolved,
                outcome: BugOutcome::Unresolved,
                unresolved_reason: Some("cannot reproduce".to_owned()),
                ..base.clone()
            },
            &fx_session(),
        )
        .expect("resolve unresolved");
    let closed = record(service, &fx_record_input("state closed", Some("state")));
    service
        .resolve_bug(
            &ResolveBugInput {
                bug_id: closed,
                outcome: BugOutcome::Closed,
                close_kind: Some(CloseKind::NotABug),
                close_reason: Some("works as intended".to_owned()),
                ..base
            },
            &fx_session(),
        )
        .expect("resolve closed");
}

fn assert_same<T: std::fmt::Debug>(service_face: &T, reader_face: &T, label: &str) {
    assert_eq!(
        format!("{service_face:?}"),
        format!("{reader_face:?}"),
        "{label} 与 BugService 同库同参返回漂移"
    );
}

/// bug 三面夹具：同一临时库上 BugService（写径造数）与 SqliteStudioReader 并存；
/// 含四状态、21 错误类型与两条复发链，返回链根与链孙 id 供断言。
struct BugFaceFixture {
    _dir: tempfile::TempDir,
    service: forge_project::BugService,
    reader: SqliteStudioReader,
    root1: String,
    grand1: String,
    wildcard1: String,
}

fn bug_face_fixture() -> BugFaceFixture {
    use forge_project::RecordBugInput;

    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("forge.db");
    let shared = open_bug_face_db(&db_path);
    {
        let guard = lock(&shared);
        guard
            .execute(
                "INSERT INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                 VALUES ('bug-face-id', ?1, 'Bug Face Fixture', '', 0, '', 0, '2026-06-02T00:00:00+00:00', '2026-06-02T00:00:00+00:00')",
                rusqlite::params![KEY],
            )
            .expect("seed project row");
    }
    let service = forge_project::BugService::from_parts(
        Arc::clone(&shared),
        Arc::new(GitlessRunner),
        Arc::new(StepClock::new()),
    );

    let mut typed_ids = Vec::new();
    for index in 1..=21 {
        let input = fx_record_input(
            &format!("typed bug {index:02}"),
            Some(&format!("type-{index:02}")),
        );
        typed_ids.push(record(&service, &input));
    }
    assert!(typed_ids.len() >= 20);
    resolve_states(&service);
    let root1 = record(&service, &fx_record_input("root one", Some("chain")));
    let child1 = record(
        &service,
        &RecordBugInput {
            recurrence_of: Some(root1.clone()),
            ..fx_record_input("child one", Some("chain"))
        },
    );
    let grand1 = record(
        &service,
        &RecordBugInput {
            recurrence_of: Some(child1.clone()),
            ..fx_record_input("grand child", Some("chain"))
        },
    );
    let root2 = record(&service, &fx_record_input("root two", Some("chain")));
    let _child2 = record(
        &service,
        &RecordBugInput {
            recurrence_of: Some(root2.clone()),
            ..fx_record_input("child two", Some("chain"))
        },
    );

    let wildcard1 = record(
        &service,
        &fx_record_input("résumé wildcard_100% case", None),
    );

    let reader = SqliteStudioReader::new(&db_path);
    BugFaceFixture {
        _dir: dir,
        service,
        reader,
        root1,
        grand1,
        wildcard1,
    }
}

/// bug 台账三面 parity：只读门面与 BugService 在同一临时库上同参调用返回一致；
/// 夹具含四状态、≥20 错误类型与两条复发链，全部经 BugService 写径造数。
#[expect(
    clippy::too_many_lines,
    reason = "组合过滤 parity 循环与三面断言连续展开，拆小反而丢同参对应"
)]
#[test]
fn bug_faces_parity_with_bug_service_read_functions() {
    use forge_project::service::{
        BugStatsInput as ServiceStatsInput, ListBugsInput as ServiceListInput,
    };
    use forge_project::{BugStatus, ListSort};

    let fx = bug_face_fixture();

    let service_stats = fx
        .service
        .bug_stats(&ServiceStatsInput {
            project_key: KEY,
            status: &[],
            search: None,
            error_types: &[],
            recurrence_only: None,
        })
        .expect("service bug_stats");
    let reader_stats = fx
        .reader
        .bug_stats(&BugStatsInput {
            project_key: KEY.to_owned(),
            status: vec![],
            search: None,
            error_types: vec![],
            recurrence_only: None,
        })
        .expect("reader bug_stats");
    assert_same(&service_stats, &reader_stats, "bug_stats");
    assert!(reader_stats.by_error_type.len() >= 20, "≥20 错误类型聚合");
    assert_eq!(reader_stats.by_status[&BugStatus::Open], 27);
    assert_eq!(reader_stats.recurrence.recurrence, 3);

    let service_page = fx
        .service
        .list_bugs(&ServiceListInput {
            project_key: KEY,
            status: &[],
            search: None,
            error_types: &[],
            recurrence_only: None,
            sort: ListSort::Active,
            offset: 2,
            limit: Some(3),
        })
        .expect("service list_bugs");
    let reader_page = fx
        .reader
        .bug_list(&ListBugsInput {
            project_key: KEY.to_owned(),
            status: vec![],
            search: None,
            error_types: vec![],
            recurrence_only: None,
            sort: BugSort::Active,
            offset: 2,
            limit: Some(3),
        })
        .expect("reader bug_list");
    assert_same(&service_page, &reader_page, "bug_list 窗口");
    assert_eq!(reader_page.total, 30);
    assert_eq!(reader_page.cards.len(), 3);
    assert!(
        reader_page
            .cards
            .iter()
            .all(|card| card.row.bug_status == BugStatus::Open),
        "未闭环在前排序：窗口内全为 open"
    );

    for (status, search, error_types, recurrence_only) in [
        (vec!["open".to_owned()], None, vec![], None),
        (vec![], Some("bug 1".to_owned()), vec![], None),
        (
            vec![],
            None,
            vec!["type-03".to_owned(), "chain".to_owned()],
            None,
        ),
        (vec![], None, vec![], Some(true)),
        (
            vec!["open".to_owned()],
            Some("typed bug 0".to_owned()),
            vec![],
            Some(false),
        ),
    ] {
        let statuses: Vec<BugStatus> = status
            .iter()
            .map(|raw| match raw.as_str() {
                "open" => BugStatus::Open,
                "fixed" => BugStatus::Fixed,
                "unresolved" => BugStatus::Unresolved,
                "closed" => BugStatus::Closed,
                other => panic!("fixture status {other}"),
            })
            .collect();
        let service_page = fx
            .service
            .list_bugs(&ServiceListInput {
                project_key: KEY,
                status: &statuses,
                search: search.as_deref(),
                error_types: &error_types,
                recurrence_only,
                sort: ListSort::Active,
                offset: 0,
                limit: Some(5),
            })
            .expect("service list_bugs combo");
        let reader_page = fx
            .reader
            .bug_list(&ListBugsInput {
                project_key: KEY.to_owned(),
                status: status.clone(),
                search: search.clone(),
                error_types: error_types.clone(),
                recurrence_only,
                sort: BugSort::Active,
                offset: 0,
                limit: Some(5),
            })
            .expect("reader bug_list combo");
        assert_same(&service_page, &reader_page, "bug_list 组合过滤");

        let service_stats = fx
            .service
            .bug_stats(&ServiceStatsInput {
                project_key: KEY,
                status: &statuses,
                search: search.as_deref(),
                error_types: &error_types,
                recurrence_only,
            })
            .expect("service bug_stats combo");
        let reader_stats = fx
            .reader
            .bug_stats(&BugStatsInput {
                project_key: KEY.to_owned(),
                status,
                search,
                error_types,
                recurrence_only,
            })
            .expect("reader bug_stats combo");
        assert_same(&service_stats, &reader_stats, "bug_stats 组合过滤");
    }

    let service_detail = fx.service.get_bug(&fx.grand1).expect("service get_bug");
    let reader_detail = fx
        .reader
        .bug_detail(&BugIdInput {
            bug_id: fx.grand1.clone(),
        })
        .expect("reader bug_detail");
    assert_same(&service_detail, &reader_detail, "bug_detail");
    let chain = reader_detail.chain.expect("recurrence chain context");
    assert_eq!(chain.length, 3);
    assert_eq!(chain.root_bug_id, fx.root1);
    assert_eq!(chain.entries.len(), 3);
    assert_eq!(chain.current_index, 2);
    assert_eq!(chain.entries[2].row.id, fx.grand1);

    let missing = fx
        .reader
        .bug_detail(&BugIdInput {
            bug_id: "missing-bug".to_owned(),
        })
        .expect_err("unknown bug_id");
    assert!(
        missing.to_string().contains("ERR_BUG_NOT_FOUND"),
        "typed not-found 码透传：{missing}"
    );
}

/// search 与原内核 `matches_search` 的语义 parity：`%` / `_` / 转义符按字面
/// 匹配（LIKE … ESCAPE），Unicode 大小写双侧折叠（内置 lower 只折 ASCII）。
#[test]
fn bug_search_parity_with_kernel_matches_search() {
    use forge_project::filter::{bug_search_keys, matches_search};

    let fx = bug_face_fixture();
    let all = fx
        .reader
        .bug_list(&ListBugsInput {
            project_key: KEY.to_owned(),
            status: vec![],
            search: None,
            error_types: vec![],
            recurrence_only: None,
            sort: BugSort::Created,
            offset: 0,
            limit: Some(100),
        })
        .expect("reader bug_list 全量基线");

    for needle in ["one%", "_", "RÉSUMÉ"] {
        let expected_ids: Vec<&str> = all
            .cards
            .iter()
            .filter(|card| matches_search(Some(needle), &bug_search_keys(card)))
            .map(|card| card.row.id.as_str())
            .collect();
        let page = fx
            .reader
            .bug_list(&ListBugsInput {
                project_key: KEY.to_owned(),
                status: vec![],
                search: Some(needle.to_owned()),
                error_types: vec![],
                recurrence_only: None,
                sort: BugSort::Created,
                offset: 0,
                limit: Some(100),
            })
            .expect("reader bug_list search");
        let actual_ids: Vec<&str> = page.cards.iter().map(|card| card.row.id.as_str()).collect();
        assert_eq!(actual_ids, expected_ids, "search {needle:?} 与原内核漂移");
    }

    let underscore = fx
        .reader
        .bug_list(&ListBugsInput {
            project_key: KEY.to_owned(),
            status: vec![],
            search: Some("_".to_owned()),
            error_types: vec![],
            recurrence_only: None,
            sort: BugSort::Created,
            offset: 0,
            limit: Some(100),
        })
        .expect("reader bug_list 下划线检索");
    assert_eq!(underscore.total, 1, "下划线按字面匹配，不当通配符命中全表");
    assert_eq!(underscore.cards[0].row.id, fx.wildcard1);

    let non_ascii = fx
        .reader
        .bug_list(&ListBugsInput {
            project_key: KEY.to_owned(),
            status: vec![],
            search: Some("RÉSUMÉ".to_owned()),
            error_types: vec![],
            recurrence_only: None,
            sort: BugSort::Created,
            offset: 0,
            limit: Some(100),
        })
        .expect("reader bug_list 非 ASCII 大写检索");
    assert_eq!(non_ascii.total, 1, "非 ASCII 大写检索词命中小写列值");
    assert_eq!(non_ascii.cards[0].row.id, fx.wildcard1);
}

/// 同刻并列负向用例（spec 组）：两 spec created_at 相同、UUID 字典序与写入序刻意相反，
/// spec_cards 与 project_tree 的并列序按 rowid（写入序）决胜；交换 uuid 后结果序不变。
/// uuid 由直插控制（写径不露 id），沿本文件既有直插先例。
fn seed_tie_spec(conn: &rusqlite::Connection, slug: &str, id: &str, created_at: &str) {
    conn.execute(
        "INSERT INTO spec_specs (id, slug, title, spec_status, tiers_json, project_key, created_at, updated_at)
         VALUES (?1, ?2, ?2, 'draft', '[]', ?3, ?4, ?4)",
        rusqlite::params![id, slug, KEY, created_at],
    )
    .expect("seed tie spec row");
}

#[test]
fn spec_cards_and_tree_same_instant_order_survives_uuid_swap() {
    let created_at = "2026-06-01T12:00:00.000Z";
    let tie_early = "tie-spec-early";
    let tie_late = "tie-spec-late";
    // 两轮 uuid 互换：先插大词序 uuid、后插小词序 uuid 与其镜像——
    // rowid 决胜两轮同序（后插在前），uuid 词序决胜则两轮结果相反。
    let uuid_pairs = [
        (
            "ffffffff-0000-0000-0000-000000000001",
            "00000000-ffff-ffff-ffff-ffffffffffff",
        ),
        (
            "00000000-ffff-ffff-ffff-ffffffffffff",
            "ffffffff-0000-0000-0000-000000000001",
        ),
    ];
    for (early_id, late_id) in uuid_pairs {
        let fx = fixture();
        {
            let conn = lock(&fx.shared);
            seed_tie_spec(&conn, tie_early, early_id, created_at);
            seed_tie_spec(&conn, tie_late, late_id, created_at);
        }

        let page = fx
            .reader
            .spec_cards(&SpecCardsInput {
                project_key: KEY.to_owned(),
                milestone_id: None,
                offset: 0,
                limit: u64::MAX,
            })
            .expect("spec_cards");
        let positions = |needle: &str| {
            page.rows
                .iter()
                .position(|card| card.slug == needle)
                .expect("tie spec in page")
        };
        assert!(
            positions(tie_late) < positions(tie_early),
            "spec_cards 同刻并列按写入序（后插在前）：{early_id} / {late_id}"
        );

        let tree = fx
            .reader
            .project_tree(&ProjectTreeInput {
                project_key: KEY.to_owned(),
            })
            .expect("project_tree");
        let tree_positions = |needle: &str| {
            tree.standalone_specs
                .iter()
                .position(|spec| spec.slug == needle)
                .expect("tie spec in tree")
        };
        assert!(
            tree_positions(tie_late) < tree_positions(tie_early),
            "左树 spec 同刻并列按写入序（后插在前）：{early_id} / {late_id}"
        );
    }
}

/// 同刻并列负向用例（attempt 组）：两 attempt.claimed 同刻、entity_id（uuid）与
/// 写入序刻意相反，尝试行并列序按 claim 事件 seq 决胜；交换 uuid 后结果序不变。
#[test]
fn attempts_same_instant_order_survives_uuid_swap() {
    let created_at = "2026-06-01T13:00:00.000Z";
    let payload = |task_id: &str| {
        format!(
            r#"{{"run_id":null,"task_id":"{task_id}","local_id":"01","attempt_seq":1,"expert":null}}"#
        )
    };
    let uuid_pairs = [
        (
            "ffffffff-0000-0000-0000-000000000002",
            "00000000-ffff-ffff-ffff-fffffffffffe",
        ),
        (
            "00000000-ffff-ffff-ffff-fffffffffffe",
            "ffffffff-0000-0000-0000-000000000002",
        ),
    ];
    for (early_id, late_id) in uuid_pairs {
        let fx = fixture();
        {
            let conn = lock(&fx.shared);
            for (entity_id, task_id) in [(early_id, "task-tie-early"), (late_id, "task-tie-late")] {
                conn.execute(
                    "INSERT INTO dispatch_events (id, project_key, slug, stream, event_type, entity_id, session_id, payload_json, created_at)
                     VALUES (?1, ?2, 'tie-attempt', 'attempt', 'attempt.claimed', ?3, NULL, ?4, ?5)",
                    rusqlite::params![
                        format!("id-{entity_id}"),
                        KEY,
                        entity_id,
                        payload(task_id),
                        created_at,
                    ],
                )
                .expect("seed tie attempt event");
            }
        }

        let page = fx
            .reader
            .list_attempts(&AttemptPageInput {
                project_key: KEY.to_owned(),
                offset: 0,
                limit: u64::MAX,
            })
            .expect("list_attempts");
        let positions = |needle: &str| {
            page.rows
                .iter()
                .position(|row| row.task_id == needle)
                .expect("tie attempt row in page")
        };
        assert!(
            positions("task-tie-late") < positions("task-tie-early"),
            "尝试行同刻并列按 claim seq（后插在前）：{early_id} / {late_id}"
        );
    }
}

/// 同刻并列负向用例（bug 组）：两 bug created_at 相同、UUID 字典序与写入序刻意相反，
/// bug 全表并列序按 rowid（写入序）决胜；交换 uuid 后结果序不变。
#[test]
fn bug_list_same_instant_order_survives_uuid_swap() {
    let created_at = "2026-06-01T14:00:00.000Z";
    let uuid_pairs = [
        (
            "ffffffff-0000-0000-0000-000000000003",
            "00000000-ffff-ffff-ffff-fffffffffffffd",
        ),
        (
            "00000000-ffff-ffff-ffff-fffffffffffffd",
            "ffffffff-0000-0000-0000-000000000003",
        ),
    ];
    for (early_id, late_id) in uuid_pairs {
        let fx = fixture();
        {
            let conn = lock(&fx.shared);
            for (bug_id, summary) in [(early_id, "同刻早录"), (late_id, "同刻晚录")] {
                conn.execute(
                    "INSERT INTO project_bugs (id, project_key, summary, bug_desc, trigger_desc, expected, actual, bug_status, container_slug, reporter, created_at, updated_at)
                     VALUES (?1, ?2, ?3, '同刻决胜夹具描述', '同刻决胜夹具触发', '同刻决胜夹具预期', '同刻决胜夹具实际', 'open', 'tie-bug', 'tester', ?4, ?4)",
                    rusqlite::params![bug_id, KEY, summary, created_at],
                )
                .expect("seed tie bug row");
            }
        }

        let page = fx
            .reader
            .bug_list(&ListBugsInput {
                project_key: KEY.to_owned(),
                status: vec![],
                search: None,
                error_types: vec![],
                recurrence_only: None,
                sort: BugSort::Active,
                offset: 0,
                limit: Some(100),
            })
            .expect("bug_list");
        let positions = |needle: &str| {
            page.cards
                .iter()
                .position(|card| card.row.id == needle)
                .expect("tie bug in page")
        };
        assert!(
            positions(late_id) < positions(early_id),
            "bug 全表同刻并列按写入序（后插在前）：{early_id} / {late_id}"
        );
    }
}

#[test]
fn ac_projection_passes_through_ac_results_evidence() {
    let fx = fixture();
    let initial = fx
        .reader
        .spec_detail_card(&SpecDetailInput {
            slug: "spec-linked-a".to_owned(),
        })
        .expect("initial spec_detail_card");
    let ac = &initial.goals[0].acs[0];
    let task_id = &ac.tasks[0].task_id;
    let next_seq = i64::try_from(ac.tasks[0].settlement_seq + 1).expect("seq");
    let payload = serde_json::json!([{
        "criterion": ac.text,
        "met": true,
        "evidence": "cargo test -p forge-dispatch studio_read ok"
    }])
    .to_string();
    {
        let conn = lock(&fx.shared);
        conn.execute(
            "INSERT INTO task_settlements (id, task_id, seq, result, ac_results_json, created_at)
             VALUES (?1, ?2, ?3, 'success', ?4, '2026-06-01T15:00:00.000Z')",
            rusqlite::params!["settle-ev-2", task_id, next_seq, payload],
        )
        .expect("insert ac_results_json settlement");
    }
    let card = fx
        .reader
        .spec_detail_card(&SpecDetailInput {
            slug: "spec-linked-a".to_owned(),
        })
        .expect("spec_detail_card");
    let ac = &card.goals[0].acs[0];
    assert_eq!(ac.tasks.len(), 1);
    assert_eq!(
        ac.tasks[0].evidence.as_deref(),
        Some("cargo test -p forge-dispatch studio_read ok")
    );
}

#[test]
fn pending_five_places_parity_with_awaiting_approval_and_reason() {
    let fx = fixture();
    let specs = SpecService::from_shared(Arc::clone(&fx.shared));
    let awaiting = specs
        .list_awaiting_acceptance(KEY)
        .expect("awaiting acceptance");
    let decisions = {
        let conn = lock(&fx.shared);
        forge_dispatch::pending::pending_decisions(&conn, &awaiting, KEY)
            .expect("pending_decisions")
    };
    let approval_row = decisions
        .iter()
        .find(|row| row.kind == forge_dispatch::pending::PendingKind::AwaitingApproval)
        .expect("awaiting_approval row present");
    assert_eq!(approval_row.phase, "approval");
    assert!(
        approval_row
            .reason
            .as_deref()
            .is_some_and(|reason| !reason.is_empty()),
        "pending decision carries non-empty reason"
    );

    let shell = fx
        .reader
        .shell_status(&ShellStatusInput {
            project_keys: vec![KEY.to_owned()],
        })
        .expect("shell_status");
    let tree = fx
        .reader
        .project_tree(&ProjectTreeInput {
            project_key: KEY.to_owned(),
        })
        .expect("project_tree");
    let overview = fx
        .reader
        .overview_summary(&OverviewInput {
            project_key: KEY.to_owned(),
        })
        .expect("overview_summary");

    let expected = u64::try_from(decisions.len()).unwrap_or(u64::MAX);
    assert_eq!(shell.projects[0].pending, expected);
    assert_eq!(shell.pending_total, expected);
    assert_eq!(tree.pending_count, expected);
    assert_eq!(overview.pending_decisions, expected);
    assert_eq!(overview.active_specs, 3);
}

#[cfg(test)]
fn explain_details(conn: &rusqlite::Connection, sql: &str) -> Vec<String> {
    let mut stmt = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .expect("prepare explain");
    let count = stmt.column_count();
    stmt.query_map([], |row| row.get::<_, String>(count - 1))
        .expect("query explain")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect explain")
}

#[cfg(test)]
fn seed_in_progress_spec_with_task(
    shared: &forge_db::SharedConn,
    writer: &FsDocWriter,
    project_key: &str,
    slug: &str,
    title: &str,
    at_str: &str,
) {
    let specs = SpecService::from_shared(Arc::clone(shared));
    let at = clock_at(at_str).now();
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: project_key.to_owned(),
                slug: slug.to_owned(),
                title: title.to_owned(),
                tiers: Some(vec!["internal-api".to_owned()]),
                milestone_id: None,
                doc_rel_path: None,
                doc_content: None,
                goals: vec![GoalInput {
                    title: "目标".to_owned(),
                    brief: None,
                    acs: vec!["AC1".to_owned()],
                }],
            },
            writer,
            at,
        )
        .expect("create_spec");
    for (target, actor) in [
        (SpecStatus::AwaitingApproval, TransitionActor::PluginTool),
        (SpecStatus::Approved, TransitionActor::Ui),
        (SpecStatus::InProgress, TransitionActor::PluginTool),
    ] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: project_key.to_owned(),
                    slug: slug.to_owned(),
                    to: target,
                    note: None,
                    actor,
                },
                writer,
                at,
            )
            .expect("transition_spec");
    }
    let conn = lock(shared);
    add_task(
        &conn,
        &clock_at(at_str),
        &AddTaskInput {
            project_key,
            slug,
            title: &format!("{title} 任务"),
            brief: Some("简报"),
            acceptance_criteria_json: Some(r#"["AC1"]"#),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("add_task");
}

#[test]
fn project_schedule_empty_project_returns_empty_view() {
    let fx = fixture();
    let view = fx
        .reader
        .project_schedule(&ProjectInput {
            project_key: "empty-proj".to_owned(),
        })
        .expect("project_schedule");
    assert_eq!(
        view.open,
        [] as [forge_dispatch::studio_read::OpenScheduleView; 0]
    );
    assert_eq!(
        view.history,
        [] as [forge_dispatch::studio_read::ClosedScheduleSummary; 0]
    );
    let specs = fx
        .reader
        .schedulable_specs(&ProjectInput {
            project_key: "empty-proj".to_owned(),
        })
        .expect("schedulable_specs");
    assert_eq!(
        specs,
        [] as [forge_dispatch::studio_read::SchedulableSpecRow; 0]
    );
}

#[cfg(test)]
fn seed_multi_chain_schedule_fixture(
    shared: &forge_db::SharedConn,
    writer: &FsDocWriter,
) -> (String, String) {
    for (slug, title) in [
        ("c1-a", "链一甲"),
        ("c1-b", "链一乙"),
        ("c2-a", "链二甲"),
        ("c2-b", "链二乙"),
        ("c3-a", "链三甲"),
        ("other-a", "他项目"),
    ] {
        let project = if slug == "other-a" { OTHER_KEY } else { KEY };
        seed_in_progress_spec_with_task(
            shared,
            writer,
            project,
            slug,
            title,
            "2026-06-01T08:00:00Z",
        );
    }

    let mut conn = lock(shared);
    let clk1 = clock_at("2026-06-01T08:01:00Z");
    let log1 = forge_dispatch::schedule::ScheduleLog::new(&conn, &clk1);
    let c1_id = log1
        .create_chain(KEY, &["c1-a".to_owned(), "c1-b".to_owned()])
        .expect("create c1")
        .chain_id;
    let c2_id = log1
        .create_chain(KEY, &["c2-a".to_owned(), "c2-b".to_owned()])
        .expect("create c2")
        .chain_id;
    let _c3_id = log1
        .create_chain(KEY, &["c3-a".to_owned()])
        .expect("create c3")
        .chain_id;
    let _other_id = log1
        .create_chain(OTHER_KEY, &["other-a".to_owned()])
        .expect("create other")
        .chain_id;

    let clk2 = clock_at("2026-06-01T08:02:00Z");
    for (slug, session_id, worktree) in [
        ("c1-a", "claude-code:s-c1", "/repo/wt-1"),
        ("c2-a", "claude-code:s-c2", "/repo/wt-2"),
    ] {
        let receipt = claim_step(
            &mut conn,
            &clk2,
            &ClaimStepInput {
                project_key: KEY,
                slug,
                session_id,
                worktree: Some(worktree),
            },
        )
        .expect("claim");
        assert!(matches!(receipt, ClaimReceipt::Claimed(_)));
    }

    forge_dispatch::schedule::ScheduleLog::new(&conn, &clk2)
        .mark_node_done(KEY, "c2-a")
        .expect("done c2-a");
    (c1_id, c2_id)
}

#[cfg(test)]
fn find_open_chain<'a>(
    view: &'a forge_dispatch::studio_read::ProjectScheduleView,
    chain_id: &str,
) -> &'a forge_dispatch::studio_read::OpenScheduleView {
    view.open
        .iter()
        .find(|c| c.chain_id == chain_id)
        .expect("open chain")
}

#[cfg(test)]
fn assert_conflict_after_same_worktree_claim(
    shared: &forge_db::SharedConn,
    reader: &SqliteStudioReader,
    c1_id: &str,
    c2_id: &str,
) {
    {
        let mut conn = lock(shared);
        let clk3 = clock_at("2026-06-01T08:03:00Z");
        let receipt = claim_step(
            &mut conn,
            &clk3,
            &ClaimStepInput {
                project_key: KEY,
                slug: "c2-b",
                session_id: "claude-code:s-c2b",
                worktree: Some("/repo/wt-1/"),
            },
        )
        .expect("claim c2-b");
        assert!(matches!(receipt, ClaimReceipt::Claimed(_)));
    }
    let view = reader
        .project_schedule(&ProjectInput {
            project_key: KEY.to_owned(),
        })
        .expect("project_schedule conflict");
    assert!(find_open_chain(&view, c1_id).worktree_conflict);
    assert!(find_open_chain(&view, c2_id).worktree_conflict);
    let c3 = view
        .open
        .iter()
        .find(|c| c.head.as_deref() == Some("c3-a"))
        .expect("c3 after");
    assert!(!c3.worktree_conflict);
}

#[test]
fn project_schedule_multi_chain_worktree_projection_and_conflict() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("forge.db");
    let shared = open_forge_db(&db_path);
    let writer = FsDocWriter {
        project_root: dir.path().to_path_buf(),
    };
    let (c1_id, c2_id) = seed_multi_chain_schedule_fixture(&shared, &writer);

    let reader = SqliteStudioReader::new(&db_path);
    let view = reader
        .project_schedule(&ProjectInput {
            project_key: KEY.to_owned(),
        })
        .expect("project_schedule");
    assert_eq!(view.open.len(), 3);
    assert_eq!(
        view.history,
        [] as [forge_dispatch::studio_read::ClosedScheduleSummary; 0]
    );

    let c1 = find_open_chain(&view, &c1_id);
    assert_eq!(c1.head.as_deref(), Some("c1-a"));
    assert_eq!(c1.worktree.as_deref(), Some("/repo/wt-1"));
    assert!(!c1.worktree_conflict);
    assert_eq!(c1.nodes.len(), 2);
    assert_eq!(c1.nodes[0].title, "链一甲");
    assert_eq!(c1.nodes[0].spec_status.as_deref(), Some("in_progress"));
    assert_eq!((c1.nodes[0].task_done, c1.nodes[0].task_total), (0, 1));
    assert!(c1.nodes[0].is_head);
    assert!(!c1.nodes[0].done);

    let c2 = find_open_chain(&view, &c2_id);
    assert_eq!(c2.head.as_deref(), Some("c2-b"));
    assert_eq!(c2.worktree.as_deref(), Some("/repo/wt-2"));
    assert!(!c2.worktree_conflict);
    assert!(c2.nodes[0].done);
    assert!(c2.nodes[1].is_head);

    let c3 = view
        .open
        .iter()
        .find(|c| c.head.as_deref() == Some("c3-a"))
        .expect("c3");
    assert_eq!(c3.worktree, None);
    assert!(!c3.worktree_conflict);

    assert_conflict_after_same_worktree_claim(&shared, &reader, &c1_id, &c2_id);
}

#[test]
fn project_schedule_history_reverse_chronological_with_auto_and_manual_close() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("forge.db");
    let shared = open_forge_db(&db_path);
    {
        let conn = lock(&shared);
        let clk1 = clock_at("2026-06-01T08:00:00Z");
        let log1 = forge_dispatch::schedule::ScheduleLog::new(&conn, &clk1);
        let c1 = log1
            .create_chain(KEY, &["h1-a".to_owned()])
            .expect("create h1")
            .chain_id;
        let c2 = log1
            .create_chain(KEY, &["h2-a".to_owned(), "h2-b".to_owned()])
            .expect("create h2")
            .chain_id;

        let clk2 = clock_at("2026-06-01T08:05:00Z");
        let log2 = forge_dispatch::schedule::ScheduleLog::new(&conn, &clk2);
        log2.mark_node_done(KEY, "h1-a").expect("auto complete h1");

        let clk3 = clock_at("2026-06-01T08:10:00Z");
        let log3 = forge_dispatch::schedule::ScheduleLog::new(&conn, &clk3);
        log3.stop_chain(KEY, Some(&c2), "人工提前停止", false)
            .expect("manual stop h2");
        let _ = c1;
    }

    let reader = SqliteStudioReader::new(&db_path);
    let view = reader
        .project_schedule(&ProjectInput {
            project_key: KEY.to_owned(),
        })
        .expect("project_schedule");
    assert_eq!(
        view.open,
        [] as [forge_dispatch::studio_read::OpenScheduleView; 0]
    );
    assert_eq!(view.history.len(), 2);
    assert_eq!(view.history[0].slugs, vec!["h2-a", "h2-b"]);
    assert_eq!(view.history[0].done, [] as [String; 0]);
    assert_eq!(
        view.history[0].close_kind,
        forge_dispatch::studio_read::ScheduleCloseKind::ManualStopped
    );
    assert_eq!(view.history[0].reason.as_deref(), Some("人工提前停止"));

    assert_eq!(view.history[1].slugs, vec!["h1-a"]);
    assert_eq!(view.history[1].done, vec!["h1-a"]);
    assert_eq!(
        view.history[1].close_kind,
        forge_dispatch::studio_read::ScheduleCloseKind::AutoCompleted
    );
    assert_eq!(
        view.history[1].reason.as_deref(),
        Some(forge_dispatch::schedule::CHAIN_COMPLETED_REASON)
    );
}

#[test]
fn schedulable_specs_filters_in_progress_and_approved_in_sql_with_task_counts() {
    let fx = fixture();
    let writer = FsDocWriter {
        project_root: fx.dir.path().to_path_buf(),
    };
    let specs = SpecService::from_shared(Arc::clone(&fx.shared));
    let at = clock_at("2026-06-01T09:00:00Z").now();
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: KEY.to_owned(),
                slug: "sched-approved".to_owned(),
                title: "已批准规格".to_owned(),
                tiers: Some(vec!["internal-api".to_owned()]),
                milestone_id: None,
                doc_rel_path: None,
                doc_content: None,
                goals: vec![GoalInput {
                    title: "G".to_owned(),
                    brief: None,
                    acs: vec!["AC1".to_owned()],
                }],
            },
            &writer,
            at,
        )
        .expect("create approved");
    for (target, actor) in [
        (SpecStatus::AwaitingApproval, TransitionActor::PluginTool),
        (SpecStatus::Approved, TransitionActor::Ui),
    ] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: KEY.to_owned(),
                    slug: "sched-approved".to_owned(),
                    to: target,
                    note: None,
                    actor,
                },
                &writer,
                at,
            )
            .expect("transition approved");
    }
    seed_in_progress_spec_with_task(
        &fx.shared,
        &writer,
        KEY,
        "sched-in-progress",
        "进行中规格",
        "2026-06-01T09:01:00Z",
    );

    let rows = fx
        .reader
        .schedulable_specs(&ProjectInput {
            project_key: KEY.to_owned(),
        })
        .expect("schedulable_specs");
    let slugs: Vec<&str> = rows.iter().map(|r| r.slug.as_str()).collect();
    assert_eq!(slugs, vec!["sched-in-progress", "sched-approved"]);
    assert_eq!(rows[0].status, "in_progress");
    assert_eq!((rows[0].task_done, rows[0].task_total), (0, 1));
    assert_eq!(rows[1].status, "approved");
    assert_eq!((rows[1].task_done, rows[1].task_total), (0, 0));
}

#[test]
fn project_schedule_explain_query_plan_uses_v3_and_scope_indexes() {
    let fx = fixture();
    let conn = lock(&fx.shared);

    let scope_plan = explain_details(
        &conn,
        "SELECT seq, id, project_key, slug, stream, event_type, entity_id, session_id, payload_json, created_at
         FROM dispatch_events
         WHERE project_key = 'proj-a' AND stream = 'schedule' AND slug IS NULL
         ORDER BY seq ASC",
    );
    let scope_joined = scope_plan.join(" | ");
    assert!(
        scope_joined.contains("idx_dispatch_events_scope"),
        "expected idx_dispatch_events_scope in plan: {scope_joined}"
    );
    assert!(
        !scope_joined.contains("SCAN dispatch_events"),
        "unexpected full scan in scope plan: {scope_joined}"
    );

    let wt_plan = explain_details(
        &conn,
        "SELECT seq, json_extract(payload_json, '$.worktree') AS worktree
         FROM dispatch_events INDEXED BY idx_dispatch_events_attempt_claimed
         WHERE project_key = 'proj-a'
           AND slug = 'spec-linked-a'
           AND stream = 'attempt'
           AND event_type = 'attempt.claimed'
           AND json_extract(payload_json, '$.worktree') IS NOT NULL
           AND length(trim(json_extract(payload_json, '$.worktree'))) > 0
         ORDER BY seq DESC
         LIMIT 1",
    );
    let wt_joined = wt_plan.join(" | ");
    assert!(
        wt_joined.contains("idx_dispatch_events_attempt_claimed"),
        "expected idx_dispatch_events_attempt_claimed in plan: {wt_joined}"
    );
    assert!(
        !wt_joined.contains("SCAN dispatch_events"),
        "unexpected full scan in worktree plan: {wt_joined}"
    );
}

#[test]
fn spec_detail_card_projects_standalone_evidence_for_unmatched_evidence_tasks() {
    let fx = fixture();
    let at = clock_at("2026-06-01T08:00:00.000Z");
    let shot_dir = fx.dir.path().join("walkthrough");
    std::fs::create_dir_all(&shot_dir).expect("mkdir");
    let shot = shot_dir.join("shot.png");
    std::fs::write(&shot, b"png").expect("write png");

    let added = add_task_at(
        &fx.shared,
        &at,
        "spec-linked-a",
        "独立真机走查",
        Some("独立真机走查并输出截图证据"),
    );
    {
        let mut guard = lock(&fx.shared);
        let pass = |_: &rusqlite::Connection| Ok(true);
        forge_task::claim::claim(
            &mut guard,
            &at,
            &forge_task::claim::ClaimInput {
                project_key: KEY,
                slug: "spec-linked-a",
                session_id: SESSION,
                local_id: Some(&added.local_id),
                predicate: Some(&pass),
            },
        )
        .expect("claim standalone task");
    }
    let shot_str = shot.to_string_lossy().into_owned();
    settle(
        &fx.shared,
        &at,
        "spec-linked-a",
        &added.local_id,
        true,
        &[&shot_str],
        Some(fx.dir.path()),
    );

    let card = fx
        .reader
        .spec_detail_card(&SpecDetailInput {
            slug: "spec-linked-a".to_owned(),
        })
        .expect("spec_detail_card");
    assert_eq!(card.standalone_evidence.len(), 1);
    assert_eq!(card.standalone_evidence[0].task_id, added.task_id);
    assert!(
        card.standalone_evidence[0]
            .artifacts
            .iter()
            .any(|path| path.ends_with("shot.png"))
    );
}
