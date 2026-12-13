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
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].session_id, "dispatch-session");
    assert_eq!(
        sessions[0].source,
        forge_task::query::SessionLinkSource::Record
    );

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
         VALUES ('link-1', ?1, 'dispatch-session', ?2, ?2)",
        params![task.task_id, support::FIXED_NOW],
    )
    .expect("seed dispatch link row");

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
    assert_eq!(sessions.len(), 2);
    assert_eq!(
        sessions[0].source,
        forge_task::query::SessionLinkSource::Link
    );
    assert_eq!(sessions[0].session_id, "dispatch-session");
    assert_eq!(
        sessions[1].source,
        forge_task::query::SessionLinkSource::Record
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
    assert_eq!(detail.sessions.len(), 1);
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
