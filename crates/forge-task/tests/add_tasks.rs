mod support;

use forge_task::add::{AddTaskInput, BatchAddTaskItem, BatchAddTasksInput};
use forge_task::errors::TaskError;
use support::{open_task_db, task_count, task_record_verbs};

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
    }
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
            tasks: &second,
        },
    )
    .expect_err("unique collision");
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
            tasks: &items,
        },
    )
    .expect_err("fix-prefixed slug");
    assert_eq!(batch_error.code(), "ERR_CONTAINER_SLUG_INVALID");
    assert_eq!(task_count(&conn), 0);
}
