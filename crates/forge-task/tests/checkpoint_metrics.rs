//! 四指标表驱动测试：期望值按 dsh `metrics.ts@91a4736d` 手工推演固化为常量。

use forge_task::checkpoints::{ContainerMetrics, MetricsSettlement, compute_container_metrics};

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
