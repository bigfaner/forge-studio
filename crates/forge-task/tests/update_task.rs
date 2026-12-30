//! spec 2.4 修改切片：状态守卫（三态可改 / 其余拒改零写入）、不可变字段（修复来源与
//! 链深携带即拒）、依赖增量增删与环拒、受阻补边同事务补跑恢复判定。
//!
//! 夹具经公开写径产生：add_tasks 建卡，其余状态经程序面 / 工具面合法转移到达。

mod support;

use forge_task::Tier;
use forge_task::add::AddTaskResult;
use forge_task::errors::TaskError;
use forge_task::machines::{TaskAction, TaskStatus};
use forge_task::transition::{TransitionInput, transition_programmatic, transition_via_tool};
use forge_task::update::{
    ExpandScopeInput, ScopeDelta, UpdateTaskInput, expand_scope_and_restore_in_tx, update_task,
};
use support::{FixedClock, add_fixture_task, fixed_clock, open_task_db, status_of};

const PROJECT_KEY: &str = "test-project";

#[cfg(test)]
fn base<'a>(slug: &'a str, local_id: &'a str) -> UpdateTaskInput<'a> {
    UpdateTaskInput {
        project_key: PROJECT_KEY,
        slug,
        local_id,
        title: None,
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
        add_depends_on: Vec::new(),
        remove_depends_on: Vec::new(),
        fix_of: None,
        chain_depth: None,
    }
}

#[cfg(test)]
fn with_title<'a>(mut input: UpdateTaskInput<'a>, title: &'a str) -> UpdateTaskInput<'a> {
    input.title = Some(title);
    input
}

#[cfg(test)]
fn add_two(conn: &rusqlite::Connection, clock: &FixedClock, slug: &str) -> Vec<AddTaskResult> {
    vec![
        add_fixture_task(conn, clock, slug, &[]),
        add_fixture_task(conn, clock, slug, &[]),
    ]
}

#[cfg(test)]
fn reach(conn: &rusqlite::Connection, clock: &FixedClock, local_id: &str, status: TaskStatus) {
    let task_id = task_id_of(conn, local_id);
    match status {
        TaskStatus::Pending => {}
        TaskStatus::InProgress | TaskStatus::Completed => {
            transition_programmatic(
                conn,
                clock,
                &ti(&task_id, TaskStatus::InProgress),
                TaskAction::ClaimTask,
            )
            .expect("claim");
            if status == TaskStatus::Completed {
                transition_programmatic(
                    conn,
                    clock,
                    &ti(&task_id, TaskStatus::Completed),
                    TaskAction::SubmitTask,
                )
                .expect("submit");
            }
        }
        TaskStatus::Blocked => {
            transition_programmatic(
                conn,
                clock,
                &ti(&task_id, TaskStatus::Blocked),
                TaskAction::AutoBlock,
            )
            .expect("auto block");
        }
        TaskStatus::Interrupted => {
            reach(conn, clock, local_id, TaskStatus::InProgress);
            transition_via_tool(conn, clock, &ti(&task_id, TaskStatus::Interrupted))
                .expect("interrupt");
        }
        TaskStatus::Suspended | TaskStatus::Skipped | TaskStatus::Rejected => {
            transition_via_tool(conn, clock, &ti(&task_id, status)).expect("tool transition");
        }
    }
}

#[cfg(test)]
fn ti(task_id: &str, to: TaskStatus) -> TransitionInput<'_> {
    TransitionInput {
        project_key: PROJECT_KEY,
        task_id,
        to_status: to,
        reason: "夹具流转",
    }
}

#[cfg(test)]
fn task_id_of(conn: &rusqlite::Connection, local_id: &str) -> String {
    conn.query_row(
        "SELECT id FROM task_tasks WHERE project_key = ?1 AND local_id = ?2",
        rusqlite::params![PROJECT_KEY, local_id],
        |row| row.get(0),
    )
    .expect("fixture task row")
}

#[cfg(test)]
fn field_of(conn: &rusqlite::Connection, local_id: &str, column: &str) -> Option<String> {
    assert!(
        matches!(
            column,
            "title"
                | "brief"
                | "expert"
                | "priority"
                | "complexity"
                | "ac_json"
                | "tiers"
                | "scope_json"
                | "context_json"
        ),
        "field whitelist"
    );
    let sql = format!("SELECT {column} FROM task_tasks WHERE id = ?1");
    conn.query_row(&sql, rusqlite::params![task_id_of(conn, local_id)], |row| {
        row.get(0)
    })
    .ok()
}

#[cfg(test)]
fn record_count(conn: &rusqlite::Connection, local_id: &str) -> usize {
    let task_id = task_id_of(conn, local_id);
    conn.query_row(
        "SELECT COUNT(*) FROM task_records WHERE task_id = ?1",
        rusqlite::params![task_id],
        |row| row.get::<_, i64>(0),
    )
    .map(|n| usize::try_from(n).expect("non-negative"))
    .expect("count records")
}

#[cfg(test)]
fn prereq_local_ids(conn: &rusqlite::Connection, local_id: &str) -> Vec<String> {
    let task_id = task_id_of(conn, local_id);
    let mut statement = conn
        .prepare(
            "SELECT p.local_id FROM task_edges e JOIN task_tasks p ON p.id = e.prerequisite_id \
             WHERE e.task_id = ?1 ORDER BY p.local_id",
        )
        .expect("prepare prereq query");
    let rows = statement
        .query_map(rusqlite::params![task_id], |row| row.get(0))
        .expect("query prereqs");
    rows.collect::<Result<Vec<_>, _>>().expect("prereq rows")
}

#[cfg(test)]
fn task_verbs(conn: &rusqlite::Connection, local_id: &str) -> Vec<String> {
    let task_id = task_id_of(conn, local_id);
    let mut statement = conn
        .prepare("SELECT verb FROM task_records WHERE task_id = ?1 ORDER BY created_at, id")
        .expect("prepare verbs");
    let rows = statement
        .query_map(rusqlite::params![task_id], |row| row.get(0))
        .expect("query verbs");
    rows.collect::<Result<Vec<_>, _>>().expect("verb rows")
}

#[test]
fn editable_statuses_allow_update_and_append_audit() {
    for status in [
        TaskStatus::Pending,
        TaskStatus::Blocked,
        TaskStatus::Suspended,
    ] {
        let root = tempfile::tempdir().expect("tempdir");
        let conn = open_task_db(&root.path().join("t.db"));
        let clock = fixed_clock();
        let card = add_fixture_task(&conn, &clock, "upd-spec", &[]);
        reach(&conn, &clock, &card.local_id, status);
        let records_before = record_count(&conn, &card.local_id);

        let input = with_title(base("upd-spec", &card.local_id), "修订后标题");
        let result = update_task(&conn, &clock, &input).expect("update allowed");

        assert_eq!(result.status, status.as_str());
        assert!(!result.restored);
        assert_eq!(
            field_of(&conn, &card.local_id, "title").as_deref(),
            Some("修订后标题")
        );
        assert_eq!(
            status_of(&conn, &task_id_of(&conn, &card.local_id)),
            status.as_str()
        );
        assert!(task_verbs(&conn, &card.local_id).contains(&"update".to_owned()));
        assert_eq!(record_count(&conn, &card.local_id), records_before + 1);
    }
}

#[test]
fn locked_statuses_reject_update_zero_write() {
    for status in [
        TaskStatus::InProgress,
        TaskStatus::Completed,
        TaskStatus::Interrupted,
        TaskStatus::Skipped,
        TaskStatus::Rejected,
    ] {
        let root = tempfile::tempdir().expect("tempdir");
        let conn = open_task_db(&root.path().join("t.db"));
        let clock = fixed_clock();
        let card = add_fixture_task(&conn, &clock, "lock-spec", &[]);
        reach(&conn, &clock, &card.local_id, status);
        let records_before = record_count(&conn, &card.local_id);

        let input = with_title(base("lock-spec", &card.local_id), "不应生效");
        let error = update_task(&conn, &clock, &input).expect_err("locked status must reject");

        assert_eq!(error.code(), "ERR_TASK_LOCKED");
        assert_eq!(
            field_of(&conn, &card.local_id, "title").as_deref(),
            Some("切片任务"),
            "status {status:?}"
        );
        assert_eq!(record_count(&conn, &card.local_id), records_before);
        assert_eq!(
            status_of(&conn, &task_id_of(&conn, &card.local_id)),
            status.as_str()
        );
    }
}

#[test]
fn fix_source_and_chain_depth_carry_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let card = add_fixture_task(&conn, &clock, "immut-spec", &[]);

    let mut fix_input = base("immut-spec", &card.local_id);
    fix_input.fix_of = Some(&card.local_id);
    let error = update_task(&conn, &clock, &fix_input).expect_err("fix_of carry must be rejected");
    assert_eq!(error.code(), "ERR_FIX_FIELDS_IMMUTABLE");

    let mut depth_input = base("immut-spec", &card.local_id);
    depth_input.chain_depth = Some(2);
    let error =
        update_task(&conn, &clock, &depth_input).expect_err("chain depth carry must be rejected");
    assert_eq!(error.code(), "ERR_FIX_FIELDS_IMMUTABLE");

    assert_eq!(record_count(&conn, &card.local_id), 1);
    assert_eq!(
        field_of(&conn, &card.local_id, "title").as_deref(),
        Some("切片任务")
    );
}

#[test]
fn incremental_dependency_add_and_remove() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let cards = add_two(&conn, &clock, "dep-spec");
    let (first, second) = (&cards[0].local_id, &cards[1].local_id);

    let mut add_input = base("dep-spec", first);
    add_input.add_depends_on = vec![second.as_str()];
    update_task(&conn, &clock, &add_input).expect("add dependency");
    assert_eq!(prereq_local_ids(&conn, first), vec![second.clone()]);

    let mut remove_input = base("dep-spec", first);
    remove_input.remove_depends_on = vec![second.as_str()];
    update_task(&conn, &clock, &remove_input).expect("remove dependency");
    assert_eq!(prereq_local_ids(&conn, first), Vec::<String>::new());
}

#[test]
fn dependency_contract_violations_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let cards = add_two(&conn, &clock, "dep-contract");
    let (first, second) = (&cards[0].local_id, &cards[1].local_id);

    let mut overlap = base("dep-contract", first);
    overlap.add_depends_on = vec![second.as_str()];
    overlap.remove_depends_on = vec![second.as_str()];
    let error =
        update_task(&conn, &clock, &overlap).expect_err("same id in both keys must be rejected");
    assert_eq!(error.code(), "ERR_INPUT_CONTRACT");

    let mut add_input = base("dep-contract", first);
    add_input.add_depends_on = vec![second.as_str()];
    update_task(&conn, &clock, &add_input).expect("add dependency");

    let mut remove_missing = base("dep-contract", first);
    remove_missing.remove_depends_on = vec![first.as_str()];
    let error = update_task(&conn, &clock, &remove_missing)
        .expect_err("remove non-prerequisite must be rejected");
    assert_eq!(error.code(), "ERR_INPUT_CONTRACT");
    assert_eq!(prereq_local_ids(&conn, first), vec![second.clone()]);

    let empty = base("dep-contract", first);
    let error =
        update_task(&conn, &clock, &empty).expect_err("empty dependency change must be rejected");
    assert_eq!(error.code(), "ERR_INPUT_CONTRACT");
}

#[test]
fn dependency_cycle_rejected_and_edges_unchanged() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let cards = add_two(&conn, &clock, "cycle-spec");
    let (first, second) = (&cards[0].local_id, &cards[1].local_id);

    let mut seed_input = base("cycle-spec", second);
    seed_input.add_depends_on = vec![first.as_str()];
    update_task(&conn, &clock, &seed_input).expect("second depends on first");

    let mut cycle_input = base("cycle-spec", first);
    cycle_input.add_depends_on = vec![second.as_str()];
    let error = update_task(&conn, &clock, &cycle_input).expect_err("cycle must be rejected");

    assert_eq!(error.code(), "ERR_CYCLE_DETECTED");
    let TaskError::CycleDetected { path, .. } = error else {
        panic!("typed cycle error");
    };
    assert_eq!(path, vec![first.clone(), second.clone(), first.clone()]);
    assert!(
        prereq_local_ids(&conn, first).is_empty(),
        "rollback keeps edges unchanged"
    );
    assert_eq!(prereq_local_ids(&conn, second), vec![first.clone()]);
}

#[test]
fn wholesale_dependency_replace_swaps_prerequisites() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let cards = [
        add_fixture_task(&conn, &clock, "replace-spec", &[]),
        add_fixture_task(&conn, &clock, "replace-spec", &[]),
        add_fixture_task(&conn, &clock, "replace-spec", &[]),
    ];
    let (first, second, third) = (&cards[0].local_id, &cards[1].local_id, &cards[2].local_id);

    let mut seed_input = base("replace-spec", first);
    seed_input.add_depends_on = vec![second.as_str()];
    update_task(&conn, &clock, &seed_input).expect("seed dependency");

    let mut replace_input = base("replace-spec", first);
    replace_input.replace_depends_on = Some(vec![third.as_str()]);
    update_task(&conn, &clock, &replace_input).expect("replace dependency");
    assert_eq!(prereq_local_ids(&conn, first), vec![third.clone()]);

    let mut widen_input = base("replace-spec", first);
    widen_input.replace_depends_on = Some(vec![second.as_str(), third.as_str()]);
    update_task(&conn, &clock, &widen_input).expect("replace with two deps");
    assert_eq!(
        prereq_local_ids(&conn, first),
        vec![second.clone(), third.clone()]
    );
}

#[test]
fn wholesale_dependency_replace_to_empty_clears_prerequisites() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let cards = add_two(&conn, &clock, "replace-empty");
    let (first, second) = (&cards[0].local_id, &cards[1].local_id);

    let mut seed_input = base("replace-empty", first);
    seed_input.add_depends_on = vec![second.as_str()];
    update_task(&conn, &clock, &seed_input).expect("seed dependency");

    let mut clear_input = base("replace-empty", first);
    clear_input.replace_depends_on = Some(Vec::new());
    update_task(&conn, &clock, &clear_input).expect("replace to empty");
    assert_eq!(prereq_local_ids(&conn, first), Vec::<String>::new());
}

#[test]
fn wholesale_replace_cycle_rejected_and_edges_unchanged() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let cards = add_two(&conn, &clock, "replace-cycle");
    let (first, second) = (&cards[0].local_id, &cards[1].local_id);

    let mut seed_input = base("replace-cycle", second);
    seed_input.add_depends_on = vec![first.as_str()];
    update_task(&conn, &clock, &seed_input).expect("second depends on first");

    let mut cycle_input = base("replace-cycle", first);
    cycle_input.replace_depends_on = Some(vec![second.as_str()]);
    let error =
        update_task(&conn, &clock, &cycle_input).expect_err("replace cycle must be rejected");

    assert_eq!(error.code(), "ERR_CYCLE_DETECTED");
    let TaskError::CycleDetected { path, .. } = error else {
        panic!("typed cycle error");
    };
    assert_eq!(path, vec![first.clone(), second.clone(), first.clone()]);
    assert!(
        prereq_local_ids(&conn, first).is_empty(),
        "rollback keeps edges unchanged"
    );
    assert_eq!(prereq_local_ids(&conn, second), vec![first.clone()]);
}

#[test]
fn replace_and_incremental_in_same_call_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let cards = add_two(&conn, &clock, "replace-mix");
    let (first, second) = (&cards[0].local_id, &cards[1].local_id);

    let mut mixed = base("replace-mix", first);
    mixed.replace_depends_on = Some(vec![second.as_str()]);
    mixed.add_depends_on = vec![second.as_str()];
    let error = update_task(&conn, &clock, &mixed).expect_err("replace and add must be exclusive");
    assert_eq!(error.code(), "ERR_INPUT_CONTRACT");
    assert_eq!(prereq_local_ids(&conn, first), Vec::<String>::new());

    let mut mixed_remove = base("replace-mix", first);
    mixed_remove.replace_depends_on = Some(vec![]);
    mixed_remove.remove_depends_on = vec![second.as_str()];
    let error = update_task(&conn, &clock, &mixed_remove)
        .expect_err("replace and remove must be exclusive");
    assert_eq!(error.code(), "ERR_INPUT_CONTRACT");
}

#[test]
fn blocked_restored_when_added_prerequisites_all_satisfied() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let cards = add_two(&conn, &clock, "restore-spec");
    let (first, second) = (&cards[0].local_id, &cards[1].local_id);
    reach(&conn, &clock, first, TaskStatus::Completed);
    reach(&conn, &clock, second, TaskStatus::Blocked);

    let mut add_input = base("restore-spec", second);
    add_input.add_depends_on = vec![first.as_str()];
    let result = update_task(&conn, &clock, &add_input).expect("blocked update");

    assert!(result.restored);
    assert_eq!(result.status, "pending");
    assert_eq!(status_of(&conn, &task_id_of(&conn, second)), "pending");
    assert!(task_verbs(&conn, second).contains(&"auto-restore".to_owned()));
}

#[test]
fn blocked_stays_when_added_prerequisite_unsatisfied() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let cards = add_two(&conn, &clock, "restore-hold");
    let (first, second) = (&cards[0].local_id, &cards[1].local_id);
    reach(&conn, &clock, second, TaskStatus::Blocked);

    let mut add_input = base("restore-hold", second);
    add_input.add_depends_on = vec![first.as_str()];
    let result = update_task(&conn, &clock, &add_input).expect("blocked update");

    assert!(!result.restored);
    assert_eq!(result.status, "blocked");
    assert_eq!(status_of(&conn, &task_id_of(&conn, second)), "blocked");
}

#[test]
fn field_validation_rejects_and_writes_nothing() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let card = add_fixture_task(&conn, &clock, "valid-spec", &[]);
    assert_eq!(record_count(&conn, &card.local_id), 1);

    let mut expert_input = base("valid-spec", &card.local_id);
    expert_input.expert = Some("Bad_Expert");
    let mut ac_empty = base("valid-spec", &card.local_id);
    ac_empty.acceptance_criteria_json = Some("[]");
    let mut ac_blank = base("valid-spec", &card.local_id);
    ac_blank.acceptance_criteria_json = Some(r#"["ok", "  "]"#);
    let mut tiers_input = base("valid-spec", &card.local_id);
    tiers_input.tiers_json = Some(r#"["ui", "nope"]"#);
    let mut scope_input = base("valid-spec", &card.local_id);
    scope_input.scope_json = Some(r#"{"unknown": []}"#);
    let mut context_input = base("valid-spec", &card.local_id);
    context_input.context_json = Some(r#"["FLAGS=P1"]"#);
    let mut context_empty_key = base("valid-spec", &card.local_id);
    context_empty_key.context_json = Some(r#"{"":"V"}"#);
    let mut context_non_string_value = base("valid-spec", &card.local_id);
    context_non_string_value.context_json = Some(r#"{"FLAGS":1}"#);
    let mut priority_input = base("valid-spec", &card.local_id);
    priority_input.priority = Some("P9");

    let cases: Vec<(UpdateTaskInput<'_>, &str)> = vec![
        (
            with_title(base("valid-spec", &card.local_id), ""),
            "ERR_TOOL_ARGS_INVALID",
        ),
        (expert_input, "ERR_EXPERT_INVALID"),
        (ac_empty, "ERR_AC_REQUIRED"),
        (ac_blank, "ERR_AC_REQUIRED"),
        (tiers_input, "ERR_TIERS_INVALID"),
        (scope_input, "ERR_SCOPE_INVALID"),
        (context_input, "ERR_CONTEXT_INVALID"),
        (context_empty_key, "ERR_CONTEXT_INVALID"),
        (context_non_string_value, "ERR_CONTEXT_INVALID"),
        (priority_input, "ERR_TOOL_ARGS_INVALID"),
    ];
    for (input, code) in &cases {
        let error = update_task(&conn, &clock, input).expect_err("validation reject");
        assert_eq!(error.code(), *code);
    }
    assert_eq!(record_count(&conn, &card.local_id), 1);
    assert_eq!(
        field_of(&conn, &card.local_id, "title").as_deref(),
        Some("切片任务")
    );
}

#[test]
fn update_context_object_passes_and_stores_object_json() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let card = add_fixture_task(&conn, &clock, "ctx-spec", &[]);

    let mut input = base("ctx-spec", &card.local_id);
    input.context_json = Some(r#"{"E2E_DEBT_SPECS":"specs/a.md","FLAGS":"P1"}"#);
    update_task(&conn, &clock, &input).expect("valid object context");
    // ast-grep-ignore: no-json-key-order-assertions —— context_json 规范形按键排序后存储，键序稳定
    assert_eq!(
        field_of(&conn, &card.local_id, "context_json").as_deref(),
        Some(r#"{"E2E_DEBT_SPECS":"specs/a.md","FLAGS":"P1"}"#)
    );
}

#[test]
fn unknown_task_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();

    let error = update_task(&conn, &clock, &base("ghost-spec", "9.9")).expect_err("unknown task");
    assert_eq!(error.code(), "ERR_TASK_NOT_FOUND");
}

/// 写事务必须在 BEGIN 处取写锁：阻塞方先持写锁，worker 卡上 BEGIN 时经 busy_handler
/// 发信号，阻塞方收到后再提交；deferred 快照升级撞并发提交即 BUSY_SNAPSHOT。
/// deferred 升级竞争不回调 busy_handler（SQLite 升级路径不重试），故 deferred 实现下
/// worker 先行报错收场，测试必红。
#[test]
fn update_write_tx_takes_the_write_lock_at_begin() {
    enum WorkerSignal {
        BlockedOnLock,
        Finished,
    }

    let root = tempfile::tempdir().expect("tempdir");
    let db_path = root.path().join("t.db");
    let conn = open_task_db(&db_path);
    let mut conn_b = open_task_db(&db_path);
    let clock = fixed_clock();
    let card = add_fixture_task(&conn, &clock, "conc-spec", &[]);
    let task_id = task_id_of(&conn, &card.local_id);
    let local_id = card.local_id.clone();

    let blocker = conn_b
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .expect("begin immediate blocker tx");
    blocker
        .execute(
            "UPDATE task_tasks SET brief = brief WHERE id = ?1",
            rusqlite::params![task_id],
        )
        .expect("blocker holds the write lock");

    let (signal_tx, signal_rx) = std::sync::mpsc::channel::<WorkerSignal>();
    let mut conn = conn;
    conn.busy_handler(Some({
        let signal_tx = signal_tx.clone();
        move |attempts| {
            if attempts == 0 {
                let _ = signal_tx.send(WorkerSignal::BlockedOnLock);
            }
            attempts < 1_000
        }
    }))
    .expect("install busy handler");

    let (result, conn) = std::thread::scope(|scope| {
        let worker_local_id = local_id.clone();
        let worker = scope.spawn(move || {
            let input = with_title(base("conc-spec", &worker_local_id), "并发修订");
            let result = update_task(&conn, &clock, &input);
            let _ = signal_tx.send(WorkerSignal::Finished);
            (result, conn)
        });
        match signal_rx.recv().expect("worker signal") {
            WorkerSignal::BlockedOnLock => blocker
                .commit()
                .expect("blocker commits while worker waits on the write lock"),
            WorkerSignal::Finished => blocker.commit().expect("release blocker tx"),
        }
        worker.join().expect("worker thread")
    });

    result.expect("update must succeed after a concurrent commit, not fail with BUSY_SNAPSHOT");
    assert_eq!(status_of(&conn, &task_id), "pending");
    assert_eq!(
        field_of(&conn, &local_id, "title").as_deref(),
        Some("并发修订")
    );
}

#[test]
fn update_tiers_writes_real_column_with_other_fields_in_same_tx() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let card = add_fixture_task(&conn, &clock, "tiers-spec", &[]);
    let records_before = record_count(&conn, &card.local_id);

    let spec_tiers = [Tier::InternalApi, Tier::PublicApi, Tier::Function];
    let mut input = base("tiers-spec", &card.local_id);
    input.title = Some("双档更新");
    input.brief = Some("补充简报");
    input.tiers_json = Some(r#"["internal-api","public-api"]"#);
    input.spec_tiers = Some(&spec_tiers);

    let result = update_task(&conn, &clock, &input).expect("update tiers must succeed");
    assert_eq!(result.status, "pending");
    assert_eq!(
        field_of(&conn, &card.local_id, "tiers").as_deref(),
        Some(r#"["internal-api","public-api"]"#)
    );
    assert_eq!(
        field_of(&conn, &card.local_id, "title").as_deref(),
        Some("双档更新")
    );
    assert_eq!(
        field_of(&conn, &card.local_id, "brief").as_deref(),
        Some("补充简报")
    );
    assert_eq!(record_count(&conn, &card.local_id), records_before + 1);
}

#[test]
fn update_tiers_outside_spec_tiers_rejects_before_tx_with_zero_write() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let cards = add_two(&conn, &clock, "tiers-subset-spec");
    let (first, second) = (&cards[0].local_id, &cards[1].local_id);
    let records_before = record_count(&conn, second);
    let tiers_before = field_of(&conn, second, "tiers");
    let title_before = field_of(&conn, second, "title");
    let brief_before = field_of(&conn, second, "brief");

    let spec_tiers = [Tier::InternalApi, Tier::Function];
    let mut input = base("tiers-subset-spec", second);
    input.title = Some("越界不应落库");
    input.brief = Some("越界不应落库");
    input.tiers_json = Some(r#"["ui"]"#);
    input.spec_tiers = Some(&spec_tiers);
    input.add_depends_on = vec![first.as_str()];

    let error = update_task(&conn, &clock, &input).expect_err("out-of-spec tiers must reject");
    assert_eq!(error.code(), "ERR_TIERS_NOT_IN_SPEC");
    assert_eq!(field_of(&conn, second, "tiers"), tiers_before);
    assert_eq!(field_of(&conn, second, "title"), title_before);
    assert_eq!(field_of(&conn, second, "brief"), brief_before);
    assert_eq!(prereq_local_ids(&conn, second), Vec::<String>::new());
    assert_eq!(record_count(&conn, second), records_before);
}

#[test]
fn update_scope_rejects_parent_traversal_with_zero_write() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let card = add_fixture_task(&conn, &clock, "scope-dotdot", &[]);
    let records_before = record_count(&conn, &card.local_id);

    for bad_scope in [
        r#"{"modified":["../outside.rs"]}"#,
        r#"{"created":["crates/a/../b.rs"]}"#,
        r#"{"removed":["crates/a/.."]}"#,
        r#"{"modified":["   "]}"#,
    ] {
        let mut input = base("scope-dotdot", &card.local_id);
        input.scope_json = Some(bad_scope);
        let error = update_task(&conn, &clock, &input).expect_err("traversal scope must reject");
        assert_eq!(error.code(), "ERR_SCOPE_INVALID");
        assert_eq!(field_of(&conn, &card.local_id, "scope_json"), None);
        assert_eq!(record_count(&conn, &card.local_id), records_before);
    }
}

#[test]
fn expand_scope_and_restore_in_tx_merges_idempotently_restores_pending_and_writes_audit() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let slug = "expand-ok";
    let card = add_fixture_task(&conn, &clock, slug, &[]);

    let mut init = base(slug, &card.local_id);
    init.scope_json = Some(r#"{"created":["src/new.rs"],"modified":["src/lib.rs"]}"#);
    update_task(&conn, &clock, &init).expect("set initial scope");
    reach(&conn, &clock, &card.local_id, TaskStatus::Blocked);
    let records_before = record_count(&conn, &card.local_id);

    let scope_add = ScopeDelta {
        created: vec!["src/new.rs".to_owned(), "src/extra.rs".to_owned()],
        modified: vec![
            "src/lib.rs".to_owned(),
            "Cargo.toml".to_owned(),
            "Cargo.toml".to_owned(),
        ],
        removed: vec!["src/old.rs".to_owned()],
    };
    let tx = rusqlite::Transaction::new_unchecked(&conn, rusqlite::TransactionBehavior::Immediate)
        .expect("begin tx");
    let outcome = expand_scope_and_restore_in_tx(
        &tx,
        &clock,
        &ExpandScopeInput {
            project_key: PROJECT_KEY,
            slug,
            local_id: &card.local_id,
            scope_add: &scope_add,
            reason: "补齐 Cargo.toml 与额外文件",
            session_id: Some("sess-expand"),
        },
    )
    .expect("expand scope must succeed");
    tx.commit().expect("commit tx");

    assert_eq!(outcome.task_id, card.task_id);
    assert_eq!(outcome.local_id, card.local_id);
    assert_eq!(outcome.added_count, 3);
    assert_eq!(status_of(&conn, &card.task_id), "pending");

    let merged: ScopeDelta =
        serde_json::from_str(&outcome.merged_scope_json).expect("valid merged scope json");
    assert_eq!(
        merged,
        ScopeDelta {
            created: vec!["src/new.rs".to_owned(), "src/extra.rs".to_owned()],
            modified: vec!["src/lib.rs".to_owned(), "Cargo.toml".to_owned()],
            removed: vec!["src/old.rs".to_owned()],
        }
    );
    assert_eq!(
        field_of(&conn, &card.local_id, "scope_json").as_deref(),
        Some(outcome.merged_scope_json.as_str())
    );

    let task_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM task_tasks WHERE project_key = ?1 AND slug = ?2",
            rusqlite::params![PROJECT_KEY, slug],
            |row| row.get(0),
        )
        .expect("task count");
    assert_eq!(task_count, 1, "expand-scope must not derive fix-* cards");

    assert_eq!(record_count(&conn, &card.local_id), records_before + 1);
    let (verb, from_status, to_status, actor, note, session_id): (
        String,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
    ) = conn
        .query_row(
            "SELECT verb, from_status, to_status, actor, note, session_id
             FROM task_records WHERE task_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1",
            rusqlite::params![card.task_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .expect("audit record");
    assert_eq!(verb, "expand-scope");
    assert_eq!(from_status.as_deref(), Some("blocked"));
    assert_eq!(to_status.as_deref(), Some("pending"));
    assert_eq!(actor, "core");
    assert_eq!(note.as_deref(), Some("补齐 Cargo.toml 与额外文件"));
    assert_eq!(session_id.as_deref(), Some("sess-expand"));
}

#[test]
fn expand_scope_and_restore_in_tx_rejects_non_blocked_and_invalid_deltas_with_zero_write() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let slug = "expand-guard";
    let pending_card = add_fixture_task(&conn, &clock, slug, &[]);
    let blocked_card = add_fixture_task(&conn, &clock, slug, &[]);

    let mut init = base(slug, &blocked_card.local_id);
    init.scope_json = Some(r#"{"modified":["src/lib.rs"]}"#);
    update_task(&conn, &clock, &init).expect("set initial scope");
    reach(&conn, &clock, &blocked_card.local_id, TaskStatus::Blocked);

    let non_empty = ScopeDelta {
        modified: vec!["Cargo.toml".to_owned()],
        ..ScopeDelta::default()
    };
    let tx = rusqlite::Transaction::new_unchecked(&conn, rusqlite::TransactionBehavior::Immediate)
        .expect("begin tx");
    let err = expand_scope_and_restore_in_tx(
        &tx,
        &clock,
        &ExpandScopeInput {
            project_key: PROJECT_KEY,
            slug,
            local_id: &pending_card.local_id,
            scope_add: &non_empty,
            reason: "not blocked",
            session_id: None,
        },
    )
    .expect_err("pending task must be rejected");
    assert!(matches!(err, TaskError::TaskLocked { .. }));
    tx.rollback().expect("rollback");
    assert_eq!(status_of(&conn, &pending_card.task_id), "pending");

    let blocked_records_before = record_count(&conn, &blocked_card.local_id);
    let invalid_cases = [
        ScopeDelta::default(),
        ScopeDelta {
            modified: vec!["  ".to_owned()],
            ..ScopeDelta::default()
        },
        ScopeDelta {
            created: vec!["/abs/path.rs".to_owned()],
            ..ScopeDelta::default()
        },
        ScopeDelta {
            created: vec![r"C:\abs\path.rs".to_owned()],
            ..ScopeDelta::default()
        },
        ScopeDelta {
            modified: vec!["../escape.rs".to_owned()],
            ..ScopeDelta::default()
        },
        ScopeDelta {
            modified: vec!["src/../escape.rs".to_owned()],
            ..ScopeDelta::default()
        },
        ScopeDelta {
            modified: vec![r"src\..\escape.rs".to_owned()],
            ..ScopeDelta::default()
        },
        ScopeDelta {
            created: vec!["dup.rs".to_owned()],
            modified: vec!["dup.rs".to_owned()],
            ..ScopeDelta::default()
        },
        ScopeDelta {
            created: vec!["src/lib.rs".to_owned()],
            ..ScopeDelta::default()
        },
    ];

    for bad in &invalid_cases {
        let tx =
            rusqlite::Transaction::new_unchecked(&conn, rusqlite::TransactionBehavior::Immediate)
                .expect("begin tx");
        let err = expand_scope_and_restore_in_tx(
            &tx,
            &clock,
            &ExpandScopeInput {
                project_key: PROJECT_KEY,
                slug,
                local_id: &blocked_card.local_id,
                scope_add: bad,
                reason: "invalid delta",
                session_id: None,
            },
        )
        .expect_err("invalid scope_add must reject");
        assert_eq!(err.code(), "ERR_SCOPE_INVALID");
        tx.rollback().expect("rollback");
    }

    assert_eq!(status_of(&conn, &blocked_card.task_id), "blocked");
    assert_eq!(
        field_of(&conn, &blocked_card.local_id, "scope_json").as_deref(),
        Some(r#"{"modified":["src/lib.rs"]}"#)
    );
    assert_eq!(
        record_count(&conn, &blocked_card.local_id),
        blocked_records_before
    );
}
