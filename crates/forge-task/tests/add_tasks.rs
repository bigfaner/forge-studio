mod support;

use forge_infra::tiers::Tier;
use forge_task::add::{AddTaskInput, BatchAddTaskItem, BatchAddTasksInput};
use forge_task::audit::AuditActor;
use forge_task::errors::TaskError;
use forge_task::machines::TaskStatus;
use forge_task::repos::TaskRepo;
use forge_task::transition::{TransitionInput, transition_human, transition_via_tool};
use support::{open_task_db, status_of, task_count, task_record_verbs};

fn clock() -> support::FixedClock {
    support::fixed_clock()
}

fn single_input<'a>(slug: &'a str, title: &'a str, depends_on: &'a [&'a str]) -> AddTaskInput<'a> {
    AddTaskInput {
        project_key: "test-project",
        slug,
        title,
        brief: Some("简报正文"),
        acceptance_criteria_json: Some(r#"["判据一"]"#),
        priority: Some("P0"),
        tiers_json: Some(r#"["internal-api"]"#),
        scope_json: None,
        context_json: None,
        depends_on,
        source_task: None,
        block_source: false,
    }
}

fn fix_input<'a>(
    slug: &'a str,
    source_task: Option<&'a str>,
    block_source: bool,
    brief: Option<&'a str>,
    context_json: Option<&'a str>,
    acceptance_criteria_json: Option<&'a str>,
) -> AddTaskInput<'a> {
    AddTaskInput {
        project_key: "test-project",
        slug,
        title: "修复卡",
        brief,
        acceptance_criteria_json,
        priority: None,
        tiers_json: None,
        scope_json: None,
        context_json,
        depends_on: &[],
        source_task,
        block_source,
    }
}

fn fix_card_request<'a>(
    source_task: &'a str,
    block_source: bool,
    brief: &'a str,
    context_json: Option<&'a str>,
    acceptance_criteria_json: Option<&'a str>,
) -> AddTaskInput<'a> {
    fix_input(
        "spec-a",
        Some(source_task),
        block_source,
        Some(brief),
        context_json,
        acceptance_criteria_json,
    )
}

#[cfg(test)]
fn fix_of_of(conn: &rusqlite::Connection, task_id: &str) -> Option<String> {
    conn.query_row(
        "SELECT fix_of_task_id FROM task_tasks WHERE id = ?1",
        rusqlite::params![task_id],
        |row| row.get(0),
    )
    .expect("task row")
}

#[cfg(test)]
fn edge_rows(conn: &rusqlite::Connection) -> Vec<(String, String, String)> {
    conn.prepare("SELECT task_id, prerequisite_id, origin FROM task_edges ORDER BY rowid")
        .expect("prepare edges")
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .expect("query edges")
        .collect::<Result<Vec<_>, _>>()
        .expect("edge rows")
}

#[cfg(test)]
fn verb_rows(
    conn: &rusqlite::Connection,
    task_id: &str,
    verb: &str,
) -> Vec<(String, String, String)> {
    conn.prepare(
        "SELECT from_status, to_status, actor FROM task_records \
         WHERE task_id = ?1 AND verb = ?2 ORDER BY created_at, id",
    )
    .expect("prepare records")
    .query_map(rusqlite::params![task_id, verb], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?.unwrap_or_default(),
            row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            row.get(2)?,
        ))
    })
    .expect("query records")
    .collect::<Result<Vec<_>, _>>()
    .expect("record rows")
}

#[cfg(test)]
fn ac_json_of(conn: &rusqlite::Connection, task_id: &str) -> Option<String> {
    conn.query_row(
        "SELECT ac_json FROM task_tasks WHERE id = ?1",
        rusqlite::params![task_id],
        |row| row.get(0),
    )
    .expect("task row")
}

fn batch_item<'a>(
    local_id: &'a str,
    title: &'a str,
    depends_on: &'a [&'a str],
    before: &'a [&'a str],
) -> BatchAddTaskItem<'a> {
    BatchAddTaskItem {
        local_id,
        title,
        brief: None,
        acceptance_criteria_json: Some(r#"["判据一"]"#),
        priority: None,
        tiers_json: Some(r#"["internal-api"]"#),
        scope_json: None,
        context_json: None,
        depends_on,
        before,
    }
}

#[test]
fn single_task_is_created_with_allocated_local_id_and_add_record() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let first = forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "任务一", &[]))
        .expect("first add");
    assert_eq!(first.local_id, "1.1");
    assert_eq!(first.slug, "spec-a");

    let second = forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "任务二", &[]))
        .expect("second add");
    assert_eq!(second.local_id, "1.2");

    let (status, title, brief, ac_json, priority, tiers) = conn
        .query_row(
            "SELECT task_status, title, brief, ac_json, priority, tiers FROM task_tasks \
             WHERE id = ?1",
            rusqlite::params![first.task_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            },
        )
        .expect("task row");
    assert_eq!(status, "pending");
    assert_eq!(title, "任务一");
    assert_eq!(brief.as_deref(), Some("简报正文"));
    assert_eq!(ac_json.as_deref(), Some(r#"["判据一"]"#));
    assert_eq!(priority.as_deref(), Some("P0"));
    assert_eq!(tiers.as_deref(), Some(r#"["internal-api"]"#));

    assert_eq!(
        task_record_verbs(&conn, &first.task_id),
        vec![("add".to_owned(), "plugin-tool".to_owned())]
    );
}

#[test]
fn single_task_resolves_container_dependency_into_manual_edge() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let first = forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "前置", &[]))
        .expect("first add");
    let second = forge_task::add::add_task(
        &conn,
        &clock(),
        &single_input("spec-a", "后继", &[first.local_id.as_str()]),
    )
    .expect("second add");

    let (task_id, prerequisite_id, origin): (String, String, String) = conn
        .query_row(
            "SELECT task_id, prerequisite_id, origin FROM task_edges",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("edge row");
    assert_eq!(task_id, second.task_id);
    assert_eq!(prerequisite_id, first.task_id);
    assert_eq!(origin, "manual");
}

#[test]
fn single_task_rejects_dangling_dependency() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let error =
        forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "后继", &["9.9"]))
            .expect_err("dangling dependency");
    assert_eq!(error.code(), "ERR_TASK_NOT_FOUND");
    assert_eq!(task_count(&conn), 0);
}

#[test]
fn batch_tasks_are_created_in_one_transaction_with_edges_last() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [
        batch_item("1.1", "任务一", &[], &[]),
        batch_item("1.2", "任务二", &["1.1"], &[]),
        batch_item("1.3", "任务三", &[], &["1.1"]),
    ];
    let results = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect("batch add");
    assert_eq!(results.len(), 3);
    assert!(results.iter().all(|r| r.slug == "spec-a"));

    assert_eq!(task_count(&conn), 3);
    let edges: Vec<(String, String)> = conn
        .prepare("SELECT task_id, prerequisite_id FROM task_edges ORDER BY task_id")
        .expect("prepare")
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("query")
        .collect::<Result<Vec<_>, _>>()
        .expect("edges");
    assert_eq!(edges.len(), 2);

    for result in &results {
        assert_eq!(
            task_record_verbs(&conn, &result.task_id),
            vec![("add".to_owned(), "plugin-tool".to_owned())]
        );
    }
}

#[test]
fn batch_with_one_invalid_item_is_rejected_whole_and_writes_nothing() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [
        batch_item("1.1", "任务一", &[], &[]),
        batch_item("1.1", "任务二", &[], &[]),
    ];
    let error = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect_err("duplicate local id");

    let TaskError::BatchInvalid {
        project_key,
        slug,
        errors,
    } = &error
    else {
        panic!("expected BatchInvalid, got {error:?}");
    };
    assert_eq!(project_key, "test-project");
    assert_eq!(slug, "spec-a");
    assert_eq!(error.code(), "ERR_BATCH_INVALID");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].index, 1);
    assert_eq!(errors[0].field, "localId");
    assert_eq!(errors[0].code, "ERR_DUP_LOCAL_ID");

    assert_eq!(task_count(&conn), 0);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM task_edges", [], |row| row
            .get::<_, i64>(0))
            .expect("edge count"),
        0
    );
}

#[test]
fn batch_local_id_collision_with_existing_row_rolls_back_whole_batch() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let first = [batch_item("1.1", "任务一", &[], &[])];
    forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: None,
            tasks: &first,
        },
    )
    .expect("seed batch");

    let second = [
        batch_item("1.2", "任务二", &[], &[]),
        batch_item("1.1", "冲突", &[], &[]),
    ];
    let error = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: None,
            tasks: &second,
        },
    )
    .expect_err("unique collision");
    assert_eq!(error.code(), "ERR_TASK_EXISTS");
    assert_eq!(task_count(&conn), 1);
}

#[test]
fn insert_task_precheck_returns_task_exists_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());
    let repo = TaskRepo::new(&conn);
    let now = "2026-01-01T00:00:00.000Z";

    repo.insert_task(
        "test-project",
        &forge_task::repos::NewTask {
            slug: "spec-a",
            local_id: "1.1",
            title: "种子任务",
            brief: None,
            ac_json: None,
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            fix_of_task_id: None,
        },
        now,
    )
    .expect("seed task");

    let error = repo
        .insert_task(
            "test-project",
            &forge_task::repos::NewTask {
                slug: "spec-a",
                local_id: "1.1",
                title: "冲突任务",
                brief: None,
                ac_json: None,
                priority: None,
                tiers_json: None,
                scope_json: None,
                context_json: None,
                fix_of_task_id: None,
            },
            now,
        )
        .expect_err("duplicate local_id");
    let TaskError::TaskExists {
        project_key,
        slug,
        local_id,
    } = &error
    else {
        panic!("expected TaskExists, got {error:?}");
    };
    assert_eq!(project_key, "test-project");
    assert_eq!(slug, "spec-a");
    assert_eq!(local_id, "1.1");
    assert_eq!(error.code(), "ERR_TASK_EXISTS");
    assert_eq!(task_count(&conn), 1);
}

fn assert_batch_rejected_zero_rows(
    conn: &rusqlite::Connection,
    items: &[BatchAddTaskItem<'_>],
) -> Option<TaskError> {
    match forge_task::add::batch_add_tasks(
        conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: None,
            tasks: items,
        },
    ) {
        Ok(results) => {
            assert!(
                results.is_empty(),
                "batch must be rejected, got {results:?}"
            );
            None
        }
        Err(error) => {
            assert_eq!(error.code(), "ERR_BATCH_INVALID");
            assert_eq!(task_count(conn), 0);
            let edge_count = conn
                .query_row("SELECT COUNT(*) FROM task_edges", [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap_or_default();
            assert_eq!(edge_count, 0);
            Some(error)
        }
    }
}

fn batch_item_with_scope<'a>(local_id: &'a str, scope_json: &'a str) -> BatchAddTaskItem<'a> {
    BatchAddTaskItem {
        scope_json: Some(scope_json),
        ..batch_item(local_id, "任务", &[], &[])
    }
}

fn batch_item_with_context<'a>(local_id: &'a str, context_json: &'a str) -> BatchAddTaskItem<'a> {
    BatchAddTaskItem {
        context_json: Some(context_json),
        ..batch_item(local_id, "任务", &[], &[])
    }
}

fn single_batch_error_fields(error: &TaskError) -> Option<(usize, &'static str, &'static str)> {
    let TaskError::BatchInvalid { errors, .. } = error else {
        return None;
    };
    assert_eq!(
        errors.len(),
        1,
        "expected exactly one item error: {errors:?}"
    );
    Some((errors[0].index, errors[0].field, errors[0].code))
}

#[test]
fn batch_scope_with_valid_three_keys_passes() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [
        batch_item_with_scope(
            "1.1",
            r#"{"created":["a/b.rs"],"modified":[],"removed":[]}"#,
        ),
        batch_item_with_scope("1.2", r#"{"modified":["c/d.rs"]}"#),
    ];
    let results = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect("valid scope");
    assert_eq!(results.len(), 2);
    assert_eq!(task_count(&conn), 2);
}

#[test]
fn batch_scope_unknown_key_is_rejected_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [batch_item_with_scope(
        "1.1",
        r#"{"created":[],"touched":["x.rs"]}"#,
    )];
    let error = assert_batch_rejected_zero_rows(&conn, &items).expect("batch must be rejected");
    let (index, field, code) = single_batch_error_fields(&error).expect("BatchInvalid");
    assert_eq!(index, 0);
    assert_eq!(field, "scope");
    assert_eq!(code, "ERR_SCOPE_UNKNOWN_KEY");
}

#[test]
fn batch_scope_absolute_path_is_rejected_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let absolute_paths = [
        r#"{"created":["/etc/passwd"]}"#,
        r#"{"created":["Z:\\project\\x.rs"]}"#,
        r#"{"created":["Z:/project/x.rs"]}"#,
    ];
    for (index, scope_json) in absolute_paths.iter().enumerate() {
        let items = [batch_item_with_scope("1.1", scope_json)];
        let error = assert_batch_rejected_zero_rows(&conn, &items).expect("batch must be rejected");
        let (item_index, field, code) = single_batch_error_fields(&error).expect("BatchInvalid");
        assert_eq!(item_index, 0, "case {index}");
        assert_eq!(field, "scope");
        assert_eq!(code, "ERR_SCOPE_ABSOLUTE_PATH", "case {index}");
    }
}

#[test]
fn batch_scope_same_path_across_arrays_is_rejected_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [batch_item_with_scope(
        "1.1",
        r#"{"created":["a.rs"],"removed":["a.rs"]}"#,
    )];
    let error = assert_batch_rejected_zero_rows(&conn, &items).expect("batch must be rejected");
    let (index, field, code) = single_batch_error_fields(&error).expect("BatchInvalid");
    assert_eq!(index, 0);
    assert_eq!(field, "scope");
    assert_eq!(code, "ERR_SCOPE_CROSS_ARRAY_DUP");
}

#[test]
fn batch_scope_malformed_shape_is_rejected_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let malformed = [
        r#"["created.rs"]"#,
        r#"{"created":"a.rs"}"#,
        r#"{"created":[1]}"#,
        r#"{"created":[""]}"#,
    ];
    for (index, scope_json) in malformed.iter().enumerate() {
        let items = [batch_item_with_scope("1.1", scope_json)];
        let error = assert_batch_rejected_zero_rows(&conn, &items).expect("batch must be rejected");
        let (item_index, field, code) = single_batch_error_fields(&error).expect("BatchInvalid");
        assert_eq!(item_index, 0, "case {index}");
        assert_eq!(field, "scope");
        assert_eq!(code, "ERR_SCOPE_INVALID", "case {index}");
    }
}

#[test]
fn batch_context_with_unique_keys_passes() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [batch_item_with_context(
        "1.1",
        r#"["DISCIPLINE=dsh","FLAGS=P1"]"#,
    )];
    let results = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect("valid context");
    assert_eq!(results.len(), 1);
    assert_eq!(task_count(&conn), 1);
}

#[test]
fn batch_context_duplicate_key_is_rejected_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [batch_item_with_context("1.1", r#"["FLAGS=P1","FLAGS=P2"]"#)];
    let error = assert_batch_rejected_zero_rows(&conn, &items).expect("batch must be rejected");
    let (index, field, code) = single_batch_error_fields(&error).expect("BatchInvalid");
    assert_eq!(index, 0);
    assert_eq!(field, "context");
    assert_eq!(code, "ERR_CONTEXT_INVALID");
}

#[test]
fn batch_context_malformed_entry_is_rejected_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let malformed = [r#"["FLAGS"]"#, r#"["=VALUE"]"#, r#""FLAGS=P1""#, r"[1]"];
    for (index, context_json) in malformed.iter().enumerate() {
        let items = [batch_item_with_context("1.1", context_json)];
        let error = assert_batch_rejected_zero_rows(&conn, &items).expect("batch must be rejected");
        let (item_index, field, code) = single_batch_error_fields(&error).expect("BatchInvalid");
        assert_eq!(item_index, 0, "case {index}");
        assert_eq!(field, "context");
        assert_eq!(code, "ERR_CONTEXT_INVALID", "case {index}");
    }
}

#[test]
fn batch_scope_and_context_errors_collect_across_items_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [
        batch_item_with_scope("1.1", r#"{"extra":["x.rs"]}"#),
        batch_item_with_context("1.2", r#"["A=1","A=2"]"#),
    ];
    let error = assert_batch_rejected_zero_rows(&conn, &items).expect("batch must be rejected");
    let TaskError::BatchInvalid { errors, .. } = &error else {
        panic!("expected BatchInvalid, got {error:?}");
    };
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].index, 0);
    assert_eq!(errors[0].code, "ERR_SCOPE_UNKNOWN_KEY");
    assert_eq!(errors[1].index, 1);
    assert_eq!(errors[1].code, "ERR_CONTEXT_INVALID");
}

#[test]
fn container_slug_with_bare_fix_prefix_is_rejected() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let single_error =
        forge_task::add::add_task(&conn, &clock(), &single_input("fix-1", "任务", &[]))
            .expect_err("fix-prefixed slug");
    assert_eq!(single_error.code(), "ERR_CONTAINER_SLUG_INVALID");

    let items = [batch_item("1.1", "任务", &[], &[])];
    let batch_error = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "fix-1",
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect_err("fix-prefixed slug");
    assert_eq!(batch_error.code(), "ERR_CONTAINER_SLUG_INVALID");
    assert_eq!(task_count(&conn), 0);
}

#[test]
fn fix_card_with_block_source_blocks_source_and_hangs_fix_chain_edge() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let source = forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "源任务", &[]))
        .expect("seed source");

    let fix = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", true, "修复请求", None, Some(r#"["判据一"]"#)),
    )
    .expect("fix card");
    assert_eq!(fix.local_id, "fix-1");
    assert!(!fix.reused);
    assert_eq!(
        fix_of_of(&conn, &fix.task_id).as_deref(),
        Some(source.task_id.as_str())
    );

    assert_eq!(status_of(&conn, &source.task_id), "blocked");
    let edges = edge_rows(&conn);
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].0, source.task_id);
    assert_eq!(edges[0].1, fix.task_id);
    assert_eq!(edges[0].2, "fix-chain");

    let auto_blocks = verb_rows(&conn, &source.task_id, "auto-block");
    assert_eq!(auto_blocks.len(), 1);
    assert_eq!(auto_blocks[0].0, "pending");
    assert_eq!(auto_blocks[0].1, "blocked");
    assert_eq!(auto_blocks[0].2, "core");
    assert_eq!(
        task_record_verbs(&conn, &fix.task_id),
        vec![("add".to_owned(), "plugin-tool".to_owned())]
    );
}

#[test]
fn fix_card_without_block_source_takes_disc_path_and_leaves_source_untouched() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let source = forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "源任务", &[]))
        .expect("seed source");

    let disc = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", false, "商议请求", None, Some(r#"["判据一"]"#)),
    )
    .expect("disc card");
    assert_eq!(disc.local_id, "disc-1");
    assert_eq!(
        fix_of_of(&conn, &disc.task_id).as_deref(),
        Some(source.task_id.as_str())
    );
    assert_eq!(status_of(&conn, &source.task_id), "pending");
    assert_eq!(edge_rows(&conn), Vec::new());
    assert_eq!(verb_rows(&conn, &source.task_id, "auto-block"), Vec::new());
}

#[test]
fn same_source_brief_and_context_reuses_active_fix_card() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let source = forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "源任务", &[]))
        .expect("seed source");
    let first = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request(
            "1.1",
            true,
            "修复请求",
            Some(r#"["FLAGS=P1","DISCIPLINE=dsh"]"#),
            Some(r#"["判据一"]"#),
        ),
    )
    .expect("first fix card");
    let records_before = task_record_verbs(&conn, &first.task_id);

    let second = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request(
            "1.1",
            true,
            "修复请求",
            Some(r#"["DISCIPLINE=dsh","FLAGS=P1"]"#),
            Some(r#"["判据一"]"#),
        ),
    )
    .expect("duplicate request reuses");
    assert!(second.reused);
    assert!(!second.ac_backfilled);
    assert_eq!(second.task_id, first.task_id);
    assert_eq!(second.local_id, "fix-1");
    assert_eq!(task_count(&conn), 2);
    assert_eq!(
        task_record_verbs(&conn, &first.task_id),
        records_before,
        "reuse must not append records"
    );
    assert_eq!(edge_rows(&conn).len(), 1, "reuse must not duplicate edges");
    let _ = source;
}

#[test]
fn reuse_backfills_acceptance_criteria_when_existing_card_ac_is_empty() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "源任务", &[]))
        .expect("seed source");
    let first = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", true, "修复请求", None, None),
    )
    .expect("fix card without ac");
    assert!(ac_json_of(&conn, &first.task_id).is_none());

    let second = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", true, "修复请求", None, Some(r#"["判据一"]"#)),
    )
    .expect("request with ac reuses and backfills");
    assert!(second.reused);
    assert!(second.ac_backfilled);
    assert_eq!(
        ac_json_of(&conn, &first.task_id).as_deref(),
        Some(r#"["判据一"]"#)
    );
    let updates = verb_rows(&conn, &first.task_id, "update-ac");
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].2, "core");
}

#[test]
fn reuse_skips_backfill_when_existing_card_ac_is_already_valid() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "源任务", &[]))
        .expect("seed source");
    let first = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", true, "修复请求", None, Some(r#"["判据一"]"#)),
    )
    .expect("fix card with ac");

    let second = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", true, "修复请求", None, Some(r#"["判据二"]"#)),
    )
    .expect("reuse without backfill");
    assert!(second.reused);
    assert!(!second.ac_backfilled);
    assert_eq!(
        ac_json_of(&conn, &first.task_id).as_deref(),
        Some(r#"["判据一"]"#)
    );
    assert_eq!(verb_rows(&conn, &first.task_id, "update-ac"), Vec::new());
}

#[test]
fn differing_brief_creates_a_new_fix_card() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "源任务", &[]))
        .expect("seed source");
    let first = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", true, "修复请求甲", None, Some(r#"["判据一"]"#)),
    )
    .expect("first fix card");
    let second = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", true, "修复请求乙", None, Some(r#"["判据一"]"#)),
    )
    .expect("different brief builds a new card");
    assert!(!second.reused);
    assert_eq!(second.local_id, "fix-2");
    assert_ne!(second.task_id, first.task_id);
    assert_eq!(task_count(&conn), 3);
}

#[test]
fn blocked_source_requires_block_source_flag() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "源任务", &[]))
        .expect("seed source");
    forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", true, "修复请求", None, Some(r#"["判据一"]"#)),
    )
    .expect("first fix card blocks source");

    let error = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", false, "商议请求", None, Some(r#"["判据一"]"#)),
    )
    .expect_err("blocked source without block_source");
    assert!(matches!(error, TaskError::ToolArgsInvalid { .. }));
    assert_eq!(task_count(&conn), 2);
}

#[test]
fn block_source_on_terminal_source_is_rejected() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let source = forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "源任务", &[]))
        .expect("seed source");
    transition_via_tool(
        &conn,
        &clock(),
        &TransitionInput {
            project_key: "test-project",
            task_id: &source.task_id,
            to_status: TaskStatus::Skipped,
            reason: "工具面跳过",
        },
    )
    .expect("skip source");

    let error = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", true, "修复请求", None, Some(r#"["判据一"]"#)),
    )
    .expect_err("terminal source with block_source");
    assert!(matches!(error, TaskError::ToolArgsInvalid { .. }));
    assert_eq!(task_count(&conn), 1);
}

#[test]
fn block_source_on_in_progress_source_is_rejected() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let source = forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "源任务", &[]))
        .expect("seed source");
    transition_human(
        &conn,
        &clock(),
        &TransitionInput {
            project_key: "test-project",
            task_id: &source.task_id,
            to_status: TaskStatus::InProgress,
            reason: "人工切入执行",
        },
        AuditActor::Ui,
    )
    .expect("move source in progress");

    let error = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", true, "修复请求", None, Some(r#"["判据一"]"#)),
    )
    .expect_err("in-progress source with block_source");
    assert!(matches!(error, TaskError::ToolArgsInvalid { .. }));
    assert_eq!(task_count(&conn), 1);
}

#[test]
fn block_source_without_source_task_is_rejected() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let error = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_input(
            "spec-a",
            None,
            true,
            Some("修复请求"),
            None,
            Some(r#"["判据一"]"#),
        ),
    )
    .expect_err("block_source without source_task");
    assert!(matches!(error, TaskError::ToolArgsInvalid { .. }));
    assert_eq!(task_count(&conn), 0);
}

#[test]
fn fix_chain_depth_walks_fix_of_column() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let source = forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "源任务", &[]))
        .expect("seed source");
    let fix1 = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", true, "修复请求甲", None, Some(r#"["判据一"]"#)),
    )
    .expect("fix-1");
    let fix2 = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("fix-1", true, "修复请求乙", None, Some(r#"["判据一"]"#)),
    )
    .expect("fix-2 of fix-1");
    assert_eq!(fix2.local_id, "fix-2");

    let repo = TaskRepo::new(&conn);
    assert_eq!(
        forge_task::add::fix_chain_depth(&repo, &source.task_id).expect("depth"),
        1
    );
    assert_eq!(
        forge_task::add::fix_chain_depth(&repo, &fix1.task_id).expect("depth"),
        2
    );
    assert_eq!(
        forge_task::add::fix_chain_depth(&repo, &fix2.task_id).expect("depth"),
        3
    );
}

#[cfg(test)]
fn cycle_path_of(error: &TaskError) -> Vec<String> {
    let TaskError::CycleDetected { path, .. } = error else {
        panic!("expected CycleDetected, got {error:?}");
    };
    path.clone()
}

#[cfg(test)]
fn chain_of_three(conn: &rusqlite::Connection) -> Vec<String> {
    let a = forge_task::add::add_task(conn, &clock(), &single_input("spec-a", "1.1", &[]))
        .expect("seed 1.1");
    let b = forge_task::add::add_task(
        conn,
        &clock(),
        &single_input("spec-a", "1.2", &[a.local_id.as_str()]),
    )
    .expect("seed 1.2");
    let c = forge_task::add::add_task(
        conn,
        &clock(),
        &single_input("spec-a", "1.3", &[b.local_id.as_str()]),
    )
    .expect("seed 1.3");
    vec![a.task_id, b.task_id, c.task_id]
}

#[test]
fn fix_card_dependency_closing_cycle_reports_full_path_and_writes_nothing() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());
    let seeded = chain_of_three(&conn);

    let input = AddTaskInput {
        depends_on: &["1.3"],
        ..fix_card_request("1.1", true, "修复请求", None, Some(r#"["判据一"]"#))
    };
    let error = forge_task::add::add_task(&conn, &clock(), &input).expect_err("cycle");
    assert_eq!(error.code(), "ERR_CYCLE_DETECTED");
    assert_eq!(
        cycle_path_of(&error),
        vec![
            "spec-a/1.1",
            "spec-a/fix-1",
            "spec-a/1.3",
            "spec-a/1.2",
            "spec-a/1.1"
        ]
    );
    assert_eq!(task_count(&conn), 3);
    assert_eq!(edge_rows(&conn).len(), 2);
    let _ = seeded;
}

#[test]
fn fix_card_dependency_equal_to_source_reports_two_step_cycle() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "源任务", &[]))
        .expect("seed 1.1");

    let input = AddTaskInput {
        depends_on: &["1.1"],
        ..fix_card_request("1.1", true, "修复请求", None, Some(r#"["判据一"]"#))
    };
    let error = forge_task::add::add_task(&conn, &clock(), &input).expect_err("two-step cycle");
    assert_eq!(
        cycle_path_of(&error),
        vec!["spec-a/1.1", "spec-a/fix-1", "spec-a/1.1"]
    );
    assert_eq!(task_count(&conn), 1);
    assert_eq!(edge_rows(&conn), Vec::new());
}

#[test]
fn fix_card_without_depends_on_keeps_structural_acyclicity() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());
    chain_of_three(&conn);

    let fix = forge_task::add::add_task(
        &conn,
        &clock(),
        &fix_card_request("1.1", true, "修复请求", None, Some(r#"["判据一"]"#)),
    )
    .expect("fix card without deps");
    assert_eq!(fix.local_id, "fix-1");
    assert_eq!(task_count(&conn), 4);
}

fn batch_field_error_of(error: &TaskError, field: &str) -> Option<&'static str> {
    let TaskError::BatchInvalid { errors, .. } = error else {
        return None;
    };
    assert_eq!(
        errors.len(),
        1,
        "expected one error for {field}: {errors:?}"
    );
    assert_eq!(errors[0].field, field);
    Some(errors[0].code)
}

fn batch_item_with_ac<'a>(local_id: &'a str, ac_json: Option<&'a str>) -> BatchAddTaskItem<'a> {
    BatchAddTaskItem {
        acceptance_criteria_json: ac_json,
        ..batch_item(local_id, "任务", &[], &[])
    }
}

fn batch_item_with_tiers<'a>(
    local_id: &'a str,
    tiers_json: Option<&'a str>,
) -> BatchAddTaskItem<'a> {
    BatchAddTaskItem {
        tiers_json,
        ..batch_item(local_id, "任务", &[], &[])
    }
}

fn batch_item_with_title<'a>(local_id: &'a str, title: &'a str) -> BatchAddTaskItem<'a> {
    BatchAddTaskItem {
        title,
        ..batch_item(local_id, "任务", &[], &[])
    }
}

#[cfg(test)]
fn assert_batch_item_rejected(
    conn: &rusqlite::Connection,
    items: &[BatchAddTaskItem<'_>],
    field: &str,
    expected_code: &str,
) {
    let Some(error) = assert_batch_rejected_zero_rows(conn, items) else {
        panic!("batch must be rejected with {field}={expected_code}");
    };
    assert_eq!(
        batch_field_error_of(&error, field),
        Some(expected_code),
        "unexpected error: {error:?}"
    );
}

#[test]
fn batch_blank_title_is_rejected_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [batch_item_with_title("1.1", "   ")];
    assert_batch_item_rejected(&conn, &items, "title", "ERR_TITLE_REQUIRED");
}

#[test]
fn batch_missing_or_blank_acceptance_criteria_is_rejected_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let cases = [
        None,
        Some("[]"),
        Some(r#"["  ","判据一"]"#),
        Some("not-json"),
    ];
    for (index, ac_json) in cases.into_iter().enumerate() {
        let items = [batch_item_with_ac("1.1", ac_json)];
        assert_batch_item_rejected(&conn, &items, "ac", "ERR_AC_INVALID");
        let _ = index;
    }
}

#[test]
fn batch_missing_empty_or_unknown_tiers_are_rejected_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let cases = [None, Some("[]"), Some(r#"["no-such-tier"]"#), Some("[1]")];
    for (case_index, tiers_json) in cases.into_iter().enumerate() {
        let items = [batch_item_with_tiers("1.1", tiers_json)];
        match forge_task::add::batch_add_tasks(
            &conn,
            &clock(),
            &BatchAddTasksInput {
                project_key: "test-project",
                slug: "spec-a",
                spec_tiers: None,
                tasks: &items,
            },
        ) {
            Err(error) => {
                assert_eq!(error.code(), "ERR_BATCH_INVALID");
                let code = batch_field_error_of(&error, "tiers");
                assert_eq!(
                    code,
                    Some("ERR_TIERS_INVALID"),
                    "case {case_index} {tiers_json:?}: {error:?}"
                );
                assert_eq!(task_count(&conn), 0, "case {case_index}");
            }
            Ok(results) => {
                panic!("case {case_index} {tiers_json:?} must be rejected, got {results:?}")
            }
        }
    }
}

#[test]
fn batch_tiers_within_six_tier_vocabulary_pass() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [batch_item_with_tiers("1.1", Some(r#"["ui","function"]"#))];
    let results = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect("valid tiers");
    assert_eq!(results.len(), 1);
    assert_eq!(task_count(&conn), 1);
}

#[test]
fn batch_tiers_outside_spec_tiers_are_rejected_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let spec = [Tier::InternalApi, Tier::Function];
    let items = [batch_item_with_tiers("1.1", Some(r#"["ui","function"]"#))];
    let error = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: Some(&spec),
            tasks: &items,
        },
    )
    .expect_err("tiers outside spec tiers");
    assert_eq!(
        batch_field_error_of(&error, "tiers"),
        Some("ERR_TIERS_NOT_IN_SPEC")
    );
    assert_eq!(task_count(&conn), 0);

    let subset = [batch_item_with_tiers("1.1", Some(r#"["function"]"#))];
    let results = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: Some(&spec),
            tasks: &subset,
        },
    )
    .expect("tiers within spec tiers");
    assert_eq!(results.len(), 1);
}

#[test]
fn batch_dangling_dependency_is_rejected_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [
        batch_item("1.1", "任务一", &[], &[]),
        batch_item("1.2", "任务二", &["9.9"], &[]),
    ];
    let error = assert_batch_rejected_zero_rows(&conn, &items).expect("dangling dependency");
    let TaskError::BatchInvalid { errors, .. } = &error else {
        panic!("expected BatchInvalid, got {error:?}");
    };
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].index, 1);
    assert_eq!(errors[0].field, "dependsOn");
    assert_eq!(errors[0].code, "ERR_TASK_NOT_FOUND");
    assert_eq!(task_count(&conn), 0);
}

#[test]
fn batch_dangling_before_successor_is_rejected_with_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [batch_item("1.1", "任务一", &[], &["9.9"])];
    let error = assert_batch_rejected_zero_rows(&conn, &items).expect("dangling successor");
    let TaskError::BatchInvalid { errors, .. } = &error else {
        panic!("expected BatchInvalid, got {error:?}");
    };
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].index, 0);
    assert_eq!(errors[0].field, "before");
    assert_eq!(errors[0].code, "ERR_TASK_NOT_FOUND");
}

#[test]
fn batch_dependency_hitting_existing_container_task_resolves() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "既有任务", &[]))
        .expect("seed existing");

    let items = [batch_item("2.1", "新任务", &["1.1"], &[])];
    let results = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect("existing dependency resolves");
    assert_eq!(results.len(), 1);
    assert_eq!(task_count(&conn), 2);
    let edges = edge_rows(&conn);
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].2, "manual");
}

#[test]
fn batch_intra_batch_cycle_is_rejected_with_full_path_and_zero_rows() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [
        batch_item("1.1", "任务一", &["1.2"], &[]),
        batch_item("1.2", "任务二", &["1.1"], &[]),
    ];
    let error = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect_err("intra-batch cycle");
    assert_eq!(error.code(), "ERR_CYCLE_DETECTED");
    assert_eq!(
        cycle_path_of(&error),
        vec!["spec-a/1.1", "spec-a/1.2", "spec-a/1.1"]
    );
    assert_eq!(task_count(&conn), 0);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM task_edges", [], |row| row
            .get::<_, i64>(0))
            .expect("edge count"),
        0
    );
}

#[test]
fn batch_cycle_through_existing_edges_is_rejected_with_full_path() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let first = forge_task::add::add_task(&conn, &clock(), &single_input("spec-a", "1.1", &[]))
        .expect("seed 1.1");
    forge_task::add::add_task(
        &conn,
        &clock(),
        &single_input("spec-a", "1.2", &[first.local_id.as_str()]),
    )
    .expect("seed 1.2 waits 1.1");

    let items = [batch_item("1.3", "任务三", &["1.2"], &["1.1"])];
    let error = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect_err("cycle through existing edges");
    assert_eq!(error.code(), "ERR_CYCLE_DETECTED");
    assert_eq!(
        cycle_path_of(&error),
        vec!["spec-a/1.1", "spec-a/1.3", "spec-a/1.2", "spec-a/1.1"]
    );
    assert_eq!(task_count(&conn), 2);
    assert_eq!(edge_rows(&conn).len(), 1);
}

#[test]
fn batch_acyclic_mixed_refs_pass() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let items = [
        batch_item("1.1", "任务一", &[], &[]),
        batch_item("1.2", "任务二", &["1.1"], &[]),
        batch_item("1.3", "任务三", &[], &["1.2"]),
    ];
    let results = forge_task::add::batch_add_tasks(
        &conn,
        &clock(),
        &BatchAddTasksInput {
            project_key: "test-project",
            slug: "spec-a",
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect("acyclic batch");
    assert_eq!(results.len(), 3);
    assert_eq!(task_count(&conn), 3);
}

#[test]
fn primary_key_conflict_surfaces_as_internal_db_error_not_task_exists() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());
    let repo = TaskRepo::new(&conn);
    let now = "2026-01-01T00:00:00.000Z";

    let task_id = repo
        .insert_task(
            "test-project",
            &forge_task::repos::NewTask {
                slug: "spec-a",
                local_id: "1.1",
                title: "种子任务",
                brief: None,
                ac_json: None,
                priority: None,
                tiers_json: None,
                scope_json: None,
                context_json: None,
                fix_of_task_id: None,
            },
            now,
        )
        .expect("seed task");

    let error = conn
        .execute(
            "INSERT INTO task_tasks (id, slug, local_id, title, task_type, task_status, \
             complexity, project_key, created_at, updated_at) \
             VALUES (?1, 'spec-a', '9.9', '主键冲突', '', 'pending', 'medium', 'test-project', ?2, ?2)",
            rusqlite::params![task_id, now],
        )
        .expect_err("primary key collision");
    let rusqlite::Error::SqliteFailure(ffi_err, _) = &error else {
        panic!("expected SqliteFailure, got {error:?}");
    };
    assert_eq!(
        ffi_err.extended_code.get(),
        rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
    );
    assert!(!TaskError::is_task_exists_constraint(&error));
    let mapped: TaskError = error.into();
    assert_eq!(mapped.code(), "ERR_DB_ERROR");
    assert_eq!(task_count(&conn), 1);
}
