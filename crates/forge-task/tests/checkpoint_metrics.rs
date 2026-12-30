//! 四指标表驱动测试：期望值按 dsh `metrics.ts@91a4736d` 手工推演固化为常量。

mod support;

use forge_task::add::{AddTaskInput, add_task};
use forge_task::checkpoints::{
    ContainerMetrics, MetricsSettlement, compute_container_metrics, container_metrics,
};
use forge_task::review::{ReviewCaller, ReviewInput, ReviewVerdictItem, review_task_ac};
use forge_task::submit::{SubmitInput, SubmitResult, submit};
use support::{
    PROJECT_KEY, ac_all_met_json, add_fixture_task, claim_fixture, fixed_clock, open_task_db,
    settlement_rows, submit_fixture_blocked, submit_fixture_success,
};

fn row<'a>(
    task_id: &'a str,
    created_at: &'a str,
    seq: i64,
    result: &'a str,
    fix_root_id: Option<&'a str>,
    commit_hash: Option<&'a str>,
    evidence_json: Option<&'a str>,
) -> MetricsSettlement<'a> {
    MetricsSettlement {
        task_id,
        seq,
        created_at,
        result,
        fix_root_id,
        commit_hash,
        evidence_json,
    }
}

/// 手工推演：已结算任务四张，首过三张；总行五行、根任务阻塞行一行；两条修复链的最新
/// 成功提交同为 c3，去重后一条。
const NORMAL_CONTAINER: ContainerMetrics = ContainerMetrics {
    first_pass_rate: 3.0 / 4.0,
    rework_ratio: 1.0 / 5.0,
    review_waves: 2,
    fix_density: 1.0 / 4.0,
};

fn normal_container_rows() -> Vec<MetricsSettlement<'static>> {
    vec![
        row(
            "t1",
            "2026-06-01T10:00:00Z",
            1,
            "success",
            None,
            Some("c1"),
            None,
        ),
        row("t2", "2026-06-01T10:00:00Z", 1, "blocked", None, None, None),
        row(
            "t2",
            "2026-06-01T11:00:00Z",
            2,
            "success",
            None,
            Some("c2"),
            None,
        ),
        row(
            "t3",
            "2026-06-01T11:30:00Z",
            1,
            "success",
            Some("t2"),
            Some("c3"),
            None,
        ),
        row(
            "t4",
            "2026-06-01T12:00:00Z",
            1,
            "success",
            Some("t4"),
            Some("c3"),
            None,
        ),
    ]
}

#[test]
fn normal_container_matches_pinned_reference_values() {
    let metrics = compute_container_metrics(&normal_container_rows(), 2);
    assert_eq!(metrics, NORMAL_CONTAINER);
}

#[test]
fn first_settlement_decides_first_pass() {
    let rows = vec![
        row("t2", "2026-06-01T10:00:00Z", 1, "blocked", None, None, None),
        row(
            "t2",
            "2026-06-01T11:00:00Z",
            2,
            "success",
            None,
            Some("c2"),
            None,
        ),
    ];
    let metrics = compute_container_metrics(&rows, 0);
    assert_eq!(metrics.first_pass_rate, 0.0, "首结算 blocked 不计入首过");
    assert_eq!(
        metrics.rework_ratio,
        1.0 / 2.0,
        "根任务 blocked 行 / 总行 = 1/2"
    );
}

#[test]
fn zero_denominators_follow_pinned_reference() {
    let metrics = compute_container_metrics(&[], 3);
    assert_eq!(
        metrics,
        ContainerMetrics {
            first_pass_rate: 0.0,
            rework_ratio: 0.0,
            review_waves: 3,
            fix_density: 0.0,
        }
    );

    let settled_no_chains = vec![row(
        "t1",
        "2026-06-01T10:00:00Z",
        1,
        "success",
        None,
        Some("c1"),
        None,
    )];
    let metrics = compute_container_metrics(&settled_no_chains, 0);
    assert_eq!(metrics.first_pass_rate, 1.0);
    assert_eq!(metrics.rework_ratio, 0.0, "无根任务 blocked 行");
    assert_eq!(metrics.fix_density, 0.0, "无 fix 链");
}

#[test]
fn fix_chain_takes_latest_success_commit_and_dedups_across_chains() {
    let rows = vec![
        row(
            "t1",
            "2026-06-01T10:00:00Z",
            1,
            "success",
            None,
            Some("c1"),
            None,
        ),
        row(
            "t2",
            "2026-06-01T11:00:00Z",
            1,
            "success",
            Some("t2"),
            None,
            None,
        ),
        row(
            "t2",
            "2026-06-01T12:00:00Z",
            2,
            "success",
            Some("t2"),
            Some("c4"),
            None,
        ),
        row(
            "t3",
            "2026-06-01T12:30:00Z",
            1,
            "success",
            Some("t3"),
            Some("c4"),
            None,
        ),
    ];
    let metrics = compute_container_metrics(&rows, 0);
    assert_eq!(
        metrics.fix_density,
        1.0 / 3.0,
        "最新 success commit 非空才定链；c4 跨链去重 → 1/3"
    );
}

/// 基线容器（无复核行）：已结算 2、首过 1、总行 2、根任务 blocked 行 1、无 fix 链。
const BASELINE_WITHOUT_REVIEW: ContainerMetrics = ContainerMetrics {
    first_pass_rate: 1.0 / 2.0,
    rework_ratio: 1.0 / 2.0,
    review_waves: 1,
    fix_density: 0.0,
};

#[test]
fn review_source_settlement_rows_are_excluded() {
    let base = vec![
        row(
            "t1",
            "2026-06-01T10:00:00Z",
            1,
            "success",
            None,
            Some("c1"),
            None,
        ),
        row("t2", "2026-06-01T10:00:00Z", 1, "blocked", None, None, None),
    ];
    let without_review = compute_container_metrics(&base, 1);
    assert_eq!(without_review, BASELINE_WITHOUT_REVIEW);

    let with_review_rows = vec![
        base[0],
        base[1],
        row(
            "t1",
            "2026-06-01T13:00:00Z",
            2,
            "success",
            None,
            Some("c9"),
            Some(r#"{"source":"review"}"#),
        ),
        row(
            "t2",
            "2026-06-01T13:00:00Z",
            2,
            "blocked",
            None,
            None,
            Some(r#"{"source":"review"}"#),
        ),
    ];
    let metrics = compute_container_metrics(&with_review_rows, 1);
    assert_eq!(
        metrics, BASELINE_WITHOUT_REVIEW,
        "复核来源结算行不计入任何一项"
    );

    let evidence_json_null = vec![
        base[0],
        base[1],
        row(
            "t1",
            "2026-06-01T13:00:00Z",
            2,
            "success",
            None,
            Some("c9"),
            None,
        ),
    ];
    let metrics = compute_container_metrics(&evidence_json_null, 1);
    assert_eq!(
        metrics.first_pass_rate,
        1.0 / 2.0,
        "evidence_json 缺失时按普通结算行计入"
    );
}

#[test]
fn submit_writes_fix_root_id_for_fix_chain_and_none_for_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&dir.path().join("forge.db"));
    let clock = fixed_clock();
    let slug = "root-submit";

    let root = add_fixture_task(&conn, &clock, slug, &[]);
    claim_fixture(&mut conn, &clock, slug, &root.local_id);
    submit_fixture_blocked(&mut conn, &clock, slug, &root.local_id, "blocked", None);

    let root_rows = settlement_rows(&conn, &root.task_id);
    assert_eq!(root_rows.len(), 1);
    assert_eq!(root_rows[0].fix_root_id, None);

    let fix2 = add_task(
        &conn,
        &clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug,
            title: "fix-2",
            brief: Some("fix-2"),
            acceptance_criteria_json: Some(r#"["ac-fix-2"]"#),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: Some("fix-1"),
            block_source: true,
        },
    )
    .expect("add fix2");

    claim_fixture(&mut conn, &clock, slug, &fix2.local_id);
    let ac_json = ac_all_met_json(&["ac-fix-2"]);
    submit(
        &mut conn,
        &clock,
        &SubmitInput {
            project_key: PROJECT_KEY,
            slug,
            local_id: &fix2.local_id,
            result: SubmitResult::Success,
            summary: Some("fixed"),
            blocked: None,
            ac_results_json: Some(&ac_json),
            commit_hash: Some("deadbeef"),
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
    .expect("submit fix2");

    let fix2_rows = settlement_rows(&conn, &fix2.task_id);
    assert_eq!(fix2_rows.len(), 1);
    assert_eq!(
        fix2_rows[0].fix_root_id.as_deref(),
        Some(root.task_id.as_str())
    );
}

#[test]
fn review_writes_fix_root_id_for_fix_chain_and_none_for_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&dir.path().join("forge.db"));
    let clock = fixed_clock();
    let slug = "root-review";

    let root = add_task(
        &conn,
        &clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug,
            title: "root",
            brief: Some("root"),
            acceptance_criteria_json: Some(r#"["ac-1"]"#),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("add root");
    claim_fixture(&mut conn, &clock, slug, &root.local_id);
    submit_fixture_success(&mut conn, &clock, slug, &root.local_id, &["ac-1"]);

    review_task_ac(
        &mut conn,
        &clock,
        &ReviewInput {
            project_key: PROJECT_KEY,
            slug,
            local_id: &root.local_id,
            caller: ReviewCaller::MainAgent,
            results: &[ReviewVerdictItem {
                criterion: "ac-1",
                met: true,
                evidence: "ok",
                sources: &[],
            }],
            note: None,
        },
    )
    .expect("review root");

    let root_rows = settlement_rows(&conn, &root.task_id);
    assert_eq!(root_rows.len(), 2);
    assert_eq!(root_rows[1].fix_root_id, None);

    let fix1 = add_task(
        &conn,
        &clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug,
            title: "fix-1",
            brief: Some("fix-1"),
            acceptance_criteria_json: Some(r#"["ac-fix-1"]"#),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: Some(&root.local_id),
            block_source: false,
        },
    )
    .expect("add fix1");
    claim_fixture(&mut conn, &clock, slug, &fix1.local_id);
    submit_fixture_success(&mut conn, &clock, slug, &fix1.local_id, &["ac-fix-1"]);

    review_task_ac(
        &mut conn,
        &clock,
        &ReviewInput {
            project_key: PROJECT_KEY,
            slug,
            local_id: &fix1.local_id,
            caller: ReviewCaller::MainAgent,
            results: &[ReviewVerdictItem {
                criterion: "ac-fix-1",
                met: true,
                evidence: "ok",
                sources: &[],
            }],
            note: None,
        },
    )
    .expect("review fix1");

    let fix1_rows = settlement_rows(&conn, &fix1.task_id);
    assert_eq!(fix1_rows.len(), 2);
    assert_eq!(
        fix1_rows[1].fix_root_id.as_deref(),
        Some(root.task_id.as_str())
    );
}

#[test]
fn container_metrics_falls_back_to_ancestry_when_fix_root_id_is_null() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&dir.path().join("forge.db"));
    let clock = fixed_clock();
    let slug = "fallback-metrics";

    let root = add_fixture_task(&conn, &clock, slug, &[]);
    claim_fixture(&mut conn, &clock, slug, &root.local_id);
    submit_fixture_blocked(&mut conn, &clock, slug, &root.local_id, "blocked", None);

    let fix1 = add_task(
        &conn,
        &clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug,
            title: "fix-1",
            brief: Some("fix-1"),
            acceptance_criteria_json: Some(r#"["ac-fix-1"]"#),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: Some(&root.local_id),
            block_source: true,
        },
    )
    .expect("add fix1");

    conn.execute(
        "INSERT INTO task_settlements (id, task_id, seq, fix_root_id, result, commit_hash, created_at) \
         VALUES ('hist-1', ?1, 1, NULL, 'success', 'abc1234', '2026-06-01T09:00:00.000Z')",
        rusqlite::params![fix1.task_id],
    )
    .expect("insert historical null fix_root_id row");

    let metrics = container_metrics(&conn, PROJECT_KEY, slug, 0).expect("container_metrics");
    assert_eq!(metrics.first_pass_rate, 0.5);
    assert_eq!(metrics.rework_ratio, 0.5);
    assert_eq!(metrics.fix_density, 0.5);
}
