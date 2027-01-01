//! Hooks 页走查：4 入口 Collapsible 卡片平铺、折叠线以下先滚入视口再展开、
//! Agent 选择器切换与不支持项静默/禁行胶囊。

use std::path::{Path, PathBuf};

use chrono::Utc;
use forge_agents::install::{InstallRequest, run as install_run};
use forge_agents::{Agent, Scope};
use forge_infra::ports::{CommandRunner, RunError, RunOutput};
use gpui_kit::{App, ElementId, SharedString, Size, Window, point, px, size};

use super::skills::badge_fixture_steps;
use super::support::{
    agent_card_ix, click, click_sidebar, expect_picker_leading, expect_viewport, integration_state,
    page_of, scenario, scenarios_on, select_agent, select_row, select_row_visible,
};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::hooks_page::{HooksPage, HooksState};
use forge_ui::pages::PageId;
use gpui_kit::test::TestWindowExt as _;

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

fn agent_switch_scenario(antigravity_ix: usize, claude_code_ix: usize) -> Scenario {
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
    at_1280_scenario("hooks-agent-switch-unsupported", switch_steps)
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
            click(
                "展开折叠线以下 Stop Hook 卡片",
                id("hooks-card-header-stop"),
            ),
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

    let agent_switch = agent_switch_scenario(antigravity_ix, claude_code_ix);

    scenarios_on(
        PageId::Hooks,
        vec![default_cards, expand_and_scroll, agent_switch],
    )
    .into_iter()
    .chain([
        pi_single_toggle_scenario(),
        opencode_single_toggle_scenario(),
    ])
    .collect()
}

struct HooksNoopRunner;

impl CommandRunner for HooksNoopRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "夹具装配不应发起外部命令".to_owned(),
            timed_out: false,
        })
    }
}

fn pi_project_forge_ts() -> PathBuf {
    catalog::forge_home()
        .join("project")
        .join(".pi")
        .join("extensions")
        .join("forge.ts")
}

fn opencode_project_forge_ts() -> PathBuf {
    catalog::forge_home()
        .join("project")
        .join(".opencode")
        .join("plugins")
        .join("forge.ts")
}

fn clear_pi_dirs() -> Step {
    Step::Act {
        describe: "清理隔离目录中的 Pi 产物",
        action: Box::new(|_, _, _| {
            let home = catalog::forge_home();
            for dir in [home.join(".pi"), home.join("project").join(".pi")] {
                if dir.exists() {
                    std::fs::remove_dir_all(&dir).expect("清理 Pi 目录");
                }
            }
        }),
    }
}

fn clear_opencode_dirs() -> Step {
    Step::Act {
        describe: "清理隔离目录中的 OpenCode 产物",
        action: Box::new(|_, _, _| {
            let home = catalog::forge_home();
            for dir in [
                home.join(".config").join("opencode"),
                home.join("project").join(".opencode"),
            ] {
                if dir.exists() {
                    std::fs::remove_dir_all(&dir).expect("清理 OpenCode 目录");
                }
            }
        }),
    }
}

fn read_forge_ts_hooks(path: &Path) -> Option<serde_json::Map<String, serde_json::Value>> {
    let raw = std::fs::read_to_string(path).ok()?;
    let begin = "/* forge-studio:managed-hook:begin\n";
    let end = "\nforge-studio:managed-hook:end */";
    let start = raw.find(begin)? + begin.len();
    let stop = raw[start..].find(end)? + start;
    let parsed: serde_json::Value = serde_json::from_str(&raw[start..stop]).ok()?;
    parsed.get("hooks")?.as_object().cloned()
}

fn integration_ready() -> Step {
    settle_when("集成表扫描完成", |studio, window, cx| {
        !integration_state(studio, cx).busy
            && window
                .try_find(ElementId::from("integration-row-0-entry"))
                .is_some_and(|el| el.visible())
            && !window
                .try_find(ElementId::from("integration-table-loading"))
                .is_some_and(|el| el.visible())
    })
}

fn integration_row_text(window: &Window, row: usize) -> Option<String> {
    let key = ElementId::from(SharedString::from(format!("integration-row-{row}-entry")));
    gpui_kit::base::test_support::texts(window)
        .into_iter()
        .find(|t| t.visible() && t.path().last() == Some(&key))
        .map(|t| t.text().to_owned())
}

fn pick_agent_in_integration(display_name: &'static str) -> Vec<Step> {
    let ix = agent_card_ix(display_name);
    vec![
        integration_ready(),
        click("打开集成页 Agent 选择器", id("integration-agent-picker")),
        settle_when("集成页目标 Agent 选项可见", move |_, window, _| {
            select_row_visible(window, 0, ix)
        }),
        click("集成页选择目标 Agent", Anchor::By(select_row(0, ix))),
        settle_when(
            "集成页选中目标 Agent 收敛",
            move |studio, window, cx| {
                integration_state(studio, cx).selected_agent.as_deref() == Some(display_name)
                    && !select_row_visible(window, 0, ix)
            },
        ),
        integration_ready(),
    ]
}

fn filter_hook_rows() -> Vec<Step> {
    vec![
        click("搜索 Hook 条目", id("integration-search-input")),
        Step::Keystrokes { text: "h o o k" },
        settle_when("筛选后 4 条 Hook 行可见", |_, window, _| {
            (0..4).all(|ix| {
                integration_row_text(window, ix).is_some_and(|t| t.contains("Hook · Forge 内置"))
            })
        }),
    ]
}

fn uninstall_project_hook(prefix: &'static str) -> Vec<Step> {
    vec![
        Step::Act {
            describe: "点击项目级 Hook 卸载按钮",
            action: Box::new(move |_, window, cx| {
                let ix = (0..4)
                    .find(|ix| {
                        integration_row_text(window, *ix).is_some_and(|t| t.starts_with(prefix))
                    })
                    .unwrap_or_else(|| panic!("应找到 {prefix} Hook 行"));
                let key = ElementId::from(SharedString::from(format!(
                    "integration-row-{ix}-project-act"
                )));
                let btn = window.find(key.clone());
                assert_eq!(btn.label(), Some("卸载"));
                crate::harness::click(window, &Anchor::By(key), cx);
            }),
        },
        settle_when("单条 Hook 卸载收敛", |studio, _, cx| {
            !integration_state(studio, cx).busy
        }),
    ]
}

fn install_project_fixture(agent: Agent) -> Step {
    Step::Act {
        describe: "经生产写径预装项目级（4 条 Hook 全开）",
        action: Box::new(move |_, _, _| {
            let home = catalog::forge_home();
            let exe = std::env::current_exe().expect("当前测试进程可执行路径");
            let request = InstallRequest {
                scope: Scope::Project,
                uninstall: false,
                forge_home: &home,
                home_root: &home,
                project_root: &home.join("project"),
                exe: &exe,
                runner: &HooksNoopRunner,
                claude_command: None,
                now_utc: Utc::now(),
                eager_tool_names: &forge_mcp::TOOL_NAMES,
                duplicate_override: None,
                custom_skills: &[],
                custom_experts: &[],
            };
            install_run(agent, &request, &mut |_, _| {}).expect("经生产写径预装项目级");
        }),
    }
}

fn hooks_page_expand_steps(
    agent: Agent,
    expected_suffix: &'static str,
    snapshot_name: &'static str,
) -> Vec<Step> {
    let display_name = agent.definition().identity.display_name;
    let ix = agent_card_ix(display_name);
    vec![
        click("打开 Hooks 页 Agent 选择器", id("hooks-agent-picker")),
        settle_when(
            "Hooks 下拉目标 Agent 选项可见",
            move |_, window, _| select_row_visible(window, 0, ix),
        ),
        click("Hooks 页选择目标 Agent", Anchor::By(select_row(0, ix))),
        settle_when(
            "Hooks 页选中目标 Agent 收敛",
            move |studio, window, cx| {
                hooks_state(studio, cx).selected_agent == Some(display_name)
                    && !select_row_visible(window, 0, ix)
            },
        ),
        Step::ExpectState(Box::new(move |_, window, _| {
            for key in HOOK_KEYS {
                let card = window
                    .try_find(ElementId::from(SharedString::from(format!(
                        "hooks-card-{key}"
                    ))))
                    .unwrap_or_else(|| panic!("hooks-card-{key} 应在场"));
                assert!(card.visible(), "hooks-card-{key} 应可见");
                assert!(
                    window
                        .try_find(ElementId::from(SharedString::from(format!(
                            "hooks-card-unsupported-{key}"
                        ))))
                        .is_none(),
                    "{display_name} 受支持卡 {key} 不应显示不支持胶囊"
                );
            }
        })),
        click(
            "展开 PreToolUse Hook 卡片",
            id("hooks-card-header-pre-tool-use"),
        ),
        settle_when("PreToolUse 预览展开", |_, window, _| {
            window
                .try_find(ElementId::from("hooks-preview-pre-tool-use"))
                .is_some_and(|el| el.visible())
                && window
                    .try_find(ElementId::from("hooks-kv-target"))
                    .is_some_and(|el| el.visible())
        }),
        Step::ExpectState(Box::new(move |_, window, _| {
            assert!(
                window
                    .try_find(ElementId::from("hooks-kv-target"))
                    .is_some_and(|el| el.visible())
                    && window
                        .try_find(ElementId::from("hooks-preview-pre-tool-use"))
                        .is_some_and(|el| el.visible())
                    && window
                        .try_find(ElementId::from("hooks-copy-preview-pre-tool-use"))
                        .is_some_and(|el| el.visible()),
                "Hooks 页展开后落点路径、预览与复制按钮应全部可见"
            );
            assert!(
                agent
                    .definition()
                    .install
                    .project
                    .hooks_file
                    .0
                    .ends_with(expected_suffix),
                "{display_name} Hooks 落点应指向 {expected_suffix}"
            );
        })),
        Step::Snapshot(snapshot_name),
    ]
}

fn pi_single_toggle_scenario() -> Scenario {
    let mut steps = vec![
        Step::Resize {
            size: HOOKS_VIEWPORT,
        },
        Step::ExpectState(expect_viewport(HOOKS_VIEWPORT)),
        clear_pi_dirs(),
        install_project_fixture(Agent::Pi),
    ];
    steps.extend(badge_fixture_steps(PageId::Integration));
    steps.extend(pick_agent_in_integration("Pi"));
    steps.extend(filter_hook_rows());
    steps.extend(uninstall_project_hook("Stop|"));
    steps.extend([
        Step::ExpectState(Box::new(|_, _, _| {
            let path = pi_project_forge_ts();
            assert!(path.is_file(), "关闭单条 stop 后 forge.ts 应仍在场");
            let hooks = read_forge_ts_hooks(&path).expect("应能解析 forge.ts 托管配置头");
            assert_eq!(
                hooks.get("stop").and_then(serde_json::Value::as_bool),
                Some(false)
            );
            for key in ["pre-tool-use", "worker-start", "worker-stop"] {
                assert_eq!(
                    hooks.get(key).and_then(serde_json::Value::as_bool),
                    Some(true),
                    "{key} 应保持 true"
                );
            }
        })),
        Step::Snapshot("pi-hooks-partial-off"),
    ]);
    steps.extend(click_sidebar(PageId::Hooks));
    steps.extend(hooks_page_expand_steps(
        Agent::Pi,
        "extensions/forge.ts",
        "pi-hooks-page-expanded",
    ));
    steps.extend(click_sidebar(PageId::Integration));
    steps.extend(pick_agent_in_integration("Pi"));
    steps.extend(filter_hook_rows());
    steps.extend(uninstall_project_hook("PreToolUse"));
    steps.extend(uninstall_project_hook("SubagentStart"));
    steps.extend(uninstall_project_hook("SubagentStop"));
    steps.extend([
        Step::ExpectState(Box::new(|_, window, _| {
            let path = pi_project_forge_ts();
            assert!(
                !path.exists(),
                "全部 4 条 Hook 卸载后 forge.ts 应被物理删除"
            );
            for ix in 0..4 {
                let act = window.find(ElementId::from(SharedString::from(format!(
                    "integration-row-{ix}-project-act"
                ))));
                assert_eq!(act.label(), Some("安装"), "行 {ix} 应回到未安装状态");
            }
        })),
        Step::Snapshot("pi-hooks-all-removed"),
        clear_pi_dirs(),
    ]);
    scenario("hooks-pi-single-toggle", steps)
}

fn opencode_single_toggle_scenario() -> Scenario {
    let mut steps = vec![
        Step::Resize {
            size: HOOKS_VIEWPORT,
        },
        Step::ExpectState(expect_viewport(HOOKS_VIEWPORT)),
        clear_opencode_dirs(),
        install_project_fixture(Agent::OpenCode),
    ];
    steps.extend(badge_fixture_steps(PageId::Integration));
    steps.extend(pick_agent_in_integration("OpenCode"));
    steps.extend(filter_hook_rows());
    steps.extend(uninstall_project_hook("Stop|"));
    steps.extend([
        Step::ExpectState(Box::new(|_, _, _| {
            let path = opencode_project_forge_ts();
            assert!(path.is_file(), "关闭单条 stop 后 forge.ts 应仍在场");
            let hooks = read_forge_ts_hooks(&path).expect("应能解析 forge.ts 托管配置头");
            assert_eq!(
                hooks.get("stop").and_then(serde_json::Value::as_bool),
                Some(false)
            );
            for key in ["pre-tool-use", "worker-start", "worker-stop"] {
                assert_eq!(
                    hooks.get(key).and_then(serde_json::Value::as_bool),
                    Some(true),
                    "{key} 应保持 true"
                );
            }
        })),
        Step::Snapshot("opencode-hooks-partial-off"),
    ]);
    steps.extend(click_sidebar(PageId::Hooks));
    steps.extend(hooks_page_expand_steps(
        Agent::OpenCode,
        "plugins/forge.ts",
        "opencode-hooks-page-expanded",
    ));
    steps.extend(click_sidebar(PageId::Integration));
    steps.extend(pick_agent_in_integration("OpenCode"));
    steps.extend(filter_hook_rows());
    steps.extend(uninstall_project_hook("PreToolUse"));
    steps.extend(uninstall_project_hook("SubagentStart"));
    steps.extend(uninstall_project_hook("SubagentStop"));
    steps.extend([
        Step::ExpectState(Box::new(|_, window, _| {
            let path = opencode_project_forge_ts();
            assert!(
                !path.exists(),
                "全部 4 条 Hook 卸载后 forge.ts 应被物理删除"
            );
            for ix in 0..4 {
                let act = window.find(ElementId::from(SharedString::from(format!(
                    "integration-row-{ix}-project-act"
                ))));
                assert_eq!(act.label(), Some("安装"), "行 {ix} 应回到未安装状态");
            }
        })),
        Step::Snapshot("opencode-hooks-all-removed"),
        clear_opencode_dirs(),
    ]);
    scenario("hooks-opencode-single-toggle", steps)
}
