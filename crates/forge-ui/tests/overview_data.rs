//! 概览读面装配集成测（studio-project-list-overview 2.1 / 3.2）：测试进程内组装真实
//! `SqliteStudioReader`（临时库 + 走查夹具库生产写径造数）与 `tests/support`
//! 计数装饰器，断言每个区块装配请求数为常量、与夹具规模无关；返回结构字段
//! 与 api-usage §2.1–§2.7 对齐。读模型自身正确性归 studio-read-faces，不重验。

#![expect(
    clippy::expect_used,
    reason = "集成测试夹具与断言：expect 失败即测试失败"
)]
#![expect(clippy::panic, reason = "集成测试断言失败以 panic 表达")]

#[path = "visual/fixtures.rs"]
mod fixtures;
#[path = "support/project_seed.rs"]
pub mod project_seed;
#[path = "support/mod.rs"]
pub mod support;

use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{DateTime, Utc};
use fixtures::{
    FIX_PROJECT_KEY, FixtureEnv, MultiRoadmap, TaskChain, fx_bug_types_20, fx_multi_roadmap,
    fx_task_chain, seed_project_row,
};
use forge_dispatch::DispatchService;
use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::events::{DispatchAppend, EventLog, EventType};
use forge_dispatch::timeline::{TimelineFilter, TimelinePage, TimelineStream};
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::service::BugService;
use forge_spec::machines::SpecStatus;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_task::add::{AddTaskInput, add_task};
use forge_task::audit::AuditActor;
use forge_task::machines::TaskStatus;
use forge_task::transition::{TransitionInput, transition_human};
use forge_ui::pages::project::overview_data::{
    BugTopPage, DecisionItem, DecisionSource, KernelDecisions, KernelTimeline, LoadFailure,
    OpenBugSource, ProjectBugs, TimelineSource, WorkerDetailView,
};
use forge_ui::pages::project::overview_data::{
    load_attempt_page, load_audit, load_bug_top, load_decisions, load_kpi, load_spec_page,
    load_timeline, load_worker_detail, load_workers,
};
use forge_ui::production_reader;
use support::RecordingReader;

struct FixedClock(DateTime<Utc>);

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

fn clock_at(rfc3339: &str) -> FixedClock {
    FixedClock(
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("固定时刻非法")
            .with_timezone(&Utc),
    )
}

fn fixture_now() -> FixedClock {
    clock_at("2026-01-15T08:00:00.000Z")
}

struct FailRunner;

impl CommandRunner for FailRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&std::path::Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "test runner never runs".to_owned(),
            timed_out: false,
        })
    }
}

/// 计数装饰器（待裁决缝）：测试侧组合根替换生产实现，逐次记录项目键。
#[derive(Clone)]
struct CountedDecisions {
    inner: Arc<KernelDecisions>,
    keys: Arc<Mutex<Vec<String>>>,
}

impl CountedDecisions {
    fn new(inner: KernelDecisions) -> Self {
        Self {
            inner: Arc::new(inner),
            keys: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn lock_keys(&self) -> MutexGuard<'_, Vec<String>> {
        self.keys
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn keys(&self) -> Vec<String> {
        self.lock_keys().clone()
    }
}

impl DecisionSource for CountedDecisions {
    fn decisions(&self, project_key: &str) -> Result<Vec<DecisionItem>, LoadFailure> {
        self.lock_keys().push(project_key.to_owned());
        self.inner.decisions(project_key)
    }
}

/// 计数装饰器（Bug 缝）：记录 (项目键, limit)，识破凑次调用。
#[derive(Clone)]
struct CountedBugs {
    inner: Arc<ProjectBugs>,
    calls: Arc<Mutex<Vec<(String, u64)>>>,
}

impl CountedBugs {
    fn new(inner: ProjectBugs) -> Self {
        Self {
            inner: Arc::new(inner),
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn calls(&self) -> Vec<(String, u64)> {
        self.lock_calls().clone()
    }

    fn lock_calls(&self) -> MutexGuard<'_, Vec<(String, u64)>> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl OpenBugSource for CountedBugs {
    fn open_bugs_top(&self, project_key: &str, limit: u64) -> Result<BugTopPage, LoadFailure> {
        self.lock_calls().push((project_key.to_owned(), limit));
        self.inner.open_bugs_top(project_key, limit)
    }
}

/// 计数装饰器（时间线 / 审计缝）：记录 (项目键, offset, limit)，识破凑次调用。
#[derive(Clone)]
struct CountedTimeline {
    inner: Arc<KernelTimeline>,
    timeline_calls: Arc<Mutex<Vec<(String, u64, u64)>>>,
    audit_calls: Arc<Mutex<Vec<(String, u64, u64)>>>,
}

impl CountedTimeline {
    fn new(inner: KernelTimeline) -> Self {
        Self {
            inner: Arc::new(inner),
            timeline_calls: Arc::new(Mutex::new(Vec::new())),
            audit_calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn timeline_calls(&self) -> Vec<(String, u64, u64)> {
        self.timeline_calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn audit_calls(&self) -> Vec<(String, u64, u64)> {
        self.audit_calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl TimelineSource for CountedTimeline {
    fn timeline(
        &self,
        project_key: &str,
        filter: &TimelineFilter,
        offset: u64,
        limit: u64,
    ) -> Result<TimelinePage, LoadFailure> {
        self.timeline_calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((project_key.to_owned(), offset, limit));
        self.inner.timeline(project_key, filter, offset, limit)
    }

    fn audit(
        &self,
        project_key: &str,
        offset: u64,
        limit: u64,
    ) -> Result<TimelinePage, LoadFailure> {
        self.audit_calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((project_key.to_owned(), offset, limit));
        self.inner.audit(project_key, offset, limit)
    }
}

/// 夹具：项目登记 + 规格/里程碑 + 任务链 + 20 张开放 Bug，全部经生产写径。
fn fixture_env() -> (FixtureEnv, MultiRoadmap, TaskChain) {
    let env = FixtureEnv::create();
    seed_project_row(&env, FIX_PROJECT_KEY);
    let multi = fx_multi_roadmap(&env);
    let chain = fx_task_chain(&env);
    fx_bug_types_20(&env);
    (env, multi, chain)
}

fn bug_source_of(env: &FixtureEnv) -> ProjectBugs {
    let conn = env.specs().shared_conn();
    ProjectBugs::new(BugService::from_parts(
        conn,
        Arc::new(FailRunner),
        Arc::new(fixture_now()),
    ))
}

fn decision_source_of(env: &FixtureEnv) -> KernelDecisions {
    let conn = env.specs().shared_conn();
    KernelDecisions::new(
        SpecService::from_shared(Arc::clone(&conn)),
        DispatchService::new(conn, Arc::new(fixture_now())),
    )
}

fn kernel_timeline_of(env: &FixtureEnv) -> KernelTimeline {
    let conn = env.specs().shared_conn();
    KernelTimeline::new(
        SpecService::from_shared(Arc::clone(&conn)),
        DispatchService::new(conn, Arc::new(fixture_now())),
    )
}

const WORKER_SESSION: &str = "claude-code:overview-worker";

/// 工人生产链夹具：独立容器建一张就绪卡，claim_step 领取 + worker_started 信号
/// （fx-chain 已有进行中任务占满并发名额 1，故不在此链领取）。
fn worker_chain(env: &FixtureEnv) -> forge_dispatch::claim::ClaimedReceipt {
    let specs = env.specs();
    let writer = env.writer();
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: "fx-worker".to_owned(),
                title: "工人态夹具".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec!["工人态夹具判据".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            clock_at("2026-01-15T08:05:00.000Z").now(),
        )
        .expect("夹具建工人态 spec");
    let shared = env.specs().shared_conn();
    let mut guard = shared.lock().expect("夹具连接锁中毒");
    let seed_clock = clock_at("2026-01-15T08:06:00.000Z");
    add_task(
        &guard,
        &seed_clock,
        &AddTaskInput {
            project_key: FIX_PROJECT_KEY,
            slug: "fx-worker",
            title: "工人态夹具任务",
            brief: None,
            acceptance_criteria_json: Some(r#"["工人态夹具判据"]"#),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("夹具建就绪卡");
    let claim_clock = clock_at("2026-01-15T08:10:00.000Z");
    let claimed = match claim_step(
        &mut guard,
        &claim_clock,
        &ClaimStepInput {
            project_key: FIX_PROJECT_KEY,
            slug: "fx-worker",
            session_id: WORKER_SESSION,
            worktree: None,
        },
    )
    .expect("夹具领取任务")
    {
        ClaimReceipt::Claimed(claimed) => claimed,
        other => panic!("夹具应领到任务，实际 {other:?}"),
    };
    let start_clock = clock_at("2026-01-15T08:11:00.000Z");
    EventLog::new(&guard, &start_clock)
        .append(&DispatchAppend {
            project_key: FIX_PROJECT_KEY.to_owned(),
            slug: Some("fx-worker".to_owned()),
            event_type: EventType::AttemptWorkerStarted,
            entity_id: Some(claimed.attempt_id.clone()),
            session_id: Some(WORKER_SESSION.to_owned()),
            payload: serde_json::json!({ "worker_id": "w1" }),
        })
        .expect("夹具 worker_started");
    claimed
}

/// 时间线三源夹具：规格流转 + dispatch 事件 + 任务流转，按时刻递增持序。
fn timeline_sources(env: &FixtureEnv, chain: &TaskChain) {
    let specs = env.specs();
    let writer = env.writer();
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: "fx-timeline".to_owned(),
                title: "时间线夹具".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec!["时间线夹具判据".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            clock_at("2026-01-15T08:20:00.000Z").now(),
        )
        .expect("夹具建时间线 spec");
    specs
        .transition_spec(
            &TransitionSpecInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: "fx-timeline".to_owned(),
                to: SpecStatus::AwaitingApproval,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            &writer,
            clock_at("2026-01-15T08:21:00.000Z").now(),
        )
        .expect("夹具流转 spec");

    let shared = env.specs().shared_conn();
    let guard = shared.lock().expect("夹具连接锁中毒");
    let event_clock = clock_at("2026-01-15T08:30:00.000Z");
    EventLog::new(&guard, &event_clock)
        .append(&DispatchAppend {
            project_key: FIX_PROJECT_KEY.to_owned(),
            slug: Some("fx-timeline".to_owned()),
            event_type: EventType::RunOpened,
            entity_id: Some("run-fixture".to_owned()),
            session_id: Some(WORKER_SESSION.to_owned()),
            payload: serde_json::json!({
                "agent": "claude-code",
                "reopen": false,
                "base_wave_seq": 0
            }),
        })
        .expect("夹具 run.opened");
    let task_clock = clock_at("2026-01-15T08:40:00.000Z");
    transition_human(
        &guard,
        &task_clock,
        &TransitionInput {
            project_key: FIX_PROJECT_KEY,
            task_id: &chain.task_ids[3],
            to_status: TaskStatus::InProgress,
            reason: "时间线夹具流转",
        },
        AuditActor::Core,
    )
    .expect("夹具任务流转");
}

#[test]
fn kpi_block_assembles_with_one_read_request() {
    let (env, _multi, _chain) = fixture_env();
    let counting = RecordingReader::new(production_reader(env.root.path()));
    let reader = counting.shared();

    let kpi = load_kpi(&reader, FIX_PROJECT_KEY).expect("KPI 装配成功");

    assert_eq!(
        counting.count(RecordingReader::OVERVIEW_SUMMARY),
        1,
        "KPI 五格必须经 overview_summary 一次调用装配"
    );
    assert_eq!(counting.distinct_keys(RecordingReader::OVERVIEW_SUMMARY), 1);
    assert_eq!(
        kpi.pending_decisions, 6,
        "5 条待验收裁决（4 里程碑 + 1 spec）+ 1 条待评审（普通受阻卡无 escalation 不入待裁决）"
    );
    assert_eq!(kpi.awaiting_acceptance_specs, 1);
    assert_eq!(kpi.ac_met, 0, "夹具 AC 均无结算");
    assert_eq!(kpi.ac_total, 54, "9 份规格 × 2 Goal × 3 AC");
    assert_eq!(kpi.open_bugs, 22);
    assert_eq!(kpi.running_workers, 0);
    assert_eq!(kpi.max_slots, 4);
}

#[test]
fn decisions_block_assembles_with_one_request_and_matches_kpi_count() {
    let (env, _multi, _chain) = fixture_env();
    let counting = RecordingReader::new(production_reader(env.root.path()));
    let counted = CountedDecisions::new(decision_source_of(&env));

    let rows = load_decisions(&counted, FIX_PROJECT_KEY).expect("待裁决装配成功");

    assert_eq!(
        counted.keys(),
        vec![FIX_PROJECT_KEY.to_owned()],
        "待裁决区一次装配调用，不逐条换参"
    );
    let acceptance: Vec<&DecisionItem> = rows
        .iter()
        .filter(|row| row.phase == "acceptance")
        .collect();
    assert_eq!(acceptance.len(), 5, "4 个待验收里程碑 + 1 个待验收 spec");
    let mut titles: Vec<&str> = acceptance.iter().map(|row| row.title.as_str()).collect();
    titles.sort_unstable();
    assert_eq!(
        titles,
        vec![
            "夹具规格 fx-wide-4",
            "走查里程碑 0",
            "走查里程碑 0",
            "走查里程碑 1",
            "走查里程碑 1",
        ]
    );
    let spec_row = rows
        .iter()
        .find(|row| row.title == "夹具规格 fx-wide-4")
        .expect("待验收 spec 裁决行");
    assert_eq!(spec_row.actions, vec!["验收"]);
    assert_eq!(
        spec_row.refs,
        vec![".forge/specs/fx-wide-4/spec.md"],
        "DecisionItem.refs 与 api-usage §2.2 参考文件 chip 序列对齐"
    );
    assert_eq!(rows.len(), 6);
    let approval: Vec<&DecisionItem> = rows.iter().filter(|row| row.phase == "approval").collect();
    assert_eq!(approval.len(), 1, "fx-wide-1 待评审规格计入 approval 行");
    assert_eq!(approval[0].actions, vec!["评审"]);
    let blocked: Vec<&DecisionItem> = rows.iter().filter(|row| row.phase == "blocked").collect();
    assert_eq!(blocked.len(), 0, "无 escalation 的受阻卡不入 blocked 行");

    let kpi = load_kpi(&counting.shared(), FIX_PROJECT_KEY).expect("KPI 装配成功");
    assert_eq!(
        usize::try_from(kpi.pending_decisions).expect("计数合法"),
        rows.len(),
        "KPI 待裁决计数与待裁决行集同源"
    );
}

#[test]
fn spec_progress_page_is_one_request_per_page() {
    let (env, multi, _chain) = fixture_env();
    let counting = RecordingReader::new(production_reader(env.root.path()));
    let reader = counting.shared();

    let page1 = load_spec_page(&reader, FIX_PROJECT_KEY, None, 0).expect("规格进度装配成功");
    assert_eq!(counting.count(RecordingReader::SPEC_CARDS), 1);
    assert_eq!(counting.distinct_keys(RecordingReader::SPEC_CARDS), 1);
    assert_eq!(page1.total, 9, "夹具 9 份规格全部在本项目");
    assert_eq!(page1.rows.len(), 9);
    let independent = page1
        .rows
        .iter()
        .find(|card| card.slug == "fx-independent")
        .expect("独立 Spec 行");
    assert_eq!(independent.roadmap_slug, None, "独立 Spec 无路线图归属");
    assert_eq!(independent.milestone_title, None);
    assert_eq!(independent.status, "draft");
    assert_eq!(independent.ac_total, 6);
    assert_eq!(independent.tasks_total, 0);

    let page2 = load_spec_page(&reader, FIX_PROJECT_KEY, None, 10).expect("第二页装配成功");
    assert_eq!(page2.rows.len(), 0);
    assert_eq!(page2.total, 9, "total 为过滤后总数，不随窗口变化");
    assert_eq!(
        counting.count(RecordingReader::SPEC_CARDS),
        2,
        "每页 1 次调用"
    );
    assert_eq!(counting.distinct_keys(RecordingReader::SPEC_CARDS), 2);

    let _filtered = load_spec_page(&reader, FIX_PROJECT_KEY, Some(&multi.wide_milestone_id), 0)
        .expect("里程碑筛选装配成功");
    assert_eq!(
        counting.count(RecordingReader::SPEC_CARDS),
        3,
        "筛选页仍 1 次调用"
    );
    assert_eq!(counting.distinct_keys(RecordingReader::SPEC_CARDS), 3);
}

#[test]
fn active_block_workers_and_attempts_are_one_request_per_page() {
    let (env, _multi, _chain) = fixture_env();
    let counting = RecordingReader::new(production_reader(env.root.path()));
    let reader = counting.shared();

    let workers = load_workers(&reader, FIX_PROJECT_KEY).expect("工人分段装配成功");
    assert_eq!(workers, Vec::new(), "夹具无调度运行态，工人分段为空集");
    assert_eq!(counting.count(RecordingReader::ACTIVE_WORKERS), 1);
    assert_eq!(counting.distinct_keys(RecordingReader::ACTIVE_WORKERS), 1);

    let attempts = load_attempt_page(&reader, FIX_PROJECT_KEY, 0).expect("尝试分段装配成功");
    assert_eq!(attempts.rows, Vec::new());
    assert_eq!(attempts.total, 0);
    let next = load_attempt_page(&reader, FIX_PROJECT_KEY, 10).expect("尝试第二页装配成功");
    assert_eq!(next.rows, Vec::new());
    assert_eq!(
        counting.count(RecordingReader::LIST_ATTEMPTS),
        2,
        "每页 1 次调用"
    );
    assert_eq!(counting.distinct_keys(RecordingReader::LIST_ATTEMPTS), 2);
}

#[test]
fn bug_top_block_pulls_first_three_open_bugs_in_one_request() {
    let (env, _multi, _chain) = fixture_env();
    let counted = CountedBugs::new(bug_source_of(&env));

    let page = load_bug_top(&counted, FIX_PROJECT_KEY).expect("Bug 首页装配成功");

    assert_eq!(
        counted.calls(),
        vec![(FIX_PROJECT_KEY.to_owned(), 3)],
        "Bug 首页恰一次 list_bugs(status=open) 且 limit=3"
    );
    assert_eq!(page.total, 22);
    assert_eq!(page.rows.len(), 3);

    let all = fixtures::bugs_of(&env, FIX_PROJECT_KEY);
    let expected_ids: Vec<String> = all
        .cards
        .iter()
        .take(3)
        .map(|card| card.row.id.clone())
        .collect();
    let ids: Vec<String> = page.rows.iter().map(|row| row.id.clone()).collect();
    assert_eq!(ids, expected_ids, "前 3 条与 bug 读面首页同序");
    for (row, card) in page.rows.iter().zip(&all.cards) {
        assert_eq!(row.summary, card.row.summary);
        assert_eq!(row.status, "open");
        assert_eq!(row.reporter, card.row.reporter);
        assert_eq!(row.error_type, card.row.error_type);
        assert_eq!(row.previous, card.row.recurrence_of, "前序字段取复发链前驱");
    }
}

#[test]
fn worker_detail_assembles_from_one_read_request() {
    let (env, _multi, _chain) = fixture_env();
    let claimed = worker_chain(&env);
    let counting = RecordingReader::new(production_reader(env.root.path()));
    let reader = counting.shared();

    let detail = load_worker_detail(&reader, WORKER_SESSION).expect("工人态装配成功");

    assert_eq!(
        counting.count(RecordingReader::WORKER_DETAIL),
        1,
        "工人态必须经 worker_detail 一次调用装配"
    );
    assert_eq!(detail.status, "running");
    assert_eq!(detail.task_id, claimed.task_id);
    assert_eq!(detail.session_id, WORKER_SESSION);
    assert_eq!(detail.started_at, "2026-01-15T08:10:00.000Z");
    assert!(detail.events.len() >= 2);
    assert_eq!(
        detail.events[0].tool, "attempt.claimed",
        "事件流按 seq 升序"
    );
    let last = detail.events.last().expect("事件流非空");
    assert_eq!(last.tool, "attempt.worker_started");
    assert!(
        detail
            .events
            .windows(2)
            .all(|pair| pair[0].at <= pair[1].at)
    );
    assert!(
        detail
            .events
            .iter()
            .all(|event| event.stream == "attempt" && event.tool.starts_with("attempt."))
    );
    assert!(
        !detail.events[0].detail.contains(' '),
        "事件行详情块为原始 JSON"
    );
    let claimed_payload: serde_json::Value =
        serde_json::from_str(&detail.events[0].detail).expect("详情块为合法 JSON");
    assert_eq!(
        claimed_payload
            .get("task_id")
            .and_then(|value| value.as_str()),
        Some(claimed.task_id.as_str()),
        "详情块携带领取任务的 task_id"
    );
    assert_eq!(
        claimed_payload
            .get("local_id")
            .and_then(|value| value.as_str()),
        Some(claimed.local_id.as_str())
    );
}

#[test]
fn worker_detail_unknown_session_returns_empty_view() {
    let (env, _multi, _chain) = fixture_env();
    let counting = RecordingReader::new(production_reader(env.root.path()));
    let reader = counting.shared();

    let detail = load_worker_detail(&reader, "claude-code:ghost").expect("未知会话收敛为空结构");

    assert_eq!(detail, WorkerDetailView::default());
    assert_eq!(counting.count(RecordingReader::WORKER_DETAIL), 1);
}

#[test]
fn timeline_block_merges_three_sources_with_kernel_paging() {
    let (env, _multi, chain) = fixture_env();
    timeline_sources(&env, &chain);
    let counted = CountedTimeline::new(kernel_timeline_of(&env));

    let all = load_timeline(&counted, FIX_PROJECT_KEY, &TimelineFilter::all(), 0, 50)
        .expect("时间线装配成功");

    assert_eq!(
        counted.timeline_calls(),
        vec![(FIX_PROJECT_KEY.to_owned(), 0, 50)],
        "时间线一次装配调用，分页参数透传内核"
    );
    assert_eq!(counted.audit_calls(), Vec::new());
    assert!(
        all.rows
            .windows(2)
            .all(|pair| pair[0].created_at >= pair[1].created_at)
    );
    for source in [
        TimelineStream::Dispatch,
        TimelineStream::TaskRecord,
        TimelineStream::SpecTransition,
    ] {
        assert!(
            all.rows.iter().any(|row| row.source == source),
            "三源齐全：{source:?}"
        );
    }
    assert_eq!(
        all.rows[0].source,
        TimelineStream::TaskRecord,
        "最新行为 08:40 的任务流转"
    );
    assert!(
        all.rows
            .iter()
            .any(|row| row.source == TimelineStream::SpecTransition
                && row.title == "时间线夹具"
                && row.kind.contains("awaiting_approval"))
    );

    let page = load_timeline(&counted, FIX_PROJECT_KEY, &TimelineFilter::all(), 1, 1)
        .expect("时间线第二页装配成功");
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.total, all.total, "total 不随窗口变化");
    assert_eq!(page.rows[0].id, all.rows[1].id, "offset 窗口取次新行");
    assert_eq!(counted.timeline_calls().len(), 2, "每页 1 次装配调用");
}

#[test]
fn timeline_filter_narrows_to_one_stream() {
    let (env, _multi, chain) = fixture_env();
    timeline_sources(&env, &chain);
    let counted = CountedTimeline::new(kernel_timeline_of(&env));
    let filter = TimelineFilter {
        streams: vec![TimelineStream::SpecTransition],
        kinds: Vec::new(),
    };

    let page =
        load_timeline(&counted, FIX_PROJECT_KEY, &filter, 0, 50).expect("筛选时间线装配成功");
    let all = load_timeline(&counted, FIX_PROJECT_KEY, &TimelineFilter::all(), 0, 50)
        .expect("全量时间线装配成功");
    let spec_rows = all
        .rows
        .iter()
        .filter(|row| row.source == TimelineStream::SpecTransition)
        .count();
    assert!(spec_rows > 0, "夹具含规格流转源");
    assert_eq!(
        page.rows.len(),
        spec_rows,
        "筛选页恰收规格流转源，其余两源被过滤"
    );
    assert!(
        page.rows
            .iter()
            .all(|row| row.source == TimelineStream::SpecTransition)
    );
}

#[test]
fn audit_block_excludes_spec_transitions_with_one_request_per_page() {
    let (env, _multi, chain) = fixture_env();
    timeline_sources(&env, &chain);
    let counted = CountedTimeline::new(kernel_timeline_of(&env));

    let page = load_audit(&counted, FIX_PROJECT_KEY, 0, 50).expect("审计装配成功");

    assert_eq!(
        counted.audit_calls(),
        vec![(FIX_PROJECT_KEY.to_owned(), 0, 50)],
        "审计一次装配调用"
    );
    assert!(
        page.rows
            .iter()
            .all(|row| row.source != TimelineStream::SpecTransition)
    );
    assert!(
        page.rows
            .iter()
            .any(|row| row.source == TimelineStream::TaskRecord)
    );
    assert!(
        page.rows
            .iter()
            .any(|row| row.source == TimelineStream::Dispatch)
    );
    assert!(
        page.rows
            .windows(2)
            .all(|pair| pair[0].created_at >= pair[1].created_at)
    );

    let timeline = load_timeline(&counted, FIX_PROJECT_KEY, &TimelineFilter::all(), 0, 50)
        .expect("时间线装配成功");
    assert!(
        timeline.total > page.total,
        "时间线行集 = 审计行集 + 规格流转差集"
    );
}
