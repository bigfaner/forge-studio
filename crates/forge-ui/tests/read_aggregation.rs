//! 集成断言：同一夹具库上四路读面对照——壳计数 / 左树模型 /
//! 概览区块 / 导航徽标对同一事实给出同一个数；左树与台账列表的 Bug 计数
//! 同口径；时间线内核分页翻页出新行。
//!
//! 断言写成对照式（两两相等且等于夹具真值），口径漂移时红在分叉处。
//! 夹具全部经生产写径（specs / tasks / bugs service），无手工种行。

use std::path::Path;
use std::sync::Arc;

use chrono::{Duration, Utc};
use forge_compose::open_forge_db;
use forge_dispatch::DispatchService;
use forge_dispatch::timeline::TimelineFilter;
use forge_infra::ports::Clock;
use forge_project::service::{
    BugOutcome, BugService, RecordBugInput, ResolveBugInput, SessionContext,
};
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::milestone::CreateMilestoneInput;
use forge_spec::roadmap::CreateRoadmapInput;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_task::add::{AddTaskInput, add_task};
use forge_task::audit::AuditActor;
use forge_task::machines::TaskStatus;
use forge_task::transition::{TransitionInput, transition_human};
use forge_ui::pages::project::ledger_filter::LedgerFilter;
use forge_ui::pages::project::overview_data::{
    KernelDecisions, KernelTimeline, load_decisions, load_spec_page, load_timeline,
};
use forge_ui::pages::project::tree_source::load_tree_rail;
use forge_ui::{
    SharedReader, load_shell_counts, production_reader, shell_project_counts, stderr_diag_sink,
};

#[path = "support/project_seed.rs"]
mod project_seed;

use project_seed::seed_project_row;

const PROJECT_KEY: &str = "agg";
const OPEN_BUGS: u64 = 2;
const TOTAL_BUGS: u64 = 3;
const SPECS: u64 = 2;
const PENDING: u64 = 1;
const TIMELINE_TASKS: usize = 12;
const TIMELINE_PAGE: u64 = 10;

struct WallClock;
impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

/// 步进时钟：每次取时 +1 分钟，夹具行 (created_at, 插入序) 排序可判定。
struct SteppedClock(std::sync::atomic::AtomicI64);
impl Clock for SteppedClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        let step = self.0.fetch_add(60, std::sync::atomic::Ordering::Relaxed);
        Utc::now() + Duration::seconds(step)
    }
}

struct FailRunner;
impl forge_infra::ports::CommandRunner for FailRunner {
    fn run(
        &self,
        _: &str,
        _: &[&str],
        _: Option<&Path>,
    ) -> Result<forge_infra::ports::RunOutput, forge_infra::ports::RunError> {
        Err(forge_infra::ports::RunError {
            message: "test runner never runs".to_owned(),
            timed_out: false,
        })
    }
}

#[expect(
    clippy::expect_used,
    reason = "测试种子装配失败应立即 panic 暴露，而非静默降级"
)]
#[expect(
    clippy::too_many_lines,
    reason = "夹具按生产写径逐条预置：规格 / 任务 / Bug 三域种子一次落库"
)]
fn seed_fixture(home: &Path) {
    let clock = SteppedClock(std::sync::atomic::AtomicI64::new(0));
    let conn = open_forge_db(home, &WallClock).expect("建临时库");
    seed_project_row(home, "p-agg", PROJECT_KEY, "聚合口径夹具项目");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: "agg-rm".to_owned(),
                title: "聚合路线图".to_owned(),
                brief: None,
                ac_entries: None,
            },
            clock.now(),
        )
        .expect("建 roadmap");
    let milestone = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: "聚合里程碑".to_owned(),
                brief: None,
                ac_entries: None,
            },
            clock.now(),
        )
        .expect("建 milestone");
    let create = |slug: &str, milestone_id: Option<&str>| {
        let slug: &'static str = Box::leak(slug.to_owned().into_boxed_str());
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: PROJECT_KEY.to_owned(),
                    slug: slug.to_owned(),
                    title: format!("聚合夹具 {slug}"),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "G".to_owned(),
                        brief: None,
                        acs: vec!["聚合夹具 AC".to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: milestone_id.map(str::to_owned),
                },
                &writer,
                clock.now(),
            )
            .expect("建夹具 spec");
    };
    create("agg-linked", Some(&milestone.id));
    create("agg-standalone", None);
    for to in [
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
    ] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: PROJECT_KEY.to_owned(),
                    slug: "agg-linked".to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                clock.now(),
            )
            .expect("流转夹具 spec 至待验收");
    }
    let mut task_ids = Vec::new();
    {
        let guard = conn.lock().expect("连接锁");
        for ix in 0..TIMELINE_TASKS {
            let title: &'static str = Box::leak(format!("聚合时间线任务 {ix:02}").into_boxed_str());
            let added = add_task(
                &guard,
                &clock,
                &AddTaskInput {
                    project_key: PROJECT_KEY,
                    slug: "agg-linked",
                    title,
                    brief: None,
                    acceptance_criteria_json: Some(r#"["聚合夹具 AC"]"#),
                    priority: None,
                    tiers_json: None,
                    scope_json: None,
                    context_json: None,
                    depends_on: &[],
                    source_task: None,
                    block_source: false,
                },
            )
            .expect("建时间线夹具任务");
            task_ids.push(added.task_id);
        }
        for task_id in &task_ids {
            transition_human(
                &guard,
                &clock,
                &TransitionInput {
                    project_key: PROJECT_KEY,
                    task_id,
                    to_status: TaskStatus::InProgress,
                    reason: "聚合口径时间线夹具",
                },
                AuditActor::Core,
            )
            .expect("流转时间线夹具任务");
        }
    }
    let bugs = BugService::from_parts(Arc::clone(&conn), Arc::new(FailRunner), Arc::new(WallClock));
    let record = |summary: &str| {
        bugs.record_bug(
            &RecordBugInput {
                branch: None,
                commit_hash: None,
                project_key: PROJECT_KEY.to_owned(),
                summary: summary.to_owned(),
                bug_desc: "描述".to_owned(),
                trigger_desc: "触发".to_owned(),
                expected: "预期".to_owned(),
                actual: "实际".to_owned(),
                suspected: None,
                error_type: Some("aggregation-red".to_owned()),
                recurrence_of: None,
                source_task_id: None,
                container_slug: None,
            },
            &SessionContext::default(),
        )
        .expect("记夹具 bug")
        .card
        .row
        .id
    };
    let _root = record("聚合夹具开放缺陷甲");
    record("聚合夹具开放缺陷乙");
    let fixed = record("聚合夹具已修复缺陷丙");
    bugs.resolve_bug(
        &ResolveBugInput {
            project_key: PROJECT_KEY.to_owned(),
            bug_id: fixed,
            outcome: BugOutcome::Fixed,
            commit_hash: Some("a".repeat(40)),
            fix_approach: Some("夹具修复方案".to_owned()),
            unresolved_reason: None,
            close_kind: None,
            close_reason: None,
            duplicate_of: None,
        },
        &SessionContext::default(),
    )
    .expect("修复夹具 bug");
}

#[gpui_kit::test]
fn four_read_faces_agree_on_same_fixture(_cx: &mut gpui_kit::TestAppContext) {
    let home = tempfile::tempdir().expect("临时 FORGE_HOME");
    seed_fixture(home.path());
    let reader: SharedReader = production_reader(home.path());
    let conn = open_forge_db(home.path(), &WallClock).expect("开装配库");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let dispatch = DispatchService::new(Arc::clone(&conn), Arc::new(WallClock));

    // 四路读面各取一次：壳计数 / 左树模型 / 概览区块 / 导航徽标（壳 pending）。
    let shell = load_shell_counts(home.path(), &reader, stderr_diag_sink());
    let tree = load_tree_rail(&reader, PROJECT_KEY, stderr_diag_sink()).expect("读树成功");
    let decisions = load_decisions(&KernelDecisions::new(specs, dispatch), PROJECT_KEY)
        .expect("内核待裁决装配");
    let spec_page = load_spec_page(&reader, PROJECT_KEY, None, 0).expect("内核规格进度装配");
    let project_counts = shell_project_counts(&reader, PROJECT_KEY);

    // 壳聚合与单项目读缝同源：徽标（pending）= 单项目 pending；open_bugs 同值。
    assert_eq!(
        shell.counts.pending, project_counts.pending,
        "导航徽标与单项目壳计数对同一待裁决事实同数"
    );
    assert_eq!(
        shell.counts.pending, PENDING,
        "壳徽标待裁决 = 夹具真值（1 份待验收 spec）"
    );
    assert_eq!(
        project_counts.open_bugs, OPEN_BUGS,
        "壳单项目 open_bugs = 夹具真值"
    );

    // 概览区块 ↔ 壳：KPI 待裁决（decisions 行数）与徽标对同一事实同数。
    assert_eq!(
        usize::try_from(shell.counts.pending).unwrap_or_default(),
        decisions.len(),
        "壳徽标与待裁决区块行数对同一事实同数"
    );

    // 左树 ↔ 壳 / 概览：open Bug 计数与规格总数对同一事实同数。
    assert_eq!(
        tree.ledger_open, project_counts.open_bugs,
        "左树台账开放计数与壳计数分叉"
    );
    assert_eq!(tree.ledger_open, OPEN_BUGS, "左树开放 Bug = 夹具真值");
    assert_eq!(tree.ledger_total, TOTAL_BUGS, "左树 Bug 总数 = 夹具真值");
    assert_eq!(
        tree.overview_specs, spec_page.total,
        "左树规格总数与规格进度区块总数分叉"
    );
    assert_eq!(tree.overview_specs, SPECS, "规格总数 = 夹具真值");

    let ledger_input = LedgerFilter::default().to_list_input(PROJECT_KEY);
    let ledger_rows = reader.bug_list(&ledger_input).expect("台账列表装配");
    assert_eq!(
        ledger_rows.total, tree.ledger_total,
        "台账默认「全部」与左树 Bug 总数口径必须一致"
    );
    assert_eq!(ledger_rows.total, TOTAL_BUGS);

    let mut open_filter = LedgerFilter::default();
    open_filter.set_status(Some("open".to_owned()));
    let open_rows = reader
        .bug_list(&open_filter.to_list_input(PROJECT_KEY))
        .expect("台账待修复筛选装配");
    assert_eq!(
        open_rows.total, tree.ledger_open,
        "台账「待修复」筛选与左树开放 Bug 计数口径必须一致"
    );
    assert_eq!(open_rows.total, OPEN_BUGS);
}

#[gpui_kit::test]
fn timeline_paging_advances_to_new_rows(_cx: &mut gpui_kit::TestAppContext) {
    let home = tempfile::tempdir().expect("临时 FORGE_HOME");
    seed_fixture(home.path());
    let conn = open_forge_db(home.path(), &WallClock).expect("开装配库");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let dispatch = DispatchService::new(Arc::clone(&conn), Arc::new(WallClock));
    let timeline = KernelTimeline::new(specs, dispatch);
    let filter = TimelineFilter::all();

    let page1 =
        load_timeline(&timeline, PROJECT_KEY, &filter, 0, TIMELINE_PAGE).expect("时间线第一页装配");
    let page2 = load_timeline(
        &timeline,
        PROJECT_KEY,
        &filter,
        TIMELINE_PAGE,
        TIMELINE_PAGE,
    )
    .expect("时间线第二页装配");

    assert!(
        page1.total > TIMELINE_PAGE,
        "夹具（12 条任务流转 + 规格流转）应超过一页，实际 {}",
        page1.total
    );
    assert_eq!(page1.rows.len(), 10, "第一页每页 10 行");
    let expected_page2 = usize::try_from(page1.total - TIMELINE_PAGE)
        .unwrap_or(0)
        .min(10);
    assert_eq!(
        page2.rows.len(),
        expected_page2,
        "第二页应收余下行（total {}，第 11 行起）",
        page1.total
    );
    let page1_ids: Vec<&str> = page1.rows.iter().map(|row| row.id.as_str()).collect();
    for row in &page2.rows {
        assert!(
            !page1_ids.contains(&row.id.as_str()),
            "翻页后出现新行：第二页行 {} 不应与第一页重复",
            row.id
        );
    }
}
