use std::cell::{Cell, RefCell};
use std::fs;
use std::path::Path;
use std::rc::Rc;

use chrono::Utc;
use gpui_kit::base::test_support;
use gpui_kit::component::theme::Theme;
use gpui_kit::component::{ActiveTheme as _, ThemeMode};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{App, ElementId, SharedString, Window, point, px};

use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::integration_page::IntegrationPage;
use forge_ui::pages::{BuiltinSkillSeed, PageId};
use forge_ui::skills_page::{SkillView, SkillsPage};

use super::support::{click, pick_agent, scenario, scenarios_on, skills_state};
use crate::harness::{Anchor, Scenario, Step, click as click_at, id, settle_when};

const FILTER_BAR: &str = "integration-filter";

const CODEX_BUILTIN_ROWS: [&str; 6] = [
    "disabled-skill",
    "plugin-skill",
    "system-skill",
    "default",
    "explorer",
    "worker",
];

const CODEX_CONFLICT_ROWS: [&str; 7] = [
    "disabled-skill",
    "grilling",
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
    write_codex_plugin(
        &cache.join("fixture"),
        "1.2.3",
        "plugin-skill",
        "Plugin first sentence.",
    );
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

fn seed_codex_conflict_fixtures() {
    seed_codex_builtin_fixtures();
    let root = catalog::user_root();
    let home = catalog::forge_home();
    let env = forge_agents::install::AssetEnv {
        scope: forge_agents::Scope::User,
        home_root: &root,
        project_root: &home.join("project"),
        now_utc: Utc::now(),
    };
    forge_agents::install::install_skill(
        forge_agents::Agent::Codex,
        &env,
        &forge_agents::install::SkillRef::Builtin { name: "grilling" },
        &mut |_, _| {},
    )
    .expect("安装托管同名技能");
    write_skill(
        &root,
        &[".codex", "skills", ".system", "grilling"],
        "Conflict first sentence. This complete description stays in the popover.",
    );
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
    write_skill(
        &disabled,
        &["skills", "disabled-skill"],
        "Disabled first sentence.",
    );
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
    element.path().iter().any(|id| id.to_string() == FILTER_BAR)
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
            Some(text.text().split('|').next().unwrap_or_default().to_owned())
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

fn rendered_row_ix(window: &Window, row_name: &str) -> Option<usize> {
    texts(window).into_iter().find_map(|text| {
        let Some(ElementId::Name(name)) = text.path().last() else {
            return None;
        };
        let name = name.as_ref();
        let row = name.strip_prefix("integration-row-")?;
        let row = row.strip_suffix("-entry")?;
        (text.text().split('|').next()? == row_name).then(|| row.parse::<usize>().ok())?
    })
}

fn highlighted_entry_name(studio: &Studio, cx: &App) -> Option<String> {
    let view = studio
        .page_view(PageId::Integration)
        .expect("集成页视图缺失");
    let page = view
        .downcast::<IntegrationPage>()
        .expect("集成页视图类型不符");
    page.read(cx)
        .highlighted_entry_name()
        .map(ToOwned::to_owned)
}

fn readonly_skill_path() -> std::path::PathBuf {
    catalog::user_root()
        .join(".codex")
        .join("skills")
        .join(".system")
        .join("grilling")
        .join("SKILL.md")
}

fn readonly_seed(studio: &Studio, cx: &App) -> Option<BuiltinSkillSeed> {
    let view = studio.page_view(PageId::Skills)?;
    let page = view.downcast::<SkillsPage>().ok()?;
    page.read(cx).readonly_skill().cloned()
}

fn readonly_body(studio: &Studio, cx: &App) -> Option<String> {
    let view = studio.page_view(PageId::Skills)?;
    let page = view.downcast::<SkillsPage>().ok()?;
    page.read(cx)
        .readonly_body_source()
        .map(ToOwned::to_owned)
}

fn skills_page_ready(studio: &Studio, cx: &App) -> bool {
    studio
        .page_view(PageId::Skills)
        .and_then(|view| view.downcast::<SkillsPage>().ok())
        .is_some_and(|page| page.read(cx).scan_is_ready())
}

fn readonly_body_ready(marker: &'static str) -> Step {
    settle_when("只读正文加载完成", move |studio, window, cx| {
        readonly_body(studio, cx).is_some_and(|source| source.contains(marker))
            && window.find("skill-ro-body").visible()
    })
}

fn click_rendered_view(row_name: &'static str) -> Step {
    Step::Act {
        describe: "点击内置行查看快捷位",
        action: Box::new(move |_, window, cx| {
            let ix = rendered_row_ix(window, row_name)
                .unwrap_or_else(|| panic!("内置行 {row_name} 应已在表内渲染"));
            let key = SharedString::from(format!("goto-{ix}"));
            click_at(window, &Anchor::By(ElementId::Name(key)), cx);
        }),
    }
}

fn skill_card_ix(studio: &Studio, cx: &App, name: &str) -> Option<usize> {
    let view = studio.page_view(PageId::Skills)?;
    let page = view.downcast::<SkillsPage>().ok()?;
    let page = page.read(cx);
    let entries = page.scan_entries();
    page.state()
        .visible(&entries)
        .iter()
        .position(|entry| entry.name == name)
}

fn skill_card_active(window: &Window, ix: usize) -> bool {
    window
        .try_find(ElementId::Name(SharedString::from(format!(
            "entry-card-active-{ix}"
        ))))
        .is_some_and(|element| element.visible())
}

fn click_skill_card(name: &'static str) -> Step {
    Step::Act {
        describe: "点击正本技能卡片",
        action: Box::new(move |studio, window, cx| {
            let ix = skill_card_ix(studio.read(cx), cx, name)
                .unwrap_or_else(|| panic!("正本技能 {name} 应已在列表内"));
            click_at(
                window,
                &Anchor::By(ElementId::Name(SharedString::from(format!("entry-card-{ix}")))),
                cx,
            );
        }),
    }
}

fn click_rendered_row(
    describe: &'static str,
    row_name: &'static str,
    suffix: &'static str,
    recorded: Rc<Cell<Option<usize>>>,
) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            let ix = rendered_row_ix(window, row_name)
                .unwrap_or_else(|| panic!("内置行 {row_name} 应已在表内渲染"));
            recorded.set(Some(ix));
            let key = SharedString::from(format!("integration-row-{ix}{suffix}"));
            click_at(window, &Anchor::By(ElementId::Name(key)), cx);
        }),
    }
}

fn expect_builtin_rows_only(names: &'static [&'static str]) -> Step {
    settle_when(
        "内置筛片下渲染行全部来自内置来源",
        move |_, window, _| {
            let rendered = rendered_entry_names(window);
            !rendered.is_empty() && rendered.iter().all(|name| names.contains(&name.as_str()))
        },
    )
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
                        assert!(!has_user_cell_text(window), "内置筛片下不渲染用户级落点行");
                        let cells = builtin_cell_texts(window);
                        assert!(
                            cells
                                .iter()
                                .any(|cell| cell.starts_with("Codex内置|随应用")),
                            "启用内置行带「随应用」胶囊：{cells:?}"
                        );
                        assert!(
                            cells.iter().any(|cell| cell.starts_with("Codex内置|已禁用|") && cell.ends_with("SKILL.md")),
                            "停用插件内置行以「已禁用」替换「随应用」且照常显示路径：{cells:?}"
                        );
                    })),
                    Step::Snapshot("builtin-codex-rows"),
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
                    Step::Snapshot("builtin-codex-rows-claude-code"),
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
                        assert!(filter_tab_selected(window, 3), "点击后第四筛片应处于选中态");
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
                        let rendered: Vec<&str> = rendered.iter().map(String::as_str).collect();
                        assert!(
                            !rendered.is_empty() && AGY_BUILTIN_ROWS.starts_with(&rendered),
                            "内置筛片保持选中时行集合随应用切换，视口内为排序前缀：{rendered:?}"
                        );
                        for fixture_row in ["live-skill", "disabled-skill"] {
                            assert!(
                                rendered.contains(&fixture_row),
                                "agy 插件行 {fixture_row} 应在视口顶部可见：{rendered:?}"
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
                            cells.iter().any(|cell| cell.starts_with("Antigravity内置|已禁用|") && cell.ends_with("SKILL.md")),
                            "agy 停用插件行显示「已禁用」且照常显示路径：{cells:?}"
                        );
                        assert!(
                            texts(window)
                                .iter()
                                .any(|text| text.text() == "live-skill|技能 · 插件 · fixture-live"),
                            "agy 插件技能行次行带插件来源"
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
                        let rendered: Vec<&str> = rendered.iter().map(String::as_str).collect();
                        assert!(
                            ["planner", "reviewer", "self"].iter().all(|name| rendered.contains(name)),
                            "滚动后应看到嵌套子代理、扁平子代理与编译内置行：{rendered:?}"
                        );
                        assert!(
                            AGY_BUILTIN_ROWS.ends_with(&rendered),
                            "滚动后视口内为内置行排序尾部：{rendered:?}"
                        );
                        assert!(
                            texts(window)
                                .iter()
                                .any(|text| text.text() == "planner|子代理 · 插件 · fixture-live"),
                            "嵌套 agent.md 子代理与技能同形展示"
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
            scenario("builtin-conflict-jump", {
                let conflict_ix = Rc::new(Cell::new(None));
                let popover_ix = Rc::clone(&conflict_ix);
                let conflict_state_ix = Rc::clone(&conflict_ix);
                let popover_state_ix = Rc::clone(&popover_ix);
                vec![
                    Step::Act {
                        describe: "预置同名系统内置与 Forge 内置技能夹具",
                        action: Box::new(|_, _, _| seed_codex_conflict_fixtures()),
                    },
                ]
                .into_iter()
                .chain(pick_agent("Codex"))
                .chain([
                    click(
                        "切到 Codex 内置筛片",
                        Anchor::Segment {
                            bar: FILTER_BAR,
                            index: 3,
                        },
                    ),
                    expect_builtin_rows_only(&CODEX_CONFLICT_ROWS),
                    Step::ExpectState(Box::new(move |_, window, _| {
                        let conflict_ix = Rc::clone(&conflict_state_ix);
                        let ix = rendered_row_ix(window, "grilling")
                            .expect("撞名内置行应渲染");
                        conflict_ix.set(Some(ix));
                        assert_eq!(
                            observed(window, &format!("integration-row-{ix}-conflict"))
                                .as_deref(),
                            Some("⚠ 同名 · Forge 内置"),
                            "同名内置行显示撞名提示"
                        );
                        let view_key = SharedString::from(format!("goto-{ix}"));
                        assert_eq!(
                            window.find(ElementId::Name(view_key.clone())).label(),
                            Some("查看 ↗"),
                            "有文件的内置技能行显示查看快捷位"
                        );
                        assert!(
                            !window
                                .elements()
                                .iter()
                                .any(|element| element.label() == Some("正本 ↗")),
                            "内置行不显示正本快捷位"
                        );
                    })),
                    Step::Snapshot("builtin-conflict-jump"),
                    click_rendered_row(
                        "点击撞名提示行",
                        "grilling",
                        "-conflict",
                        conflict_ix,
                    ),
                    settle_when("撞名跳转定位目标行", |studio, window, cx| {
                        filter_tab_selected(window, 0)
                            && rendered_entry_names(window)
                                .iter()
                                .any(|name| name == "grilling")
                            && highlighted_entry_name(studio, cx).as_deref() == Some("grilling")
                    }),
                    Step::ExpectState(Box::new(|_, window, _| {
                        let managed_ix = rendered_row_ix(window, "grilling")
                            .expect("托管同名行应已渲染");
                        assert!(
                            !observed(window, &format!("integration-row-{managed_ix}-user-cell"))
                                .is_some_and(|text| text.contains("⚠ 同名")),
                            "托管目标行不得反向显示撞名提示"
                        );
                    })),
                    click(
                        "回到内置筛片打开简介弹层",
                        Anchor::Segment {
                            bar: FILTER_BAR,
                            index: 3,
                        },
                    ),
                    expect_builtin_rows_only(&CODEX_CONFLICT_ROWS),
                    click_rendered_row(
                        "点击撞名内置行简介",
                        "grilling",
                        "-entry-btn",
                        popover_ix,
                    ),
                    settle_when("内置简介弹层展开", move |_, window, _| {
                        let popover_ix = Rc::clone(&popover_state_ix);
                        popover_ix.get().is_some_and(|ix| {
                            observed(window, &format!("detail-pop-{ix}-body")).as_deref()
                                == Some(
                                    "Conflict first sentence. This complete description stays in the popover.",
                                )
                        })
                    }),
                    Step::Snapshot("builtin-conflict-jump-popover"),
                ])
                .collect()
            }),
            scenario("builtin-readonly-view", {
                let bytes = Rc::new(RefCell::new(Vec::new()));
                let saved_check = Rc::clone(&bytes);
                let fixture_bytes = Rc::clone(&bytes);
                vec![
                    Step::Act {
                        describe: "预置同名只读目标与 Forge 正本夹具",
                        action: Box::new(move |_, _, _| {
                            seed_codex_conflict_fixtures();
                            *fixture_bytes.borrow_mut() = fs::read(readonly_skill_path()).expect("读取只读夹具");
                        }),
                    },
                ]
                .into_iter()
                .chain(pick_agent("Codex"))
                .chain([
                    click(
                        "切到 Codex 内置筛片",
                        Anchor::Segment {
                            bar: FILTER_BAR,
                            index: 3,
                        },
                    ),
                    expect_builtin_rows_only(&CODEX_CONFLICT_ROWS),
                    click_rendered_view("grilling"),
                    Step::ExpectState(Box::new(|studio, _, _| {
                        assert_eq!(studio.current_page(), PageId::Skills);
                    })),
                    readonly_body_ready("Conflict first sentence"),
                    Step::Snapshot("builtin-readonly-view"),
                    Step::Act {
                        describe: "切暗主题",
                        action: Box::new(|_, _, cx| Theme::change(ThemeMode::Dark, None, cx)),
                    },
                    settle_when("暗主题生效", |_, _, cx| cx.theme().mode.is_dark()),
                    Step::Snapshot("builtin-readonly-view-dark"),
                    Step::Act {
                        describe: "切回 Studio Light",
                        action: Box::new(|_, _, cx| {
                            Theme::change(ThemeMode::Light, None, cx);
                            forge_ui::apply_studio_theme(cx);
                        }),
                    },
                    settle_when("亮主题恢复", |_, _, cx| !cx.theme().mode.is_dark()),
                    click(
                        "切到 Markdown 预览",
                        Anchor::Segment {
                            bar: "skill-readonly-seg",
                            index: 1,
                        },
                    ),
                    settle_when("只读 Markdown 预览收敛", |studio, window, cx| {
                        skills_state(studio, cx).view == SkillView::MarkdownPreview
                            && readonly_body(studio, cx)
                                .is_some_and(|source| source.contains("Conflict first sentence"))
                            && window.find("skill-ro-body").visible()
                    }),
                    Step::Snapshot("builtin-readonly-view-preview"),
                    Step::ExpectState(Box::new(move |studio, window, cx| {
                        let path = readonly_skill_path();
                        let before = saved_check.borrow().clone();
                        let editing = studio
                            .page_view(PageId::Skills)
                            .and_then(|view| view.downcast::<SkillsPage>().ok())
                            .is_some_and(|page| page.read(cx).is_editing());
                        assert!(!editing, "只读正文不进入编辑草稿");
                        assert!(
                            window.try_find("entry-card-active-0").is_none(),
                            "只读态列表不高亮任何正本"
                        );
                        assert_eq!(
                            fs::read(&path).expect("保存后读取只读夹具"),
                            before,
                            "只读态 Ctrl+S 不得改写目标文件"
                        );
                    })),
                    click_skill_card("to-spec"),
                    settle_when("点击正本卡片退出只读态", |studio, window, cx| {
                        readonly_seed(studio, cx).is_none()
                            && skills_state(studio, cx).selected.as_deref() == Some("to-spec")
                            && skill_card_ix(studio, cx, "to-spec")
                                .is_some_and(|ix| skill_card_active(window, ix))
                            && window.try_find("skill-readonly-title").is_none()
                            && window.try_find("skill-ro-body").is_none()
                            && window.try_find("unsaved-guard-discard").is_none()
                    }),
                    click(
                        "换页到集成总览",
                        Anchor::Segment {
                            bar: "agent-subnav",
                            index: 0,
                        },
                    ),
                    settle_when("换页到达集成总览", |studio, _, _| {
                        studio.current_page() == PageId::Integration
                    }),
                    click("历史后退恢复只读态", id("nav-back")),
                    readonly_body_ready("Conflict first sentence"),
                    click(
                        "换页退出恢复的只读态",
                        Anchor::Segment {
                            bar: "agent-subnav",
                            index: 0,
                        },
                    ),
                    settle_when("换页卸载只读技能页", |studio, _, _| {
                        studio.current_page() == PageId::Integration
                            && studio.page_view(PageId::Skills).is_none()
                    }),
                    click(
                        "回到技能页",
                        Anchor::Segment {
                            bar: "agent-subnav",
                            index: 1,
                        },
                    ),
                    settle_when("技能页重建后不恢复一次性只读态", |studio, _, cx| {
                        studio.current_page() == PageId::Skills
                            && readonly_seed(studio, cx).is_none()
                            && skills_page_ready(studio, cx)
                    }),
                    Step::Act {
                        describe: "移除只读目标文件",
                        action: Box::new(|_, _, _| {
                            fs::remove_file(readonly_skill_path())
                                .expect("移除只读目标文件");
                        }),
                    },
                    click("后退到集成总览", id("nav-back")),
                    click("后退到缺失只读目标", id("nav-back")),
                    settle_when("缺失目标显示既有错误锚", |studio, window, cx| {
                        studio.current_page() == PageId::Skills
                            && readonly_seed(studio, cx).is_some()
                            && window
                                .try_find("skill-source-error")
                                .is_some_and(|element| element.visible())
                            && window.try_find("skill-ro-body").is_none()
                    }),
                ])
                .collect()
            }),
        ],
    )
}
