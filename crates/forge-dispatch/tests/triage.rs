//! 目标 7（阻塞处置）internal-api 切片：待提交推导、submit_triage 四动作、计次、
//! 超限与缓存重放（spec 2.8）。
//!
//! 夹具经公开写入路径产生：add → claim_step 领取 → 程序面受阻转移（SubmitTask 动作面）
//! → claim_step 发起处置 → submit_decision 提交。缓存行只能由「校验通过后、执行前的并发
//! 转移」竞态产生，单线程夹具不可达——按 design §2.3 的行契约用 EventLog 公开写入面种入。

mod support;

use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::events::{DispatchAppend, EventLog, EventType, Stream};
use forge_dispatch::triage::{
    RawTriageDecision, SubmitTriageInput, TRIAGE_ATTEMPTS_LIMIT, TriageAction, TriageApplied,
    submit_decision,
};
use forge_task::add::AddTaskInput;
use forge_task::machines::{TaskAction, TaskStatus};
use forge_task::transition::{TransitionInput, transition_programmatic, transition_via_tool};
use forge_task::update::UpdateTaskInput;
use support::{FixedClock, PROJECT_KEY, fixed_clock, open_forge_db};

const SLUG: &str = "triage-spec";
const SESSION: &str = "claude-code:session-06";

#[cfg(test)]
fn lock(shared: &forge_db::SharedConn) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
    shared.lock().expect("conn lock")
}

#[cfg(test)]
fn add(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    title: &str,
    brief: &str,
) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title,
            brief: Some(brief),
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
    .expect("add fixture task")
}

#[cfg(test)]
fn add_chain_card(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    source: &str,
    block_source: bool,
    brief: &str,
) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "链深夹具卡",
            brief: Some(brief),
            acceptance_criteria_json: Some(r#"["判据"]"#),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: Some(source),
            block_source,
        },
    )
    .expect("add chain card")
}

#[cfg(test)]
fn claim_step_at(shared: &forge_db::SharedConn, clock: &FixedClock) -> ClaimReceipt {
    let mut guard = lock(shared);
    claim_step(
        &mut guard,
        clock,
        &ClaimStepInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            session_id: SESSION,
            worktree: None,
        },
    )
    .expect("claim step")
}

#[cfg(test)]
fn block_via_program(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    task_id: &str,
    action: TaskAction,
) {
    transition_programmatic(
        conn,
        clock,
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id,
            to_status: TaskStatus::Blocked,
            reason: "受阻结算切片",
        },
        action,
    )
    .expect("program block transition");
}

/// 受阻且无活后继的候选任务：经领取进入执行后走程序面受阻转移
/// （SubmitTask 动作面；生产上同状态可经受阻结算 + 派生修复卡被终止化到达）。
#[cfg(test)]
fn blocked_candidate(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
) -> forge_task::add::AddTaskResult {
    let guard = lock(shared);
    let task = add(&guard, clock, "受阻候选任务", "受阻切片简报");
    drop(guard);
    let receipt = claim_step_at(shared, clock);
    assert!(
        matches!(receipt, ClaimReceipt::Claimed(_)),
        "夹具领取应成功：{receipt:?}"
    );
    let guard = lock(shared);
    block_via_program(&guard, clock, &task.task_id, TaskAction::SubmitTask);
    task
}

#[cfg(test)]
fn triage_events(
    shared: &forge_db::SharedConn,
    task_id: &str,
) -> Vec<forge_dispatch::events::DispatchEvent> {
    let guard = lock(shared);
    EventLog::new(&guard, &fixed_clock())
        .list_by_entity(PROJECT_KEY, Stream::Triage, task_id)
        .expect("triage events")
}

#[cfg(test)]
fn triage_event_types(shared: &forge_db::SharedConn, task_id: &str) -> Vec<String> {
    triage_events(shared, task_id)
        .iter()
        .map(|event| event.event_type.as_str().to_owned())
        .collect()
}

#[cfg(test)]
fn valid_add_fix(title: &str) -> RawTriageDecision {
    RawTriageDecision {
        action: Some(TriageAction::AddFix.as_str().to_owned()),
        title: Some(title.to_owned()),
        brief: Some("安装缺失依赖并复跑门禁".to_owned()),
        acceptance_criteria: vec!["依赖可解析".to_owned()],
        ..RawTriageDecision::default()
    }
}

#[cfg(test)]
fn submit(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
    local_id: &str,
    decision: &RawTriageDecision,
) -> TriageApplied {
    let mut guard = lock(shared);
    submit_decision(
        &mut guard,
        clock,
        &SubmitTriageInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id,
            session_id: SESSION,
            decision,
            report: "triage-analyst 报告正文",
        },
    )
    .expect("submit triage")
}

#[cfg(test)]
fn submit_err(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
    local_id: &str,
    decision: &RawTriageDecision,
    report: &str,
) -> String {
    let mut guard = lock(shared);
    submit_decision(
        &mut guard,
        clock,
        &SubmitTriageInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id,
            session_id: SESSION,
            decision,
            report,
        },
    )
    .expect_err("submit should be rejected")
    .code()
    .to_owned()
}

#[cfg(test)]
fn escalation_kinds(shared: &forge_db::SharedConn) -> Vec<(String, String)> {
    let guard = lock(shared);
    let events = EventLog::new(&guard, &fixed_clock())
        .list_by_scope(PROJECT_KEY, Stream::Escalation, Some(SLUG))
        .expect("escalation events");
    events
        .iter()
        .filter(|event| event.event_type == EventType::EscalationOpened)
        .filter_map(|event| {
            serde_json::from_str::<serde_json::Value>(&event.payload_json)
                .ok()
                .map(|payload| {
                    (
                        payload["kind"].as_str().unwrap_or_default().to_owned(),
                        payload["detail"].as_str().unwrap_or_default().to_owned(),
                    )
                })
        })
        .collect()
}

#[cfg(test)]
fn status_of(shared: &forge_db::SharedConn, task_id: &str) -> String {
    let guard = lock(shared);
    guard
        .query_row(
            "SELECT task_status FROM task_tasks WHERE id = ?1",
            [task_id],
            |row| row.get(0),
        )
        .expect("task status")
}

#[test]
fn blocked_task_without_live_successor_requires_triage_and_records_a_request() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    let receipt = claim_step_at(&shared, &clock);
    let ClaimReceipt::TriageRequired(required) = &receipt else {
        panic!("应回执要求处置：{receipt:?}");
    };
    assert_eq!(required.local_id, task.local_id);
    assert_eq!(required.attempts_used, 0);
    assert_eq!(required.attempts_limit, TRIAGE_ATTEMPTS_LIMIT);
    assert_eq!(required.blocked_reason, "受阻切片简报");
    assert!(required.fix_chain_remaining > 0, "链深余量为正");
    let types = triage_event_types(&shared, &task.task_id);
    assert_eq!(types, vec!["triage.requested"], "{types:?}");
    let anchor = {
        let guard = lock(&shared);
        forge_task::query::last_blocked_entry_at(&guard, PROJECT_KEY, &task.task_id)
            .expect("blocked anchor")
    };
    let payload: serde_json::Value =
        serde_json::from_str(&triage_events(&shared, &task.task_id)[0].payload_json)
            .expect("payload");
    assert_eq!(payload["blocked_at"].as_str(), anchor.as_deref());
}

#[test]
fn pending_triage_reports_in_progress_and_survives_unrelated_changes() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    // 与处置无关的改动（改标题）不动 last_blocked_at 锚点，待提交不失效。
    let guard = lock(&shared);
    forge_task::update::update_task(
        &guard,
        &clock,
        &UpdateTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id: &task.local_id,
            title: Some("无关改动后的标题"),
            brief: None,
            expert: None,
            priority: None,
            complexity: None,
            acceptance_criteria_json: None,
            tiers_json: None,
            spec_tiers: None,
            scope_json: None,
            context_json: None,
            replace_depends_on: None,
            add_depends_on: vec![],
            remove_depends_on: vec![],
            fix_of: None,
            chain_depth: None,
        },
    )
    .expect("unrelated update");
    drop(guard);
    let receipt = claim_step_at(&shared, &clock);
    let ClaimReceipt::TriageInProgress {
        local_id,
        analyst_dispatched,
        ..
    } = &receipt
    else {
        panic!("应回执处置进行中：{receipt:?}");
    };
    assert_eq!(local_id, &task.local_id);
    assert!(!analyst_dispatched);
}

#[test]
fn any_submission_ends_pending_and_add_fix_claim_brings_the_fix_card() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    let applied = submit(
        &shared,
        &clock,
        &task.local_id,
        &valid_add_fix("修复卡标题"),
    );
    let TriageApplied::AddFix {
        card_local_id,
        reused,
    } = &applied
    else {
        panic!("应为 add-fix：{applied:?}");
    };
    assert_eq!(card_local_id, "fix-1");
    assert!(!reused);
    // 源任务保持受阻、修复卡就位（同成同败的落库事实）。
    assert_eq!(status_of(&shared, &task.task_id), "blocked");
    let guard = lock(&shared);
    let fix_fix_of: Option<String> = guard
        .query_row(
            "SELECT fix_of_task_id FROM task_tasks \
             WHERE project_key = ?1 AND slug = ?2 AND local_id = 'fix-1'",
            [PROJECT_KEY, SLUG],
            |row| row.get(0),
        )
        .expect("fix card");
    drop(guard);
    assert_eq!(fix_fix_of.as_deref(), Some(task.task_id.as_str()));
    // 任何一次提交之后该任务不再待提交；处置成功后下一轮领到新建的修复任务。
    let types = triage_event_types(&shared, &task.task_id);
    assert_eq!(
        types,
        vec!["triage.requested", "triage.submitted"],
        "{types:?}"
    );
    let receipt = claim_step_at(&shared, &clock);
    let ClaimReceipt::Claimed(claimed) = &receipt else {
        panic!("应领到修复卡：{receipt:?}");
    };
    assert_eq!(claimed.local_id, "fix-1");
}

/// 链深夹具：从源任务起逐级阻塞建满六级修复链，再把最深一卡也置为受阻；
/// 之后给上游每个受阻节点各挂一张不同简报的 pending 修复卡（活后继，绕开任务级
/// 去重），使唯一无活后继的候选是链深已到顶的最深卡。
#[cfg(test)]
fn saturated_fix_chain(shared: &forge_db::SharedConn, clock: &FixedClock) -> String {
    let guard = lock(shared);
    let task = add(&guard, clock, "链深任务", "链深简报");
    let mut source = task.local_id.clone();
    for _ in 0..6 {
        let card = add_chain_card(&guard, clock, &source, true, "链深夹具简报");
        source = card.local_id;
    }
    let deepest_id: String = guard
        .query_row(
            "SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
            [PROJECT_KEY, SLUG, &source],
            |row| row.get(0),
        )
        .expect("deepest id");
    block_via_program(&guard, clock, &deepest_id, TaskAction::AutoBlock);
    for upvote in ["fix-1", "fix-2", "fix-3", "fix-4", "fix-5"] {
        add_chain_card(&guard, clock, upvote, true, "活后继夹具简报");
    }
    drop(guard);
    source
}

#[test]
fn add_fix_rejected_when_fix_chain_depth_would_exceed_the_limit() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let deepest = saturated_fix_chain(&shared, &clock);
    let guard = lock(&shared);
    let deepest_id: String = guard
        .query_row(
            "SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
            [PROJECT_KEY, SLUG, &deepest],
            |row| row.get(0),
        )
        .expect("deepest id");
    drop(guard);
    let receipt = claim_step_at(&shared, &clock);
    let ClaimReceipt::TriageRequired(required) = &receipt else {
        panic!("应回执要求处置：{receipt:?}");
    };
    assert_eq!(required.local_id, deepest);
    assert_eq!(required.fix_chain_remaining, 0, "链深已到顶");
    let code = submit_err(
        &shared,
        &clock,
        &deepest,
        &valid_add_fix("第 7 级修复"),
        "报告",
    );
    assert_eq!(code, "ERR_CHAIN_DEPTH_EXCEEDED", "{code}");
    // 确定性拒绝计次但不缓存：triage 流只记 requested + 一行失败提交。
    let types = triage_event_types(&shared, &deepest_id);
    assert_eq!(
        types,
        vec!["triage.requested", "triage.submitted"],
        "{types:?}"
    );
}

#[test]
fn wait_external_requires_an_existing_container() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    let wait_missing = RawTriageDecision {
        action: Some(TriageAction::WaitExternal.as_str().to_owned()),
        external_container: Some("missing-container".to_owned()),
        ..RawTriageDecision::default()
    };
    assert_eq!(
        submit_err(&shared, &clock, &task.local_id, &wait_missing, "报告"),
        "ERR_EXTERNAL_CONTAINER_NOT_FOUND"
    );
    // 存在的外部容器通过：拒绝已计次终结待提交，重新发起处置后提交。
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    let guard = lock(&shared);
    forge_task::add::add_task(
        &guard,
        &clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: "external-spec",
            title: "外部容器任务",
            brief: Some("外部容器简报"),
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
    .expect("external container task");
    drop(guard);
    let wait_existing = RawTriageDecision {
        action: Some(TriageAction::WaitExternal.as_str().to_owned()),
        external_container: Some("external-spec".to_owned()),
        ..RawTriageDecision::default()
    };
    let applied = submit(&shared, &clock, &task.local_id, &wait_existing);
    let TriageApplied::WaitExternal { external_container } = applied else {
        panic!("应为 wait-external");
    };
    assert_eq!(external_container, "external-spec");
}

#[test]
fn escalate_keeps_blocked_and_opens_an_escalation() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    let decision = RawTriageDecision {
        action: Some(TriageAction::Escalate.as_str().to_owned()),
        escalation_note: Some("受保护文件改动需用户授权".to_owned()),
        ..RawTriageDecision::default()
    };
    let applied = submit(&shared, &clock, &task.local_id, &decision);
    let TriageApplied::Escalate { note } = applied else {
        panic!("应为 escalate");
    };
    assert_eq!(note, "受保护文件改动需用户授权");
    assert_eq!(
        status_of(&shared, &task.task_id),
        "blocked",
        "escalate 保持受阻态"
    );
    let kinds = escalation_kinds(&shared);
    assert_eq!(
        kinds,
        vec![(
            "escalated".to_owned(),
            "受保护文件改动需用户授权".to_owned()
        )],
        "{kinds:?}"
    );
    // 升级待裁决后按待裁决处理，不再回执要求处置。
    let receipt = claim_step_at(&shared, &clock);
    assert!(
        matches!(receipt, ClaimReceipt::AwaitingHuman { .. }),
        "{receipt:?}"
    );
}

#[test]
fn invalid_action_and_report_are_counted_rejections() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    let unknown_action = RawTriageDecision {
        action: Some("ask-user".to_owned()),
        ..RawTriageDecision::default()
    };
    assert_eq!(
        submit_err(&shared, &clock, &task.local_id, &unknown_action, "报告"),
        "ERR_TRIAGE_ACTION_INVALID"
    );
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    assert_eq!(
        submit_err(
            &shared,
            &clock,
            &task.local_id,
            &valid_add_fix("修复"),
            "  "
        ),
        "ERR_TRIAGE_REPORT_INVALID"
    );
    let types = triage_event_types(&shared, &task.task_id);
    assert_eq!(
        types,
        vec![
            "triage.requested",
            "triage.submitted",
            "triage.requested",
            "triage.submitted"
        ],
        "每次提交都落行、拒绝后重新发起处置：{types:?}"
    );
    let counted: Vec<bool> = triage_events(&shared, &task.task_id)
        .iter()
        .filter(|event| event.event_type == EventType::TriageSubmitted)
        .filter_map(|event| serde_json::from_str::<serde_json::Value>(&event.payload_json).ok())
        .map(|payload| payload["counted"].as_bool().unwrap_or(false))
        .collect();
    assert_eq!(counted, vec![true, true], "拒绝提交也计次：{counted:?}");
}

#[test]
fn over_limit_rejects_marks_escalation_and_stops_asking_for_triage() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    for _ in 0..TRIAGE_ATTEMPTS_LIMIT {
        assert!(matches!(
            claim_step_at(&shared, &clock),
            ClaimReceipt::TriageRequired(_)
        ));
        assert_eq!(
            submit_err(
                &shared,
                &clock,
                &task.local_id,
                &valid_add_fix("修复"),
                "  "
            ),
            "ERR_TRIAGE_REPORT_INVALID"
        );
    }
    // 三次用尽后再次提交被拒并标处置超限。
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    assert_eq!(
        submit_err(
            &shared,
            &clock,
            &task.local_id,
            &valid_add_fix("修复"),
            "报告"
        ),
        "ERR_TRIAGE_ATTEMPTS_EXCEEDED"
    );
    let kinds: Vec<String> = escalation_kinds(&shared)
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    assert_eq!(kinds, vec!["triage_over_limit"], "{kinds:?}");
    // 超限后按待裁决处理，不再回执要求处置；本次提交不再待提交。
    let receipt = claim_step_at(&shared, &clock);
    assert!(
        matches!(receipt, ClaimReceipt::AwaitingHuman { .. }),
        "{receipt:?}"
    );
    // 任务离开受阻态后解除待裁决，恢复正常领取。
    let guard = lock(&shared);
    transition_via_tool(
        &guard,
        &clock,
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id: &task.task_id,
            to_status: TaskStatus::Pending,
            reason: "人工解除",
        },
    )
    .expect("leave blocked");
    drop(guard);
    let receipt = claim_step_at(&shared, &clock);
    assert!(
        matches!(receipt, ClaimReceipt::Claimed(_)),
        "离开受阻态后待裁决解除并可领取：{receipt:?}"
    );
}

#[cfg(test)]
fn seed_cached_decision(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
    task_id: &str,
    local_id: &str,
    decision: &serde_json::Value,
) {
    let guard = lock(shared);
    EventLog::new(&guard, clock)
        .append(&DispatchAppend {
            project_key: PROJECT_KEY.to_owned(),
            slug: Some(SLUG.to_owned()),
            event_type: EventType::TriageSubmitted,
            entity_id: Some(task_id.to_owned()),
            session_id: Some(SESSION.to_owned()),
            payload: serde_json::json!({
                "local_id": local_id,
                "decision": decision,
                "report_digest": "原始报告摘要",
                "outcome": "exec_failed",
                "counted": true,
                "cached": true,
                "since_settlement_id": null,
                "error_code": "ERR_DISPATCH_INTERNAL",
            }),
        })
        .expect("seed cached decision");
}

#[test]
fn cached_decision_is_replayed_on_the_next_claim_step() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    seed_cached_decision(
        &shared,
        &clock,
        &task.task_id,
        &task.local_id,
        &serde_json::json!(valid_add_fix("缓存修复卡")),
    );
    // 下一次领取步进重放执行：成功记 cache_replayed，修复卡随即可领。
    let receipt = claim_step_at(&shared, &clock);
    let ClaimReceipt::Claimed(claimed) = &receipt else {
        panic!("重放成功后应领到修复卡：{receipt:?}");
    };
    assert_eq!(claimed.local_id, "fix-1");
    let types = triage_event_types(&shared, &task.task_id);
    assert_eq!(
        types,
        vec![
            "triage.requested",
            "triage.submitted",
            "triage.cache_replayed"
        ],
        "{types:?}"
    );
}

#[test]
fn replay_failure_escalates_to_awaiting_human() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    seed_cached_decision(
        &shared,
        &clock,
        &task.task_id,
        &task.local_id,
        &serde_json::json!({
            "action": "wait-external",
            "external_container": "missing-container",
        }),
    );
    let receipt = claim_step_at(&shared, &clock);
    let ClaimReceipt::AwaitingHuman { items } = &receipt else {
        panic!("重放再败应升级待裁决：{receipt:?}");
    };
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, "triage_replay_failed");
    assert_eq!(items[0].task_key, format!("{SLUG}/{}", task.local_id));
    let kinds: Vec<String> = escalation_kinds(&shared)
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    assert_eq!(kinds, vec!["triage_replay_failed"], "{kinds:?}");
    let types = triage_event_types(&shared, &task.task_id);
    assert_eq!(
        types,
        vec![
            "triage.requested",
            "triage.submitted",
            "triage.cache_replayed"
        ],
        "{types:?}"
    );
}

#[test]
fn leaving_blocked_state_ends_pending_without_triage_receipt() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    let guard = lock(&shared);
    transition_via_tool(
        &guard,
        &clock,
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id: &task.task_id,
            to_status: TaskStatus::Pending,
            reason: "人工解除",
        },
    )
    .expect("leave blocked");
    drop(guard);
    let receipt = claim_step_at(&shared, &clock);
    assert!(
        matches!(receipt, ClaimReceipt::Claimed(_)),
        "离开受阻态后不再待提交、直接领取：{receipt:?}"
    );
    let types = triage_event_types(&shared, &task.task_id);
    assert_eq!(
        types,
        vec!["triage.requested"],
        "不再追加处置事件：{types:?}"
    );
}

#[test]
fn triage_stream_is_append_only_per_submission() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    submit(&shared, &clock, &task.local_id, &valid_add_fix("修复卡"));
    // 只追加触发器：UPDATE / DELETE 均被拒绝。
    let guard = lock(&shared);
    let update_error = guard
        .execute(
            "UPDATE dispatch_events SET payload_json = '{}' WHERE stream = 'triage'",
            [],
        )
        .expect_err("只追加触发器拒绝 UPDATE");
    assert!(
        update_error
            .to_string()
            .contains("append-only violation (update)"),
        "{update_error}"
    );
    let delete_error = guard
        .execute("DELETE FROM dispatch_events WHERE stream = 'triage'", [])
        .expect_err("只追加触发器拒绝 DELETE");
    assert!(
        delete_error
            .to_string()
            .contains("append-only violation (delete)"),
        "{delete_error}"
    );
}

#[test]
fn submit_outside_pending_is_rejected_without_writes() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    let decision = RawTriageDecision {
        action: Some(TriageAction::Escalate.as_str().to_owned()),
        escalation_note: Some("说明".to_owned()),
        ..RawTriageDecision::default()
    };
    // 未发起处置（无 triage.requested）时提交被拒、零写入。
    assert_eq!(
        submit_err(&shared, &clock, &task.local_id, &decision, "报告"),
        "ERR_TRIAGE_NOT_PENDING"
    );
    assert_eq!(
        triage_event_types(&shared, &task.task_id),
        Vec::<String>::new()
    );
}

#[test]
fn submit_from_a_foreign_session_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = blocked_candidate(&shared, &clock);
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));
    let mut guard = lock(&shared);
    let error = submit_decision(
        &mut guard,
        &clock,
        &SubmitTriageInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id: &task.local_id,
            session_id: "claude-code:other-session",
            decision: &RawTriageDecision {
                action: Some(TriageAction::Escalate.as_str().to_owned()),
                escalation_note: Some("说明".to_owned()),
                ..RawTriageDecision::default()
            },
            report: "报告",
        },
    )
    .expect_err("foreign session rejected");
    drop(guard);
    assert_eq!(error.code(), "ERR_TRIAGE_SESSION_MISMATCH", "{error}");
}

#[cfg(test)]
fn setup_scoped_blocked_task(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
    title: &str,
    scope_json: &str,
) -> forge_task::add::AddTaskResult {
    let guard = lock(shared);
    let added = forge_task::add::add_task(
        &guard,
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title,
            brief: Some("简报"),
            acceptance_criteria_json: None,
            priority: None,
            tiers_json: None,
            scope_json: Some(scope_json),
            context_json: None,
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("add task");
    drop(guard);
    assert!(matches!(
        claim_step_at(shared, clock),
        ClaimReceipt::Claimed(_)
    ));
    let guard = lock(shared);
    transition_programmatic(
        &guard,
        clock,
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id: &added.task_id,
            to_status: TaskStatus::Blocked,
            reason: "scope-mismatch",
        },
        TaskAction::SubmitTask,
    )
    .expect("block");
    added
}

#[cfg(test)]
fn assert_expand_scope_rejected(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
    task_id: &str,
    local_id: &str,
    label: &str,
    delta: forge_task::update::ScopeDelta,
    expected_code: &str,
) {
    assert!(matches!(
        claim_step_at(shared, clock),
        ClaimReceipt::TriageRequired(_)
    ));
    let mut guard = lock(shared);
    let records_before: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM task_records WHERE task_id = ?1",
            rusqlite::params![task_id],
            |row| row.get(0),
        )
        .expect("records before");
    let err = submit_decision(
        &mut guard,
        clock,
        &SubmitTriageInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id,
            session_id: SESSION,
            decision: &RawTriageDecision {
                action: Some(TriageAction::ExpandScope.as_str().to_owned()),
                scope_add: Some(delta),
                ..RawTriageDecision::default()
            },
            report: "尝试扩域",
        },
    )
    .expect_err(label);
    assert_eq!(err.code(), expected_code, "{label}: {err}");

    let records_after: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM task_records WHERE task_id = ?1",
            rusqlite::params![task_id],
            |row| row.get(0),
        )
        .expect("records after");
    assert_eq!(
        records_before, records_after,
        "{label}: task_records 零写入"
    );

    let status: String = guard
        .query_row(
            "SELECT task_status FROM task_tasks WHERE id = ?1",
            rusqlite::params![task_id],
            |row| row.get(0),
        )
        .expect("status");
    assert_eq!(status, "blocked", "{label}: task_tasks 状态不变");

    let submitted_payload: String = guard
        .query_row(
            "SELECT payload_json FROM dispatch_events WHERE stream = 'triage' AND event_type = 'triage.submitted' ORDER BY seq DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .expect("submitted payload");
    let parsed: serde_json::Value =
        serde_json::from_str(&submitted_payload).expect("parse submitted");
    assert_eq!(parsed["outcome"], "report_invalid", "{label}");
    assert_eq!(parsed["counted"], true, "{label}");
    assert_eq!(parsed["cached"], false, "{label}: 不得缓存重放");
}

#[test]
fn expand_scope_merges_paths_restores_pending_and_skips_fix_card() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = setup_scoped_blocked_task(
        &shared,
        &clock,
        "扩域源任务",
        r#"{"created":[],"modified":["src/a.rs"],"removed":[]}"#,
    );
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::TriageRequired(_)
    ));

    let mut guard = lock(&shared);
    let applied = submit_decision(
        &mut guard,
        &clock,
        &SubmitTriageInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id: &task.local_id,
            session_id: SESSION,
            decision: &RawTriageDecision {
                action: Some(TriageAction::ExpandScope.as_str().to_owned()),
                scope_add: Some(forge_task::update::ScopeDelta {
                    created: vec!["src/new.rs".to_owned()],
                    modified: vec!["src/a.rs".to_owned(), "src/b.rs".to_owned()],
                    removed: Vec::new(),
                }),
                ..RawTriageDecision::default()
            },
            report: "漏列 src/new.rs 与 src/b.rs",
        },
    )
    .expect("expand-scope applied");
    let TriageApplied::ExpandScope {
        added_count,
        merged_scope_json,
    } = applied
    else {
        panic!("expected ExpandScope, got {applied:?}");
    };
    assert_eq!(added_count, 2);
    assert!(merged_scope_json.contains("src/new.rs"));
    assert!(merged_scope_json.contains("src/b.rs"));

    let (status, scope_json): (String, Option<String>) = guard
        .query_row(
            "SELECT task_status, scope_json FROM task_tasks WHERE id = ?1",
            rusqlite::params![task.task_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("query task");
    assert_eq!(status, "pending");
    let parsed_scope: forge_task::update::ScopeDelta =
        serde_json::from_str(scope_json.as_deref().expect("scope_json")).expect("parse scope");
    assert_eq!(parsed_scope.created, vec!["src/new.rs"]);
    assert_eq!(parsed_scope.modified, vec!["src/a.rs", "src/b.rs"]);

    let task_count: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM task_tasks WHERE project_key = ?1 AND slug = ?2",
            rusqlite::params![PROJECT_KEY, SLUG],
            |row| row.get(0),
        )
        .expect("count tasks");
    assert_eq!(task_count, 1, "expand-scope 不得派生 fix-* 卡");

    let progress_payload: String = guard
        .query_row(
            "SELECT payload_json FROM dispatch_events WHERE stream = 'progress' ORDER BY seq DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .expect("progress payload");
    let progress_val: serde_json::Value =
        serde_json::from_str(&progress_payload).expect("parse progress");
    assert_eq!(progress_val["verb"], "blocked/scope-expanded");
    assert_eq!(progress_val["status"], "pending");
}

#[test]
fn expand_scope_rejects_invalid_and_cross_array_conflicts_without_cache() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task1 = setup_scoped_blocked_task(
        &shared,
        &clock,
        "扩域校验任务1",
        r#"{"created":[],"modified":["src/existing.rs"],"removed":[]}"#,
    );
    for (label, delta, expected_code) in [
        (
            "empty",
            forge_task::update::ScopeDelta::default(),
            "ERR_TRIAGE_REPORT_INVALID",
        ),
        (
            "absolute",
            forge_task::update::ScopeDelta {
                modified: vec!["/etc/passwd".to_owned()],
                ..Default::default()
            },
            "ERR_TRIAGE_REPORT_INVALID",
        ),
        (
            "traversal",
            forge_task::update::ScopeDelta {
                modified: vec!["../outside.rs".to_owned()],
                ..Default::default()
            },
            "ERR_TRIAGE_REPORT_INVALID",
        ),
    ] {
        assert_expand_scope_rejected(
            &shared,
            &clock,
            &task1.task_id,
            &task1.local_id,
            label,
            delta,
            expected_code,
        );
    }

    let root2 = tempfile::tempdir().expect("tempdir2");
    let shared2 = open_forge_db(&root2.path().join("t2.db"));
    let task2 = setup_scoped_blocked_task(
        &shared2,
        &clock,
        "扩域校验任务2",
        r#"{"created":[],"modified":["src/existing.rs"],"removed":[]}"#,
    );
    for (label, delta, expected_code) in [
        (
            "self-cross-array",
            forge_task::update::ScopeDelta {
                created: vec!["src/dup.rs".to_owned()],
                modified: vec!["src/dup.rs".to_owned()],
                ..Default::default()
            },
            "ERR_TRIAGE_REPORT_INVALID",
        ),
        (
            "existing-cross-array",
            forge_task::update::ScopeDelta {
                created: vec!["src/existing.rs".to_owned()],
                ..Default::default()
            },
            "ERR_SCOPE_INVALID",
        ),
    ] {
        assert_expand_scope_rejected(
            &shared2,
            &clock,
            &task2.task_id,
            &task2.local_id,
            label,
            delta,
            expected_code,
        );
    }
}

#[test]
fn expand_scope_non_blocked_task_has_zero_writes() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let guard = lock(&shared);
    let task = add(&guard, &clock, "非受阻任务", "简报");
    drop(guard);
    assert!(matches!(
        claim_step_at(&shared, &clock),
        ClaimReceipt::Claimed(_)
    ));
    let mut guard = lock(&shared);
    let events_before: i64 = guard
        .query_row("SELECT COUNT(*) FROM dispatch_events", [], |row| row.get(0))
        .expect("events before");
    let err = submit_decision(
        &mut guard,
        &clock,
        &SubmitTriageInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id: &task.local_id,
            session_id: SESSION,
            decision: &RawTriageDecision {
                action: Some(TriageAction::ExpandScope.as_str().to_owned()),
                scope_add: Some(forge_task::update::ScopeDelta {
                    modified: vec!["src/x.rs".to_owned()],
                    ..Default::default()
                }),
                ..RawTriageDecision::default()
            },
            report: "非 blocked 扩域",
        },
    )
    .expect_err("non-blocked rejected");
    let events_after: i64 = guard
        .query_row("SELECT COUNT(*) FROM dispatch_events", [], |row| row.get(0))
        .expect("events after");
    assert_eq!(events_before, events_after, "全库零写入");
    assert_eq!(err.code(), "ERR_TRIAGE_NOT_PENDING");
}
