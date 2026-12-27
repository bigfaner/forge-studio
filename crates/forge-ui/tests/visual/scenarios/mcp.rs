//! MCP 页走查：用户级/项目级 Collapsible 卡片平铺、折叠线以下先滚入视口再展开、
//! 手工命令换行不裁切、Agent 选择器切换与复制反馈。

use super::settings::seed_stale_mcp;
use super::skills::badge_fixture_steps;
use super::support::{
    agent_card_ix, click, expect_viewport, page_of, scenario, scenarios_on, select_agent,
};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::mcp_page::{McpPage, user_root};
use forge_ui::pages::PageId;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, Pixels, Size, Window, point, px, size};

use crate::harness::{Anchor, Scenario, Step, id, settle_when};

const MCP_VIEWPORT: Size<Pixels> = size(px(1280.), px(820.));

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
    expect_mcp_selected(studio, cx, catalog::agent_display_names()[0]);
    for anchor in ["mcp-agent-picker", "mcp-user-card", "mcp-project-card"] {
        assert!(
            window
                .try_find(ElementId::from(anchor))
                .is_some_and(|el| el.visible()),
            "{anchor} 应在场且可见"
        );
    }
    let user_card = window.find(ElementId::from("mcp-user-card")).bounds();
    let register_value = window
        .find(ElementId::from("mcp-user-copy-register-value"))
        .bounds();
    let register_btn = window.find(ElementId::from("mcp-user-copy-register")).bounds();
    assert!(
        register_value.origin.x >= user_card.origin.x
            && register_value.right() <= user_card.right()
            && register_btn.right() <= user_card.right(),
        "手工登记命令与复制按钮必须完整落在用户级卡片内，value={register_value:?} btn={register_btn:?} card={user_card:?}"
    );
    assert!(
        window
            .try_find(ElementId::from("mcp-project-copy-target"))
            .is_none(),
        "默认项目级卡片应处于折叠态"
    );
}

fn expect_mcp_clipboard_register(_studio: &Studio, _window: &Window, cx: &App) {
    let expected = catalog::mcp_view(
        agent_card_ix("Claude Code"),
        forge_agents::Scope::User,
        &user_root(),
        &user_root(),
        None,
        &user_root(),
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
    let codex_ix = catalog::agent_display_names()
        .iter()
        .position(|name| *name == "Codex")
        .expect("Agent 列表应含 Codex");

    let default_cards = at_1280_scenario(
        "mcp-cards-default",
        vec![
            Step::ExpectState(Box::new(expect_mcp_default)),
            Step::Snapshot("mcp-cards-default"),
        ],
    );

    let mut project_expand_steps = badge_fixture_steps(PageId::Mcp);
    project_expand_steps.extend([
        Step::Resize { size: MCP_VIEWPORT },
        Step::ExpectState(expect_viewport(MCP_VIEWPORT)),
        Step::Scroll {
            control: "滚动 MCP 卡片区使项目级卡片入视口",
            at: Anchor::At(point(px(640.), px(400.))),
            delta: point(px(0.), px(-800.)),
        },
        settle_when("项目级卡片标题滚入视口", |_, window, _| {
            window
                .try_find(ElementId::from("mcp-project-header"))
                .is_some_and(|el| {
                    el.visible()
                        && el.bounds().bottom() <= window.viewport_size().height - px(48.)
                })
        }),
        click("展开项目级 MCP 卡片", id("mcp-project-header")),
        settle_when("项目级卡片内容展开", |_, window, _| {
            window
                .try_find(ElementId::from("mcp-project-copy-target"))
                .is_some_and(|el| el.visible())
        }),
        Step::Snapshot("mcp-project-expanded"),
    ]);
    let project_expand = scenario("mcp-project-scroll-expand", project_expand_steps);

    let mut switch_and_copy_steps = vec![
        click("复制用户级手工登记命令", id("mcp-user-copy-register")),
        Step::ExpectState(Box::new(expect_mcp_clipboard_register)),
    ];
    switch_and_copy_steps.extend(select_agent("mcp-agent-picker", codex_ix));
    switch_and_copy_steps.extend([
        settle_when("MCP Agent 切换至 Codex 收敛", |studio, _, cx| {
            mcp_state_debug(studio, cx).contains("selected: Some(\"Codex\")")
        }),
        Step::ExpectState(Box::new(move |studio, window, cx| {
            expect_mcp_selected(studio, cx, "Codex");
            assert!(
                window
                    .try_find(ElementId::from("mcp-user-copy-snippet"))
                    .is_some_and(|el| el.visible()),
                "Codex 用户级卡片应展示文件配置片段复制按钮"
            );
        })),
        Step::Snapshot("mcp-agent-codex"),
    ]);
    let agent_switch_copy = at_1280_scenario("mcp-agent-switch-and-copy", switch_and_copy_steps);

    let mut all = scenarios_on(PageId::Mcp, vec![default_cards, agent_switch_copy]);
    all.push(project_expand);
    all.push(stale_scenario(codex_ix));
    all
}

/// ui-usage §7 ⑧：登记内容过期的用户级卡头「待更新」+ 说明行写登记事实。
fn stale_scenario(codex_ix: usize) -> Scenario {
    let mut steps = vec![
        Step::Resize { size: MCP_VIEWPORT },
        Step::ExpectState(expect_viewport(MCP_VIEWPORT)),
        Step::Act {
            describe: "预置替身 CLI 与 Codex 过期的 forge 登记",
            action: Box::new(|_, _, _| seed_stale_mcp()),
        },
    ];
    steps.extend(super::support::click_sidebar(PageId::Mcp));
    steps.extend(select_agent("mcp-agent-picker", codex_ix));
    steps.extend([
        settle_when("Codex 用户级卡显示待更新与说明行", |_, window, _| {
            window
                .try_find(ElementId::from("tag-待更新"))
                .is_some_and(|el| el.visible())
                && window
                    .try_find(ElementId::from("mcp-user-reason"))
                    .is_some_and(|el| el.visible())
        }),
        Step::ExpectState(Box::new(move |studio, window, cx| {
            expect_mcp_selected(studio, cx, "Codex");
            let header = window.find(ElementId::from("mcp-user-header")).bounds();
            let tag = window.find(ElementId::from("tag-待更新")).bounds();
            assert!(
                tag.bottom() <= header.bottom() + px(1.),
                "「待更新」应在卡头：tag={tag:?} header={header:?}"
            );
            let reason_box = window
                .find(ElementId::from("mcp-user-reason"))
                .bounds();
            let key = window.find(ElementId::from("kv-key-说明")).bounds();
            assert!(
                key.right() <= reason_box.origin.x && key.origin.y < reason_box.bottom(),
                "过期字段应落在「说明」行右侧：key={key:?} reason={reason_box:?}"
            );
            // 说明行文案未注册 test_text：内容经同一读面复算取证，画面以截图取证。
            let forge_home = catalog::forge_home();
            let exe = catalog::forge_cli_location(&forge_home).map(|location| location.path);
            let view = catalog::mcp_view(
                codex_ix,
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
