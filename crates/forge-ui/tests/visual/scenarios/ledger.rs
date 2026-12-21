//! 台账分布图走查（ui-usage §1.1）：真实入口（侧栏项目组 → 左树台账行）→
//! 两栏 224 / 1fr 骨架与三张分布图；溢出场景 22 类错误类型喂「另有 n 类未显示」。

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::repos::CloseKind;
use forge_project::service::{
    BugOutcome, BugService, RecordBugInput, ResolveBugInput, SessionContext,
};
use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::pages::project::ledger::LedgerPage;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, SharedString, px};

use crate::harness::{Anchor, Scenario, Step, id, settle_stable, settle_when};
use crate::scenarios::support::{WALKTHROUGH_SIZE, click, page_of, scenario_at};

struct WallClock;
impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

struct FailRunner;
impl CommandRunner for FailRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "walkthrough runner never runs".to_owned(),
        })
    }
}

fn eid(name: impl Into<SharedString>) -> ElementId {
    ElementId::from(name.into())
}

fn open_bug_service() -> BugService {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-walk-ledger", "", "台账走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    BugService::from_parts(conn, Arc::new(FailRunner), Arc::new(WallClock))
}

fn record(bugs: &BugService, error_type: &str, recurrence_of: Option<&str>) -> String {
    bugs.record_bug(
        &RecordBugInput {
            project_key: String::new(),
            summary: format!("台账走查缺陷：{error_type}"),
            bug_desc: "描述".to_owned(),
            trigger_desc: "触发".to_owned(),
            expected: "预期".to_owned(),
            actual: "实际".to_owned(),
            suspected: None,
            error_type: Some(error_type.to_owned()),
            recurrence_of: recurrence_of.map(str::to_owned),
            source_task_id: None,
            container_slug: None,
        },
        &SessionContext::default(),
    )
    .expect("记走查 bug")
    .card
    .row
    .id
}

fn resolve(bugs: &BugService, bug_id: &str, outcome: BugOutcome) {
    let (commit_hash, fix_approach, unresolved_reason, close_kind, close_reason) = match outcome {
        BugOutcome::Fixed => (
            Some("a".repeat(40)),
            Some("夹具修复方案".to_owned()),
            None,
            None,
            None,
        ),
        BugOutcome::Unresolved => (
            None,
            None,
            Some("夹具无法复现".to_owned()),
            None,
            None,
        ),
        BugOutcome::Closed => (
            None,
            None,
            None,
            Some(CloseKind::NotABug),
            Some("夹具误报关闭".to_owned()),
        ),
    };
    bugs.resolve_bug(
        &ResolveBugInput {
            project_key: String::new(),
            bug_id: bug_id.to_owned(),
            outcome,
            commit_hash,
            fix_approach,
            unresolved_reason,
            close_kind,
            close_reason,
            duplicate_of: None,
        },
        &SessionContext::default(),
    )
    .expect("流转走查 bug");
}

/// 全状态覆盖：待修复 4 / 已修复 1 / 无法复现 1 / 已关闭 1，复发链一根一环。
fn build_charts_fixture() {
    let bugs = open_bug_service();
    let _ = record(&bugs, "clippy", None);
    let _ = record(&bugs, "io-error", None);
    let fixed = record(&bugs, "ui-pixel-drift", None);
    resolve(&bugs, &fixed, BugOutcome::Fixed);
    let unresolved = record(&bugs, "timeout", None);
    resolve(&bugs, &unresolved, BugOutcome::Unresolved);
    let closed = record(&bugs, "config-invalid", None);
    resolve(&bugs, &closed, BugOutcome::Closed);
    let root = record(&bugs, "race-condition", None);
    let _ = record(&bugs, "race-condition", Some(&root));
}

/// 22 个互异错误类型全开放：柱图窗口截断后必有溢出文案。
fn build_overflow_fixture() {
    let bugs = open_bug_service();
    for error_type in crate::scenarios::wire::fixtures::FIX_ERROR_TYPES {
        let _ = record(&bugs, error_type, None);
    }
}

fn settle_visible(describe: &'static str, target: &'static str) -> Step {
    settle_when(describe, move |_, window, _| {
        window.try_find(eid(target)).is_some()
    })
}

fn settle_ledger_loaded() -> Step {
    settle_when("台账读面收敛（快照已装载）", |studio, _, cx| {
        page_of(studio, PageId::Ledger)
            .downcast::<LedgerPage>()
            .expect("台账页视图类型不符")
            .read(cx)
            .is_loaded()
    })
}

/// 项目组侧栏入口（nav-5）：组收敛为单枚菜单项（NamedChild 序 0），非主导航的 "2"。
fn project_entry() -> Anchor {
    Anchor::By(ElementId::NamedChild(
        Arc::new(ElementId::from(SharedString::from("nav-5"))),
        "0".into(),
    ))
}

/// 真实入口链：侧栏项目组入口 → 概览 → 左树「Bug 台账」行，全程点击不经 goto_page。
fn nav_to_ledger() -> Vec<Step> {
    let mut steps = vec![
        click("侧栏项目管理入口", project_entry()),
        settle_when("侧栏切至概览页", |studio, _, _| {
            studio.current_page() == PageId::Overview
        }),
    ];
    steps.push(settle_visible("左树台账行出现", "tree-ledger"));
    steps.push(click("Bug 台账行", id("tree-ledger")));
    steps.push(settle_when("切至台账页", |studio, _, _| {
        studio.current_page() == PageId::Ledger
    }));
    steps.push(settle_ledger_loaded());
    steps.push(settle_visible("分布图行出现", "ledger-chart-status"));
    steps
}

fn expect_legends(window: &gpui_kit::Window, prefix: &str, count: usize) {
    for index in 0..count {
        let legend = eid(SharedString::from(format!("{prefix}-legend-{index}")));
        let snapshot = window
            .try_find(legend)
            .unwrap_or_else(|| panic!("{prefix} 图例第 {index} 项应在场（0 值段图例仍列出）"));
        assert!(snapshot.visible(), "{prefix} 图例第 {index} 项应可见");
    }
}

fn charts_scenario() -> Scenario {
    let mut steps = vec![Step::Act {
        describe: "生产写径构造台账分布图夹具",
        action: Box::new(|_, _, _| build_charts_fixture()),
    }];
    steps.extend(nav_to_ledger());
    steps.extend([
        Step::ExpectWidth {
            element: "tree-rail",
            min: px(222.),
            max: px(226.),
        },
        Step::ExpectState(Box::new(|_, window, _| {
            let stage = window.find(eid("ledger-main")).bounds();
            let rail = window.find(eid("tree-rail")).bounds();
            let page = window.find(eid("ledger-page")).bounds();
            let gap = (stage.size.width + rail.size.width - page.size.width).as_f32();
            assert!(
                gap.abs() < 1.0,
                "右栏 1fr 与左栏 224 应铺满台账页：余量 {gap}"
            );
        })),
        Step::ExpectWidth {
            element: "ledger-chart-status",
            min: px(229.),
            max: px(231.),
        },
        Step::ExpectWidth {
            element: "ledger-chart-recurrence",
            min: px(229.),
            max: px(231.),
        },
        Step::ExpectState(Box::new(|_, window, _| {
            expect_legends(window, "ledger-donut-status", 4);
            expect_legends(window, "ledger-donut-recurrence", 2);
        })),
        Step::Snapshot("ledger-charts"),
    ]);
    scenario_at(WALKTHROUGH_SIZE, "ledger-charts", steps)
}

fn overflow_scenario() -> Scenario {
    let mut steps = vec![Step::Act {
        describe: "生产写径构造 22 类错误类型夹具",
        action: Box::new(|_, _, _| build_overflow_fixture()),
    }];
    steps.extend(nav_to_ledger());
    steps.push(settle_stable("柱图按实测容器宽收敛", "ledger-type-chart-overflow"));
    steps.push(Step::ExpectState(Box::new(|studio, window, cx| {
        let page = page_of(studio, PageId::Ledger)
            .downcast::<LedgerPage>()
            .expect("台账页视图类型不符");
        let stats = page.read(cx).stats().expect("台账已装载");
        let total = stats.by_error_type.len();
        let plot = window.find(eid("ledger-type-chart-plot-area")).bounds();
        // 条数窗口走 graph 正本函数，断言口径与产品侧同源。
        let (shown, hidden) = forge_ui::common::graph::bar_window(plot.size.width.as_f32(), total);
        assert!(
            hidden > 0 && shown < 20,
            "22 类夹具应产生溢出：total {total} shown {shown} hidden {hidden}"
        );
        let overflow = window.find("ledger-type-chart-overflow");
        assert!(
            overflow.visible()
                && overflow.bounds().origin.y >= plot.origin.y + plot.size.height,
            "溢出文案应在柱图下方在场可见"
        );
        // 溢出文案文本（另有 n 类未显示，可在下方筛选查看）由 PNG 截图目检取证；
        // n 的数值口径已由 stats 总数与实测容器宽在本断言独立复算（公式+上限 20）。
        expect_legends(window, "ledger-donut-status", 4);
        expect_legends(window, "ledger-donut-recurrence", 2);
    })));
    steps.push(Step::Snapshot("ledger-chart-overflow"));
    scenario_at(WALKTHROUGH_SIZE, "ledger-chart-overflow", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![charts_scenario(), overflow_scenario()]
}
