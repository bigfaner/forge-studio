mod support;

use forge_task::list::{ListSort, ListTasksInput, list_tasks, task_settlements};
use forge_task::machines::TaskStatus;
use forge_task::query::{QueryInclude, QueryTaskInput, query_task, task_detail};
use rusqlite::params;
use support::{
    PROJECT_KEY, add_fixture_task, add_task_with_ac, claim_fixture, fixed_clock, open_task_db,
    submit_fixture_success,
};

fn task_ids(cards: &[forge_task::list::TaskCard]) -> Vec<String> {
    cards.iter().map(|card| card.task_id.clone()).collect()
}

#[test]
fn list_filters_by_status_and_keyword() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("read.db"));
    let clock = fixed_clock();

    let pending = add_fixture_task(&conn, &clock, "list-spec", &[]);
    let done = add_fixture_task(&conn, &clock, "list-spec", &[]);
    claim_fixture(&mut conn, &clock, "list-spec", &done.local_id);
    submit_fixture_success(&mut conn, &clock, "list-spec", &done.local_id, &[]);
    let blocked = add_fixture_task(&conn, &clock, "list-spec", &[]);
    claim_fixture(&mut conn, &clock, "list-spec", &blocked.local_id);
    support::submit_fixture_blocked(
        &mut conn,
        &clock,
        "list-spec",
        &blocked.local_id,
        "夹具受阻",
        None,
    );
    add_fixture_task(&conn, &clock, "other-spec", &[]);

    let scoped = ListTasksInput {
        project_key: PROJECT_KEY,
        slug: Some("list-spec"),
        status_filter: &[TaskStatus::Pending],
        search: None,
        sort: ListSort::Created,
    };
    let cards = list_tasks(&conn, &scoped).expect("list scoped pending");
    assert!(task_ids(&cards).contains(&pending.task_id));
    assert_eq!(cards.len(), 2);

    let all = ListTasksInput {
        project_key: PROJECT_KEY,
        slug: Some("list-spec"),
        status_filter: &[],
        search: None,
        sort: ListSort::Created,
    };
    let cards = list_tasks(&conn, &all).expect("list scoped all");
    assert_eq!(cards.len(), 4);
    let statuses: Vec<&str> = cards.iter().map(|card| card.task_status.as_str()).collect();
    assert!(statuses.contains(&"pending"));
    assert!(statuses.contains(&"completed"));
    assert!(statuses.contains(&"blocked"));

    let combined = ListTasksInput {
        project_key: PROJECT_KEY,
        slug: None,
        status_filter: &[TaskStatus::Pending],
        search: Some("other-spec"),
        sort: ListSort::Active,
    };
    let cards = list_tasks(&conn, &combined).expect("list combined filter");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].slug, "other-spec");

    let by_title = ListTasksInput {
        project_key: PROJECT_KEY,
        slug: Some("list-spec"),
        status_filter: &[],
        search: Some("切片"),
        sort: ListSort::Created,
    };
    assert_eq!(list_tasks(&conn, &by_title).expect("search title").len(), 3);

    let by_case = ListTasksInput {
        project_key: PROJECT_KEY,
        slug: Some("list-spec"),
        status_filter: &[],
        search: Some(&pending.local_id.to_uppercase()),
        sort: ListSort::Created,
    };
    let cards = list_tasks(&conn, &by_case).expect("search local id case-insensitive");
    assert_eq!(task_ids(&cards), vec![pending.task_id]);

    let completed = ListTasksInput {
        project_key: PROJECT_KEY,
        slug: Some("list-spec"),
        status_filter: &[TaskStatus::Completed],
        search: None,
        sort: ListSort::Created,
    };
    let cards = list_tasks(&conn, &completed).expect("completed card hydration");
    assert_eq!(cards.len(), 1);
    assert!(cards[0].session_count >= 1);
}

#[test]
fn active_sort_orders_by_activity_weight_then_created_desc() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("sort.db"));
    let base = fixed_clock().0;
    let clock = support::FixedClock(base);
    let later = support::FixedClock(base + chrono::Duration::seconds(1));
    let latest = support::FixedClock(base + chrono::Duration::seconds(2));

    let done = add_fixture_task(&conn, &clock, "sort-spec", &[]);
    claim_fixture(&mut conn, &latest, "sort-spec", &done.local_id);
    submit_fixture_success(&mut conn, &latest, "sort-spec", &done.local_id, &[]);
    let running = add_fixture_task(&conn, &later, "sort-spec", &[]);
    claim_fixture(&mut conn, &latest, "sort-spec", &running.local_id);
    let waiting = add_fixture_task(&conn, &latest, "sort-spec", &[]);

    let input = ListTasksInput {
        project_key: PROJECT_KEY,
        slug: Some("sort-spec"),
        status_filter: &[],
        search: None,
        sort: ListSort::Active,
    };
    let cards = list_tasks(&conn, &input).expect("list active sort");
    assert_eq!(
        task_ids(&cards),
        vec![
            running.task_id.clone(),
            waiting.task_id.clone(),
            done.task_id.clone()
        ]
    );

    let created = ListTasksInput {
        project_key: PROJECT_KEY,
        slug: Some("sort-spec"),
        status_filter: &[],
        search: None,
        sort: ListSort::Created,
    };
    let cards = list_tasks(&conn, &created).expect("list created sort");
    assert_eq!(
        task_ids(&cards),
        vec![waiting.task_id, running.task_id, done.task_id]
    );
}

fn assert_dispatch_session_cards(sessions: &[forge_task::query::SessionTaskLinkCard]) {
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].session_id, "dispatch-session");
    assert_eq!(
        sessions[0].source,
        forge_task::query::SessionLinkSource::Link
    );
    assert_eq!(sessions[1].session_id, "dispatch-session");
    assert_eq!(
        sessions[1].source,
        forge_task::query::SessionLinkSource::Record
    );
}

#[test]
fn query_task_carries_four_sections() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("query.db"));
    let clock = fixed_clock();

    let head = add_task_with_ac(&conn, &clock, "query-spec", &["判据甲"]);
    let tail = add_fixture_task(&conn, &clock, "query-spec", &[&head.local_id]);
    claim_fixture(&mut conn, &clock, "query-spec", &head.local_id);

    let include = QueryInclude {
        prerequisites: true,
        waiting_on_me: true,
        records: true,
        sessions: true,
    };

    let tail_result = query_task(
        &conn,
        &QueryTaskInput {
            project_key: PROJECT_KEY,
            slug: &tail.slug,
            local_id: &tail.local_id,
            include: QueryInclude {
                prerequisites: true,
                waiting_on_me: false,
                records: true,
                sessions: false,
            },
        },
    )
    .expect("query tail task");
    assert_eq!(tail_result.task.task_id, tail.task_id);
    assert_eq!(tail_result.task.acceptance_criteria, Vec::<String>::new());
    let prerequisites = tail_result.prerequisites.expect("prerequisites section");
    assert_eq!(prerequisites.len(), 1);
    assert_eq!(prerequisites[0].slug, head.slug);
    assert_eq!(prerequisites[0].local_id, head.local_id);
    assert_eq!(
        prerequisites[0].task_status,
        TaskStatus::InProgress.as_str()
    );
    let records = tail_result.records.expect("records section");
    let verbs: Vec<&str> = records.iter().map(|entry| entry.verb.as_str()).collect();
    assert_eq!(verbs, vec!["add"]);

    let head_result = query_task(
        &conn,
        &QueryTaskInput {
            project_key: PROJECT_KEY,
            slug: &head.slug,
            local_id: &head.local_id,
            include,
        },
    )
    .expect("query head task");
    assert_eq!(
        head_result.task.acceptance_criteria,
        vec!["判据甲".to_owned()]
    );
    let waiting = head_result.waiting_on_me.expect("waiting-on-me section");
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].slug, tail.slug);
    assert_eq!(waiting[0].local_id, tail.local_id);
    let sessions = head_result.sessions.expect("sessions section");
    assert_dispatch_session_cards(&sessions);

    let gated = query_task(
        &conn,
        &QueryTaskInput {
            project_key: PROJECT_KEY,
            slug: &head.slug,
            local_id: &head.local_id,
            include: QueryInclude::default(),
        },
    )
    .expect("query without sections");
    assert!(gated.prerequisites.is_none());
    assert!(gated.waiting_on_me.is_none());
    assert!(gated.records.is_none());
    assert!(gated.sessions.is_none());

    let missing = query_task(
        &conn,
        &QueryTaskInput {
            project_key: PROJECT_KEY,
            slug: "query-spec",
            local_id: "9.9",
            include,
        },
    )
    .expect_err("missing task rejected");
    assert_eq!(missing.code(), "ERR_TASK_NOT_FOUND");
}

#[test]
fn query_sessions_reads_dispatch_links_and_record_sessions() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("sessions.db"));
    let clock = fixed_clock();

    let task = add_fixture_task(&conn, &clock, "link-spec", &[]);
    claim_fixture(&mut conn, &clock, "link-spec", &task.local_id);
    conn.execute(
        "INSERT INTO task_session_links (id, task_id, session_id, created_at, updated_at)
         VALUES ('link-1', ?1, 'record-only-session', ?2, ?2)",
        params![task.task_id, support::FIXED_NOW],
    )
    .expect("seed extra dispatch link row");

    let result = query_task(
        &conn,
        &QueryTaskInput {
            project_key: PROJECT_KEY,
            slug: "link-spec",
            local_id: &task.local_id,
            include: QueryInclude {
                sessions: true,
                ..QueryInclude::default()
            },
        },
    )
    .expect("query sessions");
    let sessions = result.sessions.expect("sessions section");
    assert_eq!(sessions.len(), 3);
    assert_eq!(
        sessions[0].source,
        forge_task::query::SessionLinkSource::Link
    );
    assert_eq!(sessions[0].session_id, "dispatch-session");
    assert_eq!(
        sessions[1].source,
        forge_task::query::SessionLinkSource::Link
    );
    assert_eq!(sessions[1].session_id, "record-only-session");
    assert_eq!(
        sessions[2].source,
        forge_task::query::SessionLinkSource::Record
    );
}

#[test]
fn claim_writes_dispatch_session_link_row() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("link-write.db"));
    let clock = fixed_clock();

    let task = add_fixture_task(&conn, &clock, "link-write-spec", &[]);
    claim_fixture(&mut conn, &clock, "link-write-spec", &task.local_id);

    let result = query_task(
        &conn,
        &QueryTaskInput {
            project_key: PROJECT_KEY,
            slug: "link-write-spec",
            local_id: &task.local_id,
            include: QueryInclude {
                sessions: true,
                ..QueryInclude::default()
            },
        },
    )
    .expect("query sessions after claim");
    let sessions = result.sessions.expect("sessions section");
    assert_dispatch_session_cards(&sessions);

    let link_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM task_session_links WHERE task_id = ?1 AND session_id = ?2",
            params![task.task_id, "dispatch-session"],
            |row| row.get(0),
        )
        .expect("count links");
    assert_eq!(link_count, 1);
}

#[test]
fn last_blocked_entry_time_reads_latest_blocked_record() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("blocked-at.db"));
    let base = fixed_clock().0;
    let clock = support::FixedClock(base);
    let later = support::FixedClock(base + chrono::Duration::seconds(1));

    let never = add_fixture_task(&conn, &clock, "blocked-at-spec", &[]);
    let blocked = add_fixture_task(&conn, &clock, "blocked-at-spec", &[]);
    claim_fixture(&mut conn, &clock, "blocked-at-spec", &blocked.local_id);
    support::submit_fixture_blocked(
        &mut conn,
        &clock,
        "blocked-at-spec",
        &blocked.local_id,
        "首次受阻",
        None,
    );

    let none = forge_task::query::last_blocked_entry_at(&conn, PROJECT_KEY, &never.task_id)
        .expect("never blocked");
    assert!(none.is_none());

    let first = forge_task::query::last_blocked_entry_at(&conn, PROJECT_KEY, &blocked.task_id)
        .expect("first blocked entry");
    assert_eq!(first.as_deref(), Some(support::FIXED_NOW));

    let fix_local = support::fix_local_ids(&conn, "blocked-at-spec")
        .into_iter()
        .next()
        .expect("fix card exists");
    claim_fixture(&mut conn, &clock, "blocked-at-spec", &fix_local);
    submit_fixture_success(&mut conn, &clock, "blocked-at-spec", &fix_local, &[]);
    claim_fixture(&mut conn, &later, "blocked-at-spec", &blocked.local_id);
    support::submit_fixture_blocked(
        &mut conn,
        &later,
        "blocked-at-spec",
        &blocked.local_id,
        "再次受阻",
        None,
    );

    let latest = forge_task::query::last_blocked_entry_at(&conn, PROJECT_KEY, &blocked.task_id)
        .expect("latest blocked entry");
    let expected = later.0.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    assert_eq!(latest.as_deref(), Some(expected.as_str()));
}

#[test]
fn auto_block_on_already_blocked_source_keeps_blocked_entry_time() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("auto-block.db"));
    let base = fixed_clock().0;
    let clock = support::FixedClock(base);
    let later = support::FixedClock(base + chrono::Duration::seconds(1));

    let source = add_task_with_ac(&conn, &clock, "auto-block-spec", &["判据戊"]);
    claim_fixture(&mut conn, &clock, "auto-block-spec", &source.local_id);
    support::submit_fixture_blocked(
        &mut conn,
        &clock,
        "auto-block-spec",
        &source.local_id,
        "首次受阻原因",
        None,
    );

    forge_task::add::add_task(
        &conn,
        &later,
        &forge_task::add::AddTaskInput {
            project_key: PROJECT_KEY,
            slug: "auto-block-spec",
            title: "修复卡二次挂接",
            brief: Some("不同简报避免复用"),
            acceptance_criteria_json: None,
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: Some(&source.local_id),
            block_source: true,
        },
    )
    .expect("fix card on already blocked source");

    let blocked_at = forge_task::query::last_blocked_entry_at(&conn, PROJECT_KEY, &source.task_id)
        .expect("blocked entry time");
    assert_eq!(blocked_at.as_deref(), Some(support::FIXED_NOW));

    let blocked_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM task_records WHERE task_id = ?1 AND to_status = 'blocked'",
            params![source.task_id],
            |row| row.get(0),
        )
        .expect("count blocked records");
    assert_eq!(blocked_rows, 1);
}

#[test]
fn blocked_entry_time_query_plan_hits_record_index() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("blocked-eqp.db"));

    let sql = forge_task::query::last_blocked_entry_sql();
    let plan_sql = format!("EXPLAIN QUERY PLAN {sql}");
    let mut statement = conn.prepare(&plan_sql).expect("prepare explain");
    let mut rows = statement
        .query(params![PROJECT_KEY, "task-id"])
        .expect("run explain");
    let mut plan = String::new();
    while let Some(row) = rows.next().expect("explain row") {
        plan.push_str(&row.get::<_, String>(3).expect("plan detail"));
        plan.push('\n');
    }
    assert!(
        plan.contains("idx_task_records_task"),
        "plan must use the record index, got: {plan}"
    );
}

#[test]
fn detail_face_hydrates_card_records_waiting_and_transitions() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("detail.db"));
    let clock = fixed_clock();

    let head = add_task_with_ac(&conn, &clock, "detail-spec", &["判据乙"]);
    let tail = add_fixture_task(&conn, &clock, "detail-spec", &[&head.local_id]);
    claim_fixture(&mut conn, &clock, "detail-spec", &head.local_id);

    let detail = task_detail(
        &conn,
        &forge_task::query::TaskDetailInput {
            project_key: PROJECT_KEY,
            task_id: &head.task_id,
        },
    )
    .expect("task detail");
    assert_eq!(detail.card.task_id, head.task_id);
    assert_eq!(detail.brief.as_deref(), Some("复核切片简报"));
    assert_eq!(detail.acceptance_criteria, vec!["判据乙".to_owned()]);
    assert_eq!(detail.records.len(), 2);
    assert_eq!(detail.waiting_on_me.len(), 1);
    assert_eq!(detail.waiting_on_me[0].local_id, tail.local_id);
    assert_eq!(detail.sessions.len(), 2);
    let targets: Vec<&str> = detail
        .allowed_transitions
        .iter()
        .map(|status| status.as_str())
        .collect();
    assert_eq!(targets.len(), 7);
    assert!(!targets.contains(&"in_progress"));

    let missing = task_detail(
        &conn,
        &forge_task::query::TaskDetailInput {
            project_key: PROJECT_KEY,
            task_id: "no-such-id",
        },
    )
    .expect_err("missing detail task");
    assert_eq!(missing.code(), "ERR_TASK_NOT_FOUND");
}

#[test]
fn settlements_face_lists_rows_per_task() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("settle.db"));
    let clock = fixed_clock();

    let done = add_task_with_ac(&conn, &clock, "settle-spec", &["判据丙"]);
    claim_fixture(&mut conn, &clock, "settle-spec", &done.local_id);
    let ac_json = support::ac_all_met_json(&["判据丙"]);
    forge_task::submit::submit(
        &mut conn,
        &clock,
        &forge_task::submit::SubmitInput {
            project_key: PROJECT_KEY,
            slug: "settle-spec",
            local_id: &done.local_id,
            result: forge_task::submit::SubmitResult::Success,
            summary: Some("成功结算"),
            blocked: None,
            ac_results_json: Some(&ac_json),
            commit_hash: Some("c1"),
            files: None,
            file_groups: None,
            gates: None,
            evidence: None,
            evidence_debt: None,
            checkout_root: None,
            session_id: None,
            key_decisions: &[],
            notes: None,
        },
    )
    .expect("submit success with commit");
    let blocked = add_task_with_ac(&conn, &clock, "settle-spec", &["判据丁"]);
    claim_fixture(&mut conn, &clock, "settle-spec", &blocked.local_id);
    support::submit_fixture_blocked(
        &mut conn,
        &clock,
        "settle-spec",
        &blocked.local_id,
        "受阻",
        None,
    );

    let rows = task_settlements(&conn, PROJECT_KEY, "settle-spec").expect("settlements face");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].slug, "settle-spec");
    assert_eq!(rows[0].local_id, done.local_id);
    assert!(!rows[0].fix_derived);
    assert_eq!(rows[0].commit_hashes, vec!["c1".to_owned()]);
    assert_eq!(rows[0].evidence_debt_count, 0);

    let empty = task_settlements(&conn, PROJECT_KEY, "no-such-spec").expect("empty container");
    assert!(empty.is_empty());
}

#[test]
fn explain_query_plan_hits_container_index_for_list_and_ready_set() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("eqp.db"));

    let list_sql = forge_task::list::task_rows_sql(true, 1);
    assert_plan_uses_container_index(&conn, &list_sql, &[PROJECT_KEY, "list-spec", "pending"]);

    let list_unscoped = forge_task::list::task_rows_sql(false, 0);
    assert_plan_uses_container_index(&conn, &list_unscoped, &[PROJECT_KEY]);

    let ready_sql = forge_task::repos::ready_pool_sql();
    assert_plan_uses_container_index(&conn, &ready_sql, &[PROJECT_KEY, "list-spec"]);
}

#[expect(
    clippy::expect_used,
    reason = "测试夹具辅助函数：expect 失败即测试失败"
)]
fn transition_fixture(
    conn: &rusqlite::Connection,
    clock: &support::FixedClock,
    task_id: &str,
    to_status: TaskStatus,
) {
    forge_task::transition::transition_via_tool(
        conn,
        clock,
        &forge_task::transition::TransitionInput {
            project_key: PROJECT_KEY,
            task_id,
            to_status,
            reason: "读面夹具",
        },
    )
    .expect("tool-face transition fixture");
}

fn assert_stats_keys(stats: &forge_task::list::TaskStats) {
    let keys: Vec<&str> = stats.by_status.keys().map(String::as_str).collect();
    let expected: Vec<&str> = TaskStatus::all()
        .into_iter()
        .map(TaskStatus::as_str)
        .collect();
    assert_eq!(keys.len(), expected.len());
    for key in &expected {
        assert!(keys.contains(key), "missing status key {key}: {keys:?}");
    }
}

#[test]
fn task_stats_returns_total_status_distribution_and_unmet_pending() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("stats.db"));
    let clock = fixed_clock();

    let head = add_task_with_ac(&conn, &clock, "stats-spec", &["判据甲"]);
    let _gated = add_fixture_task(&conn, &clock, "stats-spec", &[&head.local_id]);
    let _ready = add_fixture_task(&conn, &clock, "stats-spec", &[]);
    let done = add_fixture_task(&conn, &clock, "stats-spec", &[]);
    claim_fixture(&mut conn, &clock, "stats-spec", &done.local_id);
    submit_fixture_success(&mut conn, &clock, "stats-spec", &done.local_id, &[]);
    let blocked = add_fixture_task(&conn, &clock, "stats-spec", &[]);
    claim_fixture(&mut conn, &clock, "stats-spec", &blocked.local_id);
    support::submit_fixture_blocked(
        &mut conn,
        &clock,
        "stats-spec",
        &blocked.local_id,
        "受阻夹具",
        None,
    );
    let interrupted = add_fixture_task(&conn, &clock, "stats-spec", &[]);
    claim_fixture(&mut conn, &clock, "stats-spec", &interrupted.local_id);
    transition_fixture(&conn, &clock, &interrupted.task_id, TaskStatus::Interrupted);
    let running = add_fixture_task(&conn, &clock, "stats-spec", &[]);
    claim_fixture(&mut conn, &clock, "stats-spec", &running.local_id);
    let suspended = add_fixture_task(&conn, &clock, "stats-spec", &[]);
    transition_fixture(&conn, &clock, &suspended.task_id, TaskStatus::Suspended);
    let skipped = add_fixture_task(&conn, &clock, "stats-spec", &[]);
    transition_fixture(&conn, &clock, &skipped.task_id, TaskStatus::Skipped);
    let rejected = add_fixture_task(&conn, &clock, "stats-spec", &[]);
    transition_fixture(&conn, &clock, &rejected.task_id, TaskStatus::Rejected);
    add_fixture_task(&conn, &clock, "stats-other", &[]);

    let stats = forge_task::list::task_stats(
        &conn,
        &forge_task::list::TaskStatsInput {
            project_key: PROJECT_KEY,
            slug: Some("stats-spec"),
        },
    )
    .expect("scoped task stats");

    assert_stats_keys(&stats);
    assert_eq!(stats.total, 11);
    assert_eq!(stats.by_status["pending"], 4);
    for status in [
        TaskStatus::InProgress,
        TaskStatus::Completed,
        TaskStatus::Blocked,
        TaskStatus::Interrupted,
        TaskStatus::Suspended,
        TaskStatus::Skipped,
        TaskStatus::Rejected,
    ] {
        assert_eq!(stats.by_status[status.as_str()], 1);
    }
    assert_eq!(stats.unmet_pending, 1);

    let unscoped = forge_task::list::task_stats(
        &conn,
        &forge_task::list::TaskStatsInput {
            project_key: PROJECT_KEY,
            slug: None,
        },
    )
    .expect("unscoped task stats");
    assert_eq!(unscoped.total, 12);
    assert_eq!(unscoped.by_status["pending"], 5);
    assert_eq!(unscoped.unmet_pending, 1);

    let empty = forge_task::list::task_stats(
        &conn,
        &forge_task::list::TaskStatsInput {
            project_key: PROJECT_KEY,
            slug: Some("no-such-spec"),
        },
    )
    .expect("empty container stats");
    assert_eq!(empty.total, 0);
    assert_eq!(empty.unmet_pending, 0);
    assert_stats_keys(&empty);
    for count in empty.by_status.values() {
        assert_eq!(*count, 0);
    }
}

#[test]
fn task_graph_returns_container_tasks_and_edges() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("graph.db"));
    let clock = fixed_clock();

    let head = add_task_with_ac(&conn, &clock, "graph-spec", &["判据乙"]);
    let tail = add_fixture_task(&conn, &clock, "graph-spec", &[&head.local_id]);
    let blocked = add_fixture_task(&conn, &clock, "graph-spec", &[]);
    claim_fixture(&mut conn, &clock, "graph-spec", &blocked.local_id);
    support::submit_fixture_blocked(
        &mut conn,
        &clock,
        "graph-spec",
        &blocked.local_id,
        "受阻夹具",
        None,
    );
    add_fixture_task(&conn, &clock, "graph-other", &[]);

    let graph = forge_task::query::task_graph(
        &conn,
        &forge_task::query::TaskGraphInput {
            project_key: PROJECT_KEY,
            slug: "graph-spec",
        },
    )
    .expect("task graph");

    let ids: Vec<&str> = graph
        .tasks
        .iter()
        .map(|card| card.task_id.as_str())
        .collect();
    assert_eq!(ids.len(), 4);
    assert!(ids.contains(&head.task_id.as_str()));
    assert!(ids.contains(&tail.task_id.as_str()));
    assert!(ids.contains(&blocked.task_id.as_str()));
    assert!(
        graph.tasks.iter().all(|card| card.slug == "graph-spec"),
        "graph tasks stay in the container"
    );

    let manual = graph
        .edges
        .iter()
        .find(|edge| edge.task_id == tail.task_id)
        .expect("manual edge present");
    assert_eq!(manual.prerequisite_id, head.task_id);
    assert_eq!(manual.origin, "manual");
    let fix_chain = graph
        .edges
        .iter()
        .find(|edge| edge.origin == "fix-chain")
        .expect("fix-chain edge present");
    assert_eq!(fix_chain.task_id, blocked.task_id);
}

#[test]
fn stats_and_unmet_pending_query_plans_hit_container_index() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("stats-eqp.db"));

    let stats_sql = forge_task::list::stats_rows_sql(true);
    assert_plan_uses_container_index(&conn, &stats_sql, &[PROJECT_KEY, "stats-spec"]);

    let unmet_sql = forge_task::list::unmet_pending_sql(true);
    assert_plan_uses_container_index(&conn, &unmet_sql, &[PROJECT_KEY, "stats-spec"]);
}

#[cfg(test)]
fn assert_plan_uses_container_index(conn: &rusqlite::Connection, sql: &str, params: &[&str]) {
    let plan_sql = format!("EXPLAIN QUERY PLAN {sql}");
    let mut statement = conn.prepare(&plan_sql).expect("prepare explain");
    let named: Vec<Option<&str>> = params.iter().copied().map(Some).collect();
    let mut rows = statement
        .query(rusqlite::params_from_iter(named.iter().copied()))
        .expect("run explain");
    let mut plan = String::new();
    while let Some(row) = rows.next().expect("explain row") {
        plan.push_str(&row.get::<_, String>(3).expect("plan detail"));
        plan.push('\n');
    }
    assert!(
        plan.contains("idx_task_tasks_container"),
        "plan must use the container index, got: {plan}"
    );
}
