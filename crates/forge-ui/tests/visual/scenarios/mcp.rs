//! MCP 页走查：一服务一张正本卡、用户级/项目级只作安装状态并列、卡头折叠与展开、
//! Agent 选择器在页头左侧、手工命令换行不裁切、切换 Agent 与复制反馈。

use super::settings::seed_stale_mcp;
use super::skills::badge_fixture_steps;
use super::support::{
    agent_card_ix, click, expect_picker_leading, expect_viewport, page_of, scenario, scenarios_on,
    select_agent,
};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::mcp_page::{McpPage, user_root};
use forge_ui::pages::PageId;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, Pixels, Size, Window, px, size};

use crate::harness::{Scenario, Step, id, settle_when};

const MCP_VIEWPORT: Size<Pixels> = size(px(1280.), px(820.));
const USER_STATUS: &str = "mcp-user-status";
const PROJECT_STATUS: &str = "mcp-project-status";

fn at_1280_scenario(name: &'static str, steps: Vec<Step>) -> Scenario {
    let mut all = vec![
        Step::Resize { size: MCP_VIEWPORT },
        Step::ExpectState(expect_viewport(MCP_VIEWPORT)),
    ];
    all.extend(steps);
    scenario(name, all)
}

fn mcp_state_debug(studio: &Studio, cx: &App) -> String {
    let view = page_of(studio, PageId::Mcp)
        .downcast::<McpPage>()
        .unwrap_or_else(|_| panic!("MCP 页视图类型不符"));
    format!("{:?}", view.read(cx))
}

fn expect_mcp_selected(studio: &Studio, cx: &App, display_name: &str) {
    assert_eq!(studio.current_page(), PageId::Mcp);
    assert!(
        mcp_state_debug(studio, cx).contains(&format!("selected: Some(\"{display_name}\")")),
        "MCP 页应选中 {display_name}，实际 {}",
        mcp_state_debug(studio, cx)
    );
}

fn expect_mcp_default(studio: &Studio, window: &Window, cx: &App) {
    expect_mcp_selected(
        studio,
        cx,
        &catalog::agent_picker_options()[0].display_name,
    );
    for anchor in ["mcp-agent-picker", "mcp-card", USER_STATUS, PROJECT_STATUS] {
        assert!(
            window
                .try_find(ElementId::from(anchor))
                .is_some_and(|el| el.visible()),
            "{anchor} 应在场且可见"
        );
    }
    for gone in ["mcp-user-card", "mcp-project-card"] {
        assert!(
            window.try_find(ElementId::from(gone)).is_none(),
            "{gone}：不再按作用域铺两张同配置卡"
        );
    }
    let card = window.find(ElementId::from("mcp-card")).bounds();
    let snippet_btn = window.find(ElementId::from("mcp-copy-snippet")).bounds();
    assert!(
        snippet_btn.right() <= card.right(),
        "片段复制按钮必须完整落在正本卡内：btn={snippet_btn:?} card={card:?}"
    );
    let user_row = window.find(ElementId::from(USER_STATUS)).bounds();
    let project_row = window.find(ElementId::from(PROJECT_STATUS)).bounds();
    assert!(
        user_row.bottom() <= project_row.origin.y + px(1.),
        "用户级状态行应排在项目级状态行之上：user={user_row:?} project={project_row:?}"
    );
}

fn expect_register_command_inside_card(window: &Window) {
    let card = window.find(ElementId::from("mcp-card")).bounds();
    let register_value = window
        .find(ElementId::from("mcp-copy-register-value"))
        .bounds();
    let register_btn = window.find(ElementId::from("mcp-copy-register")).bounds();
    assert!(
        register_value.origin.x >= card.origin.x
            && register_value.right() <= card.right()
            && register_btn.right() <= card.right(),
        "手工登记命令与复制按钮必须完整落在正本卡内，value={register_value:?} btn={register_btn:?} card={card:?}"
    );
}

fn expect_mcp_clipboard_register(_studio: &Studio, _window: &Window, cx: &App) {
    let forge_home = catalog::forge_home();
    let exe = catalog::forge_cli_location(&forge_home).map(|location| location.path);
    let expected = catalog::mcp_view(
        agent_card_ix("Claude Code"),
        forge_agents::Scope::User,
        &user_root(),
        &user_root(),
        exe.as_deref(),
        &forge_home,
    )
    .registration
    .manual
    .expect("注册表形态应有登记命令")
    .register;
    let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
        let degrade_requested = std::env::var_os("FORGE_VISUAL_CLIPBOARD_DEGRADE").is_some();
        assert!(
            degrade_requested,
            "mcp-copy: 剪贴板不可读，剪贴板断言未执行；确认环境后设 FORGE_VISUAL_CLIPBOARD_DEGRADE=1 显式降级"
        );
        eprintln!(
            "mcp-copy: 剪贴板不可读，FORGE_VISUAL_CLIPBOARD_DEGRADE 生效，回退为按钮无异常断言"
        );
        return;
    };
    assert_eq!(text, expected, "剪贴板内容应等于登记命令预期文本");
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let picker_ix = |name: &str| {
        catalog::agent_picker_options()
            .iter()
            .position(|opt| opt.display_name == name)
            .unwrap_or_else(|| panic!("Agent 选择器应含 {name}"))
    };
    let codex_ix = picker_ix("Codex");
    let claude_code_ix = picker_ix("Claude Code");

    let default_cards = at_1280_scenario(
        "mcp-cards-default",
        vec![
            Step::ExpectState(Box::new(expect_mcp_default)),
            Step::ExpectState(expect_picker_leading("mcp-agent-picker")),
            Step::Snapshot("mcp-cards-default"),
        ],
    );

    let mut switch_and_copy_steps = select_agent("mcp-agent-picker", claude_code_ix);
    switch_and_copy_steps.extend([
        settle_when("MCP Agent 切换至 Claude Code 收敛", |studio, _, cx| {
            mcp_state_debug(studio, cx).contains("selected: Some(\"Claude Code\")")
        }),
        Step::ExpectState(Box::new(move |studio, window, cx| {
            expect_mcp_selected(studio, cx, "Claude Code");
            expect_register_command_inside_card(window);
        })),
        click("复制手工登记命令", id("mcp-copy-register")),
        Step::ExpectState(Box::new(expect_mcp_clipboard_register)),
        Step::Snapshot("mcp-agent-claude-code"),
    ]);
    let agent_switch_copy = at_1280_scenario("mcp-agent-switch-and-copy", switch_and_copy_steps);

    let mut collapse_steps = badge_fixture_steps(PageId::Mcp);
    collapse_steps.extend([
        Step::Resize { size: MCP_VIEWPORT },
        Step::ExpectState(expect_viewport(MCP_VIEWPORT)),
        settle_when("正本卡头滚入视口", |_, window, _| {
            window
                .try_find(ElementId::from("mcp-header"))
                .is_some_and(|el| el.visible())
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            let user = window.find(ElementId::from(USER_STATUS)).bounds();
            let project = window.find(ElementId::from(PROJECT_STATUS)).bounds();
            let card = window.find(ElementId::from("mcp-card")).bounds();
            assert!(
                user.right() <= card.right() && project.right() <= card.right(),
                "两级作用域行应并列落在同一张正本卡内：user={user:?} project={project:?} card={card:?}"
            );
        })),
        click("收起 MCP 正本卡", id("mcp-header")),
        settle_when("正本卡收起", |_, window, _| {
            window.try_find(ElementId::from(PROJECT_STATUS)).is_none()
        }),
        Step::Snapshot("mcp-card-collapsed"),
        click("展开 MCP 正本卡", id("mcp-header")),
        settle_when("项目级落点复制钮重新可见", |_, window, _| {
            window
                .try_find(ElementId::from("mcp-project-copy-target"))
                .is_some_and(|el| el.visible())
        }),
        Step::Snapshot("mcp-card-expanded"),
    ]);
    let collapse_expand = scenario("mcp-card-collapse-expand", collapse_steps);

    let mut all = scenarios_on(PageId::Mcp, vec![default_cards, agent_switch_copy]);
    all.push(collapse_expand);
    all.push(stale_scenario(codex_ix));
    all
}

/// ui-usage §7 ⑧：登记内容过期的用户级状态行「待更新」+ 说明行写登记事实。
fn stale_scenario(codex_picker_ix: usize) -> Scenario {
    let mut steps = vec![
        Step::Resize { size: MCP_VIEWPORT },
        Step::ExpectState(expect_viewport(MCP_VIEWPORT)),
        Step::Act {
            describe: "预置替身 CLI 与 Codex 过期的 forge 登记",
            action: Box::new(|_, _, _| seed_stale_mcp()),
        },
        Step::Act {
            describe: "Forge CLI 变更后按生产口径失效 MCP 页视图",
            action: Box::new(|studio, _, cx| {
                studio.update(cx, |studio, cx| {
                    studio.invalidate(forge_ui::ShellStatus::ForgeCliChanged, cx);
                });
            }),
        },
    ];
    steps.extend(super::support::click_sidebar(PageId::Mcp));
    steps.extend(select_agent("mcp-agent-picker", codex_picker_ix));
    steps.extend([
        settle_when("Codex 用户级状态行显示待更新与说明行", |_, window, _| {
            window
                .try_find(ElementId::from("tag-用户级 · 待更新"))
                .is_some_and(|el| el.visible())
                && window
                    .try_find(ElementId::from("mcp-user-reason"))
                    .is_some_and(|el| el.visible())
        }),
        Step::ExpectState(Box::new(move |studio, window, cx| {
            expect_mcp_selected(studio, cx, "Codex");
            assert!(
                window
                    .try_find(ElementId::from("mcp-copy-snippet"))
                    .is_some_and(|el| el.visible()),
                "Codex 正本卡应展示文件配置片段复制按钮"
            );
            let row = window.find(ElementId::from(USER_STATUS)).bounds();
            let tag = window.find(ElementId::from("tag-用户级 · 待更新")).bounds();
            assert!(
                tag.bottom() <= row.bottom() + px(1.),
                "「待更新」应在用户级状态行：tag={tag:?} row={row:?}"
            );
            let reason_box = window.find(ElementId::from("mcp-user-reason")).bounds();
            assert!(
                reason_box.origin.y >= tag.bottom() - px(1.) && reason_box.right() <= row.right(),
                "说明应落在状态行下方：tag={tag:?} reason={reason_box:?} row={row:?}"
            );
            // 说明行文案未注册 test_text：内容经同一读面复算取证，画面以截图取证。
            let forge_home = catalog::forge_home();
            let exe = catalog::forge_cli_location(&forge_home).map(|location| location.path);
            let view = catalog::mcp_view(
                agent_card_ix("Codex"),
                forge_agents::Scope::User,
                &user_root(),
                &user_root(),
                exe.as_deref(),
                &forge_home,
            );
            let reason = forge_ui::mcp_page::detail_reason(&view).expect("过期视图应有说明行");
            assert!(
                reason.contains("已登记但内容过期")
                    && reason.contains("/old/bin/forge")
                    && reason.contains(&forge_home.display().to_string()),
                "说明行应写过期的登记事实：{reason}"
            );
        })),
        Step::Snapshot("mcp-user-stale"),
    ]);
    scenario("mcp-user-stale", steps)
}
