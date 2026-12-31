//! Hooks 页走查：4 入口 Collapsible 卡片平铺、折叠线以下先滚入视口再展开、
//! Agent 选择器切换与不支持项静默/禁行胶囊。

use super::support::{
    click, expect_picker_leading, expect_viewport, page_of, scenario, scenarios_on, select_agent,
};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::hooks_page::{HooksPage, HooksState};
use forge_ui::pages::PageId;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, SharedString, Size, Window, point, px, size};

use crate::harness::{Anchor, Scenario, Step, id, settle_when};

const HOOKS_VIEWPORT: Size<gpui_kit::Pixels> = size(px(1280.), px(820.));
const HOOK_KEYS: [&str; 4] = ["pre-tool-use", "worker-start", "worker-stop", "stop"];

fn hooks_view<'a>(studio: &'a Studio, cx: &'a App) -> &'a HooksPage {
    page_of(studio, PageId::Hooks)
        .downcast::<HooksPage>()
        .unwrap_or_else(|_| panic!("Hooks 页视图类型不符"))
        .read(cx)
}

fn hooks_state<'a>(studio: &'a Studio, cx: &'a App) -> &'a HooksState {
    hooks_view(studio, cx).state()
}

fn at_1280_scenario(name: &'static str, steps: Vec<Step>) -> Scenario {
    let mut all = vec![
        Step::Resize {
            size: HOOKS_VIEWPORT,
        },
        Step::ExpectState(expect_viewport(HOOKS_VIEWPORT)),
    ];
    all.extend(steps);
    scenario(name, all)
}

fn expect_default_cards(studio: &Studio, window: &Window, cx: &App) {
    assert_eq!(studio.current_page(), PageId::Hooks);
    assert_eq!(
        hooks_state(studio, cx).selected_agent,
        Some(catalog::agent_picker_options()[0].display_name.as_str()),
        "进入 Hooks 页应默认选中 Agent 选择器首项"
    );
    assert!(
        window
            .try_find(ElementId::from("hooks-agent-picker"))
            .is_some_and(|el| el.visible()),
        "hooks-agent-picker 应在场且可见"
    );
    for key in HOOK_KEYS {
        let card_id = ElementId::from(SharedString::from(format!("hooks-card-{key}")));
        let card = window
            .try_find(card_id)
            .unwrap_or_else(|| panic!("hooks-card-{key} 应在场"));
        assert!(card.visible(), "hooks-card-{key} 应可见");
        let preview_id = ElementId::from(SharedString::from(format!("hooks-preview-{key}")));
        assert!(
            window.try_find(preview_id).is_none(),
            "默认折叠态 hooks-preview-{key} 不应展开"
        );
    }
    expect_antigravity_unsupported(studio, window, cx);
}

fn expect_claude_code_supported(_studio: &Studio, window: &Window, _cx: &App) {
    for key in HOOK_KEYS {
        let unsupported_id =
            ElementId::from(SharedString::from(format!("hooks-card-unsupported-{key}")));
        assert!(
            window.try_find(unsupported_id).is_none(),
            "Claude Code 受支持卡片 hooks-card-{key} 应健康静默（无不支持胶囊）"
        );
    }
}

fn expect_antigravity_unsupported(_studio: &Studio, window: &Window, _cx: &App) {
    let unsupported_id = ElementId::from("hooks-card-unsupported-worker-stop");
    assert!(
        window
            .try_find(unsupported_id)
            .is_some_and(|el| el.visible()),
        "Antigravity 下 worker-stop 应显示禁行图标「不支持」胶囊"
    );
    for key in ["pre-tool-use", "worker-start", "stop"] {
        let unsupported_id =
            ElementId::from(SharedString::from(format!("hooks-card-unsupported-{key}")));
        assert!(
            window.try_find(unsupported_id).is_none(),
            "Antigravity 下受支持卡 {key} 不应显示「不支持」胶囊"
        );
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let picker_ix = |name: &str| {
        catalog::agent_picker_options()
            .iter()
            .position(|opt| opt.display_name == name)
            .unwrap_or_else(|| panic!("Agent 选择器应含 {name}"))
    };
    let antigravity_ix = picker_ix("Antigravity");
    let claude_code_ix = picker_ix("Claude Code");

    let default_cards = at_1280_scenario(
        "hooks-cards-default",
        vec![
            Step::ExpectState(Box::new(expect_default_cards)),
            Step::ExpectState(expect_picker_leading("hooks-agent-picker")),
            Step::Snapshot("hooks-cards-default"),
        ],
    );

    let expand_and_scroll = at_1280_scenario(
        "hooks-card-expand-and-scroll",
        vec![
            click(
                "展开 PreToolUse Hook 卡片",
                id("hooks-card-header-pre-tool-use"),
            ),
            settle_when("PreToolUse 预览展开", |_, window, _| {
                window
                    .try_find(ElementId::from("hooks-preview-pre-tool-use"))
                    .is_some_and(|el| el.visible())
            }),
            Step::ExpectState(Box::new(|_, window, _| {
                for anchor in ["hooks-kv-target", "hooks-copy-preview-pre-tool-use"] {
                    assert!(
                        window
                            .try_find(ElementId::from(anchor))
                            .is_some_and(|el| el.visible()),
                        "{anchor} 展开后应可见"
                    );
                }
            })),
            Step::Scroll {
                control: "滚动 Hooks 卡片区使 Stop 卡片入视口",
                at: Anchor::At(point(px(640.), px(400.))),
                delta: point(px(0.), px(-1200.)),
            },
            settle_when("Stop 卡片标题滚入视口", |_, window, _| {
                window
                    .try_find(ElementId::from("hooks-card-header-stop"))
                    .is_some_and(|el| {
                        el.visible()
                            && el.bounds().bottom() <= window.viewport_size().height - px(28.)
                    })
            }),
            click("展开折叠线以下 Stop Hook 卡片", id("hooks-card-header-stop")),
            settle_when("Stop 预览展开", |_, window, _| {
                window
                    .try_find(ElementId::from("hooks-preview-stop"))
                    .is_some()
            }),
            Step::Scroll {
                control: "滚动 Hooks 卡片区使展开的 Stop 预览入视口",
                at: Anchor::At(point(px(640.), px(400.))),
                delta: point(px(0.), px(-400.)),
            },
            settle_when("Stop 预览滚入视口可见", |_, window, _| {
                window
                    .try_find(ElementId::from("hooks-preview-stop"))
                    .is_some_and(|el| el.visible())
            }),
            Step::Snapshot("hooks-card-expanded"),
        ],
    );

    let mut switch_steps = select_agent("hooks-agent-picker", claude_code_ix);
    switch_steps.extend([
        settle_when("Agent 切换至 Claude Code 收敛", |studio, _, cx| {
            hooks_state(studio, cx).selected_agent == Some("Claude Code")
        }),
        Step::ExpectState(Box::new(expect_claude_code_supported)),
        Step::Snapshot("hooks-agent-claude-code"),
    ]);
    switch_steps.push(click("目标 Agent 下拉", id("hooks-agent-picker")));
    for _ in 0..claude_code_ix - antigravity_ix {
        switch_steps.push(Step::Keystrokes { text: "up" });
    }
    switch_steps.extend([
        Step::Keystrokes { text: "enter" },
        settle_when("Agent 切回 Antigravity 收敛", |studio, _, cx| {
            hooks_state(studio, cx).selected_agent == Some("Antigravity")
        }),
        Step::ExpectState(Box::new(expect_antigravity_unsupported)),
        Step::Snapshot("hooks-agent-antigravity"),
    ]);
    let agent_switch = at_1280_scenario("hooks-agent-switch-unsupported", switch_steps);

    scenarios_on(
        PageId::Hooks,
        vec![default_cards, expand_and_scroll, agent_switch],
    )
}
