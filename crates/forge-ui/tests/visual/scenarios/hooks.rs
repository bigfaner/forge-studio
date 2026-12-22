//! Hooks 页走查：默认态、条目与 Agent 切换、标题栏折叠。

use super::support::{
    page_of, 
    expect_viewport, 
    scenario, 
    scenarios_on,
    click,
};


use forge_ui::catalog;
use forge_ui::hooks_page::{self, HooksPage, HooksState};
use forge_ui::pages::PageId;
use forge_ui::Studio;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    App, ElementId, Pixels, Size, Window, point, px, size,
};

use crate::harness::{
    Rgb, Scenario, Step,
    id,
};
const TAG_WARNING_BACKGROUND: Rgb = (0xff, 0xfb, 0xeb);

fn hooks_state<'a>(studio: &'a Studio, cx: &'a App) -> &'a HooksState {
    let view = page_of(studio, PageId::Hooks)
        .downcast::<HooksPage>()
        .unwrap_or_else(|_| panic!("Hooks 页视图类型不符"));
    view.read(cx).state()
}

fn expect_hooks_default(studio: &Studio, _window: &Window, cx: &App) {
    assert_eq!(studio.current_page(), PageId::Hooks);
    let state = hooks_state(studio, cx);
    let names = catalog::agent_display_names();
    assert_eq!(state.selected_agent, Some(names[0]), "默认选中第一个 Agent");
    assert_eq!(
        hooks_page::hook_options(state).first().map(|entry| entry.entry),
        state.selected_hook,
        "默认选中第一个入口"
    );
    assert_eq!(
        hooks_page::resolve_hook(state).map(|entry| entry.event_name),
        Some("PreToolUse"),
        "详情应指向第一个入口 PreToolUse"
    );
}

fn expect_hooks_agent_switched(studio: &Studio, window: &Window, cx: &App) {
    let state = hooks_state(studio, cx);
    let names = catalog::agent_display_names();
    assert_eq!(
        state.selected_agent,
        Some(names[1]),
        "切换后应选中第 2 个 Agent"
    );
    assert_eq!(
        hooks_page::resolve_hook(state).map(|entry| entry.entry),
        state.selected_hook,
        "切换 Agent 后选中入口按身份解析"
    );
    window
        .try_find(ElementId::from("hooks-note-header"))
        .expect("说明面板应在 Agent 切换后保持渲染");
    eprintln!(
        "hooks-switch-agent: 面板标题推导值 {:?}（gpui-kit 未公开渲染文本查询，标题含新 Agent 名为推导级验证，显式留痕）",
        format!("说明 · {}", names[1])
    );
}

const HOOKS_VIEWPORT: Size<Pixels> = Size {
    width: px(1280.),
    height: px(820.),
};

fn hooks_header_click(collapse_to: bool) -> Step {
    Step::ClickUntil {
        control: "Hooks 说明面板标题条",
        at: point(
            HOOKS_VIEWPORT.width - px(462.),
            HOOKS_VIEWPORT.height - px(24.),
        ),
        dy: px(-16.),
        max_steps: 12,
        until: Box::new(move |studio: &Studio, _: &Window, cx: &App| {
            hooks_state(studio, cx).panel.collapsed == collapse_to
        }),
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let at_1280 = |name: &'static str, steps: Vec<Step>| {
        let mut all = vec![
            Step::Resize {
                size: size(px(1280.), px(820.)),
            },
            Step::ExpectState(expect_viewport(size(px(1280.), px(820.)))),
        ];
        let mut steps = steps;
        all.append(&mut steps);
        scenario(name, all)
    };
    scenarios_on(
        PageId::Hooks,
        vec![
        at_1280(
            "hooks-default",
            vec![
                Step::ExpectState(Box::new(expect_hooks_default)),
                Step::Snapshot("hooks-default"),
                Step::ProbePixel {
                    at: point(px(254.), px(321.)),
                    expected: TAG_WARNING_BACKGROUND,
                },
            ],
        ),
        at_1280(
            "hooks-switch-agent",
            vec![
                click("左栏第 2 个 Agent 行", id("entry-card-1")),
                Step::ExpectState(Box::new(expect_hooks_agent_switched)),
                Step::Snapshot("hooks-switch-agent"),
            ],
        ),
        at_1280(
            "hooks-panel-collapse",
            vec![
                Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                    assert!(
                        !hooks_state(studio, cx).panel.collapsed,
                        "说明面板默认应展开"
                    );
                })),
                hooks_header_click(false),
                Step::Snapshot("hooks-panel-collapsed"),
                hooks_header_click(true),
                Step::Snapshot("hooks-panel-reexpanded"),
            ],
        ),
        ],
    )
}
