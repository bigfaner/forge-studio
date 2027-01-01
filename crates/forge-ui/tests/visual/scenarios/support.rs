//! 走查场景共享辅助：仅收被两个及以上场景模块引用的步骤、状态访问与常量。

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Utc;
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::diagrams::theme::DiagramTheme;
use forge_ui::experts_page::ExpertsPage;
use forge_ui::hooks_page::HooksPage;
use forge_ui::integration_page::{IntegrationPage, RunAction};
use forge_ui::mcp_page::McpPage;
use forge_ui::pages::PageId;
use forge_ui::skills_page::SkillsPage;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};

use gpui_kit::{
    App, ElementId, InputEvent as _, Modifiers, MouseMoveEvent, Pixels, ScrollDelta, ScrollEvent,
    SharedString, Size, Window, point, px,
};

use crate::harness::{
    Anchor, Expect, MIN_NON_CANVAS_RATIO, Scenario, Step, click as click_at, element_pixel_rect,
    hex_rgb, id, non_canvas_ratio, sample_when, settle_when,
};
pub(super) fn select_skill(name: &'static str) -> Step {
    Step::Act {
        describe: "选择技能",
        action: Box::new(move |studio, _, cx| {
            let view = studio
                .read(cx)
                .page_view(PageId::Skills)
                .expect("技能页视图缺失");
            let page = view.downcast::<SkillsPage>().expect("技能页视图类型不符");
            page.update(cx, |page, cx| page.select(name, cx));
        }),
    }
}

pub(super) const STUDIO_SIZE: Size<Pixels> = Size {
    width: px(1180.),
    height: px(820.),
};

/// 提交详情弹窗走查项目行：单一 project_key 行（清空后重插），forge_dir 与
/// worktree_dir 指向场景临时仓——提交读取按行解析工作区根与台账 worktree 列。
pub(super) fn seed_commit_dialog_project(forge_root: &Path, forge_dir: &Path, worktree_dir: &Path) {
    crate::project_seed::replace_default_project_row(
        forge_root,
        "p-commit-dialog",
        "提交详情弹窗走查项目",
        forge_dir,
        worktree_dir,
    );
}

pub(super) fn page_of(studio: &Studio, page: PageId) -> gpui_kit::AnyView {
    studio
        .page_view(page)
        .unwrap_or_else(|| panic!("页面 {page:?} 尚未创建"))
}

pub(super) fn skills_state<'a>(
    studio: &'a Studio,
    cx: &'a App,
) -> &'a forge_ui::skills_page::SkillsState {
    let view = page_of(studio, PageId::Skills)
        .downcast::<SkillsPage>()
        .unwrap_or_else(|_| panic!("技能页视图类型不符"));
    view.read(cx).state()
}

pub(super) fn experts_state<'a>(
    studio: &'a Studio,
    cx: &'a App,
) -> &'a forge_ui::experts_page::ExpertsState {
    let view = page_of(studio, PageId::Experts)
        .downcast::<ExpertsPage>()
        .unwrap_or_else(|_| panic!("专家页视图类型不符"));
    view.read(cx).state()
}

pub(super) fn integration_state<'a>(
    studio: &'a Studio,
    cx: &'a App,
) -> &'a forge_ui::integration_page::IntegrationState {
    let view = page_of(studio, PageId::Integration)
        .downcast::<IntegrationPage>()
        .unwrap_or_else(|_| panic!("集成页视图类型不符"));
    view.read(cx).state()
}

pub(super) fn integration_ready() -> Step {
    settle_when("集成表扫描完成", |studio, window, cx| {
        !integration_state(studio, cx).busy
            && window
                .try_find(ElementId::from("integration-table-loading"))
                .is_none()
            && (integration_entry_visible(window)
                || window
                    .try_find(ElementId::from("integration-table-empty"))
                    .is_some_and(|element| element.visible()))
    })
}

fn integration_entry_visible(window: &Window) -> bool {
    window.elements().iter().any(|element| {
        element.visible()
            && element.path().last().is_some_and(|id| match id {
                ElementId::Name(name) => {
                    let name = name.as_ref();
                    name.starts_with("integration-row-") && name.ends_with("-entry")
                }
                _ => false,
            })
    })
}

// ===== 集成表观测面（integration_builtin / integration_pi_opencode_rows 共用）=====

pub(super) const FILTER_BAR: &str = "integration-filter";

/// 可见文本快照：集成表行名、格文本与锚文本都从这里按路径 id 取。
pub(super) fn texts(window: &Window) -> Vec<gpui_kit::base::test_support::TextSnapshot> {
    gpui_kit::base::test_support::texts(window)
        .into_iter()
        .filter(gpui_kit::base::test_support::TextSnapshot::visible)
        .collect()
}

/// 以元素 id 末段为键取可见文本（如 `integration-builtin-group-header`）。
pub(super) fn observed(window: &Window, key: &str) -> Option<String> {
    texts(window)
        .into_iter()
        .find(|text| text.path().last().is_some_and(|id| id.to_string() == key))
        .map(|text| text.text().to_owned())
}

/// 视口内已渲染的行名（`integration-row-<ix>-entry` 文本 `|` 之前的一段）。
pub(super) fn rendered_entry_names(window: &Window) -> Vec<String> {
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

/// 按行名反查表内行号。
pub(super) fn rendered_row_ix(window: &Window, row_name: &str) -> Option<usize> {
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

pub(super) fn is_filter_tab(
    element: &gpui_kit::base::test_support::ElementSnapshot,
    index: usize,
) -> bool {
    element.path().iter().any(|id| id.to_string() == FILTER_BAR)
        && element
            .path()
            .iter()
            .any(|id| matches!(id, ElementId::Integer(n) if *n == index as u64))
}

pub(super) fn filter_tab_present(window: &Window, index: usize) -> bool {
    window
        .elements()
        .iter()
        .any(|element| is_filter_tab(element, index))
}

pub(super) fn filter_tab_text(window: &Window, index: usize) -> Option<String> {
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

/// 集成页 Agent 选择器：真实打开弹层并点击目标行，选中收敛后再等扫描完成。
pub(super) fn pick_agent(name: &'static str) -> Vec<Step> {
    let ix = catalog::agent_picker_options()
        .iter()
        .position(|opt| opt.display_name == name)
        .unwrap_or_else(|| panic!("Agent 选择器应含 {name}"));
    vec![
        integration_ready(),
        click("打开 Agent 选择器", id("integration-agent-picker")),
        settle_when("目标 Agent 可见", move |_, window, _| {
            select_row_visible(window, 0, ix)
        }),
        click("选择 Agent", Anchor::By(select_row(0, ix))),
        settle_when("Agent 选中收敛", move |studio, window, cx| {
            integration_state(studio, cx).selected_agent.as_deref() == Some(name)
                && !select_row_visible(window, 0, ix)
        }),
        integration_ready(),
    ]
}

pub(super) fn expert_catalog_source(name: &str) -> &'static str {
    forge_agents::EXPERTS
        .iter()
        .find(|(expert, _)| *expert == name)
        .expect("专家正本缺失")
        .1
}

pub(super) fn skill_catalog_source(name: &str) -> &'static str {
    forge_agents::SKILLS
        .iter()
        .find(|(skill, _)| *skill == name)
        .expect("技能正本缺失")
        .1
}

pub(super) fn markdown_body(source: &'static str) -> &'static str {
    let rest = source.strip_prefix("---\n").expect("正本缺 frontmatter");
    let closing = rest.find("\n---").expect("frontmatter 未闭合");
    let after = &rest[closing + 1..]
        .strip_prefix("---")
        .expect("frontmatter 结尾");
    after
        .strip_prefix('\n')
        .unwrap_or(after)
        .trim_start_matches('\n')
}

const MERMAID_SAMPLE_TIMEOUT_NOTE: &str = "mermaid 块渲染收敛（含非空白画布网格采样）";

pub(super) fn expect_mermaid_block_rendered(source: &'static str) -> Step {
    let id = {
        let body = markdown_body(source);
        let offset = body.find("```mermaid").expect("正本缺 mermaid 块");
        ElementId::from(SharedString::from(format!("mermaid-block-{offset}")))
    };
    let blank_reported = Cell::new(false);
    let offscreen_reported = Cell::new(false);
    sample_when(MERMAID_SAMPLE_TIMEOUT_NOTE, move |window, cx| {
        let Some(diagram) = window
            .find_all(ElementId::from("diagram"))
            .into_iter()
            .next()
        else {
            return false;
        };
        let bounds = diagram.bounds();
        let canvas = hex_rgb(&DiagramTheme::from_app(cx).to_lib_theme().background);
        let image = window
            .render_to_image()
            .expect("网格采样 render_to_image 失败");
        let Some(rect) = element_pixel_rect(&image, window.viewport_size(), bounds) else {
            if !offscreen_reported.replace(true) {
                eprintln!(
                    "mermaid 块画布空白诊断：图 bounds {bounds:?} 与视口无有效交叠，滚动入视口后重采样"
                );
            }
            scroll_diagram_into_view(window, cx, bounds);
            return false;
        };
        let ratio = non_canvas_ratio(&image, rect, canvas);
        if ratio >= MIN_NON_CANVAS_RATIO {
            return true;
        }
        // svg 位图光栅化是异步的，bounds 在场不等于墨迹已落屏；持续空白到 settle 超时即红。
        if !blank_reported.replace(true) {
            eprintln!(
                "mermaid 块画布空白诊断：图 bounds {bounds:?} 网格采样非画布底色占比 {ratio:.4} < {MIN_NON_CANVAS_RATIO}，画布底色 {canvas:?}（{id:?}）"
            );
        }
        false
    })
}

/// 图与视口无交叠时把它滚回视口：采样只认已落屏像素，看不见的图不能算已渲染。
fn scroll_diagram_into_view(window: &mut Window, cx: &mut App, bounds: gpui_kit::Bounds<Pixels>) {
    let viewport = window.viewport_size();
    let hit = point(
        px(bounds
            .origin
            .x
            .as_f32()
            .max(60.)
            .min(viewport.width.as_f32() - 40.)),
        px(viewport.height.as_f32() * 0.6),
    );
    window.dispatch_event(
        MouseMoveEvent {
            position: hit,
            modifiers: Modifiers::default(),
            pressed_button: None,
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
    let dy = if bounds.origin.y.as_f32() > viewport.height.as_f32() {
        px(-400.)
    } else {
        px(400.)
    };
    window.dispatch_event(
        ScrollEvent {
            position: hit,
            delta: ScrollDelta::Pixels(point(px(0.), dy)),
            modifiers: Modifiers::default(),
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}

pub(super) fn agent_card_ix(display_name: &str) -> usize {
    catalog::agent_display_names()
        .iter()
        .position(|name| *name == display_name)
        .unwrap_or_else(|| panic!("Agent 列表应含 {display_name}"))
}

pub(super) fn expect_viewport(expected: Size<Pixels>) -> Expect {
    Box::new(move |_: &Studio, window: &Window, _: &App| {
        assert_eq!(window.viewport_size(), expected);
    })
}

pub(super) fn expect_dialog(open: bool) -> Expect {
    Box::new(move |studio: &Studio, _: &Window, cx: &App| {
        let pending = integration_state(studio, cx).pending;
        if open {
            assert_eq!(pending, Some(RunAction::Install));
        } else {
            assert_eq!(pending, None);
        }
    })
}

/// 壳计数基准捕获：全量批跑共享同一临时根，先取种子前基准，
/// 断言改判「基准 + 本场景增量」，不依赖批内执行顺序。
pub(super) fn reload_counts_capture(baseline: &Rc<Cell<u64>>) -> Step {
    let baseline = Rc::clone(baseline);
    Step::Act {
        describe: "壳计数重读并记录种子前基准",
        action: Box::new(move |studio, _, cx| {
            studio.update(cx, |studio, cx| {
                studio.reload_counts(cx);
                baseline.set(studio.counts().pending);
            });
        }),
    }
}

/// 壳计数基准收敛捕获：reload_counts 是后台读，同步取基准拿到陈旧值，须等聚合值稳定。
pub(super) fn settle_counts_baseline(baseline: &Rc<Cell<u64>>) -> Step {
    let baseline = Rc::clone(baseline);
    let last = std::cell::RefCell::new(None::<u64>);
    let stable = Cell::new(0u32);
    settle_when(
        "壳计数基准收敛（聚合值稳定后记录种子前基准）",
        move |studio, _, _| {
            let pending = studio.counts().pending;
            let mut seen = last.borrow_mut();
            if *seen == Some(pending) {
                stable.set(stable.get() + 1);
            } else {
                stable.set(0);
                *seen = Some(pending);
            }
            if stable.get() >= 3 {
                baseline.set(pending);
                true
            } else {
                false
            }
        },
    )
}

/// 壳计数与项目清单重读（读面 reload 入口，两者分别对应徽标与弹层行数据源）。
pub(super) fn reload_studio() -> Step {
    Step::Act {
        describe: "壳计数与项目清单重读",
        action: Box::new(|studio, _, cx| {
            studio.update(cx, |studio, cx| {
                studio.reload_counts(cx);
                studio.reload_projects(cx);
            });
        }),
    }
}

pub(super) fn open_project_popover() -> Vec<Step> {
    vec![
        click("项目切换入口", id("proj-switch")),
        settle_when("项目弹层打开", |_, window, _| {
            window
                .try_find(ElementId::from("proj-pop-content"))
                .is_some_and(|snapshot| snapshot.visible())
        }),
    ]
}

pub(super) fn select_project_steps(row_id: &'static str, key: &'static str) -> Vec<Step> {
    let mut steps = open_project_popover();
    steps.push(click("切换到夹具项目", id(row_id)));
    steps.push(settle_when(
        "项目已选中且弹层关闭",
        move |studio, _, _| studio.project_key() == Some(key),
    ));
    steps
}

pub(super) fn settle_projects_loaded() -> Step {
    settle_when("项目清单收敛（非空）", |studio, _, _| {
        !studio.projects().is_empty()
    })
}

pub(super) fn expect_nav(collapsed: bool) -> Expect {
    Box::new(move |studio: &Studio, _: &Window, _: &App| {
        assert_eq!(studio.nav_collapsed(), collapsed);
    })
}

pub(super) fn expect_crumbs(labels: &[&str], clickables: &[bool]) -> Step {
    let labels: Vec<String> = labels.iter().map(|label| (*label).to_owned()).collect();
    let clickables: Vec<bool> = clickables.to_vec();
    Step::ExpectState(Box::new(move |studio, _, _| {
        let items = forge_ui::common::crumbs::crumbs(&forge_ui::shell::crumb_nodes(
            studio.nav_stack(),
            studio.current_page(),
            |id: &str| studio.milestone_crumb_labels().get(id).cloned(),
        ));
        let actual_labels: Vec<String> = items.iter().map(|crumb| crumb.label.clone()).collect();
        let actual_clickables: Vec<bool> = items.iter().map(|crumb| crumb.clickable).collect();
        assert_eq!(actual_labels, labels, "面包屑各级应在场");
        assert_eq!(actual_clickables, clickables, "末级不可点，非末级可点");
    }))
}

pub(super) fn expect_sidebar(width: f32, collapsed: bool) -> Expect {
    Box::new(move |studio: &Studio, _: &Window, _: &App| {
        assert_eq!(studio.nav_collapsed(), collapsed);
        assert_eq!(studio.sidebar_width(), width);
    })
}

pub(super) fn settle_sidebar_width(describe: &'static str) -> Step {
    let last = std::cell::RefCell::new(None);
    let stable_run = Cell::new(0u32);
    settle_when(describe, move |_, window, _| {
        let bounds = window
            .try_find(ElementId::from("toggle-nav"))
            .map(|snapshot| snapshot.bounds());
        let mut seen = last.borrow_mut();
        if bounds.is_some() && *seen == bounds {
            stable_run.set(stable_run.get() + 1);
        } else {
            stable_run.set(0);
        }
        *seen = bounds;
        stable_run.get() >= 8
    })
}

pub(super) fn scroll_content() -> Step {
    Step::Scroll {
        control: "技能源文内容区",
        at: Anchor::At(point(px(700.), px(400.))),
        delta: point(px(0.), px(-240.)),
    }
}

pub(super) fn scroll_list(list_id: &'static str) -> Step {
    Step::Scroll {
        control: "左侧条目列表",
        at: Anchor::By(ElementId::from(list_id)),
        delta: point(px(0.), px(1000.)),
    }
}

pub(super) fn expect_list_bounded(list_id: &'static str, viewport_height: Pixels) -> Step {
    Step::Act {
        describe: "列表容器高度被视口约束（溢出可滚动）",
        action: Box::new(move |_, window, _| {
            let bounds = window.find(ElementId::from(list_id)).bounds();
            assert!(
                bounds.origin.y + bounds.size.height <= viewport_height
                    && bounds.size.height < px(1500.),
                "列表容器应被视口高度约束（溢出可滚动），实际 bounds {bounds:?}"
            );
        }),
    }
}

pub(super) fn scenario(name: &'static str, steps: Vec<Step>) -> Scenario {
    Scenario {
        name,
        size: STUDIO_SIZE,
        steps,
        ignored: false,
    }
}

pub(super) fn scenario_at(size: Size<Pixels>, name: &'static str, steps: Vec<Step>) -> Scenario {
    Scenario {
        name,
        size,
        steps,
        ignored: false,
    }
}

pub(super) const WALKTHROUGH_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(900.),
};

fn sidebar_order(page: PageId) -> u32 {
    forge_ui::pages::PAGES
        .iter()
        .find(|entry| entry.meta.id == page)
        .unwrap_or_else(|| panic!("页面 {page:?} 未注册"))
        .meta
        .order
}

/// 展开侧栏入口锚：行 id = NamedChild(nav-<order>, 菜单序)，
/// 菜单序 2 = Sidebar 内容第三项（项目组菜单 · 分隔 · 主导航菜单）。
pub(super) fn nav_entry(order: u32) -> Anchor {
    Anchor::By(ElementId::NamedChild(
        std::sync::Arc::new(ElementId::from(SharedString::from(format!("nav-{order}")))),
        "2".into(),
    ))
}

/// 能力四页（技能/专家/Hook/MCP）装配是否就绪：读页面状态，非固定延时——数据经后台 Task 异步到达。
pub(super) fn capability_page_ready(studio: &Studio, page: PageId, cx: &App) -> bool {
    let Some(view) = studio.page_view(page) else {
        return false;
    };
    match page {
        PageId::Skills => view
            .downcast::<SkillsPage>()
            .is_ok_and(|page| page.read(cx).scan_is_ready()),
        PageId::Experts => view
            .downcast::<ExpertsPage>()
            .is_ok_and(|page| page.read(cx).scan_is_ready()),
        PageId::Hooks => view
            .downcast::<HooksPage>()
            .is_ok_and(|page| page.read(cx).load_is_ready()),
        PageId::Mcp => view
            .downcast::<McpPage>()
            .is_ok_and(|page| page.read(cx).load_is_ready()),
        _ => true,
    }
}

fn agent_segment_index(page: PageId) -> Option<usize> {
    match page {
        PageId::Integration => Some(0),
        PageId::Skills => Some(1),
        PageId::Experts => Some(2),
        PageId::Mcp => Some(3),
        PageId::Hooks => Some(4),
        _ => None,
    }
}

/// 点击展开侧栏入口并等待切页收敛（真实点击，不经 open_page 直开）。
/// Agent 域五分段先点唯一「Agent」侧栏入口落集成总览，再按需点顶部分段。
/// 能力页追加装配就绪 settle：切页到位不代表数据已到。
pub(super) fn click_sidebar(page: PageId) -> Vec<Step> {
    let mut steps = if let Some(seg_ix) = agent_segment_index(page) {
        let mut s = vec![
            Step::Act {
                describe: "Agent 侧栏入口",
                action: Box::new(|studio, window, cx| {
                    let target = if studio.read(cx).nav_collapsed() {
                        ElementId::from("nav-btn-10")
                    } else {
                        ElementId::NamedChild(
                            std::sync::Arc::new(ElementId::from("nav-10")),
                            "2".into(),
                        )
                    };
                    window.click(target, cx);
                }),
            },
            Step::Settle {
                describe: "Agent 侧栏切页收敛",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::Integration),
            },
        ];
        if seg_ix > 0 {
            s.push(click(
                "Agent 顶部分段",
                crate::harness::segment("agent-subnav", seg_ix),
            ));
            s.push(Step::Settle {
                describe: "Agent 分段切页收敛",
                until: Box::new(move |studio, _, _| studio.current_page() == page),
            });
        }
        s
    } else {
        vec![
            click("侧栏入口", nav_entry(sidebar_order(page))),
            Step::Settle {
                describe: "侧栏切页收敛",
                until: Box::new(move |studio, _, _| studio.current_page() == page),
            },
        ]
    };
    steps.push(Step::Settle {
        describe: "页面装配就绪（读页面状态）",
        until: Box::new(move |studio, _, cx| capability_page_ready(studio, page, cx)),
    });
    steps
}

/// 一组场景共用同一目标页：逐场景在首步前插入侧栏入口点击。
pub(super) fn scenarios_on(page: PageId, scenarios: Vec<Scenario>) -> Vec<Scenario> {
    scenarios
        .into_iter()
        .map(|mut scenario| {
            for (ix, step) in click_sidebar(page).into_iter().enumerate() {
                scenario.steps.insert(ix, step);
            }
            scenario
        })
        .collect()
}

pub(super) fn click(control: &'static str, at: Anchor) -> Step {
    Step::Click { control, at }
}

/// 共享键（project_key = ""）是全场景共用树读面：先执行场景的树夹具累积、独立 Spec 区
/// 全展开后挤占 roadmap 树区——播种前把非 keep 树行挪入一次性归档键。
/// 不走 DELETE：goals / docs / transitions 外键引用 spec 行且 transitions 禁删。
pub(super) fn archive_shared_spec_tree(forge_root: &Path, keep: &[&str]) {
    static ARCHIVE_SEQ: AtomicU64 = AtomicU64::new(0);
    let archive_key = format!(
        "walk-done-{}-{}",
        Utc::now().format("%Y%m%d%H%M%S%3f"),
        ARCHIVE_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    crate::project_seed::archive_shared_spec_tree(forge_root, &archive_key, keep);
}

/// 场景夹具统一懒播种：夹具一律进场景首个 Act——`scenarios::all()` 在
/// FORGE_VISUAL_ONLY 过滤前装配全部场景，构造期播种会把所有场景的数据串进同一
/// 临时库（sd/ov 夹具挤占 tree-rail 树区高度）。
/// `keep` 是本场景依赖他场景夹具、不参与归档的 spec slug（如 detail-evidence-doc
/// 复用 detail-evidence 的 EV 夹具）。
pub(super) fn fixture_act(
    describe: &'static str,
    keep: &'static [&'static str],
    build: impl Fn() + 'static,
) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, _, _| {
            let home = catalog::forge_home();
            archive_shared_spec_tree(&home, keep);
            build();
        }),
    }
}

/// 前一弹窗实例关闭动画期间仍在元素树里，同名 id 会双实例并存在：
/// 不用 try_find（歧义即 panic），`find_all` 取最后一个可见匹配。
pub(super) fn find_last(window: &Window, name: &str) -> Option<gpui_kit::Bounds<Pixels>> {
    window
        .find_all(ElementId::Name(SharedString::from(name.to_string())))
        .into_iter()
        .filter(gpui_kit::test::ElementSnapshot::visible)
        .map(|el| el.bounds())
        .next_back()
}

/// 弹窗宽度断言容差：入场动画缩放与布局取整的亚像素抖动余量。
pub(super) const DIALOG_WIDTH_TOLERANCE: f32 = 5.0;

/// 最上层弹窗 surface 实测宽须落在期望宽 ± 容差内；期望值取产品宽度档位常量，不写字面量。
/// 入场过渡期 surface 快照 `visible` 可为 false，几何在场即可判宽，故不按可见过滤。
pub(super) fn assert_surface_width(window: &Window, describe: &str, expected: f32) {
    let surface = window
        .find_all(ElementId::Name(SharedString::from("surface")))
        .into_iter()
        .map(|el| el.bounds())
        .next_back()
        .unwrap_or_else(|| panic!("{describe}：弹窗 surface 应在场"));
    let width = surface.size.width.as_f32();
    assert!(
        (width - expected).abs() <= DIALOG_WIDTH_TOLERANCE,
        "{describe}：弹窗宽应为 {expected}，实测 {width}"
    );
}

/// [`assert_surface_width`] 的步骤形态。
pub(super) fn expect_surface_width(describe: &'static str, expected: f32) -> Step {
    Step::ExpectState(Box::new(move |_, window, _| {
        assert_surface_width(window, describe, expected);
    }))
}

pub(super) fn select_agent(id: &'static str, target_ix: usize) -> Vec<Step> {
    let mut steps = vec![
        click("目标 Agent 下拉", crate::harness::id(id)),
        Step::Snapshot("agent-select-open"),
    ];
    for _ in 0..target_ix {
        steps.push(Step::Keystrokes { text: "down" });
    }
    steps.push(Step::Keystrokes { text: "enter" });
    steps
}

/// gpui-kit Select 三步驱动助手（弹出 / 键入 / 选中）。观测面用弹层行元素
/// （`list-item-{IndexPath}`）：分组标题是 gpui-kit 渲染的无 id 纯文本，不在元素树；
/// 文本快照只录重绘帧，静态页与缓存弹层读不到——行元素与标题匹配行为才是可靠观测面。
pub(super) fn select_row(section: usize, row: usize) -> ElementId {
    ElementId::from(SharedString::from(format!(
        "list-item-IndexPath(section: {section}, row: {row}, column: 0)"
    )))
}

pub(super) fn select_row_visible(window: &Window, section: usize, row: usize) -> bool {
    window
        .try_find(select_row(section, row))
        .is_some_and(|el| el.visible())
}

pub(super) fn select_open(
    trigger: &'static str,
    describe: &'static str,
    settled: impl Fn(&Window) -> bool + 'static,
) -> Vec<Step> {
    vec![
        click("Select 触发器", id(trigger)),
        settle_when(describe, move |_, window, _| settled(window)),
    ]
}

/// 弹层打开收敛：行渲染在触发器正下方且横向重叠，排除其他页面列表行的假满足。
pub(super) fn popup_rows_below_trigger(trigger_id: &'static str) -> impl Fn(&Window) -> bool {
    move |window: &Window| {
        let Some(trigger) = window.try_find(ElementId::from(trigger_id)) else {
            return false;
        };
        let bounds = trigger.bounds();
        let (top, left, right) = (bounds.bottom(), bounds.left(), bounds.right());
        gpui_kit::base::test_support::snapshots(window)
            .into_iter()
            .any(|snapshot| {
                snapshot.visible()
                    && snapshot
                        .role()
                        .is_some_and(|role| format!("{role:?}") == "ListItem")
                    && {
                        let row = snapshot.bounds();
                        row.top() >= top - px(8.)
                            && row.top() <= top + px(64.)
                            && row.right() > left
                            && row.left() < right
                    }
            })
    }
}

pub(super) fn select_pick_other(
    exclude: impl Fn(&str) -> bool + 'static,
    describe: &'static str,
    settled: impl Fn(&Studio, &App) -> bool + 'static,
) -> (Vec<Step>, Rc<std::cell::RefCell<Option<String>>>) {
    let picked_label = Rc::new(std::cell::RefCell::new(None::<String>));
    let captured = Rc::clone(&picked_label);
    let steps = vec![
        Step::Act {
            describe: "在弹层渲染行中锚定非当前项目并点击",
            action: Box::new(move |_, window, cx| {
                let rendered_rows = |window: &Window| {
                    gpui_kit::base::test_support::snapshots(window)
                        .into_iter()
                        .filter(|snapshot| {
                            snapshot.visible()
                                && snapshot
                                    .role()
                                    .is_some_and(|role| format!("{role:?}") == "ListItem")
                        })
                        .map(|snapshot| {
                            (
                                snapshot.label().unwrap_or_default().to_owned(),
                                snapshot.bounds(),
                            )
                        })
                        .collect::<Vec<_>>()
                };
                for _ in 0..5 {
                    let rows = rendered_rows(window);
                    if let Some((label, bounds)) = rows.iter().find(|(label, _)| !exclude(label)) {
                        *captured.borrow_mut() = Some(label.clone());
                        click_at(window, &Anchor::At(bounds.center()), cx);
                        return;
                    }
                    let Some((_, first)) = rows.first() else {
                        break;
                    };
                    crate::harness::scroll(
                        window,
                        &Anchor::At(first.center()),
                        point(px(0.), px(240.)),
                        cx,
                    );
                }
                panic!(
                    "{describe}: 弹层渲染行无可选项目，最终渲染行 {:?}",
                    rendered_rows(window)
                        .iter()
                        .map(|(label, _)| label.as_str())
                        .collect::<Vec<_>>()
                );
            }),
        },
        settle_when(describe, move |studio, _, cx| settled(studio, cx)),
    ];
    (steps, picked_label)
}

pub(super) const WALK_SKILL: &str = "walk-skill";

pub(super) fn walk_skill_source() -> String {
    format!(
        "---\nname: {WALK_SKILL}\ndescription: 走查预置技能\n---\n\n# 走查技能\n\n- 第一点\n- 第二点\n\n正文段落。\n"
    )
}

pub(super) fn capability_home() -> PathBuf {
    catalog::forge_home()
}

pub(super) fn preset_walk_skill() -> Step {
    Step::Act {
        describe: "预置自定义技能正本",
        action: Box::new(|_, _, _| {
            let dir = capability_home()
                .join("capabilities")
                .join("skills")
                .join(WALK_SKILL);
            std::fs::create_dir_all(&dir).expect("创建技能正本目录");
            std::fs::write(dir.join("SKILL.md"), walk_skill_source()).expect("写入 SKILL.md");
        }),
    }
}

pub(super) fn assert_preset_label(window: &Window, id: &'static str, expected: &str) {
    let snapshot = window.find(ElementId::from(id));
    assert_eq!(
        snapshot.label(),
        Some(expected),
        "预设 {id} 的可访问标签应为 {expected:?}"
    );
}

pub(super) fn page_text(window: &Window) -> String {
    gpui_kit::base::test_support::texts(window)
        .into_iter()
        .filter(gpui_kit::base::test_support::TextSnapshot::visible)
        .map(|text| text.text().to_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn text_under(window: &Window, path_id: &str) -> String {
    gpui_kit::base::test_support::texts(window)
        .into_iter()
        .filter(gpui_kit::base::test_support::TextSnapshot::visible)
        .filter(|text| text.path().iter().any(|id| id.to_string() == path_id))
        .map(|text| text.text().to_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

const UUID_SEGMENTS: [usize; 9] = [8, 1, 4, 1, 4, 1, 4, 1, 12];
const UUID_LEN: usize = 36;

fn find_uuid(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    if bytes.len() < UUID_LEN {
        return None;
    }
    'scan: for start in 0..=bytes.len() - UUID_LEN {
        let mut pos = start;
        for (group, &len) in UUID_SEGMENTS.iter().enumerate() {
            if group % 2 == 0 {
                if !bytes[pos..pos + len].iter().all(u8::is_ascii_hexdigit) {
                    continue 'scan;
                }
                pos += len;
            } else if bytes[pos] != b'-' {
                continue 'scan;
            } else {
                pos += 1;
            }
        }
        return Some(&text[start..start + UUID_LEN]);
    }
    None
}

/// 路径片段断言：期望值经 `Path` 拼装后以 OS 实际分隔符
/// `display()` 比对，不在断言里手写分隔符。
pub(super) fn assert_path_contains(text: &str, expected: &Path) {
    let needle = expected.display().to_string();
    assert!(
        text.contains(&needle),
        "文本应含路径 {needle}，实际片段：…{}…",
        &text[..text.len().min(needle.len() * 3)]
    );
}

pub(super) fn assert_no_uuid(text: &str) {
    let Some(hit) = find_uuid(text) else {
        return;
    };
    let at = text.find(hit).expect("命中片段应能定位");
    let from = at.saturating_sub(20);
    let to = (at + UUID_LEN + 20).min(text.len());
    panic!("快照文本含 uuid {hit}：…{}…", &text[from..to]);
}

pub(super) fn expect_snapshot_no_uuid() -> Expect {
    Box::new(|_, window, _| assert_no_uuid(&page_text(window)))
}

fn bounds_of(window: &Window, id: &'static str) -> gpui_kit::Bounds<Pixels> {
    window.find(ElementId::from(id)).bounds()
}

pub(super) fn assert_same_row(
    a: gpui_kit::Bounds<Pixels>,
    b: gpui_kit::Bounds<Pixels>,
    what: &str,
) {
    let overlap =
        (a.origin.y + a.size.height).min(b.origin.y + b.size.height) - a.origin.y.max(b.origin.y);
    let half = a.size.height.min(b.size.height) / 2.;
    assert!(
        overlap >= half,
        "{what} 应同行（竖直重叠 {overlap:?} ≥ 半高 {half:?}）"
    );
}

pub(super) fn assert_right_of(
    a: gpui_kit::Bounds<Pixels>,
    b: gpui_kit::Bounds<Pixels>,
    what: &str,
) {
    assert!(
        a.origin.x >= b.origin.x + b.size.width - px(1.),
        "{what}：前者应在后者右方（左缘 {:?} < 右缘 {:?}）",
        a.origin.x,
        b.origin.x + b.size.width
    );
}

pub(super) fn expect_same_row(a: &'static str, b: &'static str) -> Expect {
    Box::new(move |_, window, _| {
        let (a, b) = (bounds_of(window, a), bounds_of(window, b));
        assert_same_row(a, b, &format!("{a} 与 {b}"));
    })
}

/// Agent Select 在页头左侧：与标题同行、紧随标题右缘，且不越过页头中线。
pub(super) fn expect_picker_leading(picker: &'static str) -> Expect {
    Box::new(move |_, window, _| {
        let picker_b = bounds_of(window, picker);
        let title = bounds_of(window, "page-header-title");
        let bar = bounds_of(window, "page-header-bar");
        assert_same_row(picker_b, title, &format!("{picker} 与页头标题"));
        assert_right_of(picker_b, title, &format!("{picker} 与页头标题"));
        let center = bar.origin.x + bar.size.width / 2.;
        assert!(
            picker_b.origin.x + picker_b.size.width <= center,
            "{picker} 应落在页头左半区：右缘 {:?} > 中线 {center:?}",
            picker_b.origin.x + picker_b.size.width
        );
    })
}
#[expect(dead_code, reason = "本批后续 bounds 场景接入（ui-usage §0.2 词汇）")]
pub(super) fn expect_right_of(a: &'static str, b: &'static str) -> Expect {
    Box::new(move |_, window, _| {
        let (a, b) = (bounds_of(window, a), bounds_of(window, b));
        assert_right_of(a, b, &format!("{a} 与 {b}"));
    })
}

pub(super) fn expect_vcenter_aligned(a: &'static str, b: &'static str, tolerance: f32) -> Expect {
    Box::new(move |_, window, _| {
        let (a, b) = (bounds_of(window, a), bounds_of(window, b));
        let a_mid = a.origin.y + a.size.height / 2.;
        let b_mid = b.origin.y + b.size.height / 2.;
        assert!(
            (a_mid - b_mid).as_f32().abs() <= tolerance,
            "{a} 与 {b} 竖直中点应差 ≤ {tolerance}px，实测 {a_mid:?} / {b_mid:?}"
        );
    })
}

#[expect(dead_code, reason = "本批后续 bounds 场景接入（ui-usage §0.2 词汇）")]
pub(super) fn expect_hgap_at_least(a: &'static str, b: &'static str, min_gap: f32) -> Expect {
    Box::new(move |_, window, _| {
        let (a, b) = (bounds_of(window, a), bounds_of(window, b));
        let gap = b.origin.x - (a.origin.x + a.size.width);
        assert!(
            gap >= px(min_gap),
            "{a} 与 {b} 水平间隙应 ≥ {min_gap}px，实测 {gap:?}"
        );
    })
}

/// 独立 Spec 列表展开：懒播种夹具先按需重读左树，锚行在场再点「展开更多」。
pub(super) fn expand_standalone_zone(converge: &'static str) -> Vec<Step> {
    vec![
        Step::Act {
            describe: "壳层左树重读内核（夹具懒播种后重读）",
            action: Box::new(|studio, _, cx| {
                studio.update(cx, Studio::reload_tree);
            }),
        },
        settle_when(
            "左树重读收敛（夹具锚行在场）",
            move |_, window, _| window.try_find(ElementId::from(converge)).is_some(),
        ),
        Step::Act {
            describe: "独立 Spec 列表展开更多（夹具超出默认窗口时）",
            action: Box::new(|_, window, cx| {
                if window
                    .try_find(ElementId::from("tree-more-standalone"))
                    .is_some()
                {
                    click_at(
                        window,
                        &Anchor::By(ElementId::from("tree-more-standalone")),
                        cx,
                    );
                }
            }),
        },
    ]
}

pub(super) fn expand_standalone_specs(spec_row: &'static str) -> Vec<Step> {
    let mut steps = expand_standalone_zone(spec_row);
    steps.push(settle_when(
        "展开后目标独立 Spec 行在场",
        move |_, window, _| {
            window
                .try_find(ElementId::from(spec_row))
                .is_some_and(|element| element.visible())
        },
    ));
    steps
}

// ===== toast 观察面：toast 文案无走查层观察缝，在场、条数与
// bounds 走元素断言，逐字文案以同帧截图目视取证。

pub(super) fn visible_toasts(window: &Window) -> Vec<gpui_kit::Bounds<Pixels>> {
    window
        .find_all(ElementId::from("notification"))
        .into_iter()
        .filter(gpui_kit::test::ElementSnapshot::visible)
        .map(|el| el.bounds())
        .collect()
}

pub(super) fn settle_toasts(describe: &'static str, at_least: usize) -> Step {
    settle_when(describe, move |_, window, _| {
        visible_toasts(window).len() >= at_least
    })
}

/// toast 入场/堆叠动画收敛：可见 toast 的 bounds 连续两次采样不变后再做几何断言。
pub(super) fn settle_toasts_placed(describe: &'static str) -> Step {
    let last = std::cell::RefCell::new(None);
    settle_when(describe, move |_, window, _| {
        let bounds = visible_toasts(window);
        let mut seen = last.borrow_mut();
        let stable = *seen == Some(bounds.clone());
        *seen = Some(bounds);
        stable
    })
}

/// 悬停展开 sonner 折叠栈：「堆叠互不遮挡」的几何断言在展开态上做。
pub(super) fn hover_toast_stack(describe: &'static str) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            let bounds = visible_toasts(window)
                .into_iter()
                .next()
                .unwrap_or_else(|| panic!("{describe}: toast 应在场"));
            window.dispatch_event(
                MouseMoveEvent {
                    position: bounds.center(),
                    modifiers: Modifiers::default(),
                    pressed_button: None,
                }
                .to_platform_input(),
                cx,
            );
        }),
    }
}

pub(super) fn expect_toast_count(describe: &'static str, expected: usize) -> Step {
    Step::ExpectState(Box::new(move |_: &Studio, window: &Window, _: &App| {
        assert_eq!(
            visible_toasts(window).len(),
            expected,
            "{describe}: 可见 toast 条数应为 {expected}"
        );
    }))
}

pub(super) fn expect_toasts_disjoint(describe: &'static str) -> Step {
    Step::ExpectState(Box::new(move |_: &Studio, window: &Window, _: &App| {
        let bounds = visible_toasts(window);
        for (ix, a) in bounds.iter().enumerate() {
            for b in bounds.iter().skip(ix + 1) {
                let overlap_x = (a.origin.x + a.size.width).min(b.origin.x + b.size.width)
                    - a.origin.x.max(b.origin.x);
                let overlap_y = (a.origin.y + a.size.height).min(b.origin.y + b.size.height)
                    - a.origin.y.max(b.origin.y);
                assert!(
                    overlap_x <= px(0.) || overlap_y <= px(0.),
                    "{describe}: 第 {ix} 条与相邻 toast bounds 相交（{a:?} 与 {b:?}）"
                );
            }
        }
    }))
}

pub(super) fn click_toast(index: usize, describe: &'static str) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            let bounds = visible_toasts(window)
                .into_iter()
                .nth(index)
                .unwrap_or_else(|| panic!("{describe}: 第 {index} 条 toast 应在场"));
            click_at(window, &Anchor::At(bounds.center()), cx);
        }),
    }
}

/// 弹窗入场收敛（find_last 口径）：前一实例退场动画期间同名 id 双实例并存，
/// `find` 会歧义 panic，改取最后一个可见匹配判稳。
pub(super) fn settle_dialog_stable(describe: &'static str, element: &'static str) -> Step {
    let last = std::cell::RefCell::new(None);
    settle_when(describe, move |_, window, _| {
        let bounds = find_last(window, element);
        let mut seen = last.borrow_mut();
        let stable = bounds.is_some() && *seen == bounds;
        *seen = bounds;
        stable
    })
}
pub(super) fn expect_no_report_line(report_id: &'static str, describe: &'static str) -> Step {
    Step::ExpectState(Box::new(move |_: &Studio, window: &Window, _: &App| {
        assert!(
            window.try_find(ElementId::from(report_id)).is_none(),
            "{describe}: 旧报告区 {report_id} 应已移除"
        );
        assert!(
            window
                .try_find(ElementId::from(SharedString::from(format!(
                    "{report_id}-0"
                ))))
                .is_none(),
            "{describe}: 旧报告行 {report_id}-0 应已移除"
        );
    }))
}
