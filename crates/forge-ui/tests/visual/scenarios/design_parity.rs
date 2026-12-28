//! 终版原型逐页对照（studio-keyboard-ergonomics Goal 5）：默认窗 1280×840，
//! 真实入口到达每个一级导航页面，钉住壳层分区（图标栏 48、左树 224、面包屑、状态栏、
//! 顶栏 ⌘K）与页面根，亮 / 暗双主题出图。数据态场景（路线图 / 里程碑 / 规格详情）
//! 依赖库内已有 Roadmap 与 Spec，标记 ignored，只在预置库上经 FORGE_VISUAL_ONLY 点名执行。

use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::common::crumbs::crumbs;
use forge_ui::common::wire::TREE_RAIL_WIDTH;
use forge_ui::pages::PageId;
use forge_ui::shell::{SIDEBAR_COLLAPSED_WIDTH, crumb_nodes};
use gpui_kit::InputEvent as _;
use gpui_kit::component::theme::Theme;
use gpui_kit::component::{ActiveTheme as _, ThemeMode};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{App, ElementId, Pixels, Size, Window, px};

use super::support::{click, settle_projects_loaded};
use crate::harness::{Expect, Scenario, Step, id, settle_when};

const PARITY_SIZE: Size<Pixels> = Size {
    width: px(1280.),
    height: px(840.),
};

const PARITY_PROJECT_KEY: &str = "parity-project";

struct SeedClock;
impl Clock for SeedClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

/// 夹具项目行 + 一份规格：让隔离空库上的项目域页面有可点入口（幂等）。
fn seed_parity_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(
        &home,
        PARITY_PROJECT_KEY,
        PARITY_PROJECT_KEY,
        "原型对照项目",
    );
    let conn = forge_compose::open_forge_db(&home, &SeedClock).expect("走查临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    if specs
        .find_spec(PARITY_PROJECT_KEY, "parity-spec")
        .expect("查走查 spec 失败")
        .is_some()
    {
        return;
    }
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PARITY_PROJECT_KEY.to_owned(),
                slug: "parity-spec".to_owned(),
                title: "原型对照规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "对照".to_owned(),
                    brief: None,
                    acs: vec!["原型对照 AC".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &FsDocWriter {
                project_root: home.join("parity-project"),
            },
            Utc::now(),
        )
        .expect("预置走查 spec 失败");
}

fn park_pointer() -> Step {
    Step::Act {
        describe: "指针停靠窗口角（清遗留悬浮）",
        action: Box::new(|_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: gpui_kit::point(px(2.), px(2.)),
                    modifiers: gpui_kit::Modifiers::default(),
                    pressed_button: None,
                }
                .to_platform_input(),
                cx,
            );
        }),
    }
}

fn reload_tree() -> Step {
    Step::Act {
        describe: "壳层左树重读（种子后重读）",
        action: Box::new(|studio, _, cx| studio.update(cx, Studio::reload_tree)),
    }
}

/// 预置库里的真实项目（forge-studio 自身）：含 Roadmap / 里程碑 / 规格，供数据态场景经项目弹层切换到达。
const REAL_PROJECT_KEY: &str = "-Users-fanhuifeng.1-projects-github-fhf-forge-studio@a7774c84";

fn open_project_domain() -> Vec<Step> {
    let mut steps = vec![
        Step::Act {
            describe: "预置夹具项目与规格（幂等）",
            action: Box::new(|_, _, _| seed_parity_fixture()),
        },
        settle_projects_loaded(),
        click("侧栏项目管理入口", id("nav-btn-project")),
        settle_when("落概览页", |studio, _, _| {
            studio.current_page() == PageId::Overview
        }),
    ];
    steps.extend(switch_to_real_project_if_present(PageId::Overview));
    steps.push(reload_tree());
    steps.push(settle_when("左树概览行在场", |_, window, _| {
        window.try_find(ElementId::from("tree-overview")).is_some()
    }));
    steps
}

/// 壳层分区：图标栏 48、顶栏 ⌘K / 后退、状态栏、视口 1280×840；项目域左树 224。
fn expect_chrome(tree_rail: bool) -> Expect {
    Box::new(move |studio: &Studio, window: &Window, _: &App| {
        assert_eq!(
            window.viewport_size(),
            PARITY_SIZE,
            "默认窗 1280×840（ui-design §8 #23）"
        );
        assert!(studio.nav_collapsed(), "默认窗侧栏收为图标栏");
        assert_eq!(
            studio.sidebar_width(),
            SIDEBAR_COLLAPSED_WIDTH,
            "图标栏 48px"
        );
        for chrome in [
            "topbar",
            "crumbs",
            "statusbar",
            "palette-trigger",
            "nav-back",
            "nav-btn-project",
            "nav-btn-10",
            "nav-rail-settings",
        ] {
            assert!(
                window.find(ElementId::from(chrome)).visible(),
                "壳层 {chrome} 应可见"
            );
        }
        if tree_rail {
            let rail = window.find(ElementId::from("tree-rail"));
            assert!(rail.visible(), "项目域左树在场");
            assert!(
                (rail.bounds().size.width - px(TREE_RAIL_WIDTH)).abs() < px(1.),
                "左树宽应为 {TREE_RAIL_WIDTH}：{:?}",
                rail.bounds().size.width
            );
        }
    })
}

/// 面包屑首末级（Agent 域 `Agent › {分段}`，项目域首项「项目」，设置页仅页名）。
fn expect_crumbs(first: &'static str, last: Option<&'static str>) -> Expect {
    Box::new(move |studio: &Studio, _: &Window, _: &App| {
        let items = crumbs(&crumb_nodes(
            studio.nav_stack(),
            studio.current_page(),
            |id: &str| studio.milestone_crumb_labels().get(id).cloned(),
        ));
        let labels: Vec<String> = items.iter().map(|c| c.label.clone()).collect();
        assert_eq!(
            labels.first().map(String::as_str),
            Some(first),
            "{labels:?}"
        );
        if let Some(last) = last {
            assert_eq!(labels.last().map(String::as_str), Some(last), "{labels:?}");
        }
        assert!(
            items.last().is_some_and(|c| !c.clickable),
            "末级面包屑不可点"
        );
    })
}

/// 页面根在场、落在视口内且位于左树之右。
fn expect_page_root(root: &'static str) -> Expect {
    expect_page_root_after(root, true)
}

/// 纵向可滚动的页面根：只钉横向落位（左缘在左树之右、右缘不超视口），不钉高度。
fn expect_page_root_scrollable(root: &'static str) -> Expect {
    Box::new(move |_: &Studio, window: &Window, _: &App| {
        let bounds = window.find(ElementId::from(root)).bounds();
        let viewport = window.viewport_size();
        assert!(bounds.size.width > px(200.), "{root} 宽度 {bounds:?}");
        assert!(
            bounds.origin.x >= px(SIDEBAR_COLLAPSED_WIDTH + TREE_RAIL_WIDTH - 1.),
            "{root} 应在左树之右：x={:?}",
            bounds.origin.x
        );
        assert!(
            bounds.origin.x + bounds.size.width <= viewport.width + px(1.),
            "{root} 右缘超出视口：{bounds:?}"
        );
    })
}

fn expect_page_root_after(root: &'static str, after_tree: bool) -> Expect {
    expect_region(root, after_tree, px(200.), px(100.))
}

fn expect_region(root: &'static str, after_tree: bool, min_w: Pixels, min_h: Pixels) -> Expect {
    Box::new(move |_: &Studio, window: &Window, _: &App| {
        let bounds = window.find(ElementId::from(root)).bounds();
        assert!(
            bounds.size.width > min_w && bounds.size.height > min_h,
            "{root} 尺寸 {bounds:?}"
        );
        crate::harness::assert_bounds_within_viewport(root, bounds, window.viewport_size());
        let left = if after_tree {
            SIDEBAR_COLLAPSED_WIDTH + TREE_RAIL_WIDTH
        } else {
            SIDEBAR_COLLAPSED_WIDTH
        };
        assert!(
            bounds.origin.x >= px(left - 1.),
            "{root} 应在其左分区之右（≥{left}）：x={:?}",
            bounds.origin.x
        );
    })
}

fn right_drawer_present(present: bool) -> Expect {
    Box::new(move |_: &Studio, window: &Window, _: &App| {
        let inspector = window.try_find(ElementId::from("ov-inspector"));
        assert_eq!(
            inspector.is_some_and(|el| el.visible()),
            present,
            "右栏信息栏{}",
            if present { "在场" } else { "不在场" }
        );
    })
}

/// 暗主题出图后切回 Studio Light：`Theme::change` 回亮色会装载注册表默认亮色，须重放应用主题。
fn dark_snapshots(light: &'static str, dark: &'static str) -> Vec<Step> {
    vec![
        park_pointer(),
        Step::Snapshot(light),
        Step::Act {
            describe: "切暗主题",
            action: Box::new(|_, _, cx| Theme::change(ThemeMode::Dark, None, cx)),
        },
        settle_when("暗主题生效", |_, _, cx| cx.theme().mode.is_dark()),
        park_pointer(),
        Step::Snapshot(dark),
        Step::Act {
            describe: "切回 Studio Light",
            action: Box::new(|_, _, cx| {
                Theme::change(ThemeMode::Light, None, cx);
                forge_ui::apply_studio_theme(cx);
            }),
        },
        settle_when("亮主题恢复", |_, _, cx| !cx.theme().mode.is_dark()),
    ]
}

fn parity(name: &'static str, steps: Vec<Step>) -> Scenario {
    Scenario {
        name,
        size: PARITY_SIZE,
        steps,
        ignored: false,
    }
}

fn parity_data(name: &'static str, steps: Vec<Step>) -> Scenario {
    Scenario {
        name,
        size: PARITY_SIZE,
        steps,
        ignored: true,
    }
}

fn open_overview() -> Vec<Step> {
    open_project_domain()
}

fn open_ledger() -> Vec<Step> {
    let mut steps = open_overview();
    steps.push(click("左树「Bug 台账」行", id("tree-ledger")));
    steps.push(settle_when("切至台账页", |studio, _, _| {
        studio.current_page() == PageId::Ledger
    }));
    steps.push(settle_when("台账页根在场", |_, window, _| {
        window.try_find(ElementId::from("ledger-page")).is_some()
    }));
    steps
}

fn overview_scenario() -> Scenario {
    let mut steps = open_overview();
    steps.push(settle_stable("overview-canvas"));
    steps.push(Step::ExpectState(expect_chrome(true)));
    // 实测面包屑仅「项目」一级（ui-design §2.3 写 `项目 › 概览`），差异登记走查清单。
    steps.push(Step::ExpectState(expect_crumbs("项目", None)));
    steps.push(Step::ExpectState(expect_page_root("overview-canvas")));
    steps.push(Step::ExpectState(right_drawer_present(true)));
    steps.extend(dark_snapshots("light", "dark"));
    parity("parity-overview", steps)
}

fn ledger_scenario() -> Scenario {
    let mut steps = open_ledger();
    steps.push(settle_stable("ledger-page"));
    steps.push(Step::ExpectState(expect_chrome(true)));
    steps.push(Step::ExpectState(expect_crumbs("项目", Some("Bug 台账"))));
    steps.push(Step::ExpectState(expect_page_root_scrollable(
        "ledger-main",
    )));
    steps.push(Step::ExpectState(right_drawer_present(false)));
    steps.extend(dark_snapshots("light", "dark"));
    parity("parity-ledger", steps)
}

/// 首个可见左树行（id 前缀匹配）：预置库上 slug / 里程碑 id 未知，按前缀取真实入口。
fn first_row_with_prefix(window: &Window, prefix: &str) -> Option<ElementId> {
    window
        .elements()
        .into_iter()
        .find(|element| {
            element.visible()
                && element
                    .path()
                    .last()
                    .is_some_and(|id| id.to_string().starts_with(prefix))
        })
        .and_then(|element| element.path().last().cloned())
}

fn click_first_row(prefix: &'static str, describe: &'static str) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            let row = first_row_with_prefix(window, prefix)
                .unwrap_or_else(|| panic!("{describe}：无 {prefix}* 行"));
            window.click(row, cx);
        }),
    }
}

/// 预置库里有真实项目时经顶栏项目弹层切过去（真实点击），让页面呈数据态；
/// 隔离空库无此项目则停在夹具项目。切换后停留在 `stay` 页（§2.3：Agent 域切项目不踢回概览）。
fn switch_to_real_project_if_present(stay: PageId) -> Vec<Step> {
    let row: &'static str = Box::leak(format!("proj-row-{REAL_PROJECT_KEY}").into_boxed_str());
    vec![
        Step::Act {
            describe: "经项目弹层切到真实项目（存在时）",
            action: Box::new(move |studio, window, cx| {
                if !studio
                    .read(cx)
                    .projects()
                    .iter()
                    .any(|p| p.key == REAL_PROJECT_KEY)
                {
                    return;
                }
                window.click(ElementId::from("proj-switch"), cx);
                crate::harness::frame(window, cx);
                window.click(ElementId::from(row), cx);
            }),
        },
        settle_when(
            "真实项目选中（库内无此项目则不停等）",
            |studio, _, _| {
                let has_real = studio.projects().iter().any(|p| p.key == REAL_PROJECT_KEY);
                !has_real || studio.project_key() == Some(REAL_PROJECT_KEY)
            },
        ),
        settle_when("切项目后停留在当前页", move |studio, _, _| {
            studio.current_page() == stay
        }),
    ]
}

fn settle_page(page: PageId) -> Step {
    settle_when("切页收敛", move |studio, _, _| {
        studio.current_page() == page
    })
}

fn roadmap_scenario() -> Scenario {
    let mut steps = open_overview();
    steps.push(settle_when("左树 Roadmap 行在场", |_, window, _| {
        first_row_with_prefix(window, "tree-rm-").is_some()
    }));
    steps.push(click_first_row("tree-rm-", "左树 Roadmap 行（真实入口）"));
    steps.push(settle_page(PageId::RoadmapXray));
    steps.push(settle_when(
        "透视四列头在场且节点数收敛（连续两次不变）",
        |_, window, _| {
            if window.try_find(ElementId::from("xr-col-head-3")).is_none() {
                XR_NODE_SEEN.with(|seen| seen.set(None));
                return false;
            }
            let count = window
                .elements()
                .into_iter()
                .filter(|element| {
                    element.visible()
                        && element
                            .path()
                            .last()
                            .is_some_and(|id| id.to_string().starts_with("xr-node-"))
                })
                .count();
            let previous = XR_NODE_SEEN.with(|seen| seen.replace(Some(count)));
            previous == Some(count) && count >= 2
        },
    ));
    steps.push(Step::ExpectState(expect_chrome(true)));
    steps.push(Step::ExpectState(expect_crumbs("项目", None)));
    steps.push(Step::ExpectState(expect_page_root("xray-canvas")));
    steps.extend(dark_snapshots("light", "dark"));
    parity_data("parity-roadmap", steps)
}

fn milestone_scenario() -> Scenario {
    let mut steps = open_overview();
    steps.push(settle_when("左树 Roadmap 行在场", |_, window, _| {
        first_row_with_prefix(window, "tree-rm-").is_some()
    }));
    steps.push(click_first_row(
        "tree-caret-rm-",
        "Roadmap caret（展开里程碑子树）",
    ));
    steps.push(settle_when("左树里程碑行入场", |_, window, _| {
        first_milestone_row(window).is_some()
    }));
    steps.push(Step::Act {
        describe: "左树里程碑行（真实入口）",
        action: Box::new(move |_, window, cx| {
            let row = first_milestone_row(window).expect("里程碑行应在场");
            window.click(row, cx);
        }),
    });
    steps.push(settle_when("里程碑页头在场", |_, window, _| {
        window.try_find(ElementId::from("ms-title")).is_some()
    }));
    steps.push(settle_stable("ms-title"));
    steps.push(Step::ExpectState(expect_chrome(true)));
    steps.push(Step::ExpectState(expect_crumbs("项目", None)));
    steps.extend(dark_snapshots("light", "dark"));
    parity_data("parity-milestone", steps)
}

fn first_milestone_row(window: &Window) -> Option<ElementId> {
    first_row_with_prefix(window, "tree-ms-")
}

fn spec_scenario() -> Scenario {
    let mut steps = open_overview();
    steps.push(settle_when("左树规格行在场", |_, window, _| {
        first_row_with_prefix(window, "tree-spec-").is_some()
    }));
    steps.push(click_first_row("tree-spec-", "左树规格行（真实入口）"));
    steps.push(settle_page(PageId::SpecDetail));
    steps.push(settle_stable("sd-card"));
    steps.push(Step::ExpectState(expect_chrome(true)));
    steps.push(Step::ExpectState(expect_crumbs("项目", None)));
    steps.push(Step::ExpectState(expect_page_root("sd-card")));
    steps.extend(dark_snapshots("light", "dark"));
    parity_data("parity-spec", steps)
}

fn agent_scenario(page: PageId, segment: &'static str, name: &'static str) -> Scenario {
    let mut steps = vec![settle_projects_loaded()];
    steps.push(click("图标栏 Agent 入口", id("nav-btn-10")));
    steps.push(settle_page(PageId::Integration));
    if page != PageId::Integration {
        steps.push(click(
            "Agent 顶部分段",
            crate::harness::segment("agent-subnav", segment_index(page)),
        ));
        steps.push(settle_page(page));
    }
    steps.extend(switch_to_real_project_if_present(page));
    steps.push(settle_when("分段栏在场", |_, window, _| {
        window
            .try_find(ElementId::from("agent-subnav-bar"))
            .is_some_and(|el| el.visible())
    }));
    steps.push(settle_stable("agent-subnav-bar"));
    steps.push(Step::ExpectState(expect_chrome(false)));
    steps.push(Step::ExpectState(expect_crumbs("Agent", Some(segment))));
    steps.push(Step::ExpectState(expect_region(
        "agent-subnav-bar",
        false,
        px(200.),
        px(24.),
    )));
    steps.push(settle_when(
        "分段页面装配就绪（读页面状态）",
        move |studio, _, cx| super::support::capability_page_ready(studio, page, cx),
    ));
    steps.extend(dark_snapshots("light", "dark"));
    parity(name, steps)
}

fn segment_index(page: PageId) -> usize {
    match page {
        PageId::Skills => 1,
        PageId::Experts => 2,
        PageId::Mcp => 3,
        _ => 4,
    }
}

fn settings_scenario() -> Scenario {
    let mut steps = vec![settle_projects_loaded()];
    steps.push(click("图标栏设置入口", id("nav-rail-settings")));
    steps.push(settle_page(PageId::Settings));
    steps.push(settle_when("设置页根在场", |_, window, _| {
        window
            .try_find(ElementId::from("settings-page"))
            .is_some_and(|el| el.visible())
    }));
    steps.push(settle_stable("settings-page"));
    steps.push(Step::ExpectState(expect_chrome(false)));
    steps.push(Step::ExpectState(expect_crumbs("设置", Some("设置"))));
    steps.push(Step::ExpectState(expect_page_root_after(
        "settings-page",
        false,
    )));
    steps.extend(dark_snapshots("light", "dark"));
    parity("parity-settings", steps)
}

fn command_palette_scenario() -> Scenario {
    let mut steps = open_overview();
    steps.push(park_pointer());
    steps.push(click("顶栏 ⌘K 键帽", id("palette-trigger")));
    steps.push(settle_when("命令面板在场", |studio, window, _| {
        studio.palette_open() && window.try_find(ElementId::from("command")).is_some()
    }));
    steps.push(Step::ExpectState(expect_chrome(true)));
    steps.push(Step::ExpectState(Box::new(
        |studio: &Studio, window: &Window, _: &App| {
            let panel = window.find(ElementId::from("command")).bounds();
            crate::harness::assert_bounds_within_viewport("command", panel, window.viewport_size());
            assert!(
                panel.size.width <= px(960.)
                    && panel.size.width <= window.viewport_size().width * 0.9 + px(1.),
                "弹窗宽上限 min(960px, 90vw)（§8 #14）：{:?}",
                panel.size.width
            );
            assert_eq!(studio.current_page(), PageId::Overview, "打开面板不切页");
        },
    )));
    steps.push(Step::Snapshot("light"));
    steps.push(Step::Act {
        describe: "切暗主题",
        action: Box::new(|_, _, cx| Theme::change(ThemeMode::Dark, None, cx)),
    });
    steps.push(settle_when("暗主题生效", |_, _, cx| {
        cx.theme().mode.is_dark()
    }));
    steps.push(Step::Snapshot("dark"));
    steps.push(Step::Act {
        describe: "切回 Studio Light",
        action: Box::new(|_, _, cx| {
            Theme::change(ThemeMode::Light, None, cx);
            forge_ui::apply_studio_theme(cx);
        }),
    });
    steps.push(settle_when("亮主题恢复", |_, _, cx| {
        !cx.theme().mode.is_dark()
    }));
    parity("parity-command-palette", steps)
}

thread_local! {
    static XR_NODE_SEEN: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

fn settle_stable(element: &'static str) -> Step {
    crate::harness::settle_stable("页面根 bounds 收敛", element)
}

fn project_overflow_scenario() -> Scenario {
    parity_data(
        "parity-project-overflow",
        vec![
            Step::Act {
                describe: "预置 32 个登记项目",
                action: Box::new(|_, _, _| {
                    let home = catalog::forge_home();
                    for index in 0..32 {
                        let key = format!("parity-overflow-{index:02}");
                        crate::project_seed::seed_project_row(
                            &home,
                            &key,
                            &key,
                            &format!("走查项目 {index:02}"),
                        );
                    }
                }),
            },
            super::support::reload_studio(),
            settle_when("32 个项目已装载", |studio, _, _| {
                studio
                    .projects()
                    .iter()
                    .filter(|p| p.key.starts_with("parity-overflow-"))
                    .count()
                    == 32
            }),
            Step::ExpectState(super::support::expect_viewport(PARITY_SIZE)),
            click("打开项目切换弹层", id("proj-switch")),
            settle_stable("proj-pop-content"),
            Step::Snapshot("overflow"),
            Step::ExpectState(Box::new(|_, window, _| {
                let bounds = window.find(ElementId::from("proj-pop-content")).bounds();
                crate::harness::assert_bounds_within_viewport(
                    "多项目弹层",
                    bounds,
                    window.viewport_size(),
                );
            })),
        ],
    )
}

fn active_list_scroll_scenario(page: PageId, list: &'static str, name: &'static str) -> Scenario {
    let mut steps = vec![Step::Act {
        describe: "预置足以溢出列表的 32 个条目",
        action: Box::new(move |_, _, _| {
            let home = catalog::forge_home();
            for index in 0..32 {
                let name = format!("parity-scroll-{index:02}");
                let source = format!("---\nname: {name}\ndescription: 滚动走查\n---\n\n正文");
                match page {
                    PageId::Skills => {
                        forge_agents::capabilities::save_skill(
                            &home,
                            &name,
                            &std::collections::BTreeMap::from([(
                                std::path::PathBuf::from("SKILL.md"),
                                source.into_bytes(),
                            )]),
                        )
                        .expect("预置技能");
                    }
                    PageId::Experts => {
                        forge_agents::capabilities::save_expert(&home, &name, &source)
                            .expect("预置专家");
                    }
                    _ => unreachable!(),
                }
            }
        }),
    }];
    steps.extend(super::support::click_sidebar(page));
    steps.extend([
        Step::ExpectState(super::support::expect_viewport(PARITY_SIZE)),
        settle_stable(list),
        Step::ExpectState(Box::new(move |_, window, _| {
            let bounds = window.find(ElementId::from(list)).bounds();
            crate::harness::assert_bounds_within_viewport(list, bounds, window.viewport_size());
        })),
        Step::Snapshot("before-scroll"),
        Step::Act {
            describe: "滚动列表并立即捕获活动态",
            action: Box::new(move |_, window, cx| {
                let card = ElementId::from("entry-card-0");
                let before = window.find(card.clone()).bounds();
                crate::harness::scroll(window, &id(list), gpui_kit::point(px(0.), px(-240.)), cx);
                crate::harness::frame(window, cx);
                let after = window.try_find(card).map(|el| el.bounds());
                assert_ne!(after, Some(before), "列表滚动后首行位置应变化");
                let bounds = window.find(ElementId::from(list)).bounds();
                crate::harness::dispatch(
                    window,
                    gpui_kit::MouseMoveEvent {
                        position: gpui_kit::point(bounds.right() - px(2.), bounds.top() + px(80.)),
                        modifiers: gpui_kit::Modifiers::default(),
                        pressed_button: None,
                    },
                    cx,
                );
            }),
        },
        Step::Snapshot("active-scroll"),
    ]);
    parity_data(name, steps)
}

fn custom_detail_scenario(page: PageId, name: &'static str) -> Scenario {
    let (search, toggle, edit, delete) = match page {
        PageId::Skills => (
            "skills-search-input",
            "skill-toggle-paritycustom",
            "skill-edit-paritycustom",
            "skill-delete-paritycustom",
        ),
        PageId::Experts => (
            "experts-search-input",
            "expert-toggle-paritycustom",
            "expert-edit-paritycustom",
            "expert-delete-paritycustom",
        ),
        _ => unreachable!(),
    };
    let mut steps = vec![Step::Act {
        describe: "预置自定义条目",
        action: Box::new(move |_, _, _| {
            let home = catalog::forge_home();
            let source = "---\nname: paritycustom\ndescription: 原型对照\n---\n\n自定义正文";
            match page {
                PageId::Skills => {
                    forge_agents::capabilities::save_skill(
                        &home,
                        "paritycustom",
                        &std::collections::BTreeMap::from([(
                            std::path::PathBuf::from("SKILL.md"),
                            source.as_bytes().to_vec(),
                        )]),
                    )
                    .expect("预置技能");
                }
                PageId::Experts => {
                    forge_agents::capabilities::save_expert(&home, "paritycustom", source)
                        .expect("预置专家");
                }
                _ => unreachable!(),
            }
        }),
    }];
    steps.extend(super::support::click_sidebar(page));
    steps.extend([
        click("搜索自定义条目", id(search)),
        Step::Keystrokes {
            text: "paritycustom",
        },
        settle_stable(toggle),
        click("选择自定义条目", id("entry-card-0")),
        settle_stable(edit),
        Step::ExpectState(Box::new(move |_, window, _| {
            for name in [toggle, edit, delete] {
                assert!(
                    window.find(ElementId::from(name)).visible(),
                    "{name} 应可见"
                );
            }
        })),
    ]);
    steps.extend(dark_snapshots("light", "dark"));
    parity_data(name, steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        overview_scenario(),
        ledger_scenario(),
        roadmap_scenario(),
        milestone_scenario(),
        spec_scenario(),
        agent_scenario(PageId::Integration, "集成总览", "parity-agent-integration"),
        agent_scenario(PageId::Skills, "技能", "parity-agent-skills"),
        agent_scenario(PageId::Experts, "专家", "parity-agent-experts"),
        agent_scenario(PageId::Mcp, "MCP", "parity-agent-mcp"),
        agent_scenario(PageId::Hooks, "Hooks", "parity-agent-hooks"),
        settings_scenario(),
        command_palette_scenario(),
        project_overflow_scenario(),
        custom_detail_scenario(PageId::Skills, "parity-custom-skill"),
        custom_detail_scenario(PageId::Experts, "parity-custom-expert"),
        active_list_scroll_scenario(PageId::Skills, "skill-list", "parity-skill-scroll-active"),
        active_list_scroll_scenario(
            PageId::Experts,
            "expert-list",
            "parity-expert-scroll-active",
        ),
    ]
}
