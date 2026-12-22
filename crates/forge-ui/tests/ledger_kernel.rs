//! 台账读面装配集成测（architecture §2，internal-api 档）：测试进程内组装真实
//! `SqliteStudioReader`（临时库 + 夹具 record_bug 写径），以 tests/support
//! `RecordingReader` 断言装配请求数、以局部 `CaptureReader`（测试侧组合根）
//! 断言 bug_list 入参逐字段正确；行序即内核序，UI 不重排。

#![expect(
    clippy::expect_used,
    reason = "集成测装配失败应立即 panic 暴露，而非静默降级"
)]

#[path = "visual/fixtures.rs"]
mod fixtures;
#[path = "support/project_seed.rs"]
pub mod project_seed;
#[path = "support/mod.rs"]
pub mod support;

use std::sync::{Arc, Mutex};

use fixtures::{FIX_PROJECT_KEY, FixtureEnv, bugs_of, fx_bug_types_20, fx_recurrence_chain};
use forge_dispatch::studio_read::{
    AttemptPage, AttemptPageInput, BugIdInput, BugListPage, BugStats, BugStatsInput,
    GetBugResponse, ListBugsInput, MilestoneView, MilestoneViewInput, OverviewInput,
    OverviewSummary, ProjectInput, ProjectTree, ProjectTreeInput, ReadError, RoadmapXray,
    RoadmapXrayInput, ShellStatus, ShellStatusInput, SpecCardPage, SpecCardsInput, SpecDetailCard,
    SpecDetailInput, StudioReader, TaskDetailCard, TaskDetailCardInput, WorkerCard, WorkerDetail,
    WorkerDetailInput,
};
use forge_ui::common::bug_read::{BugDetailCache, new_detail_cache, open_bug};
use forge_ui::pages::project::ledger_data::{LedgerSnapshot, load_ledger_view};
use forge_ui::pages::project::ledger_filter::{
    LedgerFilter, PAGE_SIZE, recurrence_segments, status_segments, type_bar_chart,
};
use forge_ui::{SharedReader, production_reader};
use support::RecordingReader;

/// 测试侧捕获装饰器：只记 bug_list 入参，其余委托真实读模型。
#[derive(Clone)]
struct CaptureReader {
    inner: SharedReader,
    list_inputs: Arc<Mutex<Vec<ListBugsInput>>>,
}

impl CaptureReader {
    fn new(inner: SharedReader) -> Self {
        Self {
            inner,
            list_inputs: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn shared(&self) -> SharedReader {
        Arc::new(self.clone())
    }

    fn list_inputs(&self) -> Vec<ListBugsInput> {
        self.list_inputs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl StudioReader for CaptureReader {
    fn shell_status(&self, input: &ShellStatusInput) -> Result<ShellStatus, ReadError> {
        self.inner.shell_status(input)
    }

    fn overview_summary(&self, input: &OverviewInput) -> Result<OverviewSummary, ReadError> {
        self.inner.overview_summary(input)
    }

    fn spec_cards(&self, input: &SpecCardsInput) -> Result<SpecCardPage, ReadError> {
        self.inner.spec_cards(input)
    }

    fn project_tree(&self, input: &ProjectTreeInput) -> Result<ProjectTree, ReadError> {
        self.inner.project_tree(input)
    }

    fn roadmap_xray(&self, input: &RoadmapXrayInput) -> Result<RoadmapXray, ReadError> {
        self.inner.roadmap_xray(input)
    }

    fn milestone_view(&self, input: &MilestoneViewInput) -> Result<MilestoneView, ReadError> {
        self.inner.milestone_view(input)
    }

    fn spec_detail_card(&self, input: &SpecDetailInput) -> Result<SpecDetailCard, ReadError> {
        self.inner.spec_detail_card(input)
    }

    fn task_detail_card(&self, input: &TaskDetailCardInput) -> Result<TaskDetailCard, ReadError> {
        self.inner.task_detail_card(input)
    }

    fn active_workers(&self, input: &ProjectInput) -> Result<Vec<WorkerCard>, ReadError> {
        self.inner.active_workers(input)
    }

    fn worker_detail(&self, input: &WorkerDetailInput) -> Result<WorkerDetail, ReadError> {
        self.inner.worker_detail(input)
    }

    fn list_attempts(&self, input: &AttemptPageInput) -> Result<AttemptPage, ReadError> {
        self.inner.list_attempts(input)
    }

    fn bug_stats(&self, input: &BugStatsInput) -> Result<BugStats, ReadError> {
        self.inner.bug_stats(input)
    }

    fn bug_list(&self, input: &ListBugsInput) -> Result<BugListPage, ReadError> {
        self.list_inputs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(input.clone());
        self.inner.bug_list(input)
    }

    fn bug_detail(&self, input: &BugIdInput) -> Result<GetBugResponse, ReadError> {
        self.inner.bug_detail(input)
    }
}

/// 台账夹具：22 张互异错误类型 bug + 3 环复发链，全部 open，共 25 张。
fn bug_fixture(env: &FixtureEnv) -> Vec<String> {
    let mut ids = fx_bug_types_20(env);
    ids.extend(fx_recurrence_chain(env).bug_ids);
    ids
}

fn counting_reader(env: &FixtureEnv) -> RecordingReader {
    RecordingReader::new(production_reader(env.root.path()))
}

fn open_ledger(counting: &RecordingReader, filter: &LedgerFilter) -> LedgerSnapshot {
    let reader = counting.shared();
    load_ledger_view(
        &reader,
        &filter.to_stats_input(FIX_PROJECT_KEY),
        &filter.to_list_input(FIX_PROJECT_KEY),
    )
    .expect("打开台账读面失败")
}

#[test]
fn open_ledger_assembles_stats_and_list_exactly_once() {
    let env = FixtureEnv::create();
    bug_fixture(&env);
    let counting = counting_reader(&env);

    let snapshot = open_ledger(&counting, &LedgerFilter::default());

    assert_eq!(
        counting.count(RecordingReader::BUG_STATS),
        1,
        "打开台账恰一次 bug_stats，分布图计数不逐图补读"
    );
    assert_eq!(
        counting.count(RecordingReader::BUG_LIST),
        1,
        "打开台账恰一次 bug_list，分布图不以 list_bugs 全量聚合"
    );
    assert_eq!(
        counting.distinct_keys(RecordingReader::BUG_LIST),
        1,
        "bug_list 不逐页换参凑数"
    );
    for on_demand in [
        RecordingReader::BUG_DETAIL,
        RecordingReader::SHELL_STATUS,
        RecordingReader::PROJECT_TREE,
    ] {
        assert_eq!(
            counting.count(on_demand),
            0,
            "按需读面 {on_demand} 不装配期调用"
        );
    }

    assert_eq!(
        status_segments(&snapshot.stats),
        vec![
            ("待修复", 25),
            ("已修复", 0),
            ("无法复现", 0),
            ("已关闭", 0)
        ],
        "状态四段固定序，聚合与夹具一致"
    );
    assert_eq!(
        recurrence_segments(&snapshot.stats),
        vec![("复发链", 2), ("首发", 23)],
        "复发链图两段：链上复发环（有前向边）计入复发段，链根与散张计入首发"
    );

    let bars = type_bar_chart(&snapshot.stats, 1120.0);
    assert_eq!(bars.shown.len() + bars.overflow, 22, "类型总数 22");
    assert_eq!(
        bars.shown.first(),
        Some(&("regression-recurrence".to_owned(), 4)),
        "计数降序，复发链类型（夹具单张 + 链 3 环）居首"
    );
    assert_eq!(bars.overflow, 2, "1120 宽 ÷ 56 = 20 柱窗口，溢出 2 类");
    assert_eq!(bars.palette.len(), bars.shown.len(), "调色板序号随窗口等长");

    assert_eq!(snapshot.rows.total, 25, "全表 total 与夹具一致");
    let kernel_ids: Vec<String> = bugs_of(&env, FIX_PROJECT_KEY)
        .cards
        .iter()
        .map(|card| card.row.id.clone())
        .collect();
    let page_ids: Vec<String> = snapshot
        .rows
        .cards
        .iter()
        .map(|card| card.row.id.clone())
        .collect();
    let first_page_len = usize::try_from(PAGE_SIZE).unwrap_or(usize::MAX);
    assert_eq!(
        page_ids,
        kernel_ids[..first_page_len],
        "行序即内核 active 序，UI 不重排"
    );
}

#[test]
fn bug_list_window_matches_kernel_full_order_slice() {
    let env = FixtureEnv::create();
    bug_fixture(&env);
    let mut filter = LedgerFilter::default();
    assert_eq!(filter.status.as_deref(), Some("open"), "进页默认 = 待修复");
    filter.set_status(None);
    filter.go_to_page(3);

    let capture = CaptureReader::new(production_reader(env.root.path()));
    let reader = capture.shared();
    let snapshot = load_ledger_view(
        &reader,
        &filter.to_stats_input(FIX_PROJECT_KEY),
        &filter.to_list_input(FIX_PROJECT_KEY),
    )
    .expect("打开台账读面失败");

    let inputs = capture.list_inputs();
    assert_eq!(inputs.len(), 1, "恰一次 bug_list");
    assert_eq!(
        inputs[0],
        filter.to_list_input(FIX_PROJECT_KEY),
        "装配透传筛选描述符转换的入参，不另行改写"
    );
    let input = &inputs[0];
    assert!(input.status.is_empty(), "默认筛选=全部状态");
    assert_eq!(input.search, None);
    assert_eq!(input.recurrence_only, None);
    assert_eq!(input.offset, PAGE_SIZE * 2, "第 3 页 offset=20");
    assert_eq!(input.limit, Some(PAGE_SIZE));

    let kernel_ids: Vec<String> = bugs_of(&env, FIX_PROJECT_KEY)
        .cards
        .iter()
        .map(|card| card.row.id.clone())
        .collect();
    let page_ids: Vec<String> = snapshot
        .rows
        .cards
        .iter()
        .map(|card| card.row.id.clone())
        .collect();
    assert_eq!(page_ids.len(), 5, "25 张 ÷ 每页 10，第 3 页余 5 张");
    assert_eq!(page_ids, kernel_ids[20..25], "分页窗口即内核全量序切片");
}

#[test]
fn filter_change_rereads_list_once_and_resets_page() {
    let env = FixtureEnv::create();
    bug_fixture(&env);
    let counting = counting_reader(&env);

    let mut filter = LedgerFilter::default();
    filter.go_to_page(2);
    let _ = open_ledger(&counting, &filter);
    assert_eq!(counting.count(RecordingReader::BUG_LIST), 1);

    filter.set_status(Some("open".to_owned()));
    assert_eq!(filter.page, 1, "任一筛选变化 → page=1");
    let _ = open_ledger(&counting, &filter);

    assert_eq!(
        counting.count(RecordingReader::BUG_LIST),
        2,
        "筛选变化恰重读一次全表"
    );
    assert_eq!(
        counting.distinct_keys(RecordingReader::BUG_LIST),
        2,
        "重读入参随筛选变化（offset 10 → 0）"
    );
}

fn chain_entry_ids(entries: &[forge_project::filter::BugCard]) -> Vec<String> {
    entries.iter().map(|card| card.row.id.clone()).collect()
}

#[test]
fn bug_detail_opens_once_and_caches_per_bug() {
    let env = FixtureEnv::create();
    let chain = fx_recurrence_chain(&env);
    let counting = counting_reader(&env);
    let reader = counting.shared();
    let mut cache: BugDetailCache = new_detail_cache();

    let first = open_bug(&mut cache, &reader, &chain.bug_ids[1]).expect("链中详情失败");
    assert_eq!(
        counting.count(RecordingReader::BUG_DETAIL),
        1,
        "点开详情恰一次 bug_detail"
    );
    // 夹具三环同刻创建（FixClock），chronological 首位由 id 决定——透传断言
    // 与内核 get_bug 同值，不预设夹具 id 序。
    let kernel_chain = env
        .bugs()
        .get_bug(&chain.bug_ids[1])
        .expect("内核 get_bug 失败")
        .chain
        .expect("链中 bug 应带链上下文");
    let page_chain = first.chain.clone().expect("页面读面应透传链上下文");
    assert_eq!(page_chain.length, 3, "chain length 透传");
    assert_eq!(page_chain.length, kernel_chain.length);
    assert_eq!(
        page_chain.root_bug_id, kernel_chain.root_bug_id,
        "root_bug_id 透传"
    );
    assert_eq!(
        page_chain.current_index, kernel_chain.current_index,
        "链中位置透传"
    );
    assert_eq!(
        chain_entry_ids(&page_chain.entries),
        chain_entry_ids(&kernel_chain.entries),
        "entries 序与内核一致"
    );
    let created: Vec<&str> = page_chain
        .entries
        .iter()
        .map(|card| card.row.created_at.as_str())
        .collect();
    let mut sorted = created.clone();
    sorted.sort_unstable();
    assert_eq!(created, sorted, "entries 按时间序（chronological）透传");

    let again = open_bug(&mut cache, &reader, &chain.bug_ids[1]).expect("重开详情失败");
    assert_eq!(
        counting.count(RecordingReader::BUG_DETAIL),
        1,
        "同 bug 再点不重拉（页面实体缓存命中）"
    );
    assert_eq!(
        again.card.row.id, first.card.row.id,
        "缓存命中返回同值（不重读由上一断言保证）"
    );

    let root = open_bug(&mut cache, &reader, &chain.bug_ids[0]).expect("链根详情失败");
    assert_eq!(
        counting.count(RecordingReader::BUG_DETAIL),
        2,
        "另一 bug 未命中，恰再读一次"
    );
    let kernel_root = env
        .bugs()
        .get_bug(&chain.bug_ids[0])
        .expect("内核 get_bug 失败")
        .chain
        .expect("链根也应带链上下文");
    let page_root = root.chain.clone().expect("页面读面应透传链上下文");
    assert_eq!(page_root.root_bug_id, kernel_root.root_bug_id);
    assert_eq!(
        page_root.current_index, kernel_root.current_index,
        "链根位置与内核一致"
    );
    assert_eq!(page_root.length, kernel_root.length);
}

/// 同刻并列回归锚（bug 组）：夹具 22 张 bug 全部同刻（FixClock）经宿主 record_bug
/// 写径落库，uuid 词序与插入序无关联；全表并列序必须按写入序（后录在前，rowid 决胜），
/// uuid 词序参与决胜即在本夹具上翻车。同刻受控 uuid 交换的确定性负向用例在
/// forge-dispatch tests/studio_read.rs（写径不露 id，直插先例在该文件）。
#[test]
fn bug_list_same_instant_keeps_insertion_order_not_uuid_lex() {
    let env = FixtureEnv::create();
    let recorded = fx_bug_types_20(&env);

    let listed: Vec<String> = bugs_of(&env, FIX_PROJECT_KEY)
        .cards
        .iter()
        .map(|card| card.row.id.clone())
        .collect();
    let mut expected = recorded.clone();
    expected.reverse();
    assert_eq!(
        listed, expected,
        "同刻并列按写入序（后录在前），uuid 词序不参与决胜"
    );
}
