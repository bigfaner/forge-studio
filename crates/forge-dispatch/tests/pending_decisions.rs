//! `pending_decisions` 四行待裁决集成测：真实临时库（spec + task-loop + forge-studio 三域同链），
//! 经生产写径逐行造数——attempt 认领 / escalation 开放解除 / 规格三实体待验收流转 /
//! 效果链三次重试用尽（真实 triage 拒绝计次路径，禁手工置计数），断言四行各自命中、
//! 互不串行与六字段投影。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::sync::Arc;

use chrono::{DateTime, Utc};
use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::escalations::{
    EscalationOpenInput, EscalationResolveInput, open_escalation, resolve_escalation,
};
use forge_dispatch::events::{DispatchAppend, EventLog, EventType};
use forge_dispatch::pending::{
    PendingDecision, PendingKind, pending_decision_counts, pending_decisions,
};
use forge_dispatch::triage::{
    RawTriageDecision, SubmitTriageInput, TRIAGE_ATTEMPTS_LIMIT, TriageAction, submit_decision,
};
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::{ObjectiveStatus, SpecStatus};
use forge_spec::milestone::{CreateMilestoneInput, TransitionMilestoneInput};
use forge_spec::roadmap::{CreateRoadmapInput, TransitionRoadmapInput};
use forge_spec::service::{AwaitingItem, SpecService};
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_task::add::{AddTaskInput, AddTaskResult};
use forge_task::audit::AuditActor;
use forge_task::machines::{TaskAction, TaskStatus};
use forge_task::transition::{TransitionInput, transition_human, transition_programmatic};

mod support;

use support::{FixedClock, open_forge_db};

const KEY: &str = "Z-project-pending@deadbeef";
const OTHER_KEY: &str = "Z-project-other@cafebabe";
const SLUG: &str = "pending-spec";
const SESSION: &str = "claude-code:session-15";
const NOW: DateTime<Utc> = match DateTime::from_timestamp(1_768_100_000, 0) {
    Some(t) => t,
    None => panic!("常数时间戳构造失败"),
};

const TASK_SCOPE: &str =
    r#"{"created":["crates/pending/src/new.rs"],"modified":["crates/pending/src/lib.rs"]}"#;

struct Harness {
    _dir: tempfile::TempDir,
    writer: FsDocWriter,
    shared: forge_db::SharedConn,
    spec: SpecService,
}

fn clock() -> FixedClock {
    FixedClock(NOW)
}

fn lock(shared: &forge_db::SharedConn) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
    shared.lock().expect("conn lock")
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let shared = open_forge_db(&dir.path().join("forge.db"));
        let spec = SpecService::from_shared(Arc::clone(&shared));
        let writer = FsDocWriter {
            project_root: dir.path().to_path_buf(),
        };
        Self {
            _dir: dir,
            writer,
            shared,
            spec,
        }
    }

    fn add(&self, project_key: &str, title: &str, scope_json: Option<&str>) -> AddTaskResult {
        let guard = lock(&self.shared);
        forge_task::add::add_task(
            &guard,
            &clock(),
            &AddTaskInput {
                project_key,
                slug: SLUG,
                title,
                brief: None,
                acceptance_criteria_json: None,
                priority: None,
                tiers_json: None,
                scope_json,
                context_json: None,
                depends_on: &[],
                source_task: None,
                block_source: false,
            },
        )
        .expect("add fixture task")
    }

    fn block_via_human(&self, project_key: &str, task_id: &str) {
        let guard = lock(&self.shared);
        transition_human(
            &guard,
            &clock(),
            &TransitionInput {
                project_key,
                task_id,
                to_status: TaskStatus::Blocked,
                reason: "人工置受阻",
            },
            AuditActor::Ui,
        )
        .expect("human block transition");
    }

    fn append_attempt(&self, attempt_id: &str, task_id: &str) {
        let guard = lock(&self.shared);
        let _ = transition_programmatic(
            &guard,
            &clock(),
            &TransitionInput {
                project_key: KEY,
                task_id,
                to_status: TaskStatus::InProgress,
                reason: "夹具认领进入执行",
            },
            TaskAction::ClaimTask,
        );
        EventLog::new(&guard, &clock())
            .append(&DispatchAppend {
                project_key: KEY.to_owned(),
                slug: Some(SLUG.to_owned()),
                event_type: EventType::AttemptClaimed,
                entity_id: Some(attempt_id.to_owned()),
                session_id: Some(SESSION.to_owned()),
                payload: serde_json::json!({
                    "run_id": null,
                    "task_id": task_id,
                    "local_id": "1.1",
                    "attempt_seq": 1,
                    "expert": null
                }),
            })
            .expect("append attempt.claimed");
    }

    fn append_worker_started(&self, attempt_id: &str) {
        let guard = lock(&self.shared);
        EventLog::new(&guard, &clock())
            .append(&DispatchAppend {
                project_key: KEY.to_owned(),
                slug: Some(SLUG.to_owned()),
                event_type: EventType::AttemptWorkerStarted,
                entity_id: Some(attempt_id.to_owned()),
                session_id: Some(SESSION.to_owned()),
                payload: serde_json::json!({ "worker_id": "w1" }),
            })
            .expect("append attempt.worker_started");
    }

    fn open_escalation_kind(
        &self,
        project_key: &str,
        task_id: &str,
        local_id: &str,
        kind: &str,
        detail: &str,
    ) {
        let guard = lock(&self.shared);
        open_escalation(
            &guard,
            &clock(),
            &EscalationOpenInput {
                project_key,
                slug: SLUG,
                kind,
                task_id,
                local_id,
                detail,
                session_id: Some(SESSION),
            },
        )
        .expect("open escalation");
    }

    fn open_ask_user(&self, project_key: &str, task_id: &str, local_id: &str) {
        self.open_escalation_kind(
            project_key,
            task_id,
            local_id,
            "escalated",
            "工人提问：等需求裁决",
        );
    }

    fn complete_via_program(&self, project_key: &str, task_id: &str) {
        let guard = lock(&self.shared);
        transition_programmatic(
            &guard,
            &clock(),
            &TransitionInput {
                project_key,
                task_id,
                to_status: TaskStatus::InProgress,
                reason: "夹具进入执行",
            },
            TaskAction::ClaimTask,
        )
        .expect("claim transition");
        transition_programmatic(
            &guard,
            &clock(),
            &TransitionInput {
                project_key,
                task_id,
                to_status: TaskStatus::Completed,
                reason: "夹具完成",
            },
            TaskAction::SubmitTask,
        )
        .expect("complete transition");
    }

    fn resolve_ask_user(&self, task_id: &str) {
        let guard = lock(&self.shared);
        resolve_escalation(
            &guard,
            &clock(),
            &EscalationResolveInput {
                project_key: KEY,
                slug: SLUG,
                kind: "escalated",
                task_id,
                local_id: "1.1",
                reason: "人工回答",
            },
        )
        .expect("resolve ask-user escalation");
    }

    fn claim_step_at(&self) -> ClaimReceipt {
        let mut guard = lock(&self.shared);
        claim_step(
            &mut guard,
            &clock(),
            &ClaimStepInput {
                project_key: KEY,
                slug: SLUG,
                session_id: SESSION,
                worktree: None,
            },
        )
        .expect("claim step")
    }

    /// 效果失败三次重试用尽：真实 triage 路径——领取 → 程序面受阻 → 三次报告无效提交计次
    /// → 第四次提交被拒并标 `triage_over_limit`（不手工种任何事件行）。
    fn over_limit_task(&self, title: &str) -> AddTaskResult {
        let task = self.add(KEY, title, Some(TASK_SCOPE));
        let receipt = self.claim_step_at();
        assert!(
            matches!(receipt, ClaimReceipt::Claimed(_)),
            "夹具领取应成功：{receipt:?}"
        );
        {
            let guard = lock(&self.shared);
            transition_programmatic(
                &guard,
                &clock(),
                &TransitionInput {
                    project_key: KEY,
                    task_id: &task.task_id,
                    to_status: TaskStatus::Blocked,
                    reason: "受阻结算切片",
                },
                TaskAction::SubmitTask,
            )
            .expect("program block transition");
        }
        for _ in 0..TRIAGE_ATTEMPTS_LIMIT {
            assert!(matches!(
                self.claim_step_at(),
                ClaimReceipt::TriageRequired(_)
            ));
            assert_eq!(
                self.submit_err(&task.local_id, "  "),
                "ERR_TRIAGE_REPORT_INVALID"
            );
        }
        assert!(matches!(
            self.claim_step_at(),
            ClaimReceipt::TriageRequired(_)
        ));
        assert_eq!(
            self.submit_err(&task.local_id, "报告"),
            "ERR_TRIAGE_ATTEMPTS_EXCEEDED"
        );
        task
    }

    fn submit_err(&self, local_id: &str, report: &str) -> String {
        let mut guard = lock(&self.shared);
        submit_decision(
            &mut guard,
            &clock(),
            &SubmitTriageInput {
                project_key: KEY,
                slug: SLUG,
                local_id,
                session_id: SESSION,
                decision: &RawTriageDecision {
                    action: Some(TriageAction::AddFix.as_str().to_owned()),
                    title: Some("修复".to_owned()),
                    brief: Some("安装缺失依赖并复跑门禁".to_owned()),
                    acceptance_criteria: vec!["依赖可解析".to_owned()],
                    ..RawTriageDecision::default()
                },
                report,
            },
        )
        .expect_err("submit should be rejected")
        .code()
        .to_owned()
    }

    /// 等待验收行集来源：规格、路线图、里程碑三实体各经真实流转写径走到待验收。
    fn seed_awaiting_acceptance(&self) -> Vec<AwaitingItem> {
        let spec = self
            .spec
            .create_spec(
                &CreateSpecInput {
                    project_key: KEY.to_owned(),
                    slug: SLUG.to_owned(),
                    title: "待验收规格".to_owned(),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "目标一".to_owned(),
                        brief: None,
                        acs: vec!["判据 A".to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: None,
                },
                &self.writer,
                clock().0,
            )
            .expect("create spec");
        for to in [
            SpecStatus::AwaitingApproval,
            SpecStatus::Approved,
            SpecStatus::InProgress,
            SpecStatus::AwaitingAcceptance,
        ] {
            self.spec
                .transition_spec(
                    &TransitionSpecInput {
                        project_key: KEY.to_owned(),
                        slug: spec.slug.clone(),
                        to,
                        note: None,
                        actor: TransitionActor::PluginTool,
                    },
                    &self.writer,
                    clock().0,
                )
                .expect("spec transition");
        }

        let roadmap = self
            .spec
            .create_roadmap(
                &CreateRoadmapInput {
                    project_key: KEY.to_owned(),
                    slug: "pending-roadmap".to_owned(),
                    title: "待验收路线图".to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                clock().0,
            )
            .expect("create roadmap");
        for to in [
            ObjectiveStatus::InProgress,
            ObjectiveStatus::AwaitingAcceptance,
        ] {
            self.spec
                .transition_roadmap(
                    &TransitionRoadmapInput {
                        roadmap_id: roadmap.id.clone(),
                        to,
                        note: None,
                        actor: TransitionActor::PluginTool,
                    },
                    clock().0,
                )
                .expect("roadmap transition");
        }

        let milestone = self
            .spec
            .create_milestone(
                &CreateMilestoneInput {
                    roadmap_id: roadmap.id.clone(),
                    title: "待验收里程碑".to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                clock().0,
            )
            .expect("create milestone");
        // 里程碑随 in_progress 路线图建卡即链式开工，只补待验收一步。
        self.spec
            .transition_milestone(
                &TransitionMilestoneInput {
                    milestone_id: milestone.id.clone(),
                    to: ObjectiveStatus::AwaitingAcceptance,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                clock().0,
            )
            .expect("milestone transition");

        self.awaiting(KEY)
    }

    fn awaiting(&self, project_key: &str) -> Vec<AwaitingItem> {
        self.spec
            .list_awaiting_acceptance(project_key)
            .expect("list awaiting acceptance")
    }

    fn decisions(&self, project_key: &str) -> Vec<PendingDecision> {
        let awaiting = self.awaiting(project_key);
        let guard = lock(&self.shared);
        pending_decisions(&guard, &awaiting, project_key).expect("pending decisions")
    }

    fn row(&self, project_key: &str, kind: PendingKind) -> Vec<PendingDecision> {
        self.decisions(project_key)
            .into_iter()
            .filter(|decision| decision.kind == kind)
            .collect()
    }

    fn counts(&self, project_keys: &[&str]) -> Vec<(String, u64)> {
        let awaiting_by_project: Vec<(String, Vec<AwaitingItem>)> = project_keys
            .iter()
            .map(|key| ((*key).to_owned(), self.awaiting(key)))
            .collect();
        let guard = lock(&self.shared);
        pending_decision_counts(&guard, &awaiting_by_project, project_keys)
            .expect("pending decision counts")
    }
}

#[test]
fn four_rows_each_catch_their_items_with_complete_fields() {
    let h = Harness::new();

    // 效果链先行：over_limit 的真实领取路径要求容器内没有其他可领取任务。
    let over_limit = h.over_limit_task("效果失败超限任务");

    let undelivered = h.add(KEY, "输入未送达任务", Some(TASK_SCOPE));
    h.append_attempt("attempt-a1", &undelivered.task_id);

    let asked = h.add(KEY, "工人提问任务", Some(TASK_SCOPE));
    h.block_via_human(KEY, &asked.task_id);
    h.open_ask_user(KEY, &asked.task_id, &asked.local_id);

    let awaiting = h.seed_awaiting_acceptance();

    let bare_blocked = h.add(KEY, "普通受阻任务", Some(TASK_SCOPE));
    h.block_via_human(KEY, &bare_blocked.task_id);

    let replay_failed = h.add(KEY, "重放失败任务", Some(TASK_SCOPE));
    h.block_via_human(KEY, &replay_failed.task_id);
    h.open_escalation_kind(
        KEY,
        &replay_failed.task_id,
        &replay_failed.local_id,
        "triage_replay_failed",
        "缓存重放失败",
    );

    let branch_failed = h.add(KEY, "分支回退失败任务", Some(TASK_SCOPE));
    h.complete_via_program(KEY, &branch_failed.task_id);
    h.open_escalation_kind(
        KEY,
        &branch_failed.task_id,
        &branch_failed.local_id,
        "branch_check_rollback_failed",
        "提交分支校验回退失败",
    );

    assert_eq!(h.decisions(KEY).len(), 8, "四行合计 1+1+3+3");
    assert_input_row(&h, "输入未送达任务");
    assert_answer_row(&h, &asked);
    assert_acceptance_row(&h, &awaiting);
    assert_blocked_row(
        &h,
        &bare_blocked,
        &over_limit,
        &replay_failed,
        &branch_failed,
    );
}

fn assert_input_row(h: &Harness, title: &str) {
    let row = h.row(KEY, PendingKind::InputUndelivered);
    assert_eq!(
        row.len(),
        1,
        "仅仍在 in_progress 的未送达尝试命中；已 blocked 的超限任务不再重复计入"
    );
    let a1 = row
        .iter()
        .find(|d| d.key == "attempt-a1")
        .expect("手工认领桩命中输入未送达行");
    assert_eq!(a1.title, title);
    assert_eq!(a1.phase, "dispatch");
    assert_eq!(a1.actions, ["忽略", "转待处理", "转中断"]);
    assert_eq!(
        a1.ref_paths,
        ["crates/pending/src/new.rs", "crates/pending/src/lib.rs"]
    );
}

#[test]
fn undelivered_attempt_supports_ignore_pending_and_interrupt() {
    let h = Harness::new();
    let t_ignore = h.add(KEY, "忽略保持执行", Some(TASK_SCOPE));
    let t_pending = h.add(KEY, "退回待处理", Some(TASK_SCOPE));
    let t_interrupt = h.add(KEY, "直接转中断", Some(TASK_SCOPE));
    h.append_attempt("att-ignore", &t_ignore.task_id);
    h.append_attempt("att-pending", &t_pending.task_id);
    h.append_attempt("att-interrupt", &t_interrupt.task_id);
    assert_eq!(h.row(KEY, PendingKind::InputUndelivered).len(), 3);

    let clock = forge_infra::ports::SystemClock;
    {
        let conn = h.shared.lock().expect("lock");
        forge_dispatch::pending::ignore_undelivered_attempt(&conn, &clock, KEY, "att-ignore")
            .expect("忽略应成功");
    }
    let after_ignore = h.row(KEY, PendingKind::InputUndelivered);
    assert_eq!(after_ignore.len(), 2);
    assert!(after_ignore.iter().all(|row| row.key != "att-ignore"));
    let status_ignore: String = h
        .shared
        .lock()
        .expect("lock")
        .query_row(
            "SELECT task_status FROM task_tasks WHERE id = ?1",
            rusqlite::params![t_ignore.task_id],
            |row| row.get(0),
        )
        .expect("查状态");
    assert_eq!(status_ignore, "in_progress");

    {
        let conn = h.shared.lock().expect("lock");
        forge_dispatch::pending::settle_undelivered_attempt(
            &conn,
            &clock,
            KEY,
            "att-pending",
            TaskStatus::Pending,
            "待裁决：转待处理",
        )
        .expect("转待处理应成功");
    }
    let status_pending: String = h
        .shared
        .lock()
        .expect("lock")
        .query_row(
            "SELECT task_status FROM task_tasks WHERE id = ?1",
            rusqlite::params![t_pending.task_id],
            |row| row.get(0),
        )
        .expect("查状态");
    assert_eq!(status_pending, "pending");

    {
        let conn = h.shared.lock().expect("lock");
        forge_dispatch::pending::settle_undelivered_attempt(
            &conn,
            &clock,
            KEY,
            "att-interrupt",
            TaskStatus::Interrupted,
            "待裁决：转中断",
        )
        .expect("转中断应成功");
    }
    let status_interrupt: String = h
        .shared
        .lock()
        .expect("lock")
        .query_row(
            "SELECT task_status FROM task_tasks WHERE id = ?1",
            rusqlite::params![t_interrupt.task_id],
            |row| row.get(0),
        )
        .expect("查状态");
    assert_eq!(status_interrupt, "interrupted");
    assert!(h.row(KEY, PendingKind::InputUndelivered).is_empty());
}

fn assert_answer_row(h: &Harness, asked: &AddTaskResult) {
    let row = h.row(KEY, PendingKind::AwaitingAnswer);
    assert_eq!(row.len(), 1, "只有 ask-user 族入等待回答行");
    assert_eq!(row[0].key, asked.task_id);
    assert_eq!(row[0].title, "工人提问任务");
    assert_eq!(row[0].phase, "escalation");
    assert_eq!(row[0].actions, ["回答", "转中断"]);
}

fn assert_acceptance_row(h: &Harness, awaiting: &[AwaitingItem]) {
    let row = h.row(KEY, PendingKind::AwaitingAcceptance);
    assert_eq!(row.len(), 3, "规格 / 里程碑 / 路线图各一条");
    assert_eq!(
        row.iter()
            .map(|d| d.key.as_str())
            .collect::<std::collections::BTreeSet<_>>(),
        awaiting
            .iter()
            .map(|item| item.id.as_str())
            .collect::<std::collections::BTreeSet<_>>(),
        "等待验收行集与 forge-spec 待验收集合同源"
    );
    let spec_item_id = awaiting
        .iter()
        .find(|item| item.kind == "spec")
        .expect("spec 待验收事项")
        .id
        .clone();
    let spec_item = row
        .iter()
        .find(|d| d.key == spec_item_id)
        .expect("spec 待验收事项在场");
    assert_eq!(spec_item.title, "待验收规格");
    assert_eq!(spec_item.phase, "acceptance");
    assert_eq!(spec_item.actions, ["验收"]);
    assert_eq!(spec_item.ref_paths, [".forge/specs/pending-spec/spec.md"]);
    assert!(
        row.iter()
            .filter(|d| d.key != spec_item.key)
            .all(|d| d.ref_paths.is_empty()),
        "里程碑 / 路线图无文档路径，ref_paths 如实留空"
    );
}

fn assert_blocked_row(
    h: &Harness,
    bare_blocked: &AddTaskResult,
    over_limit: &AddTaskResult,
    replay_failed: &AddTaskResult,
    branch_failed: &AddTaskResult,
) {
    let row = h.row(KEY, PendingKind::BlockedFailed);
    assert_eq!(row.len(), 3, "仅三条异常 escalation 入受阻·失败行");
    assert!(
        row.iter().all(|d| d.key != bare_blocked.task_id),
        "无 escalation 的普通受阻任务不入受阻·失败行"
    );
    let exhausted = row
        .iter()
        .find(|d| d.key == over_limit.task_id)
        .expect("效果失败三次重试用尽事项以真实 task_id 为 key");
    assert_eq!(exhausted.title, "效果失败超限任务");
    assert_eq!(exhausted.phase, "blocked");
    assert_eq!(exhausted.actions, ["手动派生修复卡", "转中断"]);
    assert_eq!(exhausted.ref_paths.len(), 2);

    let replay = row
        .iter()
        .find(|d| d.key == replay_failed.task_id)
        .expect("重放失败事项以真实 task_id 为 key");
    assert_eq!(replay.title, "重放失败任务");
    assert_eq!(replay.phase, "blocked");
    assert_eq!(replay.actions, ["手动派生修复卡", "转中断"]);

    let branch = row
        .iter()
        .find(|d| d.key == branch_failed.task_id)
        .expect("分支回退失败事项以真实 task_id 为 key");
    assert_eq!(branch.title, "分支回退失败任务");
    assert_eq!(branch.phase, "branch_check");
    assert_eq!(branch.actions, ["转中断"]);
}

#[test]
fn advanced_attempts_and_resolved_escalations_do_not_appear() {
    let h = Harness::new();

    let started = h.add(KEY, "已启动任务", Some(TASK_SCOPE));
    h.append_attempt("attempt-s1", &started.task_id);
    h.append_worker_started("attempt-s1");

    let resolved_ask = h.add(KEY, "已回答任务", Some(TASK_SCOPE));
    h.block_via_human(KEY, &resolved_ask.task_id);
    h.open_ask_user(KEY, &resolved_ask.task_id, &resolved_ask.local_id);
    h.resolve_ask_user(&resolved_ask.task_id);

    let input_row = h.row(KEY, PendingKind::InputUndelivered);
    assert!(
        input_row.iter().all(|d| d.key != "attempt-s1"),
        "worker_started 后继封口，输入已送达不入行"
    );
    assert!(
        h.row(KEY, PendingKind::AwaitingAnswer)
            .iter()
            .all(|d| d.key != resolved_ask.task_id),
        "escalation.resolved 解除后不入等待回答行"
    );
    assert!(
        h.row(KEY, PendingKind::BlockedFailed)
            .iter()
            .all(|d| d.key != resolved_ask.task_id),
        "escalation.resolved 解除后不因任务仍受阻而残留受阻行"
    );
}

#[test]
fn multiple_escalations_on_same_task_deduplicate_by_task_id_and_match_counts() {
    let h = Harness::new();

    let both_ask_and_limit = h.add(KEY, "提问兼超限任务", Some(TASK_SCOPE));
    h.block_via_human(KEY, &both_ask_and_limit.task_id);
    h.open_ask_user(
        KEY,
        &both_ask_and_limit.task_id,
        &both_ask_and_limit.local_id,
    );
    h.open_escalation_kind(
        KEY,
        &both_ask_and_limit.task_id,
        &both_ask_and_limit.local_id,
        "triage_over_limit",
        "超限明细",
    );

    let both_limit_and_replay = h.add(KEY, "超限兼重放失败任务", Some(TASK_SCOPE));
    h.block_via_human(KEY, &both_limit_and_replay.task_id);
    h.open_escalation_kind(
        KEY,
        &both_limit_and_replay.task_id,
        &both_limit_and_replay.local_id,
        "triage_replay_failed",
        "重放明细",
    );
    h.open_escalation_kind(
        KEY,
        &both_limit_and_replay.task_id,
        &both_limit_and_replay.local_id,
        "triage_over_limit",
        "超限明细优先",
    );

    let all = h.decisions(KEY);
    assert_eq!(all.len(), 2, "两张任务各自按 task_id 去重后合计 2 行");
    let answer = h.row(KEY, PendingKind::AwaitingAnswer);
    assert_eq!(answer.len(), 1);
    assert_eq!(answer[0].key, both_ask_and_limit.task_id);
    let blocked = h.row(KEY, PendingKind::BlockedFailed);
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0].key, both_limit_and_replay.task_id);
    assert_eq!(blocked[0].reason.as_deref(), Some("超限明细优先"));
    assert_eq!(h.counts(&[KEY]), [(KEY.to_owned(), 2)]);
}

#[test]
fn counts_match_pending_decisions_per_project_in_input_order() {
    let h = Harness::new();

    let other_task = h.add(OTHER_KEY, "他项目提问任务", None);
    h.block_via_human(OTHER_KEY, &other_task.task_id);
    h.open_ask_user(OTHER_KEY, &other_task.task_id, &other_task.local_id);

    let asked = h.add(KEY, "本项目提问任务", Some(TASK_SCOPE));
    h.block_via_human(KEY, &asked.task_id);
    h.open_ask_user(KEY, &asked.task_id, &asked.local_id);
    h.seed_awaiting_acceptance();

    let counts = h.counts(&[KEY, OTHER_KEY]);
    assert_eq!(
        counts,
        [
            (KEY.to_owned(), h.decisions(KEY).len() as u64),
            (OTHER_KEY.to_owned(), h.decisions(OTHER_KEY).len() as u64),
        ],
        "每项目计数等于其 pending_decisions 行数，返回顺序与输入对应"
    );
    assert!(counts[0].1 >= 4, "本项目计数覆盖待回答与等待验收三条");
    assert_eq!(counts[1].1, 1, "他项目仅提问行计数，不与受阻行重复");
}

#[test]
fn empty_input_yields_empty_counts_and_dataless_project_counts_zero() {
    let h = Harness::new();

    assert!(h.counts(&[]).is_empty(), "空输入返回空 vec");
    assert_eq!(h.counts(&[KEY]), [(KEY.to_owned(), 0)], "无数据项目计 0");
}

#[test]
fn empty_and_cross_project_scopes_stay_isolated() {
    let h = Harness::new();

    let other_task = h.add(OTHER_KEY, "他项目任务", None);
    h.block_via_human(OTHER_KEY, &other_task.task_id);
    h.open_ask_user(OTHER_KEY, &other_task.task_id, &other_task.local_id);

    assert!(h.decisions(KEY).is_empty(), "无数据项目返回空集合，不抛错");
    let other_rows = h.decisions(OTHER_KEY);
    assert!(
        other_rows
            .iter()
            .any(|d| d.kind == PendingKind::AwaitingAnswer && d.key == other_task.task_id)
    );
    assert!(
        !other_rows
            .iter()
            .any(|d| d.kind == PendingKind::BlockedFailed && d.key == other_task.task_id)
    );
    assert!(
        !other_rows
            .iter()
            .any(|d| d.kind == PendingKind::AwaitingAcceptance),
        "他项目无待验收实体"
    );
}
