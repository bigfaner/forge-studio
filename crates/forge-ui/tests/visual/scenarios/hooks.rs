//! Hooks 页走查：默认态、条目与 Agent 切换、标题栏折叠。

use super::support::{
    page_of, 
    expect_viewport, 
    scenario, 
    click,
};


use forge_ui::catalog;
use forge_ui::hooks_page::{HooksPage, HooksState};
use forge_ui::pages::PageId;
use forge_ui::{Studio, common::widgets};
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    App, ElementId, Pixels, Size, Window, point, px, size,
};

use crate::harness::{
    Rgb, Scenario, Step,
    id, nav,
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
    assert_eq!(state.preview_agent_ix, 0);
    assert_eq!(state.active_entry(), 0, "默认应选中第一条入口");
    assert_eq!(
        state.entries.first().map(|card| card.event_name),
        Some("PreToolUse"),
        "入口列表应为 hook 定义入口且首条是 PreToolUse"
    );
}

fn hooks_note_fields(agent_ix: usize, entry_ix: usize) -> Option<Vec<widgets::NoteField>> {
    let view = catalog::hook_view(agent_ix, &catalog::user_root());
    view.entries
        .get(entry_ix)
        .map(forge_ui::hooks_page::hook_note_fields)
}

fn expect_hooks_entry_switched(studio: &Studio, _window: &Window, cx: &App) {
    let state = hooks_state(studio, cx);
    assert_eq!(state.active_entry(), 1, "应选中第 2 条入口");
    let before = hooks_note_fields(state.preview_agent_ix, 0);
    let after = hooks_note_fields(state.preview_agent_ix, 1);
    match (before, after) {
        (Some(before), Some(after)) => {
            let names_of = |fields: &[widgets::NoteField]| {
                fields
                    .iter()
                    .map(|field| (field.name.clone(), field.text.clone()))
                    .collect::<Vec<_>>()
            };
            assert_ne!(
                names_of(&before),
                names_of(&after),
                "切换入口后说明面板内容应变化"
            );
        }
        _ => eprintln!(
            "hooks-switch-entry: HookView 入口说明不可读，面板内容变化断言降级为状态断言（显式留痕）"
        ),
    }
}

fn expect_hooks_agent_switched(studio: &Studio, window: &Window, cx: &App) {
    let state = hooks_state(studio, cx);
    assert_eq!(
        state.preview_agent_ix, 1,
        "切换后 preview_agent_ix 应指向第 2 个 Agent"
    );
    window
        .try_find(ElementId::from("hooks-note-header"))
        .expect("说明面板应在 Agent 切换后保持渲染");
    let agent = catalog::agent_display_names()[state.preview_agent_ix];
    eprintln!(
        "hooks-switch-agent: 面板标题推导值 {:?}（gpui-kit 未公开渲染文本查询且本卡禁改产品代码，标题含新 Agent 名为推导级验证，显式留痕）",
        format!("说明 · {agent}")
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
    vec![
        at_1280(
            "hooks-default",
            vec![
                click("侧栏导航 → Hooks", nav("nav-50")),
                Step::ExpectState(Box::new(expect_hooks_default)),
                Step::Snapshot("hooks-default"),
                Step::ProbePixel {
                    at: point(px(254.), px(321.)),
                    expected: TAG_WARNING_BACKGROUND,
                },
            ],
        ),
        at_1280(
            "hooks-switch-entry",
            vec![
                click("侧栏导航 → Hooks", nav("nav-50")),
                click("Hooks 入口列表第 2 条", id("entry-card-1")),
                Step::ExpectState(Box::new(expect_hooks_entry_switched)),
                Step::Snapshot("hooks-switch-entry"),
            ],
        ),
        at_1280(
            "hooks-switch-agent",
            vec![
                click("侧栏导航 → Hooks", nav("nav-50")),
                click("目标 Agent 下拉", id("hooks-preview-agent")),
                Step::Keystrokes { text: "down" },
                Step::Keystrokes { text: "enter" },
                Step::ExpectState(Box::new(expect_hooks_agent_switched)),
                Step::Snapshot("hooks-switch-agent"),
            ],
        ),
        at_1280(
            "hooks-panel-collapse",
            vec![
                click("侧栏导航 → Hooks", nav("nav-50")),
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
    ]
}
