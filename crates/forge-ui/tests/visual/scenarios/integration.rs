//! Agent 集成页走查：卡片选中与运行状态。

use super::support::{
    integration_state, 
    expect_viewport, 
    expect_dialog, 
    scenario, 
    click,
};


use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::Studio;

use gpui_kit::{
    App, Window, px, size,
};

use crate::harness::{
    Scenario, Step,
    id, nav, settle_stable, settle_when,
};
fn expect_integration_selected(studio: &Studio, _window: &Window, cx: &App) {
    let state = integration_state(studio, cx);
    assert_eq!(studio.current_page(), PageId::Integration);
    assert_eq!(
        state.selected_agent.as_deref(),
        Some(catalog::agent_display_names()[0])
    );
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let table = scenario(
        "integration-table-narrow-wide",
        vec![
            click("侧栏导航 → Agent 集成", nav("nav-30")),
            Step::ExpectState(Box::new(expect_integration_selected)),
            Step::Resize {
                size: size(px(1492.), px(880.)),
            },
            Step::ExpectState(expect_viewport(size(px(1492.), px(880.)))),
            Step::Snapshot("table-narrow"),
            Step::Resize {
                size: size(px(1560.), px(880.)),
            },
            Step::ExpectState(expect_viewport(size(px(1560.), px(880.)))),
            Step::Snapshot("table-wide"),
        ],
    );
    let dialog = scenario(
        "integration-install-dialog-cancel",
        vec![
            click("侧栏导航 → Agent 集成", nav("nav-30")),
            click("安装到此 Agent", id("install-to-agent")),
            Step::ExpectState(expect_dialog(true)),
            Step::Snapshot("install-dialog"),
            settle_stable("对话框入场收敛", "dialog-cancel"),
            click("对话框取消", id("dialog-cancel")),
            settle_when("对话框关闭", |studio, _, cx| {
                integration_state(studio, cx).pending.is_none()
            }),
            Step::ExpectState(expect_dialog(false)),
        ],
    );
    vec![table, dialog]
}
