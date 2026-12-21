//! 写径守卫集成断言（ui-usage §3.2 / spec G4）：真实临时库上，
//! 人专边（工具面调）与必填理由边按内核规则拒收返回 typed 错误码且零落库；
//! 合法边落库并写 `spec_transitions` / 任务审计行。UI 弹窗提交回调直调这些内核写径。

#![expect(
    clippy::expect_used,
    reason = "集成夹具装配失败应立即 panic 暴露，而非静默降级"
)]

use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::errors::SpecErrorCode;
use forge_spec::machines::SpecStatus;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_task::add::{AddTaskInput, add_task};
use forge_task::machines::TaskStatus;
use forge_task::query::{TaskDetailInput, task_detail};
use forge_task::transition::{TransitionInput, transition_via_tool};

struct WallClock;

impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

fn fixture() -> (Arc<tempfile::TempDir>, SpecService) {
    let home = Arc::new(tempfile::tempdir().expect("临时 FORGE_HOME"));
    let conn = forge_compose::open_forge_db(home.path(), &WallClock).expect("建临时库");
    let specs = SpecService::from_shared(conn);
    specs
        .shared_conn()
        .lock()
        .expect("连接锁")
        .execute(
            "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES ('guard', 'guard', '守卫集成项目', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [],
        )
        .expect("预置项目行");
    (home, specs)
}

fn create_draft_spec(specs: &SpecService, writer: &FsDocWriter) {
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: "guard".to_owned(),
                slug: "guard-spec".to_owned(),
                title: "守卫集成规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G".to_owned(),
                    brief: None,
                    acs: vec!["守卫集成 AC".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            writer,
            WallClock.now(),
        )
        .expect("建 draft spec");
}

fn spec_state(specs: &SpecService) -> (SpecStatus, usize) {
    let detail = specs
        .get_spec("guard", "guard-spec")
        .expect("读 spec")
        .expect("spec 应存在");
    (detail.spec.status, detail.transitions.len())
}

fn task_state(specs: &SpecService, task_id: &str) -> (TaskStatus, usize) {
    let conn = specs.shared_conn();
    let guard = conn.lock().expect("连接锁");
    let detail = task_detail(
        &guard,
        &TaskDetailInput {
            project_key: "guard",
            task_id,
        },
    )
    .expect("读任务详情");
    let records = detail
        .records
        .iter()
        .filter(|record| record.verb == "transition")
        .count();
    (detail.card.task_status, records)
}

#[test]
fn spec_write_guard_rejects_and_persists_legal_edge() {
    let (home, specs) = fixture();
    let writer = FsDocWriter {
        project_root: home.path().join("project"),
    };
    create_draft_spec(&specs, &writer);
    specs
        .transition_spec(
            &TransitionSpecInput {
                project_key: "guard".to_owned(),
                slug: "guard-spec".to_owned(),
                to: SpecStatus::AwaitingApproval,
                note: Some("提请评审".to_owned()),
                actor: TransitionActor::Ui,
            },
            &writer,
            WallClock.now(),
        )
        .expect("合法边：draft → awaiting_approval");

    let before = spec_state(&specs);
    assert_eq!(before.0, SpecStatus::AwaitingApproval);
    assert_eq!(before.1, 1, "合法边应恰写一条 spec_transitions 审计");

    let err = specs
        .transition_spec(
            &TransitionSpecInput {
                project_key: "guard".to_owned(),
                slug: "guard-spec".to_owned(),
                to: SpecStatus::Draft,
                note: None,
                actor: TransitionActor::Ui,
            },
            &writer,
            WallClock.now(),
        )
        .expect_err("必填理由边缺 note 应拒收");
    assert_eq!(err.code, SpecErrorCode::RejectNoteRequired);
    assert_eq!(
        spec_state(&specs),
        before,
        "必填理由边拒收应零落库：状态与审计行均不变"
    );

    let err = forge_mcp::gate::transition_spec(
        &specs,
        &writer,
        "guard",
        "guard-spec",
        SpecStatus::Discarded,
        None,
        WallClock.now(),
    )
    .expect_err("人专边经工具面调应拒收");
    assert_eq!(err.code, "ERR_SPEC_HUMAN_ONLY_EDGE");
    assert_eq!(
        spec_state(&specs),
        before,
        "人专边拒收应零落库：状态与审计行均不变"
    );

    let row = specs
        .transition_spec(
            &TransitionSpecInput {
                project_key: "guard".to_owned(),
                slug: "guard-spec".to_owned(),
                to: SpecStatus::Approved,
                note: Some("评审通过".to_owned()),
                actor: TransitionActor::Ui,
            },
            &writer,
            WallClock.now(),
        )
        .expect("合法边：awaiting_approval → approved");
    assert_eq!(row.status, SpecStatus::Approved);
    let (status, transitions) = spec_state(&specs);
    assert_eq!(status, SpecStatus::Approved, "合法边应落库");
    assert_eq!(transitions, 2, "合法边应追加一条 spec_transitions 审计");
}

#[test]
fn task_write_guard_rejects_and_persists_legal_edge() {
    let (_home, specs) = fixture();
    let conn = specs.shared_conn();
    let task = {
        let guard = conn.lock().expect("连接锁");
        add_task(
            &guard,
            &WallClock,
            &AddTaskInput {
                project_key: "guard",
                slug: "guard-container",
                title: "守卫集成任务",
                brief: None,
                acceptance_criteria_json: None,
                priority: None,
                tiers_json: None,
                scope_json: None,
                context_json: None,
                depends_on: &[],
                source_task: None,
                block_source: false,
            },
        )
        .expect("建任务卡")
    };
    let input = TransitionInput {
        project_key: "guard",
        task_id: task.task_id.as_str(),
        to_status: TaskStatus::Blocked,
        reason: "",
    };

    let err = {
        let guard = conn.lock().expect("连接锁");
        transition_via_tool(&guard, &WallClock, &input)
    }
    .expect_err("必填理由边空 reason 应拒收");
    assert_eq!(err.code(), "ERR_REASON_REQUIRED");
    assert_eq!(
        task_state(&specs, &task.task_id),
        (TaskStatus::Pending, 0),
        "必填理由边拒收应零落库"
    );

    let err = {
        let guard = conn.lock().expect("连接锁");
        transition_via_tool(
            &guard,
            &WallClock,
            &TransitionInput {
                to_status: TaskStatus::InProgress,
                reason: "程序面动词专属，工具面不开放",
                ..input
            },
        )
    }
    .expect_err("人专边经工具面调应拒收");
    assert_eq!(
        err.code(),
        "ERR_INVALID_TRANSITION",
        "工具面边表不含人专边，应 typed 拒收"
    );
    assert_eq!(
        task_state(&specs, &task.task_id),
        (TaskStatus::Pending, 0),
        "人专边拒收应零落库"
    );

    let outcome = {
        let guard = conn.lock().expect("连接锁");
        transition_via_tool(
            &guard,
            &WallClock,
            &TransitionInput {
                to_status: TaskStatus::Blocked,
                reason: "前置 4.3 未完成",
                ..input
            },
        )
    }
    .expect("合法边：pending → blocked");
    assert_eq!(outcome.from_status, TaskStatus::Pending);
    assert_eq!(
        task_state(&specs, &task.task_id),
        (TaskStatus::Blocked, 1),
        "合法边应落库并写一条 transition 审计行"
    );
}
