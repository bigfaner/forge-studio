//! 概览读面装配集成测（studio-project-list-overview 2.1）：测试进程内组装真实
//! `SqliteStudioReader`（临时库 + 走查夹具库生产写径造数）与 `tests/support`
//! 计数装饰器，断言每个区块装配请求数为常量、与夹具规模无关；返回结构字段
//! 与 api-usage §2.1–§2.7 对齐。读模型自身正确性归 studio-read-faces，不重验。

#[path = "visual/fixtures.rs"]
mod fixtures;
#[path = "support/project_seed.rs"]
pub mod project_seed;
#[path = "support/mod.rs"]
pub mod support;

use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{DateTime, TimeZone, Utc};
use fixtures::{
    FIX_PROJECT_KEY, FixtureEnv, MultiRoadmap, fx_bug_types_20, fx_multi_roadmap, fx_task_chain,
    seed_project_row,
};
use forge_dispatch::DispatchService;
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::service::BugService;
use forge_spec::service::SpecService;
use forge_ui::pages::project::overview_data::{
    BugTopPage, DecisionItem, DecisionSource, KernelDecisions, LoadFailure, OpenBugSource,
    ProjectBugs,
};
use forge_ui::pages::project::overview_data::{
    load_attempt_page, load_bug_top, load_decisions, load_kpi, load_spec_page, load_workers,
};
use forge_ui::production_reader;
use support::RecordingReader;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, 15, 8, 0, 0)
            .earliest()
            .unwrap_or_else(Utc::now)
    }
}

struct FailRunner;

impl CommandRunner for FailRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&std::path::Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "test runner never runs".to_owned(),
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

/// 夹具：项目登记 + 规格/里程碑 + 任务链 + 20 张开放 Bug，全部经生产写径。
fn fixture_env() -> (FixtureEnv, MultiRoadmap) {
    let env = FixtureEnv::create();
    seed_project_row(&env, FIX_PROJECT_KEY);
    let multi = fx_multi_roadmap(&env);
    fx_task_chain(&env);
    fx_bug_types_20(&env);
    (env, multi)
}

fn bug_source_of(env: &FixtureEnv) -> ProjectBugs {
    let conn = env.specs().shared_conn();
    ProjectBugs::new(BugService::from_parts(
        conn,
        Arc::new(FailRunner),
        Arc::new(FixedClock),
    ))
}

fn decision_source_of(env: &FixtureEnv) -> KernelDecisions {
    let conn = env.specs().shared_conn();
    KernelDecisions::new(
        SpecService::from_shared(Arc::clone(&conn)),
        DispatchService::new(conn, Arc::new(FixedClock)),
    )
}

#[test]
fn kpi_block_assembles_with_one_read_request() {
    let (env, _multi) = fixture_env();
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
        "5 条待验收裁决（4 里程碑 + 1 spec）+ 1 条受阻"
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
    let (env, _multi) = fixture_env();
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
    let blocked: Vec<&DecisionItem> = rows.iter().filter(|row| row.phase == "blocked").collect();
    assert_eq!(blocked.len(), 1, "fx_task_chain 的受阻卡计入 blocked 行");

    let kpi = load_kpi(&counting.shared(), FIX_PROJECT_KEY).expect("KPI 装配成功");
    assert_eq!(
        usize::try_from(kpi.pending_decisions).expect("计数合法"),
        rows.len(),
        "KPI 待裁决计数与待裁决行集同源"
    );
}

#[test]
fn spec_progress_page_is_one_request_per_page() {
    let (env, multi) = fixture_env();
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
    let (env, _multi) = fixture_env();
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
    let (env, _multi) = fixture_env();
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
