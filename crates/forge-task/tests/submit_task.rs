//! 目标 5（结算主体）internal-api 切片：成功事务两写、受阻形态与只追加结算行。
//!
//! 夹具经 add_tasks / claim 公开写径到达进行中；判据核销快照、提交哈希与证据全文
//! 经公开结算写径核对。并发验证用临时文件库与两个连接。

mod support;

use forge_task::add::{AddTaskInput, add_task};
use forge_task::claim::{ClaimInput, claim};
use forge_task::submit::{
    BlockedInfo, ChangedFiles, EvidenceDebt, RuntimeEvidence, SettlementGates, SubmitInput,
    SubmitResult, submit,
};
use forge_task::update::{UpdateTaskInput, update_task};
use serde_json::Value;
use support::{fixed_clock, open_task_db, status_of};

const PROJECT_KEY: &str = "test-project";
const SLUG: &str = "submit-spec";

#[cfg(test)]
fn add_with_ac(
    conn: &rusqlite::Connection,
    clock: &support::FixedClock,
    ac_json: Option<&str>,
    tiers_json: Option<&str>,
) -> forge_task::add::AddTaskResult {
    add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "结算切片任务",
            brief: Some("切片简报"),
            acceptance_criteria_json: ac_json,
            priority: None,
            tiers_json,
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
fn claimed_with_tiers(
    conn: &mut rusqlite::Connection,
    tiers_json: &str,
) -> forge_task::add::AddTaskResult {
    let clock = fixed_clock();
    let task = add_with_ac(conn, &clock, None, Some(tiers_json));
    claim(conn, &clock, &claim_input(&task.local_id)).expect("claim to in_progress");
    task
}

#[cfg(test)]
fn claim_input(local_id: &str) -> ClaimInput<'_> {
    ClaimInput {
        project_key: PROJECT_KEY,
        slug: SLUG,
        local_id: Some(local_id),
        session_id: "dispatch-session",
        predicate: None,
    }
}

#[cfg(test)]
fn claimed_with_ac(
    conn: &mut rusqlite::Connection,
    ac_json: Option<&str>,
) -> forge_task::add::AddTaskResult {
    let clock = fixed_clock();
    let task = add_with_ac(conn, &clock, ac_json, None);
    claim(conn, &clock, &claim_input(&task.local_id)).expect("claim to in_progress");
    task
}

#[cfg(test)]
fn evidence<'a>(
    artifacts: &'a [&'a str],
    integration: &'a [&'a str],
    unit: &'a [&'a str],
) -> RuntimeEvidence<'a> {
    RuntimeEvidence {
        face: "internal-api",
        artifacts,
        integration,
        unit,
        note: None,
    }
}

#[cfg(test)]
fn success_input<'a>(local_id: &'a str, summary: &'a str) -> SubmitInput<'a> {
    SubmitInput {
        project_key: PROJECT_KEY,
        slug: SLUG,
        local_id,
        result: SubmitResult::Success,
        summary: Some(summary),
        blocked: None,
        ac_results_json: None,
        commit_hash: None,
        files: None,
        file_groups: None,
        gates: None,
        evidence: None,
        evidence_debt: None,
        checkout_root: None,
        session_id: None,
        key_decisions: &[],
        notes: None,
    }
}

#[cfg(test)]
fn blocked_input<'a>(local_id: &'a str, reason: &'a str) -> SubmitInput<'a> {
    SubmitInput {
        project_key: PROJECT_KEY,
        slug: SLUG,
        local_id,
        result: SubmitResult::Blocked,
        summary: None,
        blocked: Some(BlockedInfo {
            reason,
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
        session_id: None,
        key_decisions: &[],
        notes: None,
    }
}

#[cfg(test)]
fn checkout_with(paths: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir checkout");
    for path in paths {
        let abs = dir.path().join(path);
        std::fs::create_dir_all(abs.parent().expect("artifact parent")).expect("mkdir");
        std::fs::write(&abs, b"artifact").expect("write artifact");
    }
    dir
}

#[cfg(test)]
fn debt<'a>(specs: &'a [&'a str]) -> EvidenceDebt<'a> {
    EvidenceDebt {
        suite: "e2e",
        specs,
        note: None,
    }
}

#[cfg(test)]
fn settlement_rows(conn: &rusqlite::Connection, task_id: &str) -> Vec<Value> {
    let mut statement = conn
        .prepare(
            "SELECT id, seq, result, ac_results_json, commit_hash, evidence_json, created_at \
             FROM task_settlements WHERE task_id = ?1 ORDER BY seq",
        )
        .expect("prepare settlements");
    let rows = statement
        .query_map(rusqlite::params![task_id], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, String>(0)?,
                "seq": row.get::<_, i64>(1)?,
                "result": row.get::<_, String>(2)?,
                "ac_results_json": row.get::<_, String>(3)?,
                "commit_hash": row.get::<_, Option<String>>(4)?,
                "evidence_json": row.get::<_, Option<String>>(5)?,
                "created_at": row.get::<_, String>(6)?,
            }))
        })
        .expect("query settlements");
    rows.collect::<Result<Vec<_>, _>>()
        .expect("settlement rows")
}

#[cfg(test)]
fn settlement_count(conn: &rusqlite::Connection, task_id: &str) -> usize {
    settlement_rows(conn, task_id).len()
}

#[test]
fn success_settlement_writes_terminal_status_and_row_together() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, Some(r#"["判据甲","判据乙"]"#));

    let gates = SettlementGates {
        compile: Some(true),
        fmt: Some(true),
        lint: Some(true),
        test: Some(true),
        coverage: Some(0.9),
    };
    let outcome = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            ac_results_json: Some(
                r#"[{"criterion":"判据甲","met":true},{"criterion":"判据乙","met":true}]"#,
            ),
            commit_hash: Some("abc1234"),
            files: Some(&["crates/forge-task/src/submit.rs"]),
            gates: Some(gates),
            session_id: Some("sess-1"),
            ..success_input(&task.local_id, "全部判据达成")
        },
    )
    .expect("submit success");

    assert_eq!(outcome.task_id, task.task_id);
    assert_eq!(status_of(&conn, &task.task_id), "completed");

    let rows = settlement_rows(&conn, &task.task_id);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["seq"], 1);
    assert_eq!(row["result"], "success");
    assert_eq!(row["commit_hash"], "abc1234");
    let ac: Value = serde_json::from_str(row["ac_results_json"].as_str().expect("ac json"))
        .expect("ac snapshot parses");
    assert_eq!(ac.as_array().expect("ac array").len(), 2);
    assert_eq!(ac[0]["criterion"], "判据甲");
    assert_eq!(ac[0]["met"], true);
    let evidence: Value =
        serde_json::from_str(row["evidence_json"].as_str().expect("evidence json"))
            .expect("evidence parses");
    assert_eq!(evidence["summary"], "全部判据达成");
    assert_eq!(evidence["gates"]["compile"], true);
    assert_eq!(evidence["gates"]["test"], true);
    assert_eq!(evidence["gates"]["coverage"], 0.9);
    assert_eq!(
        evidence["files"],
        serde_json::json!(["crates/forge-task/src/submit.rs"])
    );

    support::task_record_verbs(&conn, &task.task_id)
        .iter()
        .find(|(verb, _)| verb == "submit")
        .expect("submit audit row");
}

#[test]
fn settlement_rows_reject_update_and_delete_via_triggers() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, None);
    submit(
        &mut conn,
        &fixed_clock(),
        &success_input(&task.local_id, "完成"),
    )
    .expect("submit success");

    let update = conn.execute(
        "UPDATE task_settlements SET result = 'blocked' WHERE task_id = ?1",
        rusqlite::params![task.task_id],
    );
    let err = update.expect_err("update on task_settlements must be rejected");
    assert!(
        err.to_string().contains("append-only violation"),
        "unexpected error: {err}"
    );

    let delete = conn.execute(
        "DELETE FROM task_settlements WHERE task_id = ?1",
        rusqlite::params![task.task_id],
    );
    let err = delete.expect_err("delete on task_settlements must be rejected");
    assert!(
        err.to_string().contains("append-only violation"),
        "unexpected error: {err}"
    );

    assert_eq!(settlement_count(&conn, &task.task_id), 1);
}

#[test]
fn settlement_seq_increments_within_the_task_chain() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add_with_ac(&conn, &clock, None, None);
    claim(&mut conn, &clock, &claim_input(&task.local_id)).expect("claim");

    submit(
        &mut conn,
        &clock,
        &blocked_input(&task.local_id, "缺依赖证据"),
    )
    .expect("blocked settlement");
    assert_eq!(status_of(&conn, &task.task_id), "blocked");

    // 受阻结算自动建出的修复卡成为源的未满足前置，先经公开写径核销再重领源任务。
    let fix_local_id: String = conn
        .query_row(
            "SELECT local_id FROM task_tasks WHERE fix_of_task_id = ?1",
            rusqlite::params![task.task_id],
            |row| row.get(0),
        )
        .expect("auto-created fix card");
    claim(&mut conn, &clock, &claim_input(&fix_local_id)).expect("claim fix card");
    submit(&mut conn, &clock, &success_input(&fix_local_id, "修复完成")).expect("fix card success");

    claim(&mut conn, &clock, &claim_input(&task.local_id)).expect("re-claim blocked");
    submit(
        &mut conn,
        &clock,
        &success_input(&task.local_id, "补齐后成功"),
    )
    .expect("success settlement");

    let rows = settlement_rows(&conn, &task.task_id);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["seq"], 1);
    assert_eq!(rows[0]["result"], "blocked");
    assert_eq!(rows[1]["seq"], 2);
    assert_eq!(rows[1]["result"], "success");
}

#[test]
fn blocked_settlement_accepts_bug_ledger_params_without_validation_or_persistence() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, None);

    let mut input = blocked_input(&task.local_id, "外部依赖未交付");
    input.blocked = Some(BlockedInfo {
        reason: "外部依赖未交付",
        kind: Some("自由词表不校验"),
        recurrence_of: Some("BUG-999-not-validated"),
    });

    let outcome = submit(&mut conn, &fixed_clock(), &input).expect("blocked settlement");

    assert_eq!(status_of(&conn, &task.task_id), "blocked");
    let rows = settlement_rows(&conn, &outcome.task_id);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["result"], "blocked");
    let evidence: Value =
        serde_json::from_str(rows[0]["evidence_json"].as_str().expect("evidence json"))
            .expect("evidence parses");
    assert_eq!(evidence["reason"], "外部依赖未交付");
    let raw = evidence.to_string();
    assert!(!raw.contains("BUG-999"), "recurrence_of must not persist");
    assert!(!raw.contains("自由词表"), "kind must not persist");
}

#[test]
fn gate_results_are_validated_all_or_none() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, None);

    let partial = |compile: Option<bool>, test: Option<bool>| SettlementGates {
        compile,
        fmt: None,
        lint: None,
        test,
        coverage: None,
    };
    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            gates: Some(partial(Some(true), None)),
            ..success_input(&task.local_id, "门禁不全")
        },
    )
    .expect_err("partial gate booleans must be rejected");
    assert_eq!(error.code(), "ERR_TOOL_ARGS_INVALID");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            gates: Some(SettlementGates {
                compile: None,
                fmt: None,
                lint: None,
                test: None,
                coverage: Some(0.5),
            }),
            ..success_input(&task.local_id, "coverage 孤行")
        },
    )
    .expect_err("coverage without the four booleans must be rejected");
    assert_eq!(error.code(), "ERR_TOOL_ARGS_INVALID");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);

    let outcome = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            gates: Some(SettlementGates {
                compile: Some(false),
                fmt: Some(false),
                lint: Some(false),
                test: Some(false),
                coverage: None,
            }),
            ..success_input(&task.local_id, "四项齐给即放行")
        },
    )
    .expect("full gate booleans pass");
    assert_eq!(status_of(&conn, &outcome.task_id), "completed");
}

#[test]
fn success_requires_summary_and_blocked_requires_reason() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, None);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &success_input(&task.local_id, "   "),
    )
    .expect_err("blank summary must be rejected");
    assert_eq!(error.code(), "ERR_SUMMARY_REQUIRED");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &blocked_input(&task.local_id, "   "),
    )
    .expect_err("blank blocked reason must be rejected");
    assert_eq!(error.code(), "ERR_REASON_REQUIRED");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn rejected_settlement_writes_nothing() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add_with_ac(&conn, &clock, None, None);

    let error = submit(
        &mut conn,
        &clock,
        &success_input(&task.local_id, "未领取就结算"),
    )
    .expect_err("pending task must not settle");

    assert_eq!(error.code(), "ERR_INVALID_TRANSITION");
    assert_eq!(status_of(&conn, &task.task_id), "pending");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn unknown_task_is_rejected_without_writing() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));

    let error = submit(&mut conn, &fixed_clock(), &success_input("99", "不存在"))
        .expect_err("unknown task");

    assert_eq!(error.code(), "ERR_TASK_NOT_FOUND");
    assert_eq!(support::task_count(&conn), 0);
}

#[test]
fn concurrent_settlements_admit_exactly_one_winner() {
    let root = tempfile::tempdir().expect("tempdir");
    let db_path = root.path().join("t.db");
    let mut conn_a = open_task_db(&db_path);
    let mut conn_b = open_task_db(&db_path);
    let task = claimed_with_ac(&mut conn_a, None);

    let results = std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            submit(
                &mut conn_a,
                &fixed_clock(),
                &success_input(&task.local_id, "甲"),
            )
        });
        let second = scope.spawn(|| {
            submit(
                &mut conn_b,
                &fixed_clock(),
                &success_input(&task.local_id, "乙"),
            )
        });
        (
            first.join().expect("thread a"),
            second.join().expect("thread b"),
        )
    });

    let winners = [&results.0, &results.1]
        .into_iter()
        .filter(|result| result.is_ok())
        .count();
    assert_eq!(winners, 1, "exactly one concurrent settlement may win");
    for result in [&results.0, &results.1] {
        if let Err(error) = result {
            assert_eq!(error.code(), "ERR_INVALID_TRANSITION");
        }
    }
    assert_eq!(settlement_count(&conn_a, &task.task_id), 1);
}

#[test]
fn e2e_tiers_without_evidence_or_debt_are_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["ui","public-api"]"#);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &success_input(&task.local_id, "无真机证据"),
    )
    .expect_err("e2e tiers without evidence or debt must be rejected");

    assert_eq!(error.code(), "ERR_RUNTIME_EVIDENCE_REQUIRED");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn evidence_debt_satisfies_e2e_tiers() {
    let root = tempfile::tempdir().expect("tempdir");
    let checkout = tempfile::tempdir().expect("tempdir");
    let spec_rel = ".forge/specs/submit-spec/journey.spec.ts";
    let spec_abs = checkout.path().join(spec_rel);
    std::fs::create_dir_all(spec_abs.parent().expect("spec parent")).expect("mkdir");
    std::fs::write(&spec_abs, b"journey").expect("write journey spec");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["ui"]"#);

    let outcome = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&[spec_rel])),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&task.local_id, "欠账申报")
        },
    )
    .expect("debt covers e2e tier");

    assert_eq!(status_of(&conn, &outcome.task_id), "completed");
    let evidence: Value = serde_json::from_str(
        settlement_rows(&conn, &outcome.task_id)[0]["evidence_json"]
            .as_str()
            .expect("evidence json"),
    )
    .expect("evidence parses");
    assert_eq!(
        evidence["fields"]["evidenceDebt"]["specs"],
        serde_json::json!([spec_rel])
    );
}

#[test]
fn debt_from_task_without_e2e_tier_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let checkout = tempfile::tempdir().expect("tempdir");
    let spec_rel = ".forge/specs/submit-spec/journey.spec.ts";
    let spec_abs = checkout.path().join(spec_rel);
    std::fs::create_dir_all(spec_abs.parent().expect("spec parent")).expect("mkdir");
    std::fs::write(&spec_abs, b"journey").expect("write journey spec");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["internal-api"]"#);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&[spec_rel])),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&task.local_id, "非 e2e 档申报欠账")
        },
    )
    .expect_err("debt from a task without e2e tiers must be rejected");

    assert_eq!(error.code(), "ERR_EVIDENCE_DEBT_NOT_E2E_OBSERVABLE");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn debt_spec_missing_from_checkout_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let checkout = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["ui"]"#);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&[".forge/specs/submit-spec/absent.spec.ts"])),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&task.local_id, "规格文件不在检出")
        },
    )
    .expect_err("debt spec missing from checkout must be rejected");

    assert_eq!(error.code(), "ERR_EVIDENCE_DEBT_SPEC_FILE_INVALID");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn debt_spec_path_without_slug_segment_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let checkout = tempfile::tempdir().expect("tempdir");
    let spec_rel = ".forge/specs/other-spec/journey.spec.ts";
    let spec_abs = checkout.path().join(spec_rel);
    std::fs::create_dir_all(spec_abs.parent().expect("spec parent")).expect("mkdir");
    std::fs::write(&spec_abs, b"journey").expect("write journey spec");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["public-api"]"#);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&[spec_rel])),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&task.local_id, "路径不含 slug 段")
        },
    )
    .expect_err("debt spec path without slug segment must be rejected");

    assert_eq!(error.code(), "ERR_EVIDENCE_DEBT_SPEC_FILE_INVALID");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn debt_spec_that_is_not_a_journey_spec_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let checkout = tempfile::tempdir().expect("tempdir");
    let spec_rel = ".forge/specs/submit-spec/spec.md";
    let spec_abs = checkout.path().join(spec_rel);
    std::fs::create_dir_all(spec_abs.parent().expect("spec parent")).expect("mkdir");
    std::fs::write(&spec_abs, b"spec").expect("write spec");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["ui"]"#);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&[spec_rel])),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&task.local_id, "非旅程规格文件")
        },
    )
    .expect_err("debt spec that is not a journey spec must be rejected");

    assert_eq!(error.code(), "ERR_EVIDENCE_DEBT_SPEC_NOT_E2E");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn internal_api_tier_requires_integration_test_path() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["internal-api"]"#);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &success_input(&task.local_id, "无集成测试路径"),
    )
    .expect_err("internal-api tier without integration path must be rejected");
    assert_eq!(error.code(), "ERR_RUNTIME_EVIDENCE_REQUIRED");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);

    let paths = ["crates/forge-task/tests/submit_task.rs"];
    let checkout = checkout_with(&paths);
    let outcome = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence: Some(evidence(&paths, &paths, &[])),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&task.local_id, "集成测试路径齐备")
        },
    )
    .expect("integration path satisfies internal-api tier");
    assert_eq!(status_of(&conn, &outcome.task_id), "completed");
}

#[test]
fn function_tier_requires_unit_test_path() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["function"]"#);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &success_input(&task.local_id, "无单元测试路径"),
    )
    .expect_err("function tier without unit path must be rejected");
    assert_eq!(error.code(), "ERR_RUNTIME_EVIDENCE_REQUIRED");

    let paths = ["crates/forge-task/src/submit.rs"];
    let checkout = checkout_with(&paths);
    let outcome = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence: Some(evidence(&paths, &[], &paths)),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&task.local_id, "单元测试路径齐备")
        },
    )
    .expect("unit path satisfies function tier");
    assert_eq!(status_of(&conn, &outcome.task_id), "completed");
}

#[test]
fn tier_paths_outside_artifacts_are_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["internal-api"]"#);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence: Some(evidence(
                &["crates/forge-task/tests/submit_task.rs"],
                &["crates/forge-task/tests/missing.rs"],
                &[],
            )),
            ..success_input(&task.local_id, "tiers 路径不在产物里")
        },
    )
    .expect_err("tier path outside artifacts must be rejected");

    assert_eq!(error.code(), "ERR_EVIDENCE_TIER_NOT_IN_ARTIFACTS");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn multiple_tiers_are_conjoined() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["internal-api","function"]"#);

    let paths = ["crates/forge-task/tests/submit_task.rs"];
    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence: Some(evidence(&paths, &paths, &[])),
            ..success_input(&task.local_id, "只满足一档")
        },
    )
    .expect_err("unmet sibling tier must reject the settlement");
    assert_eq!(error.code(), "ERR_RUNTIME_EVIDENCE_REQUIRED");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn blocked_settlement_skips_the_tier_gate() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["ui"]"#);

    let outcome = submit(
        &mut conn,
        &fixed_clock(),
        &blocked_input(&task.local_id, "真机环境不可用"),
    )
    .expect("blocked settlement runs no tier gate");

    assert_eq!(status_of(&conn, &outcome.task_id), "blocked");
}

#[test]
fn files_without_commit_hash_are_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, None);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            files: Some(&["crates/forge-task/src/submit.rs"]),
            ..success_input(&task.local_id, "有 files 无提交哈希")
        },
    )
    .expect_err("files without commit hash must be rejected");
    assert_eq!(error.code(), "ERR_DELIVERY_COMMIT_REQUIRED");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            files: Some(&["crates/forge-task/src/submit.rs"]),
            ..blocked_input(&task.local_id, "受阻也带了 files")
        },
    )
    .expect_err("blocked settlement with files without commit hash must be rejected");
    assert_eq!(error.code(), "ERR_DELIVERY_COMMIT_REQUIRED");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn evidence_artifacts_missing_from_disk_are_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let checkout = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, None);

    let artifacts = ["e2e/artifacts/shot.png"];
    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence: Some(evidence(&artifacts, &[], &[])),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&task.local_id, "产物不在盘上")
        },
    )
    .expect_err("artifact missing from disk must be rejected");
    assert_eq!(error.code(), "ERR_EVIDENCE_ARTIFACT_MISSING");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn evidence_artifacts_require_a_checkout_root() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, None);

    let artifacts = ["e2e/artifacts/shot.png"];
    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence: Some(evidence(&artifacts, &[], &[])),
            ..success_input(&task.local_id, "无检出根")
        },
    )
    .expect_err("artifacts without a checkout root must be rejected");
    assert_eq!(error.code(), "ERR_EVIDENCE_CHECKOUT_ROOT_UNAVAILABLE");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn evidence_artifacts_present_on_disk_pass() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, None);

    let artifacts = ["e2e/artifacts/shot.png"];
    let checkout = checkout_with(&artifacts);
    let outcome = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence: Some(evidence(&artifacts, &[], &[])),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&task.local_id, "产物在盘上")
        },
    )
    .expect("existing artifact passes");
    assert_eq!(status_of(&conn, &outcome.task_id), "completed");
}

#[test]
fn files_top_list_must_equal_group_union_minus_removals() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, None);

    let groups = ChangedFiles {
        created: &["crates/forge-task/src/submit.rs"],
        modified: &[],
        removed: &[],
    };
    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            commit_hash: Some("abc1234"),
            files: Some(&[
                "crates/forge-task/src/submit.rs",
                "crates/forge-task/tests/submit_task.rs",
            ]),
            file_groups: Some(groups),
            ..success_input(&task.local_id, "顶层清单多出一项")
        },
    )
    .expect_err("top list larger than group union must be rejected");
    assert_eq!(error.code(), "ERR_FILES_UNION_MISMATCH");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            commit_hash: Some("abc1234"),
            file_groups: Some(ChangedFiles {
                created: &["crates/forge-task/src/submit.rs"],
                modified: &[],
                removed: &[],
            }),
            ..success_input(&task.local_id, "只有分组没有顶层清单")
        },
    )
    .expect_err("groups without a top list must be rejected");
    assert_eq!(error.code(), "ERR_FILES_UNION_MISMATCH");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn files_with_consistent_groups_settle_with_commit_hash() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, None);

    let top = [
        "crates/forge-task/src/submit.rs",
        "crates/forge-task/tests/submit_task.rs",
    ];
    let groups = ChangedFiles {
        created: &["crates/forge-task/src/submit.rs"],
        modified: &["crates/forge-task/tests/submit_task.rs"],
        removed: &["crates/forge-task/src/old.rs"],
    };
    let outcome = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            commit_hash: Some("abc1234"),
            files: Some(&top),
            file_groups: Some(groups),
            ..success_input(&task.local_id, "清单一致")
        },
    )
    .expect("consistent files settle");
    assert_eq!(status_of(&conn, &outcome.task_id), "completed");
    let rows = settlement_rows(&conn, &outcome.task_id);
    assert_eq!(rows[0]["commit_hash"], "abc1234");
    let evidence: Value =
        serde_json::from_str(rows[0]["evidence_json"].as_str().expect("evidence json"))
            .expect("evidence parses");
    assert_eq!(evidence["files"], serde_json::json!(top));
}

#[cfg(test)]
fn ac_results(entries: &[(&str, bool)]) -> String {
    let items: Vec<Value> = entries
        .iter()
        .map(|(criterion, met)| serde_json::json!({ "criterion": criterion, "met": met }))
        .collect();
    Value::Array(items).to_string()
}

#[test]
fn success_with_any_unmet_criterion_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, Some(r#"["判据甲","判据乙"]"#));

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            ac_results_json: Some(&ac_results(&[("判据甲", true), ("判据乙", false)])),
            ..success_input(&task.local_id, "有一条未达成")
        },
    )
    .expect_err("unmet criterion must not settle as success");

    assert_eq!(error.code(), "ERR_AC_NOT_MET");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn task_with_criteria_requires_a_conclusion_for_every_item() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, Some(r#"["判据甲","判据乙"]"#));

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &success_input(&task.local_id, "有判据没给结论"),
    )
    .expect_err("criteria without conclusions must be rejected");

    assert_eq!(error.code(), "ERR_AC_REQUIRED");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);

    let outcome = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            ac_results_json: Some(&ac_results(&[("判据甲", true), ("判据乙", true)])),
            ..success_input(&task.local_id, "逐条结论齐备")
        },
    )
    .expect("per-item conclusions settle");
    assert_eq!(status_of(&conn, &outcome.task_id), "completed");
}

#[test]
fn criteria_count_mismatch_with_definition_side_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, Some(r#"["判据甲","判据乙"]"#));

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            ac_results_json: Some(&ac_results(&[("判据甲", true)])),
            ..success_input(&task.local_id, "少一条")
        },
    )
    .expect_err("fewer conclusions than criteria must be rejected");
    assert_eq!(error.code(), "ERR_AC_CRITERIA_MISMATCH");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            ac_results_json: Some(&ac_results(&[
                ("判据甲", true),
                ("判据乙", true),
                ("判据丙", true),
            ])),
            ..success_input(&task.local_id, "多一条")
        },
    )
    .expect_err("more conclusions than criteria must be rejected");
    assert_eq!(error.code(), "ERR_AC_CRITERIA_MISMATCH");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn criteria_not_aligning_with_definition_side_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, Some(r#"["判据甲","判据乙"]"#));

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            ac_results_json: Some(&ac_results(&[("判据甲", true), ("别的一条", true)])),
            ..success_input(&task.local_id, "第二条对不上")
        },
    )
    .expect_err("unaligned criterion text must be rejected");
    assert_eq!(error.code(), "ERR_AC_CRITERIA_MISMATCH");
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn fix_card_with_criteria_requires_settled_conclusions() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add_with_ac(&conn, &clock, None, None);
    claim(&mut conn, &clock, &claim_input(&task.local_id)).expect("claim");
    submit(
        &mut conn,
        &clock,
        &blocked_input(&task.local_id, "缺依赖证据"),
    )
    .expect("blocked settlement");

    let (fix_task_id, fix_local_id): (String, String) = conn
        .query_row(
            "SELECT id, local_id FROM task_tasks WHERE fix_of_task_id = ?1",
            rusqlite::params![task.task_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("auto-created fix card");
    update_task(
        &conn,
        &clock,
        &UpdateTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id: &fix_local_id,
            title: None,
            brief: None,
            expert: None,
            priority: None,
            complexity: None,
            acceptance_criteria_json: Some(r#"["修复判据甲"]"#),
            tiers_json: None,
            spec_tiers: None,
            scope_json: None,
            context_json: None,
            replace_depends_on: None,
            add_depends_on: Vec::new(),
            remove_depends_on: Vec::new(),
            fix_of: None,
            chain_depth: None,
        },
    )
    .expect("backfill fix card criteria");
    claim(&mut conn, &clock, &claim_input(&fix_local_id)).expect("claim fix card");

    let error = submit(
        &mut conn,
        &clock,
        &success_input(&fix_local_id, "修复卡没核销判据"),
    )
    .expect_err("fix card with criteria without conclusions must be rejected");
    assert_eq!(error.code(), "ERR_FIX_TASK_AC_REQUIRED");
    assert_eq!(status_of(&conn, &fix_task_id), "in_progress");
    assert_eq!(settlement_count(&conn, &fix_local_id), 0);

    let ac = ac_results(&[("修复判据甲", true)]);
    let outcome = submit(
        &mut conn,
        &clock,
        &SubmitInput {
            ac_results_json: Some(ac.as_str()),
            ..success_input(&fix_local_id, "修复判据已核销")
        },
    )
    .expect("settled fix card criteria");
    assert_eq!(status_of(&conn, &outcome.task_id), "completed");
}

#[test]
fn post_settlement_hook_runs_once_after_commit_on_success() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let root = tempfile::tempdir().expect("tempdir");
    let db_path = Arc::new(root.path().join("t.db"));
    let mut conn = open_task_db(&db_path);
    let task = claimed_with_ac(&mut conn, None);

    let calls = Arc::new(AtomicUsize::new(0));
    let hook: forge_task::submit::SettleHook = {
        let db_path = Arc::clone(&db_path);
        let calls = Arc::clone(&calls);
        Arc::new(move |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            let observer = open_task_db(&db_path);
            assert_eq!(status_of(&observer, &task.task_id), "completed");
            let rows = settlement_rows(&observer, &task.task_id);
            assert_eq!(rows.len(), 1, "hook must see the committed settlement row");
            assert_eq!(rows[0]["result"], "success");
            Ok(())
        })
    };

    let outcome = forge_task::submit::submit_with_hook(
        &mut conn,
        &fixed_clock(),
        &success_input(&task.local_id, "挂点成功"),
        Some(&hook),
    )
    .expect("settled with hook");

    assert_eq!(status_of(&conn, &outcome.task_id), "completed");
    assert!(outcome.hook_diagnostics.is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 1, "hook called exactly once");
}

#[test]
fn post_settlement_hook_failure_does_not_touch_settlement_or_status() {
    use std::sync::Arc;

    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_ac(&mut conn, None);

    let hook: forge_task::submit::SettleHook =
        Arc::new(|_| Err(forge_task::errors::TaskError::SummaryRequired));

    let outcome = forge_task::submit::submit_with_hook(
        &mut conn,
        &fixed_clock(),
        &success_input(&task.local_id, "挂点失败"),
        Some(&hook),
    )
    .expect("hook failure must not fail the settlement");

    assert_eq!(outcome.hook_diagnostics.len(), 1);
    assert_eq!(outcome.hook_diagnostics[0].code(), "ERR_SUMMARY_REQUIRED");
    assert_eq!(status_of(&conn, &task.task_id), "completed");
    let rows = settlement_rows(&conn, &task.task_id);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["result"], "success");
}

#[test]
fn evidence_debt_accepts_visual_walkthrough_scenario_without_slug_segment() {
    let root = tempfile::tempdir().expect("tempdir");
    let scenarios = [
        "crates/forge-ui/tests/visual/scenarios/settings.rs",
        "tests/visual/scenarios/overview.rs",
    ];
    let checkout = checkout_with(&scenarios);
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["ui"]"#);

    let outcome = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&scenarios)),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&task.local_id, "走查场景欠账申报")
        },
    )
    .expect("visual walkthrough scenarios satisfy e2e debt without slug segment");

    assert_eq!(status_of(&conn, &outcome.task_id), "completed");
    let evidence: Value = serde_json::from_str(
        settlement_rows(&conn, &outcome.task_id)[0]["evidence_json"]
            .as_str()
            .expect("evidence json"),
    )
    .expect("evidence parses");
    assert_eq!(
        evidence["fields"]["evidenceDebt"]["specs"],
        serde_json::json!(scenarios)
    );
}

#[test]
fn evidence_debt_visual_walkthrough_scenario_checks_disk_and_tiers() {
    let root = tempfile::tempdir().expect("tempdir");
    let checkout = tempfile::tempdir().expect("tempdir");
    let scenario = "crates/forge-ui/tests/visual/scenarios/missing.rs";
    let mut conn = open_task_db(&root.path().join("t.db"));
    let ui_task = claimed_with_tiers(&mut conn, r#"["ui"]"#);

    let missing_err = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&[scenario])),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&ui_task.local_id, "走查场景盘面缺失")
        },
    )
    .expect_err("missing visual walkthrough scenario must be rejected");
    assert_eq!(missing_err.code(), "ERR_EVIDENCE_DEBT_SPEC_FILE_INVALID");
    match missing_err {
        forge_task::errors::TaskError::EvidenceDebtSpecFileInvalid { violations } => {
            assert_eq!(violations.len(), 1);
            assert_eq!(violations[0].reasons, vec!["missing"]);
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(settlement_count(&conn, &ui_task.task_id), 0);

    let existing = checkout_with(&[scenario]);
    let non_e2e_task = claimed_with_tiers(&mut conn, r#"["internal-api"]"#);
    let tier_err = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&[scenario])),
            checkout_root: Some(existing.path().to_str().expect("utf8 checkout root")),
            ..success_input(&non_e2e_task.local_id, "非 e2e 档申报走查场景欠账")
        },
    )
    .expect_err("non-e2e tier must reject visual walkthrough scenario debt");
    assert_eq!(tier_err.code(), "ERR_EVIDENCE_DEBT_NOT_E2E_OBSERVABLE");
    assert_eq!(settlement_count(&conn, &non_e2e_task.task_id), 0);
}

#[test]
fn evidence_debt_accepts_spec_ui_usage_design_and_enforces_slug_disk_tiers() {
    let root = tempfile::tempdir().expect("tempdir");
    let valid_path = ".forge/specs/submit-spec/design/ui-usage.md";
    let wrong_slug_path = ".forge/specs/other-spec/design/ui-usage.md";
    let checkout = checkout_with(&[valid_path, wrong_slug_path]);
    let mut conn = open_task_db(&root.path().join("t.db"));

    let ui_task = claimed_with_tiers(&mut conn, r#"["ui"]"#);
    let outcome = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&[valid_path])),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&ui_task.local_id, "ui-usage 欠账申报")
        },
    )
    .expect("spec ui-usage.md satisfies e2e debt");
    assert_eq!(status_of(&conn, &outcome.task_id), "completed");

    let slug_miss_task = claimed_with_tiers(&mut conn, r#"["public-api"]"#);
    let slug_err = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&[wrong_slug_path])),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&slug_miss_task.local_id, "ui-usage slug 不匹配")
        },
    )
    .expect_err("ui-usage.md with mismatched slug must be rejected");
    assert_eq!(slug_err.code(), "ERR_EVIDENCE_DEBT_SPEC_FILE_INVALID");
    match slug_err {
        forge_task::errors::TaskError::EvidenceDebtSpecFileInvalid { violations } => {
            assert_eq!(violations.len(), 1);
            assert_eq!(violations[0].reasons, vec!["slug-segment-miss"]);
        }
        other => panic!("unexpected error: {other:?}"),
    }

    let empty_checkout = tempfile::tempdir().expect("tempdir");
    let missing_err = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&[valid_path])),
            checkout_root: Some(empty_checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&slug_miss_task.local_id, "ui-usage 盘面缺失")
        },
    )
    .expect_err("missing ui-usage.md must be rejected");
    assert_eq!(missing_err.code(), "ERR_EVIDENCE_DEBT_SPEC_FILE_INVALID");

    let non_e2e_task = claimed_with_tiers(&mut conn, r#"["function"]"#);
    let tier_err = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&[valid_path])),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&non_e2e_task.local_id, "非 e2e 档申报 ui-usage 欠账")
        },
    )
    .expect_err("non-e2e tier must reject ui-usage.md debt");
    assert_eq!(tier_err.code(), "ERR_EVIDENCE_DEBT_NOT_E2E_OBSERVABLE");
}

#[test]
fn evidence_debt_rejects_paths_outside_closed_carrier_set() {
    let root = tempfile::tempdir().expect("tempdir");
    let invalid_paths = [
        ".forge/specs/submit-spec/design/ui-design.md",
        ".forge/specs/submit-spec/ui-usage.md",
        "prefix/.forge/specs/submit-spec/design/ui-usage.md",
        "crates/forge-ui/tests/visual/scenarios/nested/settings.rs",
        "crates/forge-ui/tests/visual/other/settings.rs",
        "crates/forge-ui/tests/visual/scenarios/settings.txt",
        "crates/forge-task/tests/submit_task.rs",
    ];
    let checkout = checkout_with(&invalid_paths);
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["ui"]"#);

    for path in invalid_paths {
        let error = submit(
            &mut conn,
            &fixed_clock(),
            &SubmitInput {
                evidence_debt: Some(debt(&[path])),
                checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
                ..success_input(&task.local_id, "集合外欠账路径")
            },
        )
        .expect_err("path outside closed carrier set must be rejected");
        assert_eq!(
            error.code(),
            "ERR_EVIDENCE_DEBT_SPEC_NOT_E2E",
            "rejected path = {path}"
        );
    }
    assert_eq!(settlement_count(&conn, &task.task_id), 0);
}

#[test]
fn evidence_debt_accepts_mixed_closed_carriers_in_one_submission() {
    let root = tempfile::tempdir().expect("tempdir");
    let specs = [
        ".forge/specs/submit-spec/journey.spec.ts",
        "crates/forge-ui/tests/visual/scenarios/settings.rs",
        ".forge/specs/submit-spec/design/ui-usage.md",
    ];
    let checkout = checkout_with(&specs);
    let mut conn = open_task_db(&root.path().join("t.db"));
    let task = claimed_with_tiers(&mut conn, r#"["ui"]"#);

    let outcome = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            evidence_debt: Some(debt(&specs)),
            checkout_root: Some(checkout.path().to_str().expect("utf8 checkout root")),
            ..success_input(&task.local_id, "混合三类合法欠账载体")
        },
    )
    .expect("mixed closed carriers must be accepted");

    assert_eq!(status_of(&conn, &outcome.task_id), "completed");
}

#[test]
fn blocked_scope_mismatch_and_env_blocked_skip_auto_fix_card() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();

    for kind in ["scope-mismatch", "env-blocked"] {
        let task = claimed_with_ac(&mut conn, None);
        let outcome = submit(
            &mut conn,
            &clock,
            &SubmitInput {
                result: SubmitResult::Blocked,
                summary: None,
                blocked: Some(BlockedInfo {
                    reason: "阻塞原因",
                    kind: Some(kind),
                    recurrence_of: None,
                }),
                ..success_input(&task.local_id, "")
            },
        )
        .expect("blocked submit must succeed");

        assert_eq!(status_of(&conn, &outcome.task_id), "blocked");
        assert_eq!(settlement_count(&conn, &outcome.task_id), 1);
        let fix_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM task_tasks WHERE fix_of_task_id = ?1",
                rusqlite::params![outcome.task_id],
                |row| row.get(0),
            )
            .expect("count fix cards");
        assert_eq!(fix_count, 0, "kind={kind} must not auto-derive fix card");
    }
}

#[test]
fn blocked_new_problem_recurrence_and_none_keep_auto_fix_card() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();

    for kind in [Some("new-problem"), Some("same-family-recurrence"), None] {
        let task = claimed_with_ac(&mut conn, None);
        let outcome = submit(
            &mut conn,
            &clock,
            &SubmitInput {
                result: SubmitResult::Blocked,
                summary: None,
                blocked: Some(BlockedInfo {
                    reason: "需要派生修复卡",
                    kind,
                    recurrence_of: None,
                }),
                ..success_input(&task.local_id, "")
            },
        )
        .expect("blocked submit must succeed");

        assert_eq!(status_of(&conn, &outcome.task_id), "blocked");
        let fix_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM task_tasks WHERE fix_of_task_id = ?1",
                rusqlite::params![outcome.task_id],
                |row| row.get(0),
            )
            .expect("count fix cards");
        assert_eq!(fix_count, 1, "kind={kind:?} must auto-derive fix card");
    }
}
