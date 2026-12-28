//! 目标 6（修复链·受阻即建卡 / 修好即恢复）internal-api 切片：结算为受阻时自动建一张修复任务，
//! 以出问题的任务为来源，挂等待边并阻塞源任务，三者在同一事务；
//! 修复任务完成或跳过时反查后继，受阻且前置全满足的等待者回到待领取。
//!
//! 夹具经 add_tasks / claim / submit / transition_task 公开写径到达各状态；同事务不变量以
//! 链深超限的失败注入核对（任何一行都不落库）。

mod support;

use forge_task::add::{AddTaskInput, add_task};
use forge_task::claim::{ClaimInput, claim};
use forge_task::machines::TaskStatus;
use forge_task::submit::{BlockedInfo, SubmitInput, SubmitResult, submit};
use forge_task::transition::{TransitionInput, transition_via_tool};
use support::{fixed_clock, open_task_db, status_of};

const PROJECT_KEY: &str = "test-project";
const SLUG: &str = "fixchain-spec";

#[cfg(test)]
fn add_task_fixture(
    conn: &rusqlite::Connection,
    source_task: Option<&str>,
    block_source: bool,
) -> forge_task::add::AddTaskResult {
    add_task(
        conn,
        &fixed_clock(),
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "修复链切片任务",
            brief: Some("切片简报"),
            acceptance_criteria_json: None,
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task,
            block_source,
        },
    )
    .expect("add fixture task")
}

#[cfg(test)]
fn claim_fixture(conn: &mut rusqlite::Connection, local_id: &str) {
    claim(
        conn,
        &fixed_clock(),
        &ClaimInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id: Some(local_id),
            session_id: "dispatch-session",
            predicate: None,
        },
    )
    .expect("claim to in_progress");
}

#[cfg(test)]
fn blocked_submit(conn: &mut rusqlite::Connection, local_id: &str, reason: &str) {
    submit(
        conn,
        &fixed_clock(),
        &SubmitInput {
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
        },
    )
    .expect("blocked settlement");
}

#[cfg(test)]
fn success_submit(
    conn: &mut rusqlite::Connection,
    local_id: &str,
) -> forge_task::submit::SubmitOutcome {
    submit(
        conn,
        &fixed_clock(),
        &SubmitInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id,
            result: SubmitResult::Success,
            summary: Some("修复完成"),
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
        },
    )
    .expect("success settlement")
}

#[cfg(test)]
fn task_id_of(conn: &rusqlite::Connection, local_id: &str) -> String {
    conn.query_row(
        "SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
        rusqlite::params![PROJECT_KEY, SLUG, local_id],
        |row| row.get::<_, String>(0),
    )
    .expect("task row")
}

#[cfg(test)]
fn record_exists(
    conn: &rusqlite::Connection,
    task_id: &str,
    verb: &str,
    from: &str,
    to: &str,
    actor: &str,
) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM task_records WHERE task_id = ?1 AND verb = ?2 \
         AND from_status = ?3 AND to_status = ?4 AND actor = ?5",
        rusqlite::params![task_id, verb, from, to, actor],
        |row| row.get::<_, i64>(0),
    )
    .map(|n| n > 0)
    .expect("count records")
}

#[cfg(test)]
fn fix_card_of(conn: &rusqlite::Connection, source_id: &str) -> (String, String, Option<String>) {
    conn.query_row(
        "SELECT local_id, title, brief FROM task_tasks \
         WHERE fix_of_task_id = ?1 AND local_id LIKE 'fix-%'",
        rusqlite::params![source_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .expect("auto-created fix card")
}

#[cfg(test)]
fn fix_card_count(conn: &rusqlite::Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM task_tasks \
         WHERE slug = ?1 AND fix_of_task_id IS NOT NULL AND local_id LIKE 'fix-%'",
        rusqlite::params![SLUG],
        |row| row.get::<_, i64>(0),
    )
    .expect("count fix cards")
}

#[cfg(test)]
fn fix_chain_edges(conn: &rusqlite::Connection) -> Vec<(String, String, String)> {
    let mut statement = conn
        .prepare(
            "SELECT task_id, prerequisite_id, origin FROM task_edges WHERE origin = 'fix-chain'",
        )
        .expect("prepare edges");
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .expect("query edges");
    rows.collect::<Result<Vec<_>, _>>().expect("edge rows")
}

#[cfg(test)]
fn settlement_count(conn: &rusqlite::Connection, task_id: &str) -> usize {
    conn.query_row(
        "SELECT COUNT(*) FROM task_settlements WHERE task_id = ?1",
        rusqlite::params![task_id],
        |row| {
            row.get::<_, i64>(0)
                .map(|n| usize::try_from(n).expect("non-negative"))
        },
    )
    .expect("count settlements")
}

#[test]
fn blocked_settlement_creates_fix_card_hangs_edge_and_blocks_source_in_one_transaction() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let mut conn = open_task_db(file.path());
    let source = add_task_fixture(&conn, None, false);
    claim_fixture(&mut conn, &source.local_id);

    blocked_submit(&mut conn, &source.local_id, "外部依赖未交付");

    assert_eq!(status_of(&conn, &source.task_id), "blocked");
    let (fix_local_id, fix_title, fix_brief) = fix_card_of(&conn, &source.task_id);
    assert_eq!(fix_local_id, "fix-1");
    assert_eq!(fix_title, format!("修复 {}", source.local_id));
    assert_eq!(fix_brief.as_deref(), Some("外部依赖未交付"));

    let edges = fix_chain_edges(&conn);
    assert_eq!(edges.len(), 1, "exactly one fix-chain waiting edge");
    assert_eq!(edges[0].0, source.task_id, "edge task_id = source");
    let fix_id = task_id_of(&conn, "fix-1");
    assert_eq!(edges[0].1, fix_id, "edge prerequisite_id = fix card");

    assert_eq!(
        settlement_count(&conn, &source.task_id),
        1,
        "settlement row landed in the same transaction"
    );
    assert!(
        support::task_record_verbs(&conn, &source.task_id)
            .iter()
            .all(|(verb, _)| verb != "auto-block"),
        "source already blocked by the settlement transition: no self-loop auto-block record"
    );
}

#[test]
fn fix_card_completion_restores_blocked_source_to_pending() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let mut conn = open_task_db(file.path());
    let source = add_task_fixture(&conn, None, false);
    claim_fixture(&mut conn, &source.local_id);
    blocked_submit(&mut conn, &source.local_id, "外部依赖未交付");
    assert_eq!(status_of(&conn, &source.task_id), "blocked");
    claim_fixture(&mut conn, "fix-1");

    let outcome = success_submit(&mut conn, "fix-1");

    assert_eq!(
        outcome.restored,
        vec![forge_task::fixchain::RestoredTaskRef {
            task_id: source.task_id.clone(),
            slug: SLUG.to_owned(),
            local_id: source.local_id.clone(),
        }]
    );
    assert_eq!(
        status_of(&conn, &source.task_id),
        "pending",
        "修好即恢复：源任务回到待领取"
    );
    assert!(
        record_exists(
            &conn,
            &source.task_id,
            "auto-restore",
            "blocked",
            "pending",
            "core"
        ),
        "auto-restore 审计行落在源任务上"
    );
    assert_eq!(
        fix_chain_edges(&conn).len(),
        1,
        "等待边不删（满足 = 读时派生）"
    );
}

#[test]
fn fix_card_skipped_via_tool_transition_also_restores_blocked_source() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let mut conn = open_task_db(file.path());
    let source = add_task_fixture(&conn, None, false);
    claim_fixture(&mut conn, &source.local_id);
    blocked_submit(&mut conn, &source.local_id, "外部依赖未交付");
    assert_eq!(status_of(&conn, &source.task_id), "blocked");
    let fix_id = task_id_of(&conn, "fix-1");

    let outcome = transition_via_tool(
        &conn,
        &fixed_clock(),
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id: &fix_id,
            to_status: TaskStatus::Skipped,
            reason: "修复卡不再需要",
        },
    )
    .expect("tool-face skip of the fix card");

    assert_eq!(
        outcome.restored,
        vec![forge_task::fixchain::RestoredTaskRef {
            task_id: source.task_id.clone(),
            slug: SLUG.to_owned(),
            local_id: source.local_id.clone(),
        }]
    );
    assert_eq!(
        status_of(&conn, &source.task_id),
        "pending",
        "修复任务跳过同样触发恢复"
    );
    assert!(
        record_exists(
            &conn,
            &source.task_id,
            "auto-restore",
            "blocked",
            "pending",
            "core"
        ),
        "auto-restore 审计行落在源任务上"
    );
}

#[test]
fn blocked_waiter_with_unsatisfied_prerequisite_stays_blocked() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let mut conn = open_task_db(file.path());
    let source = add_task_fixture(&conn, None, false);
    claim_fixture(&mut conn, &source.local_id);
    blocked_submit(&mut conn, &source.local_id, "外部依赖未交付");
    let pending_other = add_task_fixture(&conn, None, false);
    let waiter = add_task(
        &conn,
        &fixed_clock(),
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "双前置等待者",
            brief: Some("等待修复卡与另一张未终态卡"),
            acceptance_criteria_json: None,
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &["fix-1", &pending_other.local_id],
            source_task: None,
            block_source: false,
        },
    )
    .expect("waiter card with two prerequisites");
    transition_via_tool(
        &conn,
        &fixed_clock(),
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id: &waiter.task_id,
            to_status: TaskStatus::Blocked,
            reason: "外部依赖未交付",
        },
    )
    .expect("waiter moved to blocked via tool face");
    claim_fixture(&mut conn, "fix-1");

    success_submit(&mut conn, "fix-1");

    assert_eq!(
        status_of(&conn, &source.task_id),
        "pending",
        "单前置（修复卡）等待者被恢复"
    );
    assert_eq!(
        status_of(&conn, &waiter.task_id),
        "blocked",
        "另一前置未到终态的等待者保持受阻"
    );
    assert!(
        !record_exists(
            &conn,
            &waiter.task_id,
            "auto-restore",
            "blocked",
            "pending",
            "core"
        ),
        "未恢复的等待者不写 auto-restore 行"
    );
}

#[test]
fn same_source_same_content_fix_request_reuses_the_live_settlement_card() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let mut conn = open_task_db(file.path());
    let source = add_task_fixture(&conn, None, false);
    claim_fixture(&mut conn, &source.local_id);
    blocked_submit(&mut conn, &source.local_id, "外部依赖未交付");
    let fix_id = task_id_of(&conn, "fix-1");
    let records_before = support::task_record_verbs(&conn, &fix_id);

    let review_derive_shaped = add_task(
        &conn,
        &fixed_clock(),
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "Fix: 修复链切片任务",
            brief: Some("外部依赖未交付"),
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
    .expect("same-content fix request");

    assert!(review_derive_shaped.reused, "同来源同内容命中复用");
    assert_eq!(review_derive_shaped.task_id, fix_id, "复用既有卡 fix-1");
    assert_eq!(review_derive_shaped.local_id, "fix-1");
    assert_eq!(fix_card_count(&conn), 1, "不新建 fix-2");
    assert_eq!(
        fix_chain_edges(&conn).len(),
        1,
        "复用不重复挂 fix-chain 等待边"
    );
    assert_eq!(
        support::task_record_verbs(&conn, &fix_id),
        records_before,
        "复用不追加审计行"
    );
    assert_eq!(
        status_of(&conn, &source.task_id),
        "blocked",
        "源任务状态不变"
    );
}

#[test]
fn same_source_different_content_fix_request_builds_a_new_card() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let mut conn = open_task_db(file.path());
    let source = add_task_fixture(&conn, None, false);
    claim_fixture(&mut conn, &source.local_id);
    blocked_submit(&mut conn, &source.local_id, "外部依赖未交付");

    let second = add_task(
        &conn,
        &fixed_clock(),
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "Fix: 修复链切片任务",
            brief: Some("另一个不同的受阻原因"),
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
    .expect("different-content fix request");

    assert!(!second.reused, "内容不同不命中复用");
    assert_eq!(second.local_id, "fix-2", "内容不同新建 fix-2");
    assert_eq!(fix_card_count(&conn), 2);
}

#[test]
fn settlement_after_terminal_fix_card_builds_a_new_card_not_reuse() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let mut conn = open_task_db(file.path());
    let source = add_task_fixture(&conn, None, false);
    claim_fixture(&mut conn, &source.local_id);
    blocked_submit(&mut conn, &source.local_id, "外部依赖未交付");
    transition_via_tool(
        &conn,
        &fixed_clock(),
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id: &task_id_of(&conn, "fix-1"),
            to_status: TaskStatus::Skipped,
            reason: "修复卡不再需要",
        },
    )
    .expect("skip fix-1");

    claim_fixture(&mut conn, &source.local_id);
    blocked_submit(&mut conn, &source.local_id, "外部依赖未交付");

    assert_eq!(
        fix_card_count(&conn),
        2,
        "终态修复卡不是复用候选，同内容也新建 fix-2"
    );
}

#[test]
fn disc_card_at_depth_over_limit_is_allowed_because_discussion_does_not_consume_depth() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let conn = open_task_db(file.path());

    let root = add_task_fixture(&conn, None, false);
    let mut source = root.local_id.clone();
    for _ in 0..6 {
        let card = add_task_fixture(&conn, Some(&source), true);
        source = card.local_id;
    }

    let disc = add_task(
        &conn,
        &fixed_clock(),
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "链尾商议",
            brief: Some("商议不占链深"),
            acceptance_criteria_json: None,
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: Some(&source),
            block_source: false,
        },
    )
    .expect("disc card at fix-depth 7 must be allowed");

    assert_eq!(disc.local_id, "disc-1");
    let disc_id = conn
        .query_row(
            "SELECT fix_of_task_id FROM task_tasks WHERE id = ?1",
            rusqlite::params![disc.task_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .expect("disc row");
    assert_eq!(
        disc_id,
        Some(
            conn.query_row(
                "SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
                rusqlite::params![PROJECT_KEY, SLUG, source],
                |row| row.get::<_, String>(0),
            )
            .expect("deepest fix card row")
        ),
        "disc card records its fix_of source without consuming depth"
    );
    assert_eq!(fix_chain_edges(&conn).len(), 6, "no new fix-chain edge");
}

#[test]
fn fix_chain_depth_exceeded_rejects_the_whole_blocked_settlement() {
    let file = tempfile::NamedTempFile::new().expect("temp db");
    let mut conn = open_task_db(file.path());

    let root = add_task_fixture(&conn, None, false);
    let mut source = root.local_id.clone();
    for _ in 0..6 {
        let card = add_task_fixture(&conn, Some(&source), true);
        source = card.local_id;
    }
    let deepest_local_id = source;
    let deepest_id = task_id_of(&conn, &deepest_local_id);
    claim_fixture(&mut conn, &deepest_local_id);
    let task_count_before = support::task_count(&conn);

    let error = submit(
        &mut conn,
        &fixed_clock(),
        &SubmitInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id: &deepest_local_id,
            result: SubmitResult::Blocked,
            summary: None,
            blocked: Some(BlockedInfo {
                reason: "修复链超限",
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
        },
    )
    .expect_err("depth 7 fix card must be rejected");

    assert_eq!(error.code(), "ERR_CHAIN_DEPTH_EXCEEDED");
    assert_eq!(
        status_of(&conn, &deepest_id),
        "in_progress",
        "rejected settlement must not move the source status"
    );
    assert_eq!(
        settlement_count(&conn, &deepest_id),
        0,
        "rejected settlement must not append a settlement row"
    );
    assert_eq!(
        support::task_count(&conn),
        task_count_before,
        "rejected fix card creation must not leave a new task row"
    );
    assert_eq!(fix_chain_edges(&conn).len(), 6, "chain edges unchanged");
}
