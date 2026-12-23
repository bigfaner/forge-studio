//! 目标 5 收尾切片：progress 流场景行、`attempt.stalled` 去重告警、retro-done 收口
//! 路由后处理（链节点完成与关链、目标自动确认、四项飞轮指标）。库一律真实临时文件库；
//! 任务与结算夹具经 forge-task 公开写径产生，spec/goal 夹具经 forge-spec 仓储写入。

mod support;

use chrono::{DateTime, Utc};
use forge_dispatch::events::{DispatchAppend, EventLog, EventType, ProgressScenario, Stream};
use forge_dispatch::progress::{
    FlywheelPayload, ProgressEntry, StalledInput, StalledKind, on_retro_done,
    record_attempt_stalled, record_progress,
};
use forge_dispatch::runs::RunOpenedPayload;
use forge_dispatch::schedule::ScheduleLog;
use forge_spec::machines::SpecStatus;
use forge_spec::repos::{AcRow, GoalRow, Repos, SpecRow};
use forge_task::add::AddTaskInput;
use forge_task::submit::{SubmitInput, SubmitResult, submit};
use rusqlite::params;
use support::{FIXED_NOW, PROJECT_KEY, fixed_clock, open_forge_db};

const SLUG: &str = "wrap-up-spec";
const SESSION: &str = "claude-code:session-09b";

#[cfg(test)]
fn clock_at(rfc3339: &str) -> support::FixedClock {
    support::FixedClock(
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("fixed instant")
            .with_timezone(&Utc),
    )
}

#[cfg(test)]
fn clock() -> support::FixedClock {
    fixed_clock()
}

#[cfg(test)]
fn lock(shared: &forge_db::SharedConn) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
    shared.lock().expect("conn lock")
}

#[cfg(test)]
fn add(conn: &rusqlite::Connection, clock: &support::FixedClock) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "收尾切片任务",
            brief: Some("收尾切片简报"),
            acceptance_criteria_json: Some(r#"["判据甲"]"#),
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
fn claim_and_settle(conn: &mut rusqlite::Connection, clock: &support::FixedClock) {
    forge_task::claim::claim(
        conn,
        clock,
        &forge_task::claim::ClaimInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id: Some("1.1"),
            session_id: SESSION,
            predicate: None,
        },
    )
    .expect("kernel claim");
    submit(
        conn,
        clock,
        &SubmitInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id: "1.1",
            result: SubmitResult::Success,
            summary: Some("完成"),
            blocked: None,
            ac_results_json: Some(r#"[{"criterion":"判据甲","met":true}]"#),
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
    .expect("kernel settle");
}

#[cfg(test)]
fn event_types(conn: &rusqlite::Connection, stream: Stream) -> Vec<String> {
    let slug = if stream == Stream::Schedule {
        None
    } else {
        Some(SLUG)
    };
    let mut statement = conn
        .prepare(
            "SELECT event_type FROM dispatch_events \
             WHERE project_key = ?1 AND stream = ?2 AND slug IS ?3 ORDER BY seq ASC",
        )
        .expect("prepare event types");
    let rows = statement
        .query_map(params![PROJECT_KEY, stream.as_str(), slug], |row| {
            row.get::<_, String>(0)
        })
        .expect("query event types");
    rows.collect::<Result<Vec<_>, _>>()
        .expect("event type rows")
}

/// spec + 两个待确认目标（一个判据已由任务结算达成，一个无达成投影）。
/// 待确认态只能经 review_goal 到达，灰盒夹具直种；生产写径可达性由 forge-mcp 的
/// update_spec_recomputes_goal_advance 端到端用例覆盖，这里只测收尾路由的判定。
#[cfg(test)]
fn seed_spec_with_goals(conn: &rusqlite::Connection) {
    let repos = Repos::new(conn);
    let spec = SpecRow {
        id: "spec-wrap-up".to_owned(),
        slug: SLUG.to_owned(),
        title: "收尾规格".to_owned(),
        status: SpecStatus::Approved,
        tiers: Vec::new(),
        project_key: PROJECT_KEY.to_owned(),
        milestone_id: None,
        created_at: FIXED_NOW.to_owned(),
        updated_at: FIXED_NOW.to_owned(),
    };
    repos.specs.insert(&spec).expect("insert spec row");
    for (index, (suffix, criterion)) in [("met", "判据甲"), ("unmet", "判据乙")]
        .into_iter()
        .enumerate()
    {
        let goal_id = format!("goal-{suffix}");
        repos
            .specs
            .insert_goal(&GoalRow {
                id: goal_id.clone(),
                spec_id: spec.id.clone(),
                sort_key: i64::try_from(index + 1).unwrap_or(i64::MAX),
                title: format!("目标 {suffix}"),
                brief: None,
                goal_status: "pending".to_owned(),
                created_at: FIXED_NOW.to_owned(),
                updated_at: FIXED_NOW.to_owned(),
            })
            .expect("insert goal row");
        repos
            .specs
            .insert_ac(&AcRow {
                id: format!("ac-{suffix}"),
                goal_id: goal_id.clone(),
                sort_key: 1,
                criterion: criterion.to_owned(),
                created_at: FIXED_NOW.to_owned(),
                updated_at: FIXED_NOW.to_owned(),
            })
            .expect("insert ac row");
        conn.execute(
            "UPDATE spec_goals SET goal_status = 'awaiting_confirmation' WHERE id = ?1",
            params![goal_id],
        )
        .expect("seed goal status");
    }
}

#[cfg(test)]
fn open_a_run(conn: &rusqlite::Connection) {
    EventLog::new(conn, &clock())
        .append(&DispatchAppend {
            project_key: PROJECT_KEY.to_owned(),
            slug: Some(SLUG.to_owned()),
            event_type: EventType::RunOpened,
            entity_id: Some("run-09b".to_owned()),
            session_id: Some(SESSION.to_owned()),
            payload: serde_json::to_value(RunOpenedPayload {
                agent: "claude-code".to_owned(),
                reopen: false,
                base_wave_seq: 0,
            })
            .expect("run payload"),
        })
        .expect("open run fixture");
}

#[test]
fn progress_rows_record_entry_points_with_closed_scenarios() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("forge.db"));
    let clock = clock();
    let entry_rows = [
        (ProgressScenario::ClaimNew, Some("1.1"), "in_progress"),
        (ProgressScenario::TaskComplete, Some("1.1"), "completed"),
        (ProgressScenario::LoopTriage, Some("1.2"), "blocked"),
        (ProgressScenario::LoopFinishAll, None, "completed"),
    ];
    {
        let mut guard = lock(&shared);
        let conn = &mut *guard;
        add(conn, &clock);
        for (scenario, local_id, status) in entry_rows {
            record_progress(
                conn,
                &clock,
                &ProgressEntry {
                    project_key: PROJECT_KEY,
                    slug: SLUG,
                    scenario,
                    status,
                    local_id,
                    task_id: local_id.map(|_| "task-1"),
                    session_id: Some(SESSION),
                },
            )
            .expect("record progress row");
        }
    }
    let guard = lock(&shared);
    assert_eq!(
        event_types(&guard, Stream::Progress),
        [
            "claim/new",
            "task/complete",
            "loop/triage",
            "loop/finish-all"
        ],
        "领取、结算、处置、收口各留一行，场景码取封闭词表"
    );
    let (verb, status, local_id): (String, String, Option<String>) = guard
        .query_row(
            "SELECT json_extract(payload_json, '$.verb'), json_extract(payload_json, '$.status'), \
             json_extract(payload_json, '$.local_id') FROM dispatch_events \
             WHERE stream = 'progress' AND event_type = 'claim/new' ORDER BY seq DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("progress payload");
    assert_eq!(
        (verb.as_str(), status.as_str(), local_id.as_deref()),
        ("claim/new", "in_progress", Some("1.1"))
    );
    let pending: i64 = guard
        .query_row(
            "SELECT json_extract(payload_json, '$.counts.pending') \
             FROM dispatch_events WHERE stream = 'progress' AND event_type = 'claim/new'",
            [],
            |row| row.get(0),
        )
        .expect("progress counts");
    assert_eq!(pending, 1, "载荷四项计数取自容器现态");
}

#[test]
fn attempt_stalled_is_deduped_per_attempt_and_kind_and_never_opens_escalation() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("forge.db"));
    let clock = clock();
    let input = |kind| StalledInput {
        project_key: PROJECT_KEY,
        slug: SLUG,
        attempt_id: "attempt-1",
        task_id: "task-1",
        kind,
        elapsed_secs: 600,
    };
    {
        let guard = lock(&shared);
        let conn = &guard;
        assert!(
            record_attempt_stalled(conn, &clock, &input(StalledKind::ExecutionTimeout))
                .expect("first stalled writes")
        );
        assert!(
            !record_attempt_stalled(conn, &clock, &input(StalledKind::ExecutionTimeout))
                .expect("repeat stalled is deduped")
        );
        assert!(
            record_attempt_stalled(conn, &clock, &input(StalledKind::DispatchTimeout))
                .expect("other kind writes")
        );
    }
    let guard = lock(&shared);
    assert_eq!(
        event_types(&guard, Stream::Attempt),
        ["attempt.stalled", "attempt.stalled"]
    );
    let kinds: Vec<String> = {
        let mut statement = guard
            .prepare(
                "SELECT json_extract(payload_json, '$.kind') FROM dispatch_events \
                 WHERE stream = 'attempt' ORDER BY seq ASC",
            )
            .expect("prepare kinds");
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("query kinds");
        rows.collect::<Result<Vec<_>, _>>().expect("kind rows")
    };
    assert_eq!(kinds, ["execution_timeout", "dispatch_timeout"]);
    assert!(
        event_types(&guard, Stream::Escalation).is_empty(),
        "健康事件不产生待裁决记录"
    );
    let non_pending: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM task_tasks WHERE task_status != 'pending'",
            [],
            |row| row.get(0),
        )
        .expect("task status count");
    assert_eq!(non_pending, 0, "执行超时只写告警，不改任务状态");
}

#[test]
fn retro_done_marks_chain_node_closes_last_node_and_records_flywheel() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("forge.db"));
    let clock = clock();
    {
        let guard = lock(&shared);
        let conn = &guard;
        ScheduleLog::new(conn, &clock)
            .create_chain(PROJECT_KEY, &[SLUG.to_owned()])
            .expect("create chain");
        open_a_run(conn);
    }
    let lines = {
        let guard = lock(&shared);
        on_retro_done(&guard, &clock, PROJECT_KEY, SLUG)
    };
    let guard = lock(&shared);
    assert_eq!(
        event_types(&guard, Stream::Schedule),
        ["schedule.created", "schedule.node_done", "schedule.stopped"],
        "链内节点记 node_done，末节点完成关链"
    );
    assert!(event_types(&guard, Stream::Progress).contains(&"loop/finish-all".to_owned()));
    let flywheel: String = guard
        .query_row(
            "SELECT payload_json FROM dispatch_events \
             WHERE stream = 'run' AND event_type = 'run.flywheel_recorded'",
            [],
            |row| row.get(0),
        )
        .expect("flywheel recorded");
    let payload: FlywheelPayload = serde_json::from_str(&flywheel).expect("flywheel payload");
    assert_eq!(
        (
            payload.first_pass_rate,
            payload.rework_ratio,
            payload.review_waves,
            payload.fix_density
        ),
        (0.0, 0.0, 0, 0.0),
        "无结算行的空容器四项指标全部为零"
    );
    assert!(
        event_types(&guard, Stream::Escalation).is_empty(),
        "健康事件不产生待裁决记录"
    );
    assert!(lines.iter().any(|line| line.contains("[flywheel]")));
    assert!(lines.iter().any(|line| line.contains("[schedule]")));
}

#[test]
fn retro_done_auto_completes_awaiting_confirmation_goal_with_review_passed() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("forge.db"));
    let clock = clock_at("2026-06-01T08:00:00.000Z");
    {
        let mut guard = lock(&shared);
        let conn = &mut *guard;
        add(conn, &clock);
        claim_and_settle(conn, &clock);
    }
    {
        let guard = lock(&shared);
        seed_spec_with_goals(&guard);
    }
    let lines = {
        let guard = lock(&shared);
        on_retro_done(&guard, &clock, PROJECT_KEY, SLUG)
    };
    let guard = lock(&shared);
    let statuses: Vec<(String, String)> = {
        let mut statement = guard
            .prepare(
                "SELECT id, goal_status FROM spec_goals WHERE spec_id = 'spec-wrap-up' ORDER BY id",
            )
            .expect("prepare goal statuses");
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("query goal statuses");
        rows.collect::<Result<Vec<_>, _>>()
            .expect("goal status rows")
    };
    assert_eq!(
        statuses,
        vec![
            ("goal-met".to_owned(), "completed".to_owned()),
            ("goal-unmet".to_owned(), "awaiting_confirmation".to_owned()),
        ],
        "待确认且复核通过的目标自动完成，投影未达成的保持待确认"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("retro-done 自动确认"))
    );
}
