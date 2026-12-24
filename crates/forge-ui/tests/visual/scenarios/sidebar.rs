//! 侧栏走查：折叠、展开与宽度收拢；侧栏入口逐页落位与折叠图标栏可达；
//! 展开菜单行计数徽标内边距（ui-usage §4.3）。

use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_ui::shell::NAV_BADGE_ROW_INSET;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Window, point, px};

use super::support::{
    click, expect_nav, expect_sidebar, nav_entry, reload_studio, scenario,
    settle_projects_loaded, settle_sidebar_width,
};
use forge_ui::pages::PageId;
use crate::harness::{Expect, Scenario, Step, id};

fn expect_current(page: PageId) -> Expect {
    Box::new(move |studio: &forge_ui::Studio, _, _| {
        assert_eq!(
            studio.current_page(),
            page,
            "侧栏入口应直达 {page:?}"
        );
    })
}

/// 折叠图标栏逐页可达：真实点击 nav-btn-<order> 直达四页（ui-usage §1）。
fn rail_reach_scenario() -> Scenario {
    let mut steps: Vec<Step> = Vec::new();
    for (page, btn, snap) in [
        (PageId::Experts, "nav-btn-10", "rail-experts"),
        (PageId::Skills, "nav-btn-20", "rail-skills"),
        (PageId::Hooks, "nav-btn-30", "rail-hooks"),
        (PageId::Mcp, "nav-btn-40", "rail-mcp"),
        (PageId::Integration, "nav-btn-50", "rail-integration"),
    ] {
        steps.push(click("图标栏入口", id(btn)));
        steps.push(Step::ExpectState(expect_current(page)));
        steps.push(Step::Snapshot(snap));
    }
    let mut reach = vec![
        click("侧栏收起", id("toggle-nav")),
        settle_sidebar_width("折叠宽度动画收敛"),
        Step::ExpectState(expect_nav(true)),
    ];
    reach.append(&mut steps);
    scenario("sidebar-rail-reach-pages", reach)
}

struct BadgeClock;
impl Clock for BadgeClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

/// 徽标内边距夹具：单项目一枚待验收 spec（批内幂等：spec 已存在则跳过）。
fn seed_badge_inset_fixture() {
    let home = forge_ui::catalog::forge_home();
    crate::project_seed::seed_project_row(
        &home,
        "walk-badge-inset",
        "walk-badge-inset",
        "徽标内边距走查项目",
    );
    let conn = forge_compose::open_forge_db(&home, &BadgeClock).expect("走查临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("walkthrough-project"),
    };
    let slug = "badge-inset-pending";
    if specs
        .find_spec("walk-badge-inset", slug)
        .expect("查走查 spec 失败")
        .is_some()
    {
        return;
    }
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: "walk-badge-inset".to_owned(),
                slug: slug.to_owned(),
                title: "徽标内边距走查规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G".to_owned(),
                    brief: None,
                    acs: vec!["徽标内边距走查 AC".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            BadgeClock.now(),
        )
        .expect("预置走查 spec 失败");
    for to in [
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
    ] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: "walk-badge-inset".to_owned(),
                    slug: slug.to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                BadgeClock.now(),
            )
            .expect("流转走查 spec 失败");
    }
}

/// 徽标锚点绘制圆的右缘：徽标容器是零宽锚点，绘制圆自锚点右缘溢出 4px/位
/// （与 scenarios/shell.rs badge_painted_right 同式；本场景不折叠，只取展开态）。
fn badge_painted_right(anchor_left: gpui_kit::Pixels, digits: f32) -> gpui_kit::Pixels {
    anchor_left + px(4. * digits)
}

fn badge_digits(pending: u64) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "位数 ≤3，f32 精度足够")]
    let digits = if pending > 99 {
        3
    } else {
        pending.to_string().len()
    } as f32;
    digits
}

/// 概览菜单行内的徽标快照：`nav-badge` 在 4 个入口同名，按路径含 nav-5 筛选
/// （与 scenarios/shell.rs badge_in_overview_row 同式）。
fn badge_in_overview_row(window: &Window) -> Option<gpui_kit::base::test_support::ElementSnapshot> {
    window
        .find_all(ElementId::from("nav-badge"))
        .into_iter()
        .find(|badge| badge.path().iter().any(|id| id.to_string().contains("nav-5")))
}

/// 徽标内边距：展开菜单行内徽标 bounds 完整落在行 bounds 内，
/// 且绘制右缘距行右缘 ≥ NAV_BADGE_ROW_INSET（行内边距 p_2 − 补位回落 2px）。
fn badge_inset_scenario() -> Scenario {
    scenario(
        "sidebar-badge-inset",
        vec![
            Step::Act {
                describe: "预置单枚待裁决夹具（经内核写径，批内幂等）",
                action: Box::new(|_, _, _| seed_badge_inset_fixture()),
            },
            reload_studio(),
            settle_projects_loaded(),
            Step::Settle {
                describe: "壳计数收敛（待裁决非零）",
                until: Box::new(|studio, _, _| studio.counts().pending > 0),
            },
            Step::ExpectState(Box::new(|studio, window, _| {
                let pending = studio.counts().pending;
                // 行 id 是 NamedChild(nav-5, "0") 形态（gpui-kit SidebarMenuItem 注册）。
                let row = window
                    .find(ElementId::from((ElementId::from("nav-5"), "0")))
                    .bounds();
                let badge = badge_in_overview_row(window)
                    .expect("概览菜单行内应有徽标")
                    .bounds();
                assert!(
                    badge.left() >= row.left() - px(1.)
                        && badge.right() <= row.right() + px(1.)
                        && badge.top() >= row.top() - px(1.)
                        && badge.bottom() <= row.bottom() + px(1.),
                    "徽标 bounds 应完整落在菜单行 bounds 内：badge {badge:?} row {row:?}"
                );
                let painted_right = badge_painted_right(badge.left(), badge_digits(pending));
                assert!(
                    painted_right <= row.right() + px(1.),
                    "徽标绘制圆（自锚点溢出 4px/位）应完整落在菜单行内：painted {painted_right:?} row right {:?}",
                    row.right()
                );
                assert!(
                    badge.right() <= row.right() - px(NAV_BADGE_ROW_INSET) + px(1.),
                    "徽标 bounds 右缘应距行右缘 ≥ NAV_BADGE_ROW_INSET({NAV_BADGE_ROW_INSET}px)：badge right {:?} row right {:?}",
                    badge.right(),
                    row.right()
                );
            })),
            Step::Snapshot("sidebar-badge-inset"),
        ],
    )
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let toggle = scenario(
        "sidebar-collapse-expand",
        vec![
            click("侧栏导航 → 专家团", nav_entry(10)),
            Step::ExpectState(expect_current(PageId::Experts)),
            Step::Snapshot("sidebar-expanded"),
            click("侧栏收起", id("toggle-nav")),
            settle_sidebar_width("折叠宽度动画收敛"),
            Step::ExpectState(expect_nav(true)),
            Step::Snapshot("sidebar-collapsed"),
            click("侧栏展开", id("toggle-nav")),
            settle_sidebar_width("展开宽度动画收敛"),
            Step::ExpectState(expect_nav(false)),
            Step::Snapshot("sidebar-reexpanded"),
        ],
    );
    let resize = scenario(
        "sidebar-resize-drag",
        vec![
            Step::Snapshot("sidebar-expanded"),
            Step::DragMid {
                control: "侧栏分隔条",
                from: point(px(172.), px(400.)),
                to: point(px(260.), px(400.)),
                name: "sidebar-dragging",
            },
            Step::ExpectState(expect_sidebar(256., false)),
            settle_sidebar_width("拖宽动画收敛"),
            Step::Snapshot("sidebar-resized"),
            click("侧栏收起", id("toggle-nav")),
            settle_sidebar_width("折叠宽度动画收敛"),
            Step::ExpectState(expect_sidebar(
                forge_ui::shell::SIDEBAR_COLLAPSED_WIDTH,
                true,
            )),
            Step::Snapshot("sidebar-drag-collapsed"),
            // 收起态拖右缘：起点实际宽 48，48 + (260 − 50) = 258 越过阈值展开。
            Step::DragMid {
                control: "侧栏分隔条",
                from: point(px(50.), px(400.)),
                to: point(px(260.), px(400.)),
                name: "sidebar-collapsed-dragging",
            },
            Step::ExpectState(expect_sidebar(258., false)),
            settle_sidebar_width("收起态拖宽展开收敛"),
            Step::ExpectState(expect_nav(false)),
            Step::Snapshot("sidebar-collapsed-drag-expanded"),
            Step::DragMid {
                control: "侧栏分隔条",
                from: point(px(259.), px(400.)),
                to: point(px(40.), px(400.)),
                name: "sidebar-drag-back-collapsing",
            },
            Step::ExpectState(expect_sidebar(
                forge_ui::shell::SIDEBAR_COLLAPSED_WIDTH,
                true,
            )),
            Step::Snapshot("sidebar-drag-back-collapsed"),
            click("侧栏展开", id("toggle-nav")),
            settle_sidebar_width("展开宽度动画收敛"),
            Step::ExpectState(expect_sidebar(forge_ui::shell::SIDEBAR_DEFAULT_WIDTH, false)),
            Step::Snapshot("sidebar-reexpanded"),
        ],
    );
    vec![toggle, resize, rail_reach_scenario(), badge_inset_scenario()]
}
