//! 读面三件：list_bugs 过滤/排序/分页、bug_stats 聚合与 total 一致性、get_bug 链上下文与轨迹。

mod support;

use forge_project::errors::ProjectError;
use forge_project::filter::ListSort;
use forge_project::repos::{BugStatus, CloseKind};
use forge_project::service::{
    BugOutcome, BugService, BugStatsInput, ListBugsInput, ResolveBugInput,
};
use support::write_fixtures::{
    FX_PROJECT, fx_bug_revisions, fx_bug_states, fx_bug_types_20, fx_bugs_n, fx_record_input,
    fx_recurrence_chain, fx_session, open_service,
};

fn list_input(status: &[BugStatus]) -> ListBugsInput<'_> {
    ListBugsInput {
        project_key: FX_PROJECT,
        status,
        search: None,
        error_types: &[],
        recurrence_only: None,
        sort: ListSort::Created,
        offset: 0,
        limit: None,
    }
}

fn stats_input<'a>(
    status: &'a [BugStatus],
    search: Option<&'a str>,
    error_types: &'a [String],
    recurrence_only: Option<bool>,
) -> BugStatsInput<'a> {
    BugStatsInput {
        project_key: FX_PROJECT,
        status,
        search,
        error_types,
        recurrence_only,
    }
}

fn dup_of(service: &BugService, target: &str) -> Result<String, ProjectError> {
    let duplicate = service
        .record_bug(
            &fx_record_input("duplicate of target", Some("dup")),
            &fx_session("fx", "fx"),
        )?
        .card
        .row
        .id;
    service.resolve_bug(
        &ResolveBugInput {
            project_key: FX_PROJECT.to_owned(),
            bug_id: duplicate.clone(),
            outcome: BugOutcome::Closed,
            close_kind: Some(CloseKind::Duplicate),
            close_reason: Some("same root cause".to_owned()),
            duplicate_of: Some(target.to_owned()),
            commit_hash: None,
            fix_approach: None,
            unresolved_reason: None,
        },
        &fx_session("fx", "fx"),
    )?;
    Ok(duplicate)
}

fn close_not_a_bug(service: &BugService, bug_id: &str) -> Result<(), ProjectError> {
    service.resolve_bug(
        &ResolveBugInput {
            project_key: FX_PROJECT.to_owned(),
            bug_id: bug_id.to_owned(),
            outcome: BugOutcome::Closed,
            close_kind: Some(CloseKind::NotABug),
            close_reason: Some("target closed after the fact".to_owned()),
            commit_hash: None,
            fix_approach: None,
            unresolved_reason: None,
            duplicate_of: None,
        },
        &fx_session("fx", "fx"),
    )?;
    Ok(())
}

#[test]
fn list_bugs_query_plan_hits_status_index() {
    use std::iter;

    use rusqlite::params_from_iter;

    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    fx_bug_types_20(&service);

    let status_cases: Vec<Vec<BugStatus>> = vec![
        vec![],
        vec![BugStatus::Open],
        vec![BugStatus::Open, BugStatus::Closed],
    ];
    let conn = service.shared_conn();
    let guard = conn.lock().expect("fixture conn lock");
    for statuses in &status_cases {
        let selected: &[BugStatus] = if statuses.is_empty() {
            &forge_project::repos::ALL_BUG_STATUSES
        } else {
            statuses
        };
        let sql = forge_project::repos::list_bugs_sql(statuses);
        let binds: Vec<&str> = iter::once(FX_PROJECT)
            .chain(selected.iter().map(|status| status.as_str()))
            .collect();
        let mut statement = guard
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .expect("prepare explain");
        let details: Vec<String> = statement
            .query_map(params_from_iter(binds.iter()), |row| row.get(3))
            .expect("run explain")
            .collect::<Result<Vec<_>, _>>()
            .expect("explain rows");
        let plan = details.join("\n");
        assert!(
            plan.contains("idx_project_bugs_status"),
            "list_bugs 热路径必须命中 idx_project_bugs_status，计划：{plan}"
        );
        assert!(
            !plan.contains("SCAN project_bugs"),
            "list_bugs 热路径禁止全表扫描，计划：{plan}"
        );
    }
}

#[test]
fn list_bugs_empty_filter_returns_all_and_total_is_stable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let ids = fx_bug_types_20(&service);
    assert_eq!(ids.len(), 24);

    let page = service.list_bugs(&list_input(&[])).expect("list");
    assert_eq!(page.total, 24);
    assert_eq!(page.cards.len(), 24);

    let paged = ListBugsInput {
        offset: 2,
        limit: Some(5),
        ..list_input(&[])
    };
    let page = service.list_bugs(&paged).expect("list");
    assert_eq!(page.total, 24, "total does not follow offset/limit");
    assert_eq!(page.cards.len(), 5);

    let beyond = ListBugsInput {
        offset: 99,
        ..list_input(&[])
    };
    let page = service.list_bugs(&beyond).expect("list");
    assert_eq!(page.total, 24, "total unchanged when offset beyond");
    assert!(page.cards.is_empty(), "offset beyond = empty page");
}

#[test]
fn list_bugs_filters_by_status_set() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    fx_bug_states(&service);
    fx_bug_types_20(&service);

    let fixed = service
        .list_bugs(&list_input(&[BugStatus::Fixed]))
        .expect("list");
    assert_eq!(fixed.total, 1);
    assert_eq!(fixed.cards[0].row.summary, "state fixed");

    let terminal = service
        .list_bugs(&list_input(&[BugStatus::Fixed, BugStatus::Closed]))
        .expect("list");
    assert_eq!(terminal.total, 2);

    let open = service
        .list_bugs(&list_input(&[BugStatus::Open]))
        .expect("list");
    assert_eq!(open.total, 24);
}

#[test]
fn list_bugs_keyword_hits_seven_texts_status_label_and_close_reason() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    fx_bug_states(&service);
    fx_bug_types_20(&service);

    let cases: [(&str, u64); 4] = [
        ("STATE", 3),
        ("desc of bug 07", 1),
        ("works as intended", 1),
        ("no-such-needle-xyz", 0),
    ];
    for (term, expected) in cases {
        let page = ListBugsInput {
            search: Some(term),
            ..list_input(&[])
        };
        let page = service.list_bugs(&page).expect("list");
        assert_eq!(page.total, expected, "search {term:?}");
    }
}

#[test]
fn list_bugs_filters_by_error_type_set() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    fx_bug_types_20(&service);

    let timeout: Vec<String> = vec!["timeout".to_owned()];
    let page = ListBugsInput {
        error_types: &timeout,
        ..list_input(&[])
    };
    let page = service.list_bugs(&page).expect("list");
    assert_eq!(page.total, 4);

    let mixed: Vec<String> = vec!["timeout".to_owned(), "lint".to_owned()];
    let page = ListBugsInput {
        error_types: &mixed,
        ..list_input(&[])
    };
    let page = service.list_bugs(&page).expect("list");
    assert_eq!(page.total, 7);

    let unknown: Vec<String> = vec!["no-such-label".to_owned()];
    let page = ListBugsInput {
        error_types: &unknown,
        ..list_input(&[])
    };
    let page = service.list_bugs(&page).expect("list");
    assert_eq!(page.total, 0);
}

#[test]
fn list_bugs_recurrence_only_splits_chains_by_full_edge_count() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    fx_recurrence_chain(&service);
    fx_bug_types_20(&service);

    let recurrence = ListBugsInput {
        recurrence_only: Some(true),
        ..list_input(&[])
    };
    let page = service.list_bugs(&recurrence).expect("list");
    assert_eq!(page.total, 3, "non-root entries of two chains");
    let with_parent = page
        .cards
        .iter()
        .filter(|c| c.row.recurrence_of.is_some())
        .count();
    assert_eq!(with_parent, 3);

    let first_only = ListBugsInput {
        recurrence_only: Some(false),
        ..list_input(&[])
    };
    let page = service.list_bugs(&first_only).expect("list");
    assert_eq!(page.total, 24 + 2);
    let without_parent = page
        .cards
        .iter()
        .filter(|c| c.row.recurrence_of.is_none())
        .count();
    assert_eq!(without_parent, 26);
}

#[test]
fn list_bugs_limit_defaults_to_30_adjustable_and_converges_to_bounds() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    fx_bugs_n(&service, 105);

    let default_page = service.list_bugs(&list_input(&[])).expect("list");
    assert_eq!(default_page.total, 105);
    assert_eq!(
        default_page.cards.len(),
        30,
        "no limit = default page of 30"
    );

    let small = ListBugsInput {
        limit: Some(5),
        ..list_input(&[])
    };
    assert_eq!(service.list_bugs(&small).expect("list").cards.len(), 5);

    let large = ListBugsInput {
        limit: Some(40),
        ..list_input(&[])
    };
    assert_eq!(service.list_bugs(&large).expect("list").cards.len(), 40);

    let zero = ListBugsInput {
        limit: Some(0),
        ..list_input(&[])
    };
    assert_eq!(
        service.list_bugs(&zero).expect("list").cards.len(),
        1,
        "limit 0 converges to lower bound"
    );

    let oversized = ListBugsInput {
        limit: Some(500),
        ..list_input(&[])
    };
    assert_eq!(
        service.list_bugs(&oversized).expect("list").cards.len(),
        100,
        "limit 500 converges to upper bound"
    );

    let last_page = ListBugsInput {
        offset: 100,
        limit: Some(500),
        ..list_input(&[])
    };
    let page = service.list_bugs(&last_page).expect("list");
    assert_eq!(
        page.cards.len(),
        5,
        "clamped limit still paginates with offset"
    );
}

#[test]
fn list_bugs_sort_active_keeps_open_bugs_before_terminal() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    fx_bug_states(&service);
    fx_bug_types_20(&service);

    let page = ListBugsInput {
        sort: ListSort::Active,
        ..list_input(&[])
    };
    let page = service.list_bugs(&page).expect("list");
    assert_eq!(page.total, 27);
    let first_terminal = page
        .cards
        .iter()
        .position(|c| c.row.bug_status != BugStatus::Open)
        .expect("terminal present");
    assert_eq!(first_terminal, 24, "24 open bugs precede three terminals");
    for card in &page.cards[first_terminal..] {
        assert_ne!(card.row.bug_status, BugStatus::Open);
    }
}

fn stats_total(service: &BugService, status: &[BugStatus]) -> Result<u64, ProjectError> {
    Ok(service.list_bugs(&list_input(status))?.total)
}

#[test]
fn bug_stats_aggregates_three_groups() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    fx_bug_states(&service);
    fx_bug_types_20(&service);

    let stats = service
        .bug_stats(&stats_input(&[], None, &[], None))
        .expect("stats");
    assert_eq!(stats.by_status.get(&BugStatus::Open), Some(&24));
    assert_eq!(stats.by_status.get(&BugStatus::Fixed), Some(&1));
    assert_eq!(stats.by_status.get(&BugStatus::Closed), Some(&1));
    assert_eq!(stats.by_status.get(&BugStatus::Unresolved), Some(&1));
    assert_eq!(
        stats.by_status.values().sum::<u64>(),
        stats_total(&service, &[]).expect("stats_total")
    );

    let timeout = stats
        .by_error_type
        .iter()
        .find(|a| a.error_type == "timeout")
        .expect("timeout aggregate");
    assert_eq!(timeout.total, 4);
    assert_eq!(timeout.open, 4);
    assert_eq!(timeout.fixed, 0);
    assert_eq!(timeout.last_seen_at, "2026-01-01T00:00:00+00:00");

    let rec = stats.recurrence;
    assert_eq!(rec.recurrence, 0);
    assert_eq!(rec.first_occurrence, 27);

    let by_total_desc: Vec<u64> = stats.by_error_type.iter().map(|a| a.total).collect();
    let mut sorted = by_total_desc.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(by_total_desc, sorted, "aggregates ordered by total desc");
}

type FilterCombo<'a> = (&'a [BugStatus], Option<&'a str>, &'a [String], Option<bool>);

fn read_filter<'a>(
    statuses: &'a [BugStatus],
    search: Option<&'a str>,
    error_types: &'a [String],
    recurrence_only: Option<bool>,
) -> forge_project::repos::BugReadFilter<'a> {
    forge_project::repos::BugReadFilter {
        project_key: FX_PROJECT,
        statuses,
        search,
        error_types,
        recurrence_only,
    }
}

/// 读面 SQL 下推守卫：筛选 / 排序 / 分页 / 聚合全部在 SQL 侧完成，
/// 计划禁全表扫描、排序 tiebreak 用 rowid 而非 UUID id。
#[test]
fn read_face_sql_pushes_filter_sort_and_aggregation_down() {
    use forge_project::filter::ListSort;
    use forge_project::repos::{BugStatus, bug_stats_read_sql, list_bugs_read_sql};
    use rusqlite::params_from_iter;

    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let conn = service.shared_conn();
    let guard = conn.lock().expect("fixture conn lock");

    let timeout: Vec<String> = vec!["timeout".to_owned()];
    let statuses = [BugStatus::Open];
    let filter = read_filter(&statuses, Some("  Needle X  "), &timeout, Some(true));
    let (list_sql, list_binds) = list_bugs_read_sql(&filter, ListSort::Active);
    assert!(list_sql.contains("ORDER BY"), "排序下推 SQL：{list_sql}");
    assert!(list_sql.contains("rowid"), "tiebreak 用 rowid：{list_sql}");
    assert!(
        !list_sql.contains(" id DESC"),
        "禁 UUID id tiebreak：{list_sql}"
    );
    assert!(list_sql.contains("LIMIT"), "分页窗口下推 SQL：{list_sql}");
    assert_eq!(
        list_binds.len(),
        12 + 1 + 1 + 1,
        "search 列 ×12（含 id / commit_hash）+ status + 类型 + 复发"
    );
    assert!(
        list_sql.contains("lower_unicode"),
        "大小写折叠双侧下推 SQL：{list_sql}"
    );
    assert!(list_sql.contains("ESCAPE"), "通配符字面转义：{list_sql}");
    assert_eq!(
        list_binds.last().map(String::as_str),
        Some("%Needle X%"),
        "bind 保持原 needle（折叠由 lower_unicode 在 SQL 侧完成）"
    );

    let plan_of = |sql: &str, binds: &[String]| {
        let mut statement = guard
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .expect("prepare explain");
        let details: Vec<String> = statement
            .query_map(params_from_iter(binds.iter()), |row| row.get(3))
            .expect("run explain")
            .collect::<Result<Vec<_>, _>>()
            .expect("explain rows");
        details.join("\n")
    };
    let mut list_plan_binds = list_binds.clone();
    list_plan_binds.push("0".to_owned());
    list_plan_binds.push("0".to_owned());
    let plan = plan_of(&list_sql, &list_plan_binds);
    assert!(
        plan.contains("idx_project_bugs_status"),
        "读面热路径命中状态索引，计划：{plan}"
    );
    assert!(
        !plan.contains("SCAN project_bugs"),
        "禁全表扫描，计划：{plan}"
    );

    let (stats_sqls, stats_binds) = bug_stats_read_sql(&filter);
    assert_eq!(stats_sqls.len(), 3, "状态聚合 + 类型聚合 + 复发计数");
    for (sql, binds) in stats_sqls.iter().zip(stats_binds.iter()) {
        assert!(
            sql.contains("GROUP BY") || sql.contains("COUNT"),
            "聚合下推：{sql}"
        );
        let plan = plan_of(sql, binds);
        assert!(
            !plan.contains("SCAN project_bugs"),
            "聚合禁全表扫描，计划：{plan}"
        );
    }
}

#[test]
fn bug_stats_matches_list_bugs_total_across_filter_combinations() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    fx_bug_states(&service);
    fx_bug_types_20(&service);
    fx_recurrence_chain(&service);

    let timeout: Vec<String> = vec!["timeout".to_owned()];
    let lint: Vec<String> = vec!["lint".to_owned(), "chain".to_owned()];
    let combos: Vec<FilterCombo> = vec![
        (&[], None, &[], None),
        (&[BugStatus::Open], None, &[], None),
        (&[BugStatus::Fixed], None, &[], None),
        (&[BugStatus::Closed, BugStatus::Unresolved], None, &[], None),
        (&[], Some("bug 0"), &[], None),
        (&[], Some("root"), &[], None),
        (&[], None, &timeout, None),
        (&[BugStatus::Open], None, &lint, None),
        (&[], None, &[], Some(true)),
        (&[BugStatus::Open], None, &[], Some(true)),
        (&[], None, &[], Some(false)),
        (&[], Some("state"), &[], Some(false)),
    ];

    for (status, search, error_types, recurrence_only) in combos {
        let page_input = ListBugsInput {
            status,
            search,
            error_types,
            recurrence_only,
            ..list_input(&[])
        };
        let page = service.list_bugs(&page_input).expect("list");
        let stats = service
            .bug_stats(&stats_input(status, search, error_types, recurrence_only))
            .expect("stats");
        assert_eq!(
            stats.by_status.values().sum::<u64>(),
            page.total,
            "status={status:?} search={search:?} error_types={error_types:?} recurrence_only={recurrence_only:?}"
        );
        assert_eq!(
            stats.recurrence.recurrence + stats.recurrence.first_occurrence,
            page.total,
            "recurrence split matches filtered set"
        );
    }
}

#[test]
fn get_bug_returns_revisions_ascending_with_fields_and_notes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let bug_id = fx_bug_revisions(&service);

    let response = service.get_bug(&bug_id).expect("get");
    assert_eq!(response.card.row.id, bug_id);
    assert!(response.chain.is_none(), "isolated bug has no chain");
    assert_eq!(response.duplicate_target_closed, None);
    assert_eq!(response.revisions.len(), 2);
    let seqs: Vec<i64> = response
        .revisions
        .iter()
        .map(|r| r.row.revision_seq)
        .collect();
    assert_eq!(seqs, vec![1, 2], "revision_seq ascending");
    let notes: Vec<&str> = response
        .revisions
        .iter()
        .map(|r| r.row.note.as_str())
        .collect();
    assert_eq!(notes, vec!["first note", "second note"]);
    let fields: Vec<Vec<&str>> = response
        .revisions
        .iter()
        .map(|r| r.fields_changed.iter().map(String::as_str).collect())
        .collect();
    assert_eq!(fields, vec![vec!["summary"], vec!["actual"]]);
}

#[test]
fn get_bug_returns_chain_context_for_recurrence_member() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let ids = fx_recurrence_chain(&service);
    let [root1, child1, grand1, _root2, _child2] = ids.as_slice() else {
        panic!("fixture ids");
    };

    let response = service.get_bug(child1).expect("get child");
    let chain = response.chain.as_ref().expect("chain context");
    assert_eq!(chain.length, 3);
    assert_eq!(response.card.row.id, *child1);
    assert_eq!(chain.entries[chain.current_index].row.id, *child1);
    let entry_ids: Vec<&str> = chain.entries.iter().map(|c| c.row.id.as_str()).collect();
    assert!(entry_ids.contains(&root1.as_str()));
    assert!(entry_ids.contains(&grand1.as_str()));
}

#[test]
fn get_bug_marks_duplicate_target_closed_without_cascade() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let target = service
        .record_bug(
            &fx_record_input("dup target", Some("dup")),
            &fx_session("fx", "fx"),
        )
        .expect("record target")
        .card
        .row
        .id;
    let duplicate = dup_of(&service, &target).expect("duplicate fixture");

    let before = service.get_bug(&duplicate).expect("get duplicate");
    assert_eq!(
        before.duplicate_target_closed, None,
        "no mark while target open"
    );

    close_not_a_bug(&service, &target).expect("close fixture");

    let after = service.get_bug(&duplicate).expect("get duplicate");
    assert_eq!(
        after.duplicate_target_closed,
        Some(target.clone()),
        "marked by live lookup after target closed, no cascade"
    );
    let target_view = service.get_bug(&target).expect("get target");
    assert_eq!(target_view.duplicate_target_closed, None);
}

#[test]
fn get_bug_missing_id_is_typed_not_found() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = open_service(dir.path());
    let error = service
        .get_bug("00000000-0000-4000-8000-000000000000")
        .expect_err("missing bug");
    assert_eq!(error.code(), "ERR_BUG_NOT_FOUND");
}
