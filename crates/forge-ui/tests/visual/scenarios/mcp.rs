//! MCP 页走查：Agent 卡片切换、注册表来源、文件条目与复制反馈。

use super::skills::{badge_fixture_steps, expect_badge_tags, switch_to_project_scope};
use super::support::{
    page_of, 
    agent_card_ix, 
    scenario, 
    scenarios_on,
    click,
};


use forge_ui::catalog;
use forge_ui::mcp_page::{McpPage, user_root};
use forge_ui::pages::PageId;
use forge_ui::Studio;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    App, ElementId, Pixels, Window, point, px,
};

use crate::harness::{
    Anchor, Rgb, Scenario, Step, id, settle_stable, settle_when,
};
const COPY_ICON_IDLE: Rgb = (0xf6, 0xf7, 0xf9);
const COPY_ICON_COPIED: Rgb = (0x1c, 0x23, 0x31);

const MCP_LIST_CLICK_X: Pixels = px(400.);
const MCP_CARD_TOP: Pixels = px(82.4);
const MCP_CARD_PITCH: Pixels = px(82.4);

#[expect(
    clippy::cast_precision_loss,
    reason = "Agent 序号转坐标，个位数精度足够"
)]
fn agent_card(display_name: &str) -> Anchor {
    let y = MCP_CARD_TOP + MCP_CARD_PITCH * (agent_card_ix(display_name) as f32 + 0.5);
    Anchor::At(point(MCP_LIST_CLICK_X, px(y.as_f32())))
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

fn expect_mcp_default(studio: &Studio, _window: &Window, cx: &App) {
    expect_mcp_selected(studio, cx, catalog::agent_display_names()[0]);
}

fn expect_mcp_registry_manual(studio: &Studio, window: &Window, cx: &App) {
    expect_mcp_selected(studio, cx, "Claude Code");
    assert_eq!(
        window.find_all(ElementId::from("mcp-copy-register")).len(),
        1,
        "注册表形态 Agent 应恰好展示一条登记命令"
    );
}

fn expect_mcp_file_entry(studio: &Studio, _window: &Window, cx: &App) {
    expect_mcp_selected(studio, cx, "Codex");
    let view = catalog::mcp_view(agent_card_ix("Codex"), forge_agents::Scope::User, &user_root(), &user_root());
    let entry = view
        .registration
        .entry_text
        .unwrap_or_else(|| panic!("Codex 条目预览应为文件形态"));
    assert!(
        entry.contains("[mcp_servers.forge]"),
        "Codex 条目预览应含 forge 的 TOML 表，实际 {entry:?}"
    );
}

fn expect_mcp_clipboard_register(_studio: &Studio, _window: &Window, cx: &App) {
    let expected = catalog::mcp_view(
        agent_card_ix("Claude Code"),
        forge_agents::Scope::User,
        &user_root(),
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

/// 复制按钮取色探针。command_row 改走 kv_row_w 后复制按钮 id 唯一归属 Clipboard，
/// 探针点落在真实按钮上：空闲态断按钮外围（center − 6,−6）仍为卡片底色
/// #f6f7f9（未进入点击反馈态）；复制后断按钮中心为已复制态 Check 图标墨色
/// #1c2331（像素经亚像素抗锯齿，取实测定值精确比对，不用容差近似）。
fn copy_feedback_probe(describe: &'static str, expected: Rgb) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            let bounds = window.find(ElementId::from("mcp-copy-register")).bounds();
            crate::harness::frame(window, cx);
            let image = window
                .render_to_image()
                .expect("复制反馈探针 render_to_image 失败");
            let center = bounds.center();
            let at = if expected == COPY_ICON_IDLE {
                point(center.x - px(6.), center.y - px(6.))
            } else {
                point(center.x, center.y)
            };
            let (ix, iy) = crate::harness::probe_point(&image, window.viewport_size(), at);
            let pixel = image.get_pixel(ix, iy).0;
            assert_eq!(
                [pixel[0], pixel[1], pixel[2]],
                [expected.0, expected.1, expected.2],
                "{describe}: {at:?} 期望 {expected:?} 实测 {pixel:?}"
            );
        }),
    }
}

fn expect_command_alignment(_: &Studio, window: &Window, _: &App) {
    let register = window
        .find(ElementId::from("mcp-copy-register-value"))
        .bounds();
    let remove = window.find(ElementId::from("mcp-copy-remove-value")).bounds();
    let target = window.find(ElementId::from("mcp-kv-target")).bounds();
    assert!(
        (register.origin.x - target.origin.x).abs() <= px(1.),
        "登记命令值左 x 应与登记描述卡 kv 值左 x 相等（±1px），register {:?} / kv {:?}",
        register.origin.x,
        target.origin.x
    );
    assert!(
        (register.origin.x - remove.origin.x).abs() <= px(1.),
        "登记 / 移除两行命令值左 x 应相等（±1px），register {:?} / remove {:?}",
        register.origin.x,
        remove.origin.x
    );
}

/// MCP 页两级徽标场景（test-strategy §2 Goal 3）：生效视图下项目级已登记的
/// Claude Code（`.mcp.json` 文件条目）徽标显示项目级那份的状态；项目级视图下
/// 项目级未登记而用户级已登记的 Antigravity 徽标显示「用户级」。状态层经
/// `mcp_state_debug` 探针双保险。
fn badge_scope_scenario() -> Scenario {
    let mut steps = badge_fixture_steps(PageId::Mcp);
    steps.extend([
        settle_when(
            "MCP 页按生效口径挂载收敛（已登记徽标在场）",
            |_, window, _| super::skills::badge_tag_visible(window, "已登记"),
        ),
        Step::ExpectState(Box::new(|studio: &Studio, window: &Window, cx: &App| {
            let debug = mcp_state_debug(studio, cx);
            assert!(
                debug.contains("status: Ready"),
                "MCP 页生效视图应含项目级已登记的 Agent（status: Ready），实际 {debug}"
            );
            expect_badge_tags(window, &["已登记"], "MCP 页生效视图");
        })),
        Step::Snapshot("mcp-badge-effective"),
    ]);
    steps.extend(switch_to_project_scope());
    steps.extend([
        Step::ExpectState(Box::new(|studio: &Studio, window: &Window, cx: &App| {
            let debug = mcp_state_debug(studio, cx);
            assert!(
                debug.contains("user_only: true"),
                "MCP 页项目级视图应把「项目级未登记而用户级已登记」记为用户级徽标，实际 {debug}"
            );
            expect_badge_tags(window, &["user-scope"], "MCP 页项目级视图");
        })),
        Step::Snapshot("mcp-badge-project"),
    ]);
    scenario("mcp-badge-two-level-scope", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let default = scenario(
        "mcp-default",
        vec![
            Step::ExpectState(Box::new(expect_mcp_default)),
            Step::Snapshot("mcp-default"),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert!(
                    window
                        .try_find(ElementId::from("card-登记描述"))
                        .is_some(),
                    "分组框预设（GroupBox）应在元素树中在场"
                );
                assert!(
                    window
                        .try_find(ElementId::from("mcp-copy-register"))
                        .is_some(),
                    "复制按钮预设（Clipboard）应在元素树中在场"
                );
            })),
            Step::ExpectWidth {
                element: "kv-key-形态",
                min: px(83.),
                max: px(85.),
            },
        ],
    );
    let registry = scenario(
        "mcp-registry-agent",
        vec![
            click("MCP Agent 列表 → Claude Code", agent_card("Claude Code")),
            Step::ExpectState(Box::new(expect_mcp_registry_manual)),
            Step::Snapshot("registry-manual-commands"),
        ],
    );
    let file = scenario(
        "mcp-file-agent",
        vec![
            click("MCP Agent 列表 → Codex", agent_card("Codex")),
            Step::ExpectState(Box::new(expect_mcp_file_entry)),
            Step::Snapshot("file-entry-preview"),
        ],
    );
    let copy = scenario(
        "mcp-copy",
        vec![
            click("MCP Agent 列表 → Claude Code", agent_card("Claude Code")),
            Step::ExpectState(Box::new(expect_mcp_registry_manual)),
            copy_feedback_probe("复制前按钮图标为 Copy 形（未进入已复制态）", COPY_ICON_IDLE),
            click("复制登记命令", id("mcp-copy-register")),
            Step::ExpectState(Box::new(expect_mcp_clipboard_register)),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert!(
                    window
                        .try_find(ElementId::from("mcp-copy-register"))
                        .is_some(),
                    "复制反馈元素（Clipboard）点击后应在元素树中在场"
                );
            })),
            copy_feedback_probe(
                "复制后按钮图标为 Check 形（2 秒已复制反馈在场）",
                COPY_ICON_COPIED,
            ),
            Step::Snapshot("after-copy"),
        ],
    );
    let command_align = scenario(
        "mcp-command-alignment",
        vec![
            click("MCP Agent 列表 → Claude Code", agent_card("Claude Code")),
            settle_stable("登记描述卡尺寸收敛", "card-登记描述"),
            Step::ExpectState(Box::new(expect_command_alignment)),
            Step::Snapshot("mcp-command-alignment"),
        ],
    );
    let mut all = scenarios_on(
        PageId::Mcp,
        vec![default, registry, file, copy, command_align],
    );
    all.push(badge_scope_scenario());
    all
}
