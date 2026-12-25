//! Hooks 页走查：Agent 清单默认态、切换 Agent 选项重建、select 与详情联动、
//! 半装 Agent 琥珀徽标、分栏尺寸与 MCP 页一致、面板折叠。

use std::cell::Cell;
use std::fmt::Write as _;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use super::skills::{badge_fixture_steps, expect_badge_tags, switch_to_project_scope};
use super::support::{
    click, click_sidebar, expect_viewport, page_of, scenario, scenario_at, scenarios_on,
    select_open, select_pick, select_row, select_row_visible, select_type,
};
use super::wire::fixtures::FIX_HOOKS_LONG_COMMAND;
use forge_agents::Agent;
use forge_ui::catalog;
use forge_ui::common::pager::LEFT_RAIL_WIDTH;
use forge_ui::common::widgets::PillVariant;
use forge_ui::hooks_page::{self, HooksPage, HooksState};
use forge_ui::pages::PageId;
use forge_ui::Studio;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, Pixels, SharedString, Size, Window, point, px, size};

use crate::harness::{Anchor, Rgb, Scenario, Step, expect_pixel, id, settle_stable, settle_when};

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
        hooks_page::hook_options(state)
            .first()
            .map(hooks_page::hook_key),
        state.selected_hook,
        "默认选中该 Agent 的第一个 hook 入口（完整复合键）"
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
    let view = hooks_view(studio, cx);
    assert_eq!(
        window.try_find(ElementId::from("hooks-exe-note")).is_some(),
        !view.exe_located(),
        "exe 未定位提示节点在场性应与装配期缓存的定位结果一致"
    );
}

fn hook_event_name(event: forge_agents::HookEvent) -> &'static str {
    match event {
        forge_agents::HookEvent::PreToolUse => "PreToolUse",
        forge_agents::HookEvent::SubagentStart => "SubagentStart",
        forge_agents::HookEvent::SubagentStop => "SubagentStop",
        forge_agents::HookEvent::SessionStart => "SessionStart",
        forge_agents::HookEvent::Stop => "Stop",
    }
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
    let expected_labels: Vec<String> = forge_agents::AGENTS
        .iter()
        .find(|agent| agent.definition().identity.display_name == names[1])
        .expect("Agent 清单应含第 2 个 Agent")
        .definition()
        .hook
        .install
        .entries
        .iter()
        .zip(options.iter())
        .map(|((event, matcher, _), view)| {
            let mut expected =
                format!("{} · {}", hook_event_name(*event), hooks_page::matcher_text(*matcher));
            let summary = hooks_page::command_summary(&view.command);
            if !summary.is_empty() {
                let _ = write!(expected, " · {summary}");
            }
            expected
        })
        .collect();
    let labels: Vec<_> = options.iter().map(hooks_page::hook_option_label).collect();
    for label in &labels {
        assert!(
            !label.contains('—'),
            "选项 {label:?} 不应出现「—」占位：无 matcher 显示「任意」"
        );
    }
    assert_eq!(
        labels, expected_labels,
        "切换后 select 选项应为「事件 · matcher · 命令摘要」三元组"
    );
    let first = options
        .first()
        .unwrap_or_else(|| panic!("切换后的 Agent 应有 hook 入口"));
    assert_eq!(
        hooks_page::resolve_hook(state).map(hooks_page::hook_key),
        Some(hooks_page::hook_key(first)),
        "切换 Agent 后详情解析应与新 Agent 选项组首项一致（选中愿望保留，复合键不在新组内时回落首项）"
    );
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
    for id in ["hooks-detail", "hooks-detail-scroll", "hooks-preview", "hooks-note-header"] {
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
        hooks_page::resolve_hook(state).map(hooks_page::hook_key),
        Some(hooks_page::hook_key(&options[1])),
        "select 下选第 2 项应驱动 SelectHook 并刷新详情解析（完整复合键）"
    );
    expect_select_value(studio, window, cx, "切换 hook 入口");
    expect_sync_panels(window, "切换 hook 入口后");
}

/// 弹层行可访问标签（= 选项 title，即「事件 · matcher · 命令摘要」三元组）。
fn row_label(window: &Window, section: usize) -> Option<String> {
    window
        .try_find(select_row(section, 0))
        .map(|el| el.label().unwrap_or_default().to_owned())
}

/// 分组选择器展开态：四个分组（组名 = 事件类型）各一行，行文本 = 三元组
/// 全标签（事件 · matcher · 命令摘要，无 matcher 显示「任意」，无「—」）；
/// 分组次序 = 事件类型次序。
fn expect_select_groups(studio: &Studio, window: &Window, cx: &App) {
    assert_eq!(studio.current_page(), PageId::Hooks);
    let options = hooks_page::hook_options(hooks_state(studio, cx));
    assert_eq!(options.len(), 4, "前提：默认 Agent 有 4 个 hook 入口");
    for (section, entry) in options.iter().enumerate() {
        let expected = hooks_page::hook_option_label(entry);
        assert!(!expected.contains('—'), "选项 {expected:?} 不应出现「—」占位");
        let summary = hooks_page::command_summary(&entry.command);
        assert!(
            !summary.is_empty() && expected.contains(&summary),
            "选项行 {expected:?} 应含命令摘要 {summary:?}，摘要不被截没"
        );
        assert_eq!(
            row_label(window, section),
            Some(expected.clone()),
            "弹层 section {section} 行文本应为三元组 {expected}"
        );
    }
}

/// matcher 片段过滤（「键入 matcher 片段」口径）：仅 PreToolUse 组（section 0）
/// 保留，其余分组被过滤。
fn expect_matcher_filtered(_: &Studio, window: &Window, _: &App) {
    assert!(
        select_row_visible(window, 0, 0),
        "过滤后应保留 matcher 匹配项所在分组"
    );
    for section in 1..4 {
        assert!(
            window.try_find(select_row(section, 0)).is_none(),
            "不匹配 matcher 的分组 section {section} 应被过滤掉"
        );
    }
}

/// 组名文本行为断言（分组标题是 gpui-kit 无 id 纯文本，直接文本断言不可查）：
/// 键入组名片段「subagent」时 SubagentStart / SubagentStop 两组被标题匹配保留
/// （各带全部行，重排为 section 0/1），PreToolUse / Stop 两组被过滤——证明组名
/// 即事件类型文本且分组标题随其组保留。
fn expect_title_filtered(_: &Studio, window: &Window, _: &App) {
    for section in [0, 1] {
        let label = row_label(window, section);
        assert!(
            label.as_deref().is_some_and(|text| text.contains("任意")
                && (text.contains("SubagentStart") || text.contains("SubagentStop"))),
            "标题匹配保留的分组 section {section} 行应为三元组（事件名 ·「任意」· 摘要），实际 {label:?}"
        );
    }
    for section in [2, 3] {
        assert!(
            window.try_find(select_row(section, 0)).is_none(),
            "标题不匹配的分组 section {section} 应被过滤掉"
        );
    }
}

/// 键盘选中（down + enter）确认第二项：SelectHook 生效且 select 显示值同步。
fn expect_picked_second_option(studio: &Studio, cx: &App) -> bool {
    let state = hooks_state(studio, cx);
    let options = hooks_page::hook_options(state);
    assert!(options.len() >= 2, "前提：当前 Agent 至少有 2 个 hook 入口");
    assert_eq!(
        hooks_page::resolve_hook(state).map(hooks_page::hook_key),
        Some(hooks_page::hook_key(&options[1])),
        "键盘选中应确认第二项并驱动 SelectHook（完整复合键）"
    );
    let view = hooks_view(studio, cx);
    let picked = view.hook_select_value(cx).as_deref()
        == Some(hooks_page::hook_option_label(&options[1]).as_str());
    assert!(
        picked,
        "select 显示值应与确认入口的全标签一致，实际 {:?}",
        view.hook_select_value(cx)
    );
    picked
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
            // 全量下 mcp 页手工登记场景已把 Claude Code 装到用户级（临时根批内
            // 累积），先经域卸载复位用户级 hooks——「未预置的行未安装」负锚不受
            // 批序影响（install::run 全量卸载需 claude CLI，hooks 域卸载不需要）。
            let claude = Agent::ClaudeCode.definition();
            let claude_hooks_file = claude
                .install
                .user
                .hooks_file
                .resolve(&catalog::forge_home());
            forge_agents::uninstall(claude, &claude_hooks_file)
                .expect("经域卸载复位 Claude Code 用户级 hooks");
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

/// 预置长 command 夹具：全量安装 Codex hooks 后把所有 command 值替换为
/// FIX_HOOKS_LONG_COMMAND（超过旧 660px 详情容器宽）。
fn preset_long_command_hooks() -> Step {
    Step::Act {
        describe: "预置 Codex 长 command hooks 文件（临时 FORGE_HOME）",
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
            let replaced = replace_commands(&mut root, 0);
            assert!(replaced > 0, "预置应替换至少一条 command，实际 {replaced}");
            std::fs::write(
                &hooks_file,
                serde_json::to_string_pretty(&root).expect("序列化长 command hooks"),
            )
            .expect("回写长 command Codex hooks 文件");
        }),
    }
}

fn replace_commands(value: &mut serde_json::Value, count: usize) -> usize {
    let mut count = count;
    match value {
        serde_json::Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                if key == "command" && item.is_string() {
                    *item = serde_json::Value::String(FIX_HOOKS_LONG_COMMAND.to_owned());
                    count += 1;
                } else {
                    count = replace_commands(item, count);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items.iter_mut() {
                count = replace_commands(item, count);
            }
        }
        _ => {}
    }
    count
}

fn expect_command_layout(studio: &Studio, window: &Window, _: &App) {
    assert_eq!(studio.current_page(), PageId::Hooks);
    assert!(
        FIX_HOOKS_LONG_COMMAND.chars().count() > 200,
        "夹具守卫：长 command 应超过旧 660px 容器一行的容量"
    );
    let command = window
        .find(ElementId::from("hooks-copy-command-value"))
        .bounds();
    let button = window.find(ElementId::from("hooks-copy-command")).bounds();
    let card = window.find(ElementId::from("card-hook 详情")).bounds();
    assert!(
        (command.origin.x - window.find(ElementId::from("hooks-kv-target")).bounds().origin.x)
            .abs()
            <= px(1.),
        "执行命令值左 x 应与同卡 kv 值左 x 相等（±1px），command {:?} / kv {:?}",
        command.origin.x,
        window.find(ElementId::from("hooks-kv-target")).bounds().origin.x
    );
    assert!(
        command.size.height <= px(24.),
        "长 command 应单行不折行（文本高 {:?}）",
        command.size.height
    );
    assert!(
        button.origin.x >= card.origin.x
            && button.origin.y >= card.origin.y
            && button.origin.x + button.size.width <= card.origin.x + card.size.width
            && button.origin.y + button.size.height <= card.origin.y + card.size.height,
        "复制按钮必须完整落在卡片内（3f79fcde）：按钮 {button:?} 卡 {card:?}"
    );
    assert!(
        command.origin.x + command.size.width <= button.origin.x + px(1.),
        "长 command 应在复制按钮左缘收口（省略让位），值右缘 {:?} 按钮左缘 {:?}",
        command.origin.x + command.size.width,
        button.origin.x
    );
    assert!(
        !super::support::page_text(window).contains(FIX_HOOKS_LONG_COMMAND),
        "悬停前长 command 应被省略（全文不得直接出现在页面文本）"
    );
    for card_id in ["card-hook 详情", "card-JSON 配置片段预览"] {
        let width = window.find(ElementId::from(card_id)).bounds().size.width;
        assert!(
            width >= px(1000.),
            "{card_id} 容器宽应 ≥ 1000px，实际 {width:?}"
        );
    }
}

// div 托管 tooltip 500ms 显示延迟且不注册可查询元素：悬停后 ≥700ms 且整帧变化才采样。
thread_local! {
    static TOOLTIP_HOVER_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    static TOOLTIP_FRAME_BASELINE: Cell<u64> = const { Cell::new(0) };
}

fn frame_checksum(window: &Window) -> u64 {
    let image = window.render_to_image().expect("取证渲染失败");
    let mut checksum = 0u64;
    let mut y = 0u32;
    while y < image.height() {
        let mut x = 0u32;
        while x < image.width() {
            checksum = checksum
                .wrapping_mul(31)
                .wrapping_add(u64::from(u32::from_ne_bytes(image.get_pixel(x, y).0)));
            x += 7;
        }
        y += 7;
    }
    checksum
}

fn tooltip_window_reached(window: &Window) -> bool {
    let Some(hover_at) = TOOLTIP_HOVER_AT.with(Cell::get) else {
        return false;
    };
    hover_at.elapsed() >= std::time::Duration::from_millis(700)
        && TOOLTIP_FRAME_BASELINE.with(Cell::get) != frame_checksum(window)
}

fn expect_detail_column_width(studio: &Studio, window: &Window, _: &App) {
    let expected =
        window.viewport_size().width - px(studio.sidebar_width()) - LEFT_RAIL_WIDTH;
    let width = window
        .find(ElementId::from("hooks-detail"))
        .bounds()
        .size
        .width;
    assert!(
        (width - expected).abs() <= px(1.),
        "hooks 右栏宽应 = 视口 − 侧栏 {} − 左栏 {LEFT_RAIL_WIDTH:?}，期望 {expected:?} 实际 {width:?}",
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

/// 首项 top y 采集与比对（±1px）：先在 Hooks 页记录列表首项 top y，
/// 切到 MCP 页后断言其列表首项 top y 相等（ui-usage §4）。
fn top_y_steps() -> (Rc<Cell<f32>>, Step, Step) {
    let list_top = Rc::new(Cell::new(0.0_f32));
    let capture = {
        let list_top = Rc::clone(&list_top);
        Step::ExpectState(Box::new(move |_, window: &Window, _: &App| {
            let top = window
                .find(ElementId::from("hooks-agent-row-0"))
                .bounds()
                .origin
                .y;
            list_top.set(top.as_f32());
        }))
    };
    let expect_aligned = {
        let list_top = Rc::clone(&list_top);
        Step::ExpectState(Box::new(move |_, window: &Window, _: &App| {
            let hooks_top = px(list_top.get());
            let mcp_top = window
                .find(ElementId::from("entry-card-0"))
                .bounds()
                .origin
                .y;
            assert!(
                (mcp_top - hooks_top).abs() <= px(1.),
                "MCP 页列表首项 top y 应与 Hooks 页相等（±1px），hooks {hooks_top:?} / mcp {mcp_top:?}"
            );
        }))
    };
    (list_top, capture, expect_aligned)
}

fn command_alignment_scenario() -> Scenario {
    let codex_row = codex_row_ix();
    let mut steps = vec![preset_long_command_hooks()];
    steps.extend(click_sidebar(PageId::Hooks));
    steps.extend([
        click(
            "左栏 Codex Agent 行",
            Anchor::By(ElementId::from(SharedString::from(format!(
                "entry-card-{codex_row}"
            )))),
        ),
        settle_stable("hook 详情卡尺寸收敛", "card-hook 详情"),
        Step::ExpectState(Box::new(expect_command_layout)),
        Step::ExpectState(Box::new(|_, window, _| {
            TOOLTIP_FRAME_BASELINE.with(|cell| cell.set(frame_checksum(window)));
        })),
        Step::Hover {
            control: "执行命令值（悬停 tooltip 全文）",
            at: Anchor::By(ElementId::from("hooks-copy-command-value")),
        },
        Step::ExpectState(Box::new(|_, _, _| {
            TOOLTIP_HOVER_AT.with(|cell| cell.set(Some(Instant::now())));
        })),
        crate::harness::sample_when(
            "tooltip 已绘制（悬停后过显示延迟且整帧变化）",
            |window, _| tooltip_window_reached(window),
        ),
        // div 托管 tooltip 不注册可查询元素、文本不进绘制帧文本快照，
        // 全文在场以截图目视取证（Snapshot "hooks-command-tooltip-full-text"）。
        Step::Snapshot("hooks-command-tooltip-full-text"),
        Step::Snapshot("hooks-command-alignment"),
    ]);
    scenario_at(
        size(px(1600.), px(820.)),
        "hooks-command-alignment",
        steps,
    )
}

/// 分组搜索选择器场景（ui-usage §7）：弹出断言组行与选项文本，选中驱动
/// SelectHook，matcher 片段与组名片段两轮过滤后断言分组结构。
fn select_groups_scenario() -> Scenario {
    let opens_popup = |window: &Window| {
        (0..4).all(|section| select_row_visible(window, section, 0))
    };
    let mut all = vec![
        Step::Resize {
            size: size(px(1280.), px(820.)),
        },
        Step::ExpectState(expect_viewport(size(px(1280.), px(820.)))),
    ];
    let steps: Vec<Step> = select_open("hooks-hook-select", "Select 弹层展开（四组各一行）", opens_popup)
            .into_iter()
            .chain([
                Step::ExpectState(Box::new(expect_select_groups)),
                Step::Snapshot("hooks-select-groups-open"),
            ])
            .chain(select_pick(
                "键盘选中第二项驱动 SelectHook",
                expect_picked_second_option,
            ))
            .chain([Step::Snapshot("hooks-select-groups-picked")])
            .chain(select_open("hooks-hook-select", "Select 弹层重开展开", opens_popup))
            .chain(select_type("mcp__forge__", "matcher 片段过滤收敛", |window| {
                select_row_visible(window, 0, 0)
                    && (1..4).all(|section| !select_row_visible(window, section, 0))
            }))
            .chain([Step::ExpectState(Box::new(expect_matcher_filtered))])
            .chain(select_type(
                "ctrl-a",
                "全选既有查询（为换组名片段做准备）",
                |window| select_row_visible(window, 0, 0),
            ))
            .chain(select_type("subagent", "组名片段过滤收敛", |window| {
                select_row_visible(window, 0, 0) && select_row_visible(window, 1, 0)
            }))
            .chain([
                Step::ExpectState(Box::new(expect_title_filtered)),
                Step::Snapshot("hooks-select-groups-filtered"),
            ])
            .collect();
    all.extend(steps);
    scenario("hooks-select-groups", all)
}

fn badge_agent_row_ix(display_name: &str) -> usize {
    catalog::agent_display_names()
        .iter()
        .position(|name| *name == display_name)
        .unwrap_or_else(|| panic!("Agent 清单应含 {display_name}"))
}

fn expect_hooks_badge_effective(studio: &Studio, window: &Window, cx: &App) {
    let state = hooks_state(studio, cx);
    let claude_ix = badge_agent_row_ix("Claude Code");
    let antigravity_ix = badge_agent_row_ix("Antigravity");
    assert_eq!(
        hooks_page::agent_badge(&state.agents[claude_ix]),
        (PillVariant::Green, "已安装", None),
        "生效视图下项目级已装的 Claude Code 行徽标应显示项目级那份的状态"
    );
    assert_eq!(
        hooks_page::agent_badge(&state.agents[antigravity_ix]).1,
        "已安装",
        "生效视图下用户级已装、项目级未装的 Antigravity 应回落用户级那份"
    );
    expect_badge_tags(window, &["已安装"], "Hook 页生效视图");
}

fn expect_hooks_badge_project(studio: &Studio, window: &Window, cx: &App) {
    let state = hooks_state(studio, cx);
    let claude_ix = badge_agent_row_ix("Claude Code");
    let antigravity_ix = badge_agent_row_ix("Antigravity");
    let claude = &state.agents[claude_ix];
    let antigravity = &state.agents[antigravity_ix];
    assert_eq!(
        hooks_page::agent_badge(claude),
        (PillVariant::Green, "已安装", None),
        "项目级视图下项目级已装的 Claude Code 行徽标应显示项目级那份的状态"
    );
    assert!(
        claude.user_only_keys.is_empty(),
        "项目级已装的 Claude Code 不应记「用户级」徽标键"
    );
    assert_eq!(
        antigravity.user_only_keys.len(),
        antigravity.entries.len(),
        "项目级未装而用户级已装的 Antigravity 全部入口应记入「用户级」徽标键"
    );
    assert_eq!(
        antigravity.entries.len(),
        Agent::Antigravity.definition().hook.install.entries.len(),
        "夹具守卫：Antigravity 用户级 hooks 应全量安装"
    );
    expect_badge_tags(window, &["user-scope"], "Hook 页项目级视图");
}

/// Hook 页两级徽标场景（test-strategy §2 Goal 3）：生效视图下项目级已装的
/// Claude Code 行徽标显示项目级那份的状态；项目级视图下项目级未装而用户级
/// 已装的 Antigravity 行徽标显示「用户级」。状态层经 `agent_badge` /
/// user_only_keys 探针，渲染层经徽标 tag 元素与快照文本双保险。
fn badge_scope_scenario() -> Scenario {
    let mut steps = badge_fixture_steps(PageId::Hooks);
    steps.extend([
        settle_when(
            "Hook 页按生效口径挂载收敛（已安装徽标在场）",
            |_, window, _| super::skills::badge_tag_visible(window, "已安装"),
        ),
        Step::ExpectState(Box::new(expect_hooks_badge_effective)),
        Step::Snapshot("hooks-badge-effective"),
    ]);
    steps.extend(switch_to_project_scope());
    steps.extend([
        Step::ExpectState(Box::new(expect_hooks_badge_project)),
        Step::Snapshot("hooks-badge-project"),
    ]);
    scenario("hooks-badge-two-level-scope", steps)
}

fn at_1280_scenario(name: &'static str, steps: Vec<Step>) -> Scenario {
    let mut all = vec![
        Step::Resize {
            size: size(px(1280.), px(820.)),
        },
        Step::ExpectState(expect_viewport(size(px(1280.), px(820.)))),
    ];
    let mut steps = steps;
    all.append(&mut steps);
    scenario(name, all)
}

fn amber_partial_scenario() -> Scenario {
    let mut steps = vec![preset_partial_codex_hooks()];
    steps.extend(click_sidebar(PageId::Hooks));
    steps.extend([
        Step::ExpectState(Box::new(expect_codex_badge_amber)),
        probe_codex_badge_amber(),
        Step::Snapshot("hooks-amber-partial-agent"),
    ]);
    at_1280_scenario("hooks-amber-partial-agent", steps)
}

fn split_width_scenario() -> Scenario {
    let (_list_top, capture_hooks_top, expect_mcp_top_aligned) = top_y_steps();
    at_1280_scenario(
        "hooks-split-width",
        vec![
            Step::ExpectWidth {
                element: "hooks-agent-list",
                min: LEFT_RAIL_WIDTH - px(1.),
                max: LEFT_RAIL_WIDTH + px(1.),
            },
            Step::ExpectState(Box::new(expect_detail_column_width)),
            capture_hooks_top,
            Step::Snapshot("hooks-split-width-hooks"),
        ]
        .into_iter()
        .chain(click_sidebar(PageId::Mcp))
        .chain([
            Step::ExpectWidth {
                element: "mcp-agent-list",
                min: LEFT_RAIL_WIDTH - px(1.),
                max: LEFT_RAIL_WIDTH + px(1.),
            },
            expect_mcp_top_aligned,
            Step::Snapshot("hooks-split-width-mcp"),
        ])
        .collect(),
    )
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let at_1280 = at_1280_scenario;
    let amber_partial = amber_partial_scenario();
    let split_width = split_width_scenario();
    let command_alignment = command_alignment_scenario();
    let mut all = scenarios_on(
        PageId::Hooks,
        vec![
            split_width,
            command_alignment,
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
            select_groups_scenario(),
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
    all.push(badge_scope_scenario());
    all
}
