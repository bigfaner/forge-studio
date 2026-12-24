//! Agent 集成页走查：卡片选中与运行状态。

use super::support::{
    integration_state, 
    expect_viewport, 
    expect_dialog, 
    scenario, 
    scenarios_on,
    click,
};


use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::Studio;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    App, ElementId, Window, px, size,
};

use crate::harness::{
    Scenario, Step,
    id, settle_stable, settle_when,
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
    let scope_choice = scenario(
        "integration-install-scope-choice",
        vec![
            click("安装到此 Agent", id("install-to-agent")),
            Step::ExpectState(expect_dialog(true)),
            settle_stable("对话框入场收敛", "dialog-cancel"),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                for anchor in ["scope-choice-row", "scope-choice-user", "scope-choice-project"] {
                    assert!(
                        window
                            .try_find(ElementId::from(anchor))
                            .is_some_and(|el| el.visible()),
                        "Agent 集成页安装对话框落点单选锚 {anchor} 应在场且可见"
                    );
                }
            })),
            Step::Snapshot("integration-install-scope-choice"),
            click("对话框取消", id("dialog-cancel")),
            settle_when("对话框关闭", |studio, _, cx| {
                integration_state(studio, cx).pending.is_none()
            }),
            Step::ExpectState(expect_dialog(false)),
        ],
    );
    scenarios_on(PageId::Integration, vec![table, dialog, scope_choice])
}
