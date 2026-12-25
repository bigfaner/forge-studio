//! MCP 页走查：Agent 卡片切换、注册表来源、文件条目与复制反馈、登记跳过
//! toast 与两级条目预览（手工登记命令）。

use super::skills::{badge_fixture_steps, expect_badge_tags, switch_to_project_scope};
use super::support::{
    page_of,
    agent_card_ix,
    click,
    click_scope_segment,
    click_sidebar,
    integration_state,
    scenario,
    scenarios_on,
    settle_dialog_stable,
    settle_toasts,
    visible_toasts,
};


use forge_ui::catalog;
use forge_ui::integration_page::{InstallEnv, claude_command};
use forge_ui::mcp_page::{McpPage, user_root};
use forge_ui::pages::{PageId, ViewScope};
use forge_ui::Studio;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    App, ElementId, Pixels, SharedString, Window, point, px,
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
    let register_button = window.find(ElementId::from("mcp-copy-register")).bounds();
    let remove = window.find(ElementId::from("mcp-copy-remove-value")).bounds();
    let target = window.find(ElementId::from("mcp-kv-target")).bounds();
    let card = window.find(ElementId::from("card-条目预览")).bounds();
    assert!(
        register_button.origin.x >= card.origin.x
            && register_button.origin.y >= card.origin.y
            && register_button.origin.x + register_button.size.width
                <= card.origin.x + card.size.width
            && register_button.origin.y + register_button.size.height
                <= card.origin.y + card.size.height,
        "复制按钮必须完整落在卡片内（3f79fcde）：按钮 {register_button:?} 卡 {card:?}"
    );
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

// ===== 登记跳过 toast 与两级条目预览（ui-usage §4.16/§5，test-strategy §2 Goal 10）=====

/// 替身由走查入口装配（前插隔离子进程 PATH，详见 stub_claude_dir）：守卫解析结果。
fn guard_claude_stub() {
    let env = InstallEnv::collect();
    let resolved = claude_command(&env.path_entries)
        .unwrap_or_else(|| panic!("claude 替身应可经 PATH 解析到"));
    assert!(
        resolved.file_name().is_some_and(|name| name
            .to_string_lossy()
            .starts_with("claude")),
        "PATH 上应解析到 claude 替身，实际 {resolved:?}"
    );
}

fn select_agent_steps(name: &'static str) -> Vec<Step> {
    let ix = agent_card_ix(name);
    vec![
        click(
            "Agent 卡",
            Anchor::By(ElementId::Name(SharedString::from(format!(
                "entry-card-{ix}"
            )))),
        ),
        settle_when("Agent 选中收敛", move |studio, _, cx| {
            integration_state(studio, cx).selected_agent.as_deref() == Some(name)
        }),
    ]
}

fn settle_run_done(describe: &'static str) -> Step {
    settle_when(describe, |studio, _, cx| {
        let state = integration_state(studio, cx);
        !state.busy && state.pending.is_none()
    })
}

fn choose_scope(scope: forge_agents::Scope) -> Vec<Step> {
    let (control, button) = match scope {
        forge_agents::Scope::User => ("落点单选切到用户级", "scope-choice-user"),
        forge_agents::Scope::Project => ("落点单选切到项目级", "scope-choice-project"),
    };
    vec![
        click(control, id(button)),
        settle_when("落点单选收敛", move |studio, _, cx| {
            integration_state(studio, cx)
                .target
                .as_ref()
                .is_some_and(|target| target.scope == scope)
        }),
    ]
}

/// 断言指定 Agent 卡当前口径的预览源形态（注册表形态出手工登记命令、JSON
/// 条目形态出落点文件条目文本）。
fn assert_selected_card_format(describe: &'static str, agent: &'static str, format: &'static str) -> Step {
    Step::ExpectState(Box::new(move |studio: &Studio, _: &Window, cx: &App| {
        let debug = mcp_state_debug(studio, cx);
        let start = debug
            .find(&format!("display_name: \"{agent}\""))
            .unwrap_or_else(|| panic!("{describe}: 卡片 {agent} 应在 MCP 状态中，实际 {debug}"));
        let end = debug[start..]
            .find("McpAgentCard {")
            .map_or(debug.len(), |offset| start + offset);
        let card = &debug[start..end];
        assert!(
            card.contains(&format!("format_label: \"{format}\"")),
            "{describe}: {agent} 当前口径的预览源应为 {format}，实际 {card}"
        );
    }))
}

/// toast 逐字文案无走查层观察缝（Notification.message 私有、纯 div 文本不进
/// 快照文本记录，同 3.5 口径）：在场与回流走元素断言，文案以同帧截图目视。
fn manual_register_scenario() -> Scenario {
    let mut steps = vec![Step::Act {
        describe: "守卫：PATH 上应解析到 claude 替身",
        action: Box::new(|_, _, _| guard_claude_stub()),
    }];
    steps.extend(badge_fixture_steps(PageId::Integration));
    steps.push(settle_stable("集成页挂载收敛", "install-to-agent"));
    steps.extend(select_agent_steps("Claude Code"));
    steps.push(click("安装到此 Agent", id("install-to-agent")));
    steps.push(settle_dialog_stable("安装对话框入场收敛", "dialog-cancel"));
    steps.extend(choose_scope(forge_agents::Scope::User));
    steps.push(click("执行安装（用户级）", id("confirm-install")));
    steps.push(settle_run_done("Claude Code 用户级安装回流（登记跳过分支）"));
    steps.push(settle_toasts("跳过登记 toast 到场", 1));
    steps.push(Step::Snapshot("mcp-skip-toast"));
    // toast 5 秒自动隐藏超 settle 上限：断言口径改读通知注册表计数（自动隐藏
    // 仍由产品侧定时器承担），随后经公开清场入口解除对口径段开关的遮挡。
    steps.push(Step::Act {
        describe: "安装 toast 收场：读通知注册表计数后清场",
        action: Box::new(|_, window, cx| {
            assert_eq!(
                window.notifications(cx).len(),
                visible_toasts(window).len(),
                "安装 toast 注册表应与在场 toast 一致（自动隐藏由产品侧定时器承担，无幽灵注册）"
            );
            window.clear_notifications(cx);
        }),
    });
    steps.push(settle_when("toast 清场后不在场", |_, window, _| {
        visible_toasts(window).is_empty()
    }));

    steps.extend(click_sidebar(PageId::Mcp));
    steps.push(settle_stable("MCP 页挂载收敛", "card-登记描述"));
    // 用户级口径：注册表形态条目预览 = 可复制的手工登记命令。
    steps.push(click_scope_segment("口径切到用户级", 1));
    steps.push(settle_when("壳口径切到用户级", |studio, _, _| {
        studio.view_scope() == ViewScope::User
    }));
    steps.extend(vec![
        click("MCP Agent 列表 → Claude Code", agent_card("Claude Code")),
        settle_when("用户级视图选中 Claude Code", |studio, _, cx| {
            mcp_state_debug(studio, cx)
                .contains("selected: Some(\"Claude Code\")")
        }),
    ]);
    steps.push(assert_selected_card_format("用户级口径", "Claude Code", "注册表"));
    steps.push(Step::ExpectState(Box::new(
        |_: &Studio, window: &Window, _: &App| {
            let button = window
                .try_find(ElementId::from("mcp-copy-register"))
                .expect("用户级口径条目预览应带可复制的登记命令按钮");
            assert!(button.visible(), "登记命令复制按钮应可见");
        },
    )));
    steps.push(click("复制登记命令", id("mcp-copy-register")));
    steps.push(Step::ExpectState(Box::new(expect_mcp_clipboard_register)));
    steps.push(Step::Snapshot("mcp-manual-register-user"));

    // 项目级口径：同一 Agent 切为 .mcp.json 文件条目，登记命令随之消失。
    steps.extend(switch_to_project_scope());
    steps.extend(vec![
        click("MCP Agent 列表 → Claude Code（项目级）", agent_card("Claude Code")),
        settle_when("项目级视图选中 Claude Code", |studio, _, cx| {
            mcp_state_debug(studio, cx)
                .contains("selected: Some(\"Claude Code\")")
        }),
    ]);
    steps.push(assert_selected_card_format("项目级口径", "Claude Code", "JSON 条目"));
    steps.push(Step::ExpectState(Box::new(
        |_: &Studio, window: &Window, _: &App| {
            assert!(
                window.try_find(ElementId::from("mcp-copy-register")).is_none(),
                "项目级口径是 .mcp.json 条目，注册表登记命令与复制按钮应缺席"
            );
        },
    )));
    steps.push(Step::Snapshot("mcp-manual-register-project"));
    scenario("mcp-manual-register", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {    let default = scenario(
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
    all.push(manual_register_scenario());
    all
}
