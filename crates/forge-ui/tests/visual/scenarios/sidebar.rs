//! 侧栏走查：折叠、展开与宽度收拢；侧栏入口逐页落位与折叠图标栏可达。

use super::support::{click, expect_nav, expect_sidebar, nav_entry, scenario, settle_sidebar_width};
use forge_ui::pages::PageId;
use gpui_kit::{point, px};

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
            Step::DragMid {
                control: "侧栏分隔条",
                from: point(px(50.), px(400.)),
                to: point(px(260.), px(400.)),
                name: "sidebar-collapsed-dragging",
            },
            Step::ExpectState(expect_sidebar(
                forge_ui::shell::SIDEBAR_COLLAPSED_WIDTH,
                true,
            )),
            click("侧栏展开", id("toggle-nav")),
            settle_sidebar_width("展开宽度动画收敛"),
            Step::ExpectState(expect_sidebar(256., false)),
            Step::Snapshot("sidebar-reexpanded"),
        ],
    );
    vec![toggle, resize, rail_reach_scenario()]
}
