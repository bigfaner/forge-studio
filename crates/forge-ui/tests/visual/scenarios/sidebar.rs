//! 侧栏走查：折叠、展开与宽度收拢。

use super::support::{
    expect_nav, 
    expect_sidebar, 
    settle_sidebar_width, 
    scenario, 
    click,
};



use gpui_kit::{
    point, px,
};

use crate::harness::{
    Scenario, Step,
    id, nav,
};
pub(super) fn scenarios() -> Vec<Scenario> {
    let toggle = scenario(
        "sidebar-collapse-expand",
        vec![
            click("侧栏导航 → 技能", nav("nav-10")),
            Step::ExpectState(expect_nav(false)),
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
    vec![toggle, resize]
}
