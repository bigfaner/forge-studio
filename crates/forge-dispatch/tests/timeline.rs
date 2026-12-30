//! `list_timeline` 三源合并集成测：真实临时库（spec + task-loop + forge-studio 三域同链），
//! 经生产写径（SpecService 流转 / add_task 审计行 / EventLog 只追加）造三源数据，
//! 断言归并排序稳定、同刻并列按插入序（ord）决胜而非 uuid 词序、过滤生效、分页不重不漏、跨项目隔离。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::sync::Arc;

use chrono::{DateTime, Utc};
use forge_dispatch::events::{DispatchAppend, EventLog, EventType};
use forge_dispatch::migrations::STUDIO_DOMAIN;
use forge_dispatch::timeline::{
    SQL_DISPATCH_AND_TASK_RECORDS, TimelineFilter, TimelinePage, TimelineRow, TimelineStream,
    list_audit, list_timeline,
};
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_task::add::{AddTaskInput, add_task};
use rusqlite::params;

mod support;

use support::{FixedClock, KERNEL_TASK_VERBS, i64_rows, open_forge_db};

const KEY: &str = "Z-project-timeline@deadbeef";
const OTHER_KEY: &str = "Z-project-other@cafebabe";
const NOW: DateTime<Utc> = match DateTime::from_timestamp(1_768_100_000, 0) {
    Some(t) => t,
    None => panic!("常数时间戳构造失败"),
};

fn clock_at(seconds: i64) -> FixedClock {
    FixedClock(NOW + chrono::Duration::seconds(seconds))
}

struct Harness {
    _dir: tempfile::TempDir,
    writer: FsDocWriter,
    shared: forge_db::SharedConn,
    spec: SpecService,
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let shared = open_forge_db(&dir.path().join("forge.db"));
        let spec = SpecService::from_shared(Arc::clone(&shared));
        let writer = FsDocWriter {
            project_root: dir.path().to_path_buf(),
        };
        Self {
            _dir: dir,
            writer,
            shared,
            spec,
        }
    }

    fn seed_spec_transitions(&self) {
        let spec = self
            .spec
            .create_spec(
                &CreateSpecInput {
                    project_key: KEY.to_owned(),
                    slug: "timeline-spec".to_owned(),
                    title: "规格甲".to_owned(),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "目标一".to_owned(),
                        brief: None,
                        acs: vec!["判据 A".to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: None,
                },
                &self.writer,
                clock_at(1).0,
            )
            .expect("create spec");
        for (sec, title) in [(2, "流转甲"), (5, "流转乙"), (6, "流转丙")] {
            self.spec
                .transition_spec(
                    &TransitionSpecInput {
                        project_key: KEY.to_owned(),
                        slug: spec.slug.clone(),
                        to: match title {
                            "流转甲" => forge_spec::machines::SpecStatus::AwaitingApproval,
                            "流转乙" => forge_spec::machines::SpecStatus::Approved,
                            _ => forge_spec::machines::SpecStatus::InProgress,
                        },
                        note: None,
                        actor: TransitionActor::PluginTool,
                    },
                    &self.writer,
                    clock_at(sec).0,
                )
                .expect("spec transition");
        }
    }

    fn seed_dispatch_events(&self) {
        let guard = self.shared.lock().expect("lock shared conn");
        let clock_run = clock_at(4);
        let log = EventLog::new(&guard, &clock_run);
        log.append(&DispatchAppend {
            project_key: KEY.to_owned(),
            slug: Some("timeline-container".to_owned()),
            event_type: EventType::RunOpened,
            entity_id: Some("run-1".to_owned()),
            session_id: Some("claude-code:s1".to_owned()),
            payload: serde_json::json!({ "agent": "claude-code" }),
        })
        .expect("append run event");
        let clock_attempt = clock_at(6);
        let log = EventLog::new(&guard, &clock_attempt);
        log.append(&DispatchAppend {
            project_key: KEY.to_owned(),
            slug: Some("timeline-container".to_owned()),
            event_type: EventType::AttemptClaimed,
            entity_id: Some("attempt-1".to_owned()),
            session_id: Some("claude-code:s2".to_owned()),
            payload: serde_json::json!({ "local_id": "01" }),
        })
        .expect("append attempt event");
    }

    fn seed_task_record(&self, project_key: &str, title: &str, at: i64) {
        let guard = self.shared.lock().expect("lock shared conn");
        add_task(
            &guard,
            &clock_at(at),
            &AddTaskInput {
                project_key,
                slug: "timeline-container",
                title,
                brief: None,
                acceptance_criteria_json: None,
                priority: None,
                tiers_json: None,
                scope_json: None,
                context_json: None,
                depends_on: &[],
                source_task: None,
                block_source: false,
            },
        )
        .expect("add task writes task_record");
    }

    fn spec_transition_rows(
        &self,
        project_key: &str,
    ) -> Vec<forge_spec::service::ProjectTransitionRow> {
        self.spec
            .list_project_transitions(project_key, 0, 10_000)
            .expect("list project transitions")
    }

    fn all_rows(&self, project_key: &str) -> Vec<TimelineRow> {
        let transitions = self.spec_transition_rows(project_key);
        let guard = self.shared.lock().expect("lock shared conn");
        list_timeline(
            &guard,
            &transitions,
            project_key,
            &TimelineFilter::all(),
            0,
            u64::MAX,
        )
        .expect("list timeline")
        .rows
    }
}

fn page(harness: &Harness, project_key: &str, offset: u64, limit: u64) -> TimelinePage {
    let transitions = harness.spec_transition_rows(project_key);
    let guard = harness.shared.lock().expect("lock shared conn");
    list_timeline(
        &guard,
        &transitions,
        project_key,
        &TimelineFilter::all(),
        offset,
        limit,
    )
    .expect("timeline page")
}

#[test]
fn merges_three_sources_in_desc_order_with_total() {
    let h = Harness::new();
    h.seed_spec_transitions();
    h.seed_task_record(KEY, "任务甲", 3);
    h.seed_dispatch_events();
    h.seed_task_record(OTHER_KEY, "他项目任务", 7);

    let rows = h.all_rows(KEY);
    assert_eq!(
        rows.len(),
        h.spec_transition_rows(KEY).len() + 2 + 1,
        "spec 流转 + 两条 dispatch 事件 + 一条 task_record"
    );
    assert!(
        rows.windows(2)
            .all(|pair| newest_first(&pair[0], &pair[1]).is_le()),
        "全行集按 (created_at DESC, ord DESC) 稳定排序"
    );

    let labels: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| (r.stream_label.as_str(), r.kind.as_str()))
        .collect();
    assert!(labels.contains(&("run", "run.opened")));
    assert!(labels.contains(&("attempt", "attempt.claimed")));
    assert!(labels.contains(&("task-record", "add")));
    assert!(
        labels.iter().any(|(_, kind)| kind.contains("→")),
        "spec 流转 kind 为 from→to"
    );
    assert!(
        rows.iter().all(|r| r.source != TimelineStream::TaskRecord
            || KERNEL_TASK_VERBS.contains(&r.kind.as_str())),
        "task-record 行 kind 落内核动词词表"
    );

    let transitions = h.spec_transition_rows(KEY);
    let total_and_len = {
        let guard = h.shared.lock().expect("lock shared conn");
        let page = list_timeline(
            &guard,
            &transitions,
            KEY,
            &TimelineFilter::all(),
            0,
            u64::MAX,
        )
        .expect("full page");
        (total_usize(page.total), page.rows.len())
    };
    assert_eq!(
        total_and_len,
        (rows.len(), rows.len()),
        "total = 过滤后全行集行数"
    );

    assert_eq!(h.all_rows(OTHER_KEY).len(), 1, "跨项目行不串流");
}

#[test]
fn same_instant_cross_source_rows_tiebreak_by_insertion_order() {
    let h = Harness::new();
    h.seed_task_record(KEY, "同秒任务", 6);
    h.seed_dispatch_events();
    // spec 流转丙已在 ts6（Harness::seed_spec_transitions）。
    h.seed_spec_transitions();

    let rows = h.all_rows(KEY);
    let same_instant: Vec<&TimelineRow> = rows
        .iter()
        .filter(|r| {
            r.created_at
                == clock_at(6)
                    .0
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        })
        .collect();
    assert_eq!(same_instant.len(), 3, "同秒三源各一条都入面");
    assert_eq!(
        same_instant
            .iter()
            .map(|r| r.source)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3,
        "同秒行跨 dispatch / task-record / spec 三源"
    );
    assert!(
        same_instant
            .windows(2)
            .all(|pair| pair[0].ord >= pair[1].ord),
        "同刻并列按插入序 ord 倒序决胜，uuid 词序不参与"
    );
    let reread = h.all_rows(KEY);
    let same_ids: Vec<&str> = same_instant.iter().map(|r| r.id.as_str()).collect();
    let reread_ids: Vec<&str> = reread
        .iter()
        .filter(|r| same_ids.contains(&r.id.as_str()))
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(same_ids, reread_ids, "同刻并列序跨读取稳定");
}

#[test]
fn stream_and_kind_filters_narrow_the_page() {
    let h = Harness::new();
    h.seed_spec_transitions();
    h.seed_task_record(KEY, "任务甲", 3);
    h.seed_dispatch_events();

    let transitions = h.spec_transition_rows(KEY);
    let guard = h.shared.lock().expect("lock shared conn");

    let spec_only = list_timeline(
        &guard,
        &transitions,
        KEY,
        &TimelineFilter {
            streams: vec![TimelineStream::SpecTransition],
            kinds: Vec::new(),
        },
        0,
        u64::MAX,
    )
    .expect("spec-only page");
    assert!(
        spec_only
            .rows
            .iter()
            .all(|r| r.source == TimelineStream::SpecTransition && r.stream_label == "spec")
    );
    assert_eq!(total_usize(spec_only.total), transitions.len());
    assert_eq!(spec_only.rows.len(), transitions.len());

    let kind_only = list_timeline(
        &guard,
        &transitions,
        KEY,
        &TimelineFilter {
            streams: Vec::new(),
            kinds: vec!["run.opened".to_owned()],
        },
        0,
        u64::MAX,
    )
    .expect("kind-only page");
    assert_eq!(kind_only.total, 1);
    assert_eq!(kind_only.rows[0].stream_label, "run");

    let both = list_timeline(
        &guard,
        &transitions,
        KEY,
        &TimelineFilter {
            streams: vec![TimelineStream::Dispatch],
            kinds: vec!["run.opened".to_owned()],
        },
        0,
        u64::MAX,
    )
    .expect("stream+kind page");
    assert_eq!(both.total, 1);

    let nothing = list_timeline(
        &guard,
        &transitions,
        KEY,
        &TimelineFilter {
            streams: vec![TimelineStream::TaskRecord],
            kinds: vec!["run.opened".to_owned()],
        },
        0,
        u64::MAX,
    )
    .expect("disjoint filter page");
    assert_eq!(nothing.total, 0, "stream 与 kind 交集为空 → 空页");
}

#[test]
fn pagination_concatenates_without_overlap_or_gap() {
    let h = Harness::new();
    h.seed_spec_transitions();
    h.seed_task_record(KEY, "任务甲", 3);
    h.seed_dispatch_events();

    let full = h.all_rows(KEY);
    let mut paged: Vec<TimelineRow> = Vec::new();
    let mut offset = 0u64;
    loop {
        let page = page(&h, KEY, offset, 2);
        assert_eq!(total_usize(page.total), full.len(), "total 恒为全行集行数");
        let page_len = page.rows.len();
        paged.extend(page.rows);
        if page_len < 2 {
            break;
        }
        offset += 2;
    }
    assert_eq!(paged, full, "逐页拼接 == 全量：不重不漏");

    let beyond = page(&h, KEY, 100, 10);
    assert_eq!(beyond.rows.len(), 0, "offset 超界 → 空页");
    assert_eq!(total_usize(beyond.total), full.len(), "超界空页仍带 total");
}

#[test]
fn audit_face_excludes_spec_transitions_and_keeps_task_and_dispatch_rows() {
    let h = Harness::new();
    h.seed_spec_transitions();
    h.seed_task_record(KEY, "审计任务", 3);
    h.seed_dispatch_events();

    let guard = h.shared.lock().expect("lock shared conn");
    let audit = list_audit(&guard, KEY, 0, u64::MAX).expect("audit page");

    let sources: std::collections::BTreeSet<_> = audit.rows.iter().map(|r| r.source).collect();
    assert_eq!(
        sources,
        std::collections::BTreeSet::from([TimelineStream::Dispatch, TimelineStream::TaskRecord]),
        "审计面只含 task-record 与 dispatch 两源"
    );
    assert_eq!(
        total_usize(audit.total),
        3,
        "spec 流转三行不入审计面，total 只计任务与调度记录"
    );
    assert!(
        audit.rows.iter().all(|r| r.created_at
            != clock_at(2)
                .0
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
        "spec 流转时刻的行不入审计面"
    );
    assert!(
        audit
            .rows
            .windows(2)
            .all(|pair| newest_first(&pair[0], &pair[1]).is_le()),
        "审计面同 (created_at DESC, ord DESC) 排序"
    );

    let one_row = list_audit(&guard, KEY, 1, 1).expect("audit offset page");
    assert_eq!(
        one_row.rows[0], audit.rows[1],
        "审计面分页窗口与全量行集一致"
    );
}

#[test]
fn audit_face_same_instant_rows_tiebreak_by_insertion_order() {
    let h = Harness::new();
    h.seed_task_record(KEY, "同秒审计任务", 6);
    h.seed_dispatch_events();

    let guard = h.shared.lock().expect("lock shared conn");
    let audit = list_audit(&guard, KEY, 0, u64::MAX).expect("audit page");
    let same_instant: Vec<&TimelineRow> = audit
        .rows
        .iter()
        .filter(|r| {
            r.created_at
                == clock_at(6)
                    .0
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        })
        .collect();
    assert_eq!(same_instant.len(), 2, "同秒任务与调度记录都入审计面");
    assert!(
        same_instant[0].ord > same_instant[1].ord,
        "同刻跨源按插入序 ord 倒序稳定 tiebreak，uuid 词序不参与"
    );
}

#[test]
fn timeline_rows_carry_written_actor_for_task_records_and_none_elsewhere() {
    let h = Harness::new();
    h.seed_spec_transitions();
    h.seed_task_record(KEY, "审计任务", 3);
    h.seed_dispatch_events();

    let transitions = h.spec_transition_rows(KEY);
    let guard = h.shared.lock().expect("lock shared conn");
    let audit = list_audit(&guard, KEY, 0, u64::MAX).expect("audit page");

    let record = audit
        .rows
        .iter()
        .find(|r| r.source == TimelineStream::TaskRecord)
        .expect("task-record row");
    assert_eq!(
        record.actor.as_deref(),
        Some("plugin-tool"),
        "list_audit 行 actor 与写入的 AuditAppend.actor 一致"
    );
    let dispatch = audit
        .rows
        .iter()
        .find(|r| r.source == TimelineStream::Dispatch)
        .expect("dispatch row");
    assert_eq!(dispatch.actor, None, "dispatch 事件行 actor 为 None");

    let timeline = list_timeline(
        &guard,
        &transitions,
        KEY,
        &TimelineFilter::all(),
        0,
        u64::MAX,
    )
    .expect("timeline page");
    let spec = timeline
        .rows
        .iter()
        .find(|r| r.source == TimelineStream::SpecTransition)
        .expect("spec transition row");
    assert_eq!(spec.actor, None, "spec 流转行 actor 为 None");
}

fn newest_first(a: &TimelineRow, b: &TimelineRow) -> std::cmp::Ordering {
    b.created_at
        .cmp(&a.created_at)
        .then_with(|| b.ord.cmp(&a.ord))
}

fn total_usize(total: u64) -> usize {
    usize::try_from(total).expect("total 为行集长度，不越 usize")
}

#[test]
fn open_shared_wiring_keeps_studio_domain_anchor() {
    let h = Harness::new();
    let guard = h.shared.lock().expect("lock shared conn");
    let versions = i64_rows(
        &guard,
        &format!(
            "SELECT version FROM schema_meta WHERE domain = '{STUDIO_DOMAIN}' ORDER BY version"
        ),
    );
    assert_eq!(
        versions,
        [1, 2, 3],
        "studio 域版本链 v1→v3（v2 = timeline 取证索引）"
    );
}

/// 索引取证：两 SQL 源查询里 dispatch_events 分支必须命中 v2 timeline 索引、
/// 禁全表扫描；task_records 分支允许顺序扫描（其域迁移指纹冻结不加索引）。
#[test]
fn dispatch_source_query_hits_timeline_index_and_merges_two_sources_sorted() {
    let h = Harness::new();
    h.seed_spec_transitions();
    h.seed_task_record(KEY, "任务甲", 3);
    h.seed_dispatch_events();

    {
        let guard = h.shared.lock().expect("lock shared conn");
        let mut statement = guard
            .prepare(&format!(
                "EXPLAIN QUERY PLAN {SQL_DISPATCH_AND_TASK_RECORDS}"
            ))
            .expect("prepare explain");
        let details: Vec<String> = statement
            .query_map(params![KEY], |row| row.get::<_, String>(3))
            .expect("run explain")
            .collect::<Result<Vec<_>, _>>()
            .expect("explain rows");
        let joined = details.join("\n");
        assert!(
            joined.contains("idx_dispatch_events_timeline"),
            "dispatch_events 源必须命中 v2 timeline 索引，计划：{joined}"
        );
        assert!(
            !joined.contains("SCAN dispatch_events"),
            "dispatch_events 源禁止全表扫描，计划：{joined}"
        );
    }

    let timeline_rows = h.all_rows(KEY);
    assert!(
        timeline_rows
            .windows(2)
            .all(|pair| newest_first(&pair[0], &pair[1]).is_le()),
        "list_timeline 三源合并按 (created_at DESC, ord DESC) 排序"
    );

    let guard = h.shared.lock().expect("lock shared conn");
    let audit = list_audit(&guard, KEY, 0, u64::MAX).expect("audit page");
    let audit_two_sources: std::collections::BTreeSet<_> =
        audit.rows.iter().map(|r| r.source).collect();
    assert_eq!(
        audit_two_sources,
        std::collections::BTreeSet::from([TimelineStream::Dispatch, TimelineStream::TaskRecord]),
        "list_audit 两 SQL 源齐全"
    );
    assert!(
        audit
            .rows
            .windows(2)
            .all(|pair| newest_first(&pair[0], &pair[1]).is_le()),
        "list_audit 两源合并按 (created_at DESC, ord DESC) 排序"
    );
}
