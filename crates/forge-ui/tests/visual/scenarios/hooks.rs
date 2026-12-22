//! Hooks 页走查：Agent 清单默认态、切换 Agent 选项重建、select 与详情联动、
//! 半装 Agent 琥珀徽标、分栏尺寸与 MCP 页一致、面板折叠。

use std::path::Path;

use super::support::{click, click_sidebar, expect_viewport, page_of, scenario, scenarios_on};
use forge_agents::Agent;
use forge_ui::catalog;
use forge_ui::common::widgets::PillVariant;
use forge_ui::hooks_page::{self, HooksPage, HooksState};
use forge_ui::pages::PageId;
use forge_ui::Studio;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, Pixels, SharedString, Size, Window, point, px, size};

use crate::harness::{Rgb, Scenario, Step, expect_pixel, id};

fn hooks_view<'a>(studio: &'a Studio, cx: &'a App) -> &'a HooksPage {
    page_of(studio, PageId::Hooks)
        .downcast::<HooksPage>()
        .unwrap_or_else(|_| panic!("Hooks 页视图类型不符"))
        .read(cx)
}

fn hooks_state<'a>(studio: &'a Studio, cx: &'a App) -> &'a HooksState {
    hooks_view(studio, cx).state()
}

fn expect_select_value(
    studio: &Studio,
    window: &Window,
    cx: &App,
    describe: &'static str,
) {
    let state = hooks_state(studio, cx);
    let view = hooks_view(studio, cx);
    let resolved = hooks_page::resolve_hook(state).expect("选中 Agent 应有可解析 hook 入口");
    let expected = hooks_page::hook_option_label(resolved);
    assert_eq!(
        view.hook_select_value(cx).as_deref(),
        Some(expected.as_str()),
        "{describe}: select 显示值应与 resolve_hook 解析的入口一致"
    );
    window
        .try_find(ElementId::from("hooks-hook-select"))
        .expect("头行 hook select 应在场");
}

fn expect_default(studio: &Studio, window: &Window, cx: &App) {
    assert_eq!(studio.current_page(), PageId::Hooks);
    let names = catalog::agent_display_names();
    let state = hooks_state(studio, cx);
    assert_eq!(
        state.selected_agent,
        Some(names[0]),
        "进入页面应默认选中第一个 Agent"
    );
    assert_eq!(
        hooks_page::hook_options(state).first().map(|entry| entry.entry),
        state.selected_hook,
        "默认选中该 Agent 的第一个 hook 入口"
    );
    for id in ["hooks-agent-list", "hooks-detail", "hooks-preview"] {
        window
            .try_find(ElementId::from(id))
            .unwrap_or_else(|| panic!("{id} 应在场"));
    }
    window
        .try_find(ElementId::from("hooks-agent-row-0"))
        .expect("左栏 Agent 行 hooks-agent-row-0 应在场");
    window
        .try_find(ElementId::from("hooks-note-header"))
        .expect("说明面板应随有效 (Agent, hook) 渲染");
    expect_select_value(studio, window, cx, "默认态");
}

fn expect_agent_switched(studio: &Studio, window: &Window, cx: &App) {
    let names = catalog::agent_display_names();
    let state = hooks_state(studio, cx);
    assert_eq!(
        state.selected_agent,
        Some(names[1]),
        "点击左栏第 2 行后应选中第 2 个 Agent"
    );
    let options = hooks_page::hook_options(state);
    assert_eq!(
        options.len(),
        hooks_state(studio, cx)
            .agents
            .iter()
            .find(|card| Some(card.display_name) == state.selected_agent)
            .map_or(0, |card| card.entries.len()),
        "切换后 select 选项应来自新 Agent 的 hook 入口"
    );
    let first = options
        .first()
        .unwrap_or_else(|| panic!("切换后的 Agent 应有 hook 入口"));
    assert_eq!(
        state.selected_hook,
        Some(first.entry),
        "切换 Agent 后选中入口应与新 Agent 选项组对齐"
    );
    let labels: Vec<_> = options.iter().map(hooks_page::hook_option_label).collect();
    let select_value = hooks_view(studio, cx)
        .hook_select_value(cx)
        .expect("切换 Agent 后 select 应有显示值");
    assert!(
        labels.contains(&select_value),
        "select 显示值 {select_value:?} 应落在新 Agent 的选项集 {labels:?} 内"
    );
    expect_select_value(studio, window, cx, "切换 Agent");
}

fn expect_sync_panels(window: &Window, describe: &'static str) {
    for id in ["hooks-detail", "hooks-preview", "hooks-note-header"] {
        window
            .try_find(ElementId::from(id))
            .unwrap_or_else(|| panic!("{describe}: {id} 应随 (Agent, hook) 刷新在场"));
    }
}

fn expect_hook_picked(studio: &Studio, window: &Window, cx: &App) {
    let state = hooks_state(studio, cx);
    let options = hooks_page::hook_options(state);
    assert!(options.len() >= 2, "前提：当前 Agent 至少有 2 个 hook 入口");
    assert_eq!(
        hooks_page::resolve_hook(state).map(|entry| entry.entry),
        Some(options[1].entry),
        "select 下选第 2 项应驱动 SelectHook 并刷新详情解析"
    );
    expect_select_value(studio, window, cx, "切换 hook 入口");
    expect_sync_panels(window, "切换 hook 入口后");
}

fn expect_sync_after_agent_switch(studio: &Studio, window: &Window, cx: &App) {
    let names = catalog::agent_display_names();
    let state = hooks_state(studio, cx);
    assert_eq!(
        state.selected_agent,
        Some(names[2]),
        "点击左栏第 3 行后应选中第 3 个 Agent"
    );
    let resolved = hooks_page::resolve_hook(state).expect("第 3 个 Agent 应有 hook 入口");
    let labels: Vec<_> = hooks_page::hook_options(state)
        .iter()
        .map(hooks_page::hook_option_label)
        .collect();
    let select_value = hooks_view(studio, cx)
        .hook_select_value(cx)
        .expect("切换 Agent 后 select 应有显示值");
    assert_eq!(
        select_value,
        hooks_page::hook_option_label(resolved),
        "切换 Agent 后 select 显示值应与详情解析的入口同步重建"
    );
    assert!(
        labels.contains(&select_value),
        "select 显示值 {select_value:?} 应落在新 Agent 的选项集 {labels:?} 内"
    );
    expect_select_value(studio, window, cx, "切换 Agent 后同步");
    expect_sync_panels(window, "切换 Agent 后");
}

const AMBER_PILL_BG: Rgb = (0xff, 0xfb, 0xeb);

fn preset_partial_codex_hooks() -> Step {
    Step::Act {
        describe: "预置 Codex 半装 hooks 文件（临时 FORGE_HOME）",
        action: Box::new(|_, _, _| {
            let definition = Agent::Codex.definition();
            let hooks_file = definition
                .install
                .user
                .hooks_file
                .resolve(&catalog::forge_home());
            forge_agents::install(definition, &hooks_file, Path::new("forge"))
                .expect("经域安装全量写入 Codex hooks");
            let mut root: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(&hooks_file).expect("读回 Codex hooks 文件"),
            )
            .expect("Codex hooks 文件应为合法 JSON");
            let removed = root
                .get_mut("hooks")
                .and_then(|hooks| hooks.as_object_mut())
                .and_then(|hooks| hooks.remove("Stop"))
                .is_some();
            assert!(removed, "预置应摘除 Stop 事件组造成半装");
            std::fs::write(
                &hooks_file,
                serde_json::to_string_pretty(&root).expect("序列化半装 hooks"),
            )
            .expect("回写半装 Codex hooks 文件");
            let installed =
                forge_agents::installed_entries(definition, &hooks_file).expect("读回安装事实");
            assert_eq!(
                installed.len() + 1,
                definition.hook.install.entries.len(),
                "预置后 Codex 应为半装（恰缺一项），实际 {installed:?}"
            );
        }),
    }
}

fn codex_row_ix() -> usize {
    catalog::agent_display_names()
        .iter()
        .position(|name| *name == "Codex")
        .expect("Agent 清单应含 Codex")
}

fn expect_codex_badge_amber(studio: &Studio, _: &Window, cx: &App) {
    let state = hooks_state(studio, cx);
    let codex = state
        .agents
        .get(codex_row_ix())
        .unwrap_or_else(|| panic!("第 {} 行应为 Codex", codex_row_ix()));
    assert_eq!(
        hooks_page::agent_badge(codex),
        (PillVariant::Amber, "部分", None),
        "半装 Codex 的行徽标应为琥珀「部分」"
    );
    let claude_ix = catalog::agent_display_names()
        .iter()
        .position(|name| *name == "Claude Code")
        .expect("Agent 清单应含 Claude Code");
    let claude = &state.agents[claude_ix];
    assert_eq!(
        hooks_page::agent_badge(claude).1,
        "未安装",
        "未预置的 Claude Code 行应保持未安装，证明琥珀来自半装预置"
    );
}

fn probe_codex_badge_amber() -> Step {
    Step::Act {
        describe: "Codex 行徽标取色断琥珀",
        action: Box::new(|_, window, cx| {
            let bounds = window
                .find(ElementId::from(SharedString::from(format!(
                    "hooks-agent-badge-{}",
                    codex_row_ix()
                ))))
                .bounds();
            let y = bounds.center().y;
            expect_pixel(window, cx, point(bounds.left() + px(3.), y), AMBER_PILL_BG);
            expect_pixel(window, cx, point(bounds.right() - px(3.), y), AMBER_PILL_BG);
        }),
    }
}

fn expect_detail_column_width(studio: &Studio, window: &Window, _: &App) {
    let expected = window.viewport_size().width - px(studio.sidebar_width()) - px(285.);
    let width = window
        .find(ElementId::from("hooks-detail"))
        .bounds()
        .size
        .width;
    assert!(
        (width - expected).abs() <= px(1.),
        "hooks 右栏宽应 = 视口 − 侧栏 {} − 左栏 285，期望 {expected:?} 实际 {width:?}",
        studio.sidebar_width()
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
    let amber_partial = {
        let mut steps = vec![preset_partial_codex_hooks()];
        steps.extend(click_sidebar(PageId::Hooks));
        steps.extend([
            Step::ExpectState(Box::new(expect_codex_badge_amber)),
            probe_codex_badge_amber(),
            Step::Snapshot("hooks-amber-partial-agent"),
        ]);
        at_1280("hooks-amber-partial-agent", steps)
    };
    let split_width = at_1280(
        "hooks-split-width",
        vec![
            Step::ExpectWidth {
                element: "hooks-agent-list",
                min: px(284.),
                max: px(286.),
            },
            Step::ExpectState(Box::new(expect_detail_column_width)),
            Step::Snapshot("hooks-split-width-hooks"),
        ]
        .into_iter()
        .chain(click_sidebar(PageId::Mcp))
        .chain([
            Step::ExpectWidth {
                element: "mcp-agent-list",
                min: px(284.),
                max: px(286.),
            },
            Step::Snapshot("hooks-split-width-mcp"),
        ])
        .collect(),
    );
    let mut all = scenarios_on(
        PageId::Hooks,
        vec![
            split_width,
            at_1280(
                "hooks-agent-default",
                vec![
                    Step::ExpectState(Box::new(expect_default)),
                    Step::Snapshot("hooks-agent-default"),
                ],
            ),
            at_1280(
                "hooks-switch-agent-options",
                vec![
                    click("左栏第 2 个 Agent 行", id("entry-card-1")),
                    Step::ExpectState(Box::new(expect_agent_switched)),
                    Step::Snapshot("hooks-switch-agent-options"),
                ],
            ),
            at_1280(
                "hooks-switch-select-sync",
                vec![
                    click("头行 hook select", id("hooks-hook-select")),
                    Step::Keystrokes { text: "down" },
                    Step::Keystrokes { text: "enter" },
                    Step::ExpectState(Box::new(expect_hook_picked)),
                    click("左栏第 3 个 Agent 行", id("entry-card-2")),
                    Step::ExpectState(Box::new(expect_sync_after_agent_switch)),
                    Step::Snapshot("hooks-switch-select-sync"),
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
    );
    all.insert(3, amber_partial);
    all
}
