//! 目标 6（判据复核）internal-api 切片：结论命中面（定义侧 ∪ 历史结算项）、
//! sources 覆盖闸、worker 身份拒、来源为复核的结算行只追加、
//! 未达成转已中断 + 按修复链派卡（占深度）、派卡失败的诊断回执。
//!
//! 夹具经 add_tasks / claim / submit_task 公开写径到达目标状态；落库事实
//! 另一连接直查核对。复核语义对齐 dsh-forge task-loop 域的 `reviewTaskAc`
//! （钉在 dsh-forge@91a4736d）。

mod support;

use forge_task::review::{
    ReviewCaller, ReviewInput, ReviewMatched, ReviewVerdictItem, review_task_ac,
};
use forge_task::submit::SubmitResult;
use support::{
    PROJECT_KEY, add_task_with_ac, claim_fixture, fix_local_ids, fixed_clock, open_task_db,
    settlement_rows, status_of, submit_fixture_blocked, submit_fixture_success, task_record_verbs,
};

const SLUG: &str = "review-spec";

fn review_input<'a>(results: &'a [ReviewVerdictItem<'a>], caller: ReviewCaller) -> ReviewInput<'a> {
    review_input_for(results, caller, "1.1")
}

fn review_input_for<'a>(
    results: &'a [ReviewVerdictItem<'a>],
    caller: ReviewCaller,
    local_id: &'a str,
) -> ReviewInput<'a> {
    ReviewInput {
        project_key: PROJECT_KEY,
        slug: SLUG,
        local_id,
        results,
        note: None,
        caller,
    }
}

fn verdict<'a>(
    criterion: &'a str,
    met: bool,
    evidence: &'a str,
    sources: &'a [&'a str],
) -> ReviewVerdictItem<'a> {
    ReviewVerdictItem {
        criterion,
        met,
        evidence,
        sources,
    }
}

#[test]
fn review_criterion_matching_neither_definition_nor_history_is_rejected() {
    let clock = fixed_clock();
    let mut conn = open_task_db(&clock_db_file());
    add_task_with_ac(&conn, &clock, SLUG, &["判据甲"]);
    claim_fixture(&mut conn, &clock, SLUG, "1.1");
    submit_fixture_success(&mut conn, &clock, SLUG, "1.1", &["判据甲"]);

    let results = [verdict("无中生有", true, "证据", &[])];
    let error = review_task_ac(
        &mut conn,
        &clock,
        &review_input(&results, ReviewCaller::MainAgent),
    )
    .expect_err("unmatched criterion must be rejected");

    assert_eq!(error.code(), "ERR_AC_CRITERIA_MISMATCH");
    assert!(error.to_string().contains("无中生有"));
    assert!(error.to_string().contains("判据甲"));

    assert_eq!(settlement_rows(&conn, &task_id_of(&conn)).len(), 1);
    assert_eq!(status_of(&conn, &task_id_of(&conn)), "completed");
}

#[test]
fn review_sources_uncovered_unalignable_items_are_rejected_and_listed() {
    let clock = fixed_clock();
    let mut conn = open_task_db(&clock_db_file());
    let task = add_task_with_ac(&conn, &clock, SLUG, &["判据甲"]);
    claim_fixture(&mut conn, &clock, SLUG, "1.1");
    let snapshot =
        serde_json::json!([{ "criterion": "偏离判据的结算原文", "met": false }]).to_string();
    submit_fixture_blocked(&mut conn, &clock, SLUG, "1.1", "受阻理由", Some(&snapshot));

    let results = [verdict("偏离判据的结算原文", false, "复核证据", &[])];
    let error = review_task_ac(
        &mut conn,
        &clock,
        &review_input(&results, ReviewCaller::MainAgent),
    )
    .expect_err("uncovered unalignable items must be rejected");

    assert_eq!(error.code(), "ERR_EVIDENCE_TIER_NOT_IN_ARTIFACTS");
    assert!(error.to_string().contains("偏离判据的结算原文"));

    assert_eq!(settlement_rows(&conn, &task.task_id).len(), 1);
    assert_eq!(status_of(&conn, &task.task_id), "blocked");
}

#[test]
fn review_source_quoting_non_settlement_text_is_rejected() {
    let clock = fixed_clock();
    let mut conn = open_task_db(&clock_db_file());
    let task = add_task_with_ac(&conn, &clock, SLUG, &["判据甲"]);
    claim_fixture(&mut conn, &clock, SLUG, "1.1");
    let snapshot =
        serde_json::json!([{ "criterion": "偏离判据的结算原文", "met": false }]).to_string();
    submit_fixture_blocked(&mut conn, &clock, SLUG, "1.1", "受阻理由", Some(&snapshot));

    let results = [verdict(
        "偏离判据的结算原文",
        false,
        "复核证据",
        &["杜撰原文"],
    )];
    let error = review_task_ac(
        &mut conn,
        &clock,
        &review_input(&results, ReviewCaller::MainAgent),
    )
    .expect_err("sources must quote latest settlement items verbatim");

    assert_eq!(error.code(), "ERR_TOOL_ARGS_INVALID");
    assert_eq!(settlement_rows(&conn, &task.task_id).len(), 1);
}

#[test]
fn review_sources_covering_unalignable_items_pass_and_absorb() {
    let clock = fixed_clock();
    let mut conn = open_task_db(&clock_db_file());
    let task = add_task_with_ac(&conn, &clock, SLUG, &["判据甲"]);
    claim_fixture(&mut conn, &clock, SLUG, "1.1");
    let snapshot =
        serde_json::json!([{ "criterion": "偏离判据的结算原文", "met": false }]).to_string();
    submit_fixture_blocked(&mut conn, &clock, SLUG, "1.1", "受阻理由", Some(&snapshot));

    let results = [verdict(
        "偏离判据的结算原文",
        false,
        "复核证据",
        &["偏离判据的结算原文"],
    )];
    let outcome = review_task_ac(
        &mut conn,
        &clock,
        &review_input(&results, ReviewCaller::MainAgent),
    )
    .expect("covered sources pass the coverage gate");

    assert_eq!(outcome.result, SubmitResult::Blocked);
    assert_eq!(outcome.absorbed, vec!["偏离判据的结算原文"]);
    assert_eq!(outcome.unaligned, vec!["判据甲"]);
    assert_eq!(outcome.verdicts[0].matched, ReviewMatched::Settlement);
    assert_eq!(outcome.derived_fix_task.as_ref().unwrap().local_id, "fix-2");

    let rows = settlement_rows(&conn, &task.task_id);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].result, "blocked");
    let evidence: serde_json::Value =
        serde_json::from_str(rows[1].evidence_json.as_deref().expect("review evidence"))
            .expect("parse evidence");
    assert_eq!(evidence["source"], "review");
}

#[test]
fn worker_caller_is_rejected_by_the_kernel() {
    let clock = fixed_clock();
    let mut conn = open_task_db(&clock_db_file());
    let task = add_task_with_ac(&conn, &clock, SLUG, &["判据甲"]);
    claim_fixture(&mut conn, &clock, SLUG, "1.1");
    submit_fixture_success(&mut conn, &clock, SLUG, "1.1", &["判据甲"]);

    let results = [verdict("判据甲", true, "证据", &[])];
    let error = review_task_ac(
        &mut conn,
        &clock,
        &review_input(&results, ReviewCaller::Worker),
    )
    .expect_err("worker must not run ac review");

    assert_eq!(error.code(), "ERR_REVIEW_CALLER_FORBIDDEN");
    assert_eq!(settlement_rows(&conn, &task.task_id).len(), 1);
    assert_eq!(status_of(&conn, &task.task_id), "completed");
}

#[test]
fn review_appends_source_review_row_and_keeps_old_rows() {
    let clock = fixed_clock();
    let mut conn = open_task_db(&clock_db_file());
    let task = add_task_with_ac(&conn, &clock, SLUG, &["判据甲"]);
    claim_fixture(&mut conn, &clock, SLUG, "1.1");
    submit_fixture_success(&mut conn, &clock, SLUG, "1.1", &["判据甲"]);
    let before = settlement_rows(&conn, &task.task_id);

    let results = [verdict("判据甲", true, "复核通过", &[])];
    let outcome = review_task_ac(
        &mut conn,
        &clock,
        &review_input(&results, ReviewCaller::MainAgent),
    )
    .expect("matched verdict on a completed task");

    assert_eq!(outcome.result, SubmitResult::Success);
    assert_eq!(outcome.settlement_seq, 2);
    assert_eq!(outcome.verdicts[0].matched, ReviewMatched::Definition);
    assert_eq!(outcome.verdicts[0].aligned_to.as_deref(), Some("判据甲"));
    assert_eq!(outcome.unaligned, Vec::<String>::new());
    assert_eq!(outcome.absorbed, Vec::<String>::new());
    assert!(outcome.diagnostics.is_none());
    assert!(outcome.derived_fix_task.is_none());

    let after = settlement_rows(&conn, &task.task_id);
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].id, before[0].id);
    assert_eq!(after[0].result, before[0].result);
    assert_eq!(after[0].ac_results_json, before[0].ac_results_json);
    assert_eq!(after[0].evidence_json, before[0].evidence_json);
    assert_eq!(after[1].result, "success");
    let evidence: serde_json::Value =
        serde_json::from_str(after[1].evidence_json.as_deref().expect("review evidence"))
            .expect("parse evidence");
    assert_eq!(evidence["source"], "review");
    assert_eq!(status_of(&conn, &task.task_id), "completed");
}

#[test]
fn review_not_met_transitions_to_interrupted_and_derives_fix_card() {
    let clock = fixed_clock();
    let mut conn = open_task_db(&clock_db_file());
    let task = add_task_with_ac(&conn, &clock, SLUG, &["判据甲"]);
    claim_fixture(&mut conn, &clock, SLUG, "1.1");
    submit_fixture_success(&mut conn, &clock, SLUG, "1.1", &["判据甲"]);

    let results = [verdict("判据甲", false, "复核证据：实现与判据不符", &[])];
    let outcome = review_task_ac(
        &mut conn,
        &clock,
        &review_input(&results, ReviewCaller::MainAgent),
    )
    .expect("review verdict recorded");

    assert_eq!(outcome.result, SubmitResult::Blocked);
    let fix = outcome.derived_fix_task.as_ref().expect("fix card derived");
    assert_eq!(fix.local_id, "fix-1");
    assert!(outcome.diagnostics.is_none());

    assert_eq!(status_of(&conn, &task.task_id), "blocked");
    assert!(
        task_record_verbs(&conn, &task.task_id)
            .contains(&("transition".to_owned(), "core".to_owned()))
    );
    assert!(
        task_record_verbs(&conn, &task.task_id)
            .contains(&("auto-block".to_owned(), "core".to_owned()))
    );

    let fix_fix_of: Option<String> = conn
        .query_row(
            "SELECT fix_of_task_id FROM task_tasks WHERE id = ?1",
            [&fix.task_id],
            |row| row.get(0),
        )
        .expect("fix card row");
    assert_eq!(fix_fix_of.as_deref(), Some(task.task_id.as_str()));

    let waiting_edges: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM task_edges WHERE task_id = ?1 AND prerequisite_id = ?2 \
             AND origin = 'fix-chain'",
            [&task.task_id, &fix.task_id],
            |row| row.get(0),
        )
        .expect("waiting edge count");
    assert_eq!(waiting_edges, 1);
}

#[test]
fn review_derivation_failure_preserves_review_row_with_diagnostics() {
    let clock = fixed_clock();
    let mut conn = open_task_db(&clock_db_file());
    let task = add_task_with_ac(&conn, &clock, SLUG, &["判据甲"]);
    let mut current = "1.1".to_owned();
    for round in 1..=6 {
        claim_fixture(&mut conn, &clock, SLUG, &current);
        submit_fixture_blocked(
            &mut conn,
            &clock,
            SLUG,
            &current,
            &format!("受阻理由 {round}"),
            None,
        );
        current = format!("fix-{round}");
    }
    claim_fixture(&mut conn, &clock, SLUG, "fix-6");
    submit_fixture_success(&mut conn, &clock, SLUG, "fix-6", &["判据甲"]);

    let results = [verdict("判据甲", false, "复核证据", &["判据甲"])];
    let outcome = review_task_ac(
        &mut conn,
        &clock,
        &review_input_for(&results, ReviewCaller::MainAgent, "fix-6"),
    )
    .expect("review row must survive fix-card derivation failure");

    assert_eq!(outcome.result, SubmitResult::Blocked);
    assert!(outcome.derived_fix_task.is_none());
    let diagnostics = outcome
        .diagnostics
        .as_deref()
        .expect("diagnostics recorded");
    assert!(diagnostics.contains("ERR_CHAIN_DEPTH_EXCEEDED"));

    assert_eq!(status_of(&conn, &task.task_id), "blocked");
    let fix6_id = conn
        .query_row(
            "SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = 'fix-6'",
            rusqlite::params![PROJECT_KEY, SLUG],
            |row| row.get::<_, String>(0),
        )
        .expect("fix-6 row");
    assert_eq!(status_of(&conn, &fix6_id), "interrupted");
    let fix6_rows = settlement_rows(&conn, &fix6_id);
    assert_eq!(fix6_rows.len(), 2);
    assert_eq!(fix6_rows[1].result, "blocked");
    let evidence: serde_json::Value = serde_json::from_str(
        fix6_rows[1]
            .evidence_json
            .as_deref()
            .expect("review evidence"),
    )
    .expect("parse evidence");
    assert_eq!(evidence["source"], "review");
    assert_eq!(fix_local_ids(&conn, SLUG).len(), 6);
}

#[cfg(test)]
fn task_id_of(conn: &rusqlite::Connection) -> String {
    conn.query_row(
        "SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = '1.1'",
        rusqlite::params![PROJECT_KEY, SLUG],
        |row| row.get(0),
    )
    .expect("fixture task row")
}

#[cfg(test)]
fn clock_db_file() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("forge-task-review-{}", forge_task::new_id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join("review.sqlite3")
}
