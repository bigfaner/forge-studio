use std::fs;
use std::path::Path;

use gpui_kit::base::test_support;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{App, ElementId, Window, point, px};

use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::pages::PageId;

use super::support::{click, pick_agent, scenario, scenarios_on};
use crate::harness::{Anchor, Scenario, Step, settle_when};

const FILTER_BAR: &str = "integration-filter";

const CODEX_BUILTIN_ROWS: [&str; 6] = [
    "disabled-skill",
    "plugin-skill",
    "system-skill",
    "default",
    "explorer",
    "worker",
];

const AGY_BUILTIN_ROWS: [&str; 13] = [
    "agy-customizations",
    "antigravity-guide",
    "disabled-skill",
    "env-setup",
    "live-skill",
    "migrate-agent-settings",
    "migrate-workflows",
    "browser",
    "image-generator",
    "planner",
    "research",
    "reviewer",
    "self",
];

fn seed_codex_builtin_fixtures() {
    let root = catalog::user_root();
    write_skill(
        &root,
        &[".codex", "skills", ".system", "system-skill"],
        "System first sentence.",
    );
    let cache = root
        .join(".codex")
        .join("plugins")
        .join("cache")
        .join("market");
    fs::create_dir_all(cache.join("fixture").join("not-semver")).expect("非 SemVer 版本目录");
    write_codex_plugin(&cache.join("fixture"), "1.2.3", "plugin-skill", "Plugin first sentence.");
    write_codex_plugin(
        &cache.join("disabled-plugin"),
        "0.9.0",
        "disabled-skill",
        "Disabled first sentence.",
    );
    let broken = cache
        .join("broken-plugin")
        .join("1.0.0")
        .join(".codex-plugin");
    fs::create_dir_all(&broken).expect("损坏清单目录");
    fs::write(broken.join("plugin.json"), "{\"skills\": ").expect("损坏清单内容");
    let config_dir = root.join(".codex");
    fs::create_dir_all(&config_dir).expect("codex 配置目录");
    fs::write(
        config_dir.join("config.toml"),
        "[plugins.\"disabled-plugin@market\"]\nenabled = false\n",
    )
    .expect("插件停用配置");
}

fn write_codex_plugin(plugin_dir: &Path, version: &str, skill: &str, description: &str) {
    write_skill(plugin_dir, &[version, "skills", skill], description);
    let manifest = plugin_dir.join(version).join(".codex-plugin");
    fs::create_dir_all(&manifest).expect("插件清单目录");
    fs::write(manifest.join("plugin.json"), r#"{"skills":"skills"}"#).expect("插件清单");
}

fn seed_agy_builtin_fixtures() {
    let root = catalog::user_root();
    let plugins = root.join(".gemini").join("config").join("plugins");
    let live = plugins.join("fixture-live");
    write_skill(&live, &["skills", "live-skill"], "Live first sentence.");
    fs::write(
        live.join("plugin.json"),
        r#"{"skills":"skills","agents":["planner","reviewer"]}"#,
    )
    .expect("agy 插件清单");
    fs::create_dir_all(live.join("agents").join("planner")).expect("嵌套子代理目录");
    fs::write(
        live.join("agents").join("planner").join("agent.md"),
        "---\ndescription: Planner first sentence.\n---\n",
    )
    .expect("嵌套子代理");
    fs::write(
        live.join("agents").join("reviewer.md"),
        "---\ndescription: Reviewer first sentence.\n---\n",
    )
    .expect("扁平子代理");
    let disabled = plugins.join("fixture-disabled");
    write_skill(&disabled, &["skills", "disabled-skill"], "Disabled first sentence.");
    fs::write(
        disabled.join("plugin.json"),
        r#"{"skills":"skills","disabled":true}"#,
    )
    .expect("禁用插件清单");
}

fn write_skill(root: &Path, relative: &[&str], description: &str) {
    let dir = relative
        .iter()
        .fold(root.to_path_buf(), |dir, part| dir.join(part));
    fs::create_dir_all(&dir).expect("技能目录");
    fs::write(
        dir.join("SKILL.md"),
        format!("---\ndescription: {description}\n---\n"),
    )
    .expect("SKILL.md");
}

fn is_filter_tab(element: &test_support::ElementSnapshot, index: usize) -> bool {
    element
        .path()
        .iter()
        .any(|id| id.to_string() == FILTER_BAR)
        && element
            .path()
            .iter()
            .any(|id| matches!(id, ElementId::Integer(n) if *n == index as u64))
}

fn filter_tab_present(window: &Window, index: usize) -> bool {
    window
        .elements()
        .iter()
        .any(|element| is_filter_tab(element, index))
}

fn filter_tab_selected(window: &Window, index: usize) -> bool {
    window
        .elements()
        .iter()
        .any(|element| is_filter_tab(element, index) && element.selected() == Some(true))
}

fn texts(window: &Window) -> Vec<test_support::TextSnapshot> {
    test_support::texts(window)
        .into_iter()
        .filter(test_support::TextSnapshot::visible)
        .collect()
}

fn filter_tab_text(window: &Window, index: usize) -> Option<String> {
    texts(window)
        .into_iter()
        .find(|text| {
            text.path().iter().any(|id| id.to_string() == FILTER_BAR)
                && text
                    .path()
                    .last()
                    .is_some_and(|id| matches!(id, ElementId::Integer(n) if *n == index as u64))
        })
        .map(|text| text.text().to_owned())
}

fn observed(window: &Window, key: &str) -> Option<String> {
    texts(window)
        .into_iter()
        .find(|text| text.path().last().is_some_and(|id| id.to_string() == key))
        .map(|text| text.text().to_owned())
}

fn rendered_entry_names(window: &Window) -> Vec<String> {
    texts(window)
        .into_iter()
        .filter_map(|text| {
            let Some(ElementId::Name(name)) = text.path().last() else {
                return None;
            };
            let name = name.as_ref();
            if !name.starts_with("integration-row-") || !name.ends_with("-entry") {
                return None;
            }
            Some(
                text.text()
                    .split('|')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
            )
        })
        .collect()
}

fn builtin_cell_texts(window: &Window) -> Vec<String> {
    texts(window)
        .into_iter()
        .filter_map(|text| {
            let Some(ElementId::Name(name)) = text.path().last() else {
                return None;
            };
            let name = name.as_ref();
            if !name.starts_with("integration-row-") || !name.ends_with("-builtin-cell") {
                return None;
            }
            Some(text.text().to_owned())
        })
        .collect()
}

fn has_user_cell_text(window: &Window) -> bool {
    texts(window).iter().any(|text| {
        let Some(ElementId::Name(name)) = text.path().last() else {
            return false;
        };
        let name = name.as_ref();
        name.starts_with("integration-row-") && name.ends_with("-user-cell")
    })
}

fn expect_builtin_rows_only(names: &'static [&'static str]) -> Step {
    settle_when("内置筛片下渲染行全部来自内置来源", move |_, window, _| {
        let rendered = rendered_entry_names(window);
        !rendered.is_empty()
            && rendered
                .iter()
                .all(|name| names.contains(&name.as_str()))
    })
}

#[expect(
    clippy::too_many_lines,
    reason = "两场景步骤共用夹具与筛选锚，单函数保持「切筛片—切 Agent」叙事连贯"
)]
pub(super) fn scenarios() -> Vec<Scenario> {
    scenarios_on(
        PageId::Integration,
        vec![
        scenario(
            "builtin-codex-rows",
            vec![Step::Act {
                describe: "预置 codex 内置探查夹具（系统技能、插件缓存、停用与损坏清单）",
                action: Box::new(|_, _, _| seed_codex_builtin_fixtures()),
            }]
            .into_iter()
            .chain(pick_agent("Codex"))
            .chain([
                Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                    assert_eq!(
                        filter_tab_text(window, 3).as_deref(),
                        Some("Codex内置"),
                        "第四筛片标签随应用显示名"
                    );
                    assert!(
                        filter_tab_present(window, 3),
                        "有内置来源的应用应显示第四筛片"
                    );
                    assert!(
                        filter_tab_selected(window, 0),
                        "切 Agent 后筛片保持「全部」"
                    );
                })),
                click(
                    "切到第四筛片",
                    Anchor::Segment {
                        bar: FILTER_BAR,
                        index: 3,
                    },
                ),
                expect_builtin_rows_only(&CODEX_BUILTIN_ROWS),
                Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                    assert_eq!(
                        observed(window, "integration-builtin-group-header").as_deref(),
                        Some("Codex内置 · 取证 0.180.0 · 2026-12-29"),
                        "内置组头随所选应用变化"
                    );
                    let warning = observed(window, "integration-builtin-warning")
                        .expect("损坏插件夹具应触发警告行");
                    assert!(
                        warning.contains("插件 · broken-plugin：清单损坏")
                            && warning.contains("插件 · fixture：版本目录不是 SemVer"),
                        "警告行按来源聚合清单损坏与版本目录失败：{warning}"
                    );
                    assert_eq!(
                        rendered_entry_names(window),
                        CODEX_BUILTIN_ROWS
                            .iter()
                            .map(|name| (*name).to_owned())
                            .collect::<Vec<_>>(),
                        "选中第四筛片后只剩内置行且按类型与名称排序"
                    );
                    assert!(
                        !has_user_cell_text(window),
                        "内置筛片下不渲染用户级落点行"
                    );
                    let cells = builtin_cell_texts(window);
                    assert!(
                        cells
                            .iter()
                            .any(|cell| cell.starts_with("Codex内置|随应用")),
                        "启用内置行带「随应用」胶囊：{cells:?}"
                    );
                    assert!(
                        cells.iter().any(|cell| cell == "Codex内置|已禁用"),
                        "停用插件内置行以「已禁用」替换「随应用」：{cells:?}"
                    );
                })),
            ])
            .chain(pick_agent("Claude Code"))
            .chain([
                Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                    assert!(
                        !filter_tab_present(window, 3),
                        "无内置来源的应用隐藏第四筛片"
                    );
                    assert!(
                        filter_tab_selected(window, 0),
                        "切到无内置来源的应用后筛片回到「全部」"
                    );
                    assert!(
                        window
                            .try_find(ElementId::from("integration-builtin-group-header"))
                            .is_none(),
                        "无内置来源的应用不渲染内置组头"
                    );
                    let rendered = rendered_entry_names(window);
                    assert!(
                        rendered.iter().any(|name| name == "grilling"),
                        "筛片回「全部」后恢复渲染非内置行：{rendered:?}"
                    );
                })),
                Step::Snapshot("builtin-codex-rows"),
            ])
            .collect(),
        ),
        scenario(
            "builtin-agy-rows",
            vec![Step::Act {
                describe: "预置 agy 插件夹具（两种子代理形态与停用插件）",
                action: Box::new(|_, _, _| seed_agy_builtin_fixtures()),
            }]
            .into_iter()
            .chain(pick_agent("Codex"))
            .chain([
                Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                    assert_eq!(
                        filter_tab_text(window, 3).as_deref(),
                        Some("Codex内置"),
                        "切 Agent 前第四筛片为 Codex"
                    );
                })),
                click(
                    "切到第四筛片",
                    Anchor::Segment {
                        bar: FILTER_BAR,
                        index: 3,
                    },
                ),
                expect_builtin_rows_only(&CODEX_BUILTIN_ROWS),
                Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                    assert!(
                        filter_tab_selected(window, 3),
                        "点击后第四筛片应处于选中态"
                    );
                })),
            ])
            .chain(pick_agent("Antigravity"))
            .chain([
                Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                    assert_eq!(
                        filter_tab_text(window, 3).as_deref(),
                        Some("Antigravity内置"),
                        "切 Agent 后第四筛片标签随应用变化"
                    );
                    assert_eq!(
                        observed(window, "integration-builtin-group-header").as_deref(),
                        Some("Antigravity内置 · 取证 agy 1.6.5 / App 44.9.1 · 2026-12-29"),
                        "内置组头随所选应用变化"
                    );
                    let rendered = rendered_entry_names(window);
                    assert!(
                        rendered
                            .iter()
                            .all(|name| AGY_BUILTIN_ROWS.contains(&name.as_str())),
                        "内置筛片保持选中时行集合随应用切换：{rendered:?}"
                    );
                    for fixture_row in ["live-skill", "disabled-skill", "planner"] {
                        assert!(
                            rendered.iter().any(|name| name == fixture_row),
                            "agy 插件行 {fixture_row} 应已入行集合：{rendered:?}"
                        );
                    }
                    let cells = builtin_cell_texts(window);
                    assert!(
                        cells
                            .iter()
                            .any(|cell| cell.starts_with("Antigravity内置|随应用")),
                        "agy 启用插件行带「随应用」胶囊：{cells:?}"
                    );
                    assert!(
                        cells.iter().any(|cell| cell == "Antigravity内置|已禁用"),
                        "agy 停用插件行显示「已禁用」：{cells:?}"
                    );
                    assert!(
                        texts(window)
                            .iter()
                            .any(|text| text.text() == "live-skill|技能 · 插件 · fixture-live"),
                        "agy 插件技能行次行带插件来源"
                    );
                    assert!(
                        texts(window)
                            .iter()
                            .any(|text| text.text() == "planner|子代理 · 插件 · fixture-live"),
                        "嵌套 agent.md 子代理与技能同形展示"
                    );
                })),
                Step::Scroll {
                    control: "滚动内置行到表尾",
                    at: Anchor::At(point(px(600.), px(500.))),
                    delta: point(px(0.), px(-1200.)),
                },
                settle_when("扁平子代理行滚入视口", |_, window, _| {
                    rendered_entry_names(window)
                        .iter()
                        .any(|name| name == "reviewer")
                }),
                Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                    let rendered = rendered_entry_names(window);
                    assert!(
                        rendered.iter().any(|name| name == "reviewer")
                            && rendered.iter().any(|name| name == "self"),
                        "滚动后应看到扁平子代理与编译内置行：{rendered:?}"
                    );
                    assert!(
                        texts(window)
                            .iter()
                            .any(|text| text.text() == "reviewer|子代理 · 插件 · fixture-live"),
                        "扁平 agent.md 形态与嵌套形态同形展示"
                    );
                })),
                Step::Snapshot("builtin-agy-rows"),
            ])
            .collect(),
        ),
        ],
    )
}