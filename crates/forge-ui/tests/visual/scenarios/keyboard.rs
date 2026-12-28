use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use chrono::Utc;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::milestone::CreateMilestoneInput;
use forge_spec::roadmap::CreateRoadmapInput;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput};
use forge_infra::ports::Clock;
use forge_ui::catalog;
use forge_ui::common::wire::TreeRowKey;
use forge_ui::pages::{NavTarget, PageId};
use forge_ui::shell::NavDirection;
use forge_ui::shell::shortcuts::Action;
use forge_ui::shell::secondary_keystroke_source;
use forge_ui::shell::command_palette::keystroke_source;
use forge_ui::skills_page::{SkillView, SkillsPage};
use gpui_kit::component::theme::Theme;
use gpui_kit::component::{ActiveTheme as _, IndexPath, ThemeMode};
use gpui_kit::test::TestWindowExt as _;
use forge_ui::Studio;
use gpui_kit::{App, ElementId, Point, SharedString, Size, Window, px};

use forge_ui::experts_page::{ExpertView, ExpertsPage};
use forge_ui::integration_page::IntegrationPage;
use forge_ui::pages::project::ledger::LedgerPage;

use super::support::{
    capability_home, click, click_sidebar, experts_state, fixture_act, page_of, scenario,
    scenario_at, settle_projects_loaded, skills_state,
};
use crate::harness::{Expect, Scenario, Step, frame, id, probe_point, settle_when};

fn palette_row_labels(window: &Window) -> Vec<String> {
    (0..64)
        .filter_map(|row| window.try_find(IndexPath::new(row)))
        .filter_map(|row| row.label().map(str::to_owned))
        .collect()
}

fn expect_palette(visible_rows: impl Into<Vec<&'static str>>) -> Expect {
    let visible_rows: Vec<&'static str> = visible_rows.into();
    Box::new(move |studio: &Studio, window: &Window, cx: &App| {
        let command = window.find(ElementId::from("command"));
        assert!(command.visible(), "⌘K 面板应在场");
        let labels = palette_row_labels(window);
        for label in &visible_rows {
            assert!(
                labels.iter().any(|row| row == label),
                "面板应含「{label}」：{labels:?}"
            );
        }
        let palette_focus = studio
            .palette_focus_handle(cx)
            .expect("面板会话在场");
        assert_eq!(
            window.focused(cx),
            Some(palette_focus),
            "面板输入框持有焦点"
        );
    })
}

fn expect_history(page: PageId, back: bool, forward: bool) -> Expect {
    Box::new(move |studio: &Studio, window: &Window, _: &App| {
        assert_eq!(studio.current_page(), page);
        assert_eq!(studio.can_go(NavDirection::Back), back, "后退可用态");
        assert_eq!(studio.can_go(NavDirection::Forward), forward, "前进可用态");
        for button in ["nav-back", "nav-forward"] {
            assert!(
                window.find(ElementId::from(button)).visible(),
                "顶栏应常驻 {button}"
            );
        }
    })
}

fn settle_page(page: PageId) -> Step {
    settle_when("切页收敛", move |studio, _, _| studio.current_page() == page)
}

fn press(direction: NavDirection) -> Step {
    Step::Act {
        describe: "按下导航历史快捷键",
        action: Box::new(move |_, window, cx| {
            let key = gpui_kit::Keystroke::parse_with_os(
                &direction.keystroke_source(),
                cx.platform_info().os,
            )
            .expect("键位表映射为合法 keystroke");
            window.dispatch_keystroke(key, cx);
        }),
    }
}

fn sample_button_center(button: &'static str, slot: &Rc<RefCell<Option<image::Rgba<u8>>>>) -> Step {
    let slot = Rc::clone(slot);
    Step::Act {
        describe: "采样顶栏按钮中心像素",
        action: Box::new(move |_, window, cx| {
            frame(window, cx);
            let image = window
                .render_to_image()
                .expect("顶栏按钮像素采样渲染失败");
            let center: Point<_> = window.find(ElementId::from(button)).bounds().center();
            let (x, y) = probe_point(&image, window.viewport_size(), center);
            *slot.borrow_mut() = Some(*image.get_pixel(x, y));
        }),
    }
}

fn expect_center_changed(
    button: &'static str,
    before: &Rc<RefCell<Option<image::Rgba<u8>>>>,
) -> Step {
    let before = Rc::clone(before);
    Step::Act {
        describe: "断言按钮启用后像素与禁用态不同",
        action: Box::new(move |_, window, cx| {
            frame(window, cx);
            let image = window
                .render_to_image()
                .expect("顶栏按钮像素采样渲染失败");
            let center: Point<_> = window.find(ElementId::from(button)).bounds().center();
            let (x, y) = probe_point(&image, window.viewport_size(), center);
            let now = *image.get_pixel(x, y);
            assert_ne!(
                before.borrow().expect("已采样禁用态像素"),
                now,
                "禁用与启用态图标像素应可辨"
            );
        }),
    }
}

fn dirty_skill_edit() -> Vec<Step> {
    vec![
        click("新建技能", id("skill-new")),
        click("技能标识输入框", id("skill-edit-name")),
        Step::Keystrokes { text: "walkdirty" },
        settle_when("草稿偏离基线（脏编辑态）", |studio, _, cx| {
            skills_state(studio, cx).has_unsaved_changes()
        }),
    ]
}

fn nav_history_scenario() -> Scenario {
    let disabled_back = Rc::new(RefCell::new(None));
    let mut steps = vec![
        settle_projects_loaded(),
        Step::ExpectState(expect_history(PageId::Overview, false, false)),
        sample_button_center("nav-back", &disabled_back),
        Step::Snapshot("nav-history-disabled"),
        click("无历史时点击禁用的后退按钮", id("nav-back")),
        Step::ExpectState(expect_history(PageId::Overview, false, false)),
    ];
    steps.extend([
        click("图标栏设置入口", id("nav-rail-settings")),
        settle_page(PageId::Settings),
        Step::ExpectState(expect_history(PageId::Settings, true, false)),
        expect_center_changed("nav-back", &disabled_back),
        Step::Snapshot("nav-history-back-enabled"),
        click("顶栏后退", id("nav-back")),
        settle_page(PageId::Overview),
        Step::ExpectState(expect_history(PageId::Overview, false, true)),
        Step::Snapshot("nav-history-after-back"),
        press(NavDirection::Forward),
        settle_page(PageId::Settings),
        Step::ExpectState(expect_history(PageId::Settings, true, false)),
        press(NavDirection::Back),
        settle_page(PageId::Overview),
        Step::ExpectState(expect_history(PageId::Overview, false, true)),
    ]);
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend([
    ]);
    steps.extend(dirty_skill_edit());
    steps.extend([
        click("脏编辑态点击后退", id("nav-back")),
        settle_when("离开确认弹出", |_, window, _| {
            window
                .find(ElementId::from("unsaved-guard-discard"))
                .visible()
        }),
        Step::ExpectState(expect_history(PageId::Skills, true, false)),
        Step::Snapshot("nav-history-dirty-guard"),
        click("放弃修改", id("unsaved-guard-discard")),
        settle_page(PageId::Integration),
        Step::ExpectState(expect_history(PageId::Integration, true, true)),
    ]);
    scenario("keyboard-nav-history", steps)
}

fn press_palette_key() -> Step {
    Step::Act {
        describe: "按下 ⌘K",
        action: Box::new(|_, window, cx| {
            let key = gpui_kit::Keystroke::parse_with_os(&keystroke_source(), cx.platform_info().os)
                .expect("面板键位映射为合法 keystroke");
            window.dispatch_keystroke(key, cx);
        }),
    }
}

fn build_palette_fixture() {
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &SeedClock).expect("临时库");
    let specs = SpecService::from_shared(conn);
    for (key, title) in [("palette-alpha", "Palette Alpha"), ("palette-beta", "Palette Beta")] {
        crate::project_seed::seed_project_row(&home, key, key, title);
        let roadmap = specs.create_roadmap(
            &CreateRoadmapInput {
                project_key: key.to_owned(),
                slug: format!("{key}-road"),
                title: format!("{title} Road"),
                brief: None,
                ac_entries: None,
            },
            SeedClock.now(),
        ).expect("路线图");
        let milestone = specs.create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id,
                title: format!("{title} Stage"),
                brief: None,
                ac_entries: None,
            },
            SeedClock.now(),
        ).expect("里程碑");
        specs.create_spec(
            &CreateSpecInput {
                project_key: key.to_owned(),
                slug: format!("{key}-spec"),
                title: format!("{title} Spec"),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G".into(), brief: None, acs: vec!["AC".into()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: Some(milestone.id),
            },
            &FsDocWriter { project_root: home.join("project") },
            SeedClock.now(),
        ).expect("规格");
    }
}

fn palette_jump(query: &'static str, label: &'static str) -> Vec<Step> {
    let mut steps = vec![
        press_palette_key(),
        settle_when("命令面板首行出现", |_, window, _| {
            window.try_find(IndexPath::new(0)).is_some()
        }),
        Step::Keystrokes { text: query },
        settle_when("首行命中跳转目标", move |_, window, _| {
            palette_row_labels(window).first().is_some_and(|row| row == label)
        }),
        Step::ExpectState(expect_palette([label])),
    ];
    if label == "设置" {
        steps.push(Step::Snapshot("command-palette-filtered"));
    }
    steps.extend([
        Step::Keystrokes { text: "enter" },
        settle_when("确认后面板关闭", |studio, window, _| {
            !studio.palette_open() && window.try_find(ElementId::from("command")).is_none()
        }),
    ]);
    steps
}

fn command_palette_scenario() -> Scenario {
    let mut steps = vec![
        Step::Act {
            describe: "预置两个独立项目的路线图、里程碑和规格",
            action: Box::new(|studio, _, cx| {
                build_palette_fixture();
                studio.update(cx, Studio::reload_projects);
            }),
        },
        settle_when("两个项目清单就绪", |studio, _, _| {
            studio.projects().iter().filter(|project| project.key.starts_with("palette-")).count() == 2
        }),
    ];
    steps.extend(super::support::select_project_steps("proj-row-palette-beta", "palette-beta"));
    steps.extend(click_sidebar(PageId::Skills));
    steps.push(click("顶栏快速跳转按钮", id("palette-trigger")));
    steps.push(settle_when("按钮打开面板", |studio, window, _| {
        studio.palette_open() && window.try_find(IndexPath::new(0)).is_some()
    }));
    steps.push(Step::Snapshot("command-palette-open"));
    steps.extend([
        Step::Act {
            describe: "切暗主题",
            action: Box::new(|_, _, cx| Theme::change(ThemeMode::Dark, None, cx)),
        },
        settle_when("暗主题生效", |_, _, cx| cx.theme().mode.is_dark()),
        Step::ExpectState(expect_palette(["切换到 Palette Alpha", "Palette Beta"])),
        Step::Snapshot("command-palette-open-dark"),
        Step::Act {
            describe: "恢复 Studio Light",
            action: Box::new(|_, _, cx| {
                Theme::change(ThemeMode::Light, None, cx);
                forge_ui::apply_studio_theme(cx);
            }),
        },
        settle_when("亮主题恢复", |_, _, cx| !cx.theme().mode.is_dark()),
    ]);
    steps.push(Step::Keystrokes { text: "escape" });
    steps.push(settle_when("Esc 关闭面板", |studio, window, _| {
        !studio.palette_open() && window.try_find(ElementId::from("command")).is_none()
    }));
    for (query, label, key, road) in [
        ("a l p h a", "切换到 Palette Alpha", "palette-alpha", "palette-alpha-road"),
        ("b e t a", "切换到 Palette Beta", "palette-beta", "palette-beta-road"),
    ] {
        steps.extend(palette_jump(query, label));
        steps.push(Step::ExpectState(Box::new(move |studio, _, _| {
            assert_eq!(studio.project_key(), Some(key));
        })));
        steps.push(settle_when("目标项目左树加载", move |studio, _, cx| {
            studio.rail().is_some_and(|rail| rail.read(cx).model().roadmaps.iter().any(|rm| rm.slug == road))
        }));
    }
    steps.extend(palette_jump("r o a d m a p", "路线图 · Palette Beta Road"));
    steps.push(Step::ExpectState(Box::new(|studio, _, _| {
        assert_eq!(studio.nav_stack().last(), Some(&NavTarget::Roadmap { slug: "palette-beta-road".into() }));
    })));
    steps.push(Step::Snapshot("command-palette-roadmap"));
    steps.extend(palette_jump("m i l s t", "M1 Palette Beta Stage · Palette Beta Road"));
    steps.push(Step::ExpectState(Box::new(|studio, _, cx| {
        let rail = studio.rail().expect("左树");
        let id = rail.read(cx).model().roadmaps[0].milestones[0].id.clone();
        assert_eq!(studio.nav_stack().last(), Some(&NavTarget::Milestone { roadmap: "palette-beta-road".into(), id }));
    })));
    steps.push(Step::Snapshot("command-palette-milestone"));
    steps.extend(palette_jump("s p c", "规格 Palette Beta Spec · Palette Beta Road"));
    steps.push(Step::ExpectState(Box::new(|studio, _, _| {
        assert!(matches!(studio.nav_stack().last(), Some(NavTarget::SpecDetail { slug, .. }) if slug == "palette-beta-spec"));
    })));
    steps.push(Step::Snapshot("command-palette-spec"));
    for (query, label, page) in [
        ("o v r v w", "项目概览", PageId::Overview),
        ("l d g r", "Bug 台账", PageId::Ledger),
        ("i n t g r", "Agent · 集成总览", PageId::Integration),
        ("s k l", "Agent · 技能", PageId::Skills),
        ("e x p r t", "Agent · 专家", PageId::Experts),
        ("m c p", "Agent · MCP", PageId::Mcp),
        ("h k s", "Agent · Hooks", PageId::Hooks),
        ("s t t n g s", "设置", PageId::Settings),
    ] {
        steps.extend(palette_jump(query, label));
        steps.push(Step::ExpectState(Box::new(move |studio, _, _| {
            assert_eq!(studio.current_page(), page);
            assert_eq!(studio.project_key(), Some("palette-beta"));
        })));
    }
    steps.push(Step::Snapshot("command-palette-settings"));
    scenario("keyboard-command-palette", steps)
}

fn press_secondary(action: Action) -> Step {
    Step::Act {
        describe: "按下 secondary 系快捷键",
        action: Box::new(move |_, window, cx| {
            let key = gpui_kit::Keystroke::parse_with_os(
                &secondary_keystroke_source(action),
                cx.platform_info().os,
            )
            .expect("键位表映射为合法 keystroke");
            window.dispatch_keystroke(key, cx);
        }),
    }
}

fn settle_rail(collapsed: bool) -> Step {
    settle_when("左树宽度收敛", move |_, window, _| {
        window
            .try_find(ElementId::from("tree-rail"))
            .is_some_and(|rail| (rail.bounds().size.width == px(0.)) == collapsed)
    })
}

fn settle_inspector(collapsed: bool) -> Step {
    settle_when("右栏在场态收敛", move |_, window, _| {
        window.try_find(ElementId::from("ov-inspector")).is_none() == collapsed
    })
}

fn expect_panels(left_collapsed: bool, right_collapsed: bool) -> Expect {
    Box::new(move |studio: &Studio, window: &Window, _: &App| {
        assert_eq!(studio.left_tree_collapsed(), left_collapsed, "左树折叠位");
        assert_eq!(studio.right_drawer_collapsed(), right_collapsed, "右栏折叠位");
        assert_eq!(studio.current_page(), PageId::Overview);
        let rail = window.find(ElementId::from("tree-rail")).bounds();
        assert_eq!(rail.size.width == px(0.), left_collapsed, "左树宽 {rail:?}");
        assert_eq!(
            window.try_find(ElementId::from("ov-inspector")).is_none(),
            right_collapsed,
            "右栏在场态"
        );
        for button in ["toggle-left-tree", "toggle-right-drawer"] {
            assert!(
                window.find(ElementId::from(button)).visible(),
                "顶栏应常驻 {button}"
            );
        }
    })
}

fn panel_toggle_scenario() -> Scenario {
    let steps = vec![
        settle_projects_loaded(),
        settle_rail(false),
        settle_inspector(false),
        Step::ExpectState(expect_panels(false, false)),
        Step::Snapshot("panels-open"),
        press_secondary(Action::ToggleLeftPanel),
        settle_rail(true),
        Step::ExpectState(expect_panels(true, false)),
        Step::Snapshot("panels-left-collapsed"),
        press_secondary(Action::ToggleRightPanel),
        settle_inspector(true),
        Step::ExpectState(expect_panels(true, true)),
        Step::Snapshot("panels-both-collapsed"),
        press_secondary(Action::ToggleLeftPanel),
        settle_rail(false),
        Step::ExpectState(expect_panels(false, true)),
        press_secondary(Action::ToggleRightPanel),
        settle_inspector(false),
        Step::ExpectState(expect_panels(false, false)),
        click("顶栏左树按钮", id("toggle-left-tree")),
        settle_rail(true),
        Step::ExpectState(expect_panels(true, false)),
        press_secondary(Action::ToggleLeftPanel),
        settle_rail(false),
        Step::ExpectState(expect_panels(false, false)),
        press_secondary(Action::ToggleLeftPanel),
        settle_rail(true),
        press_secondary(Action::ToggleRightPanel),
        settle_inspector(true),
        Step::ExpectState(expect_panels(true, true)),
        press_secondary(Action::ToggleRightPanel),
        settle_inspector(false),
        press_secondary(Action::ToggleLeftPanel),
        settle_rail(false),
        Step::ExpectState(expect_panels(false, false)),
    ];
    scenario("keyboard-panel-toggles", steps)
}

fn preset_list_skills() -> Step {
    Step::Act {
        describe: "预置自定义技能列表",
        action: Box::new(|_, _, _| {
            for ix in 0..16 {
                let name = format!("kb-list-{ix:02}");
                let dir = capability_home()
                    .join("capabilities")
                    .join("skills")
                    .join(&name);
                std::fs::create_dir_all(&dir).expect("创建技能正本目录");
                std::fs::write(
                    dir.join("SKILL.md"),
                    format!("---\nname: {name}\ndescription: 列表键盘走查 {ix:02}\n---\n\n正文\n"),
                )
                .expect("写入 SKILL.md");
            }
        }),
    }
}

fn card_bounds(window: &Window, ix: usize) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    window
        .find(ElementId::from(SharedString::from(format!("entry-card-{ix}"))))
        .bounds()
}

fn card_in_view(window: &Window, list: &'static str, ix: usize) -> bool {
    let list = window.find(ElementId::from(list)).bounds();
    let card = card_bounds(window, ix);
    card.origin.y >= list.origin.y
        && card.origin.y + card.size.height <= list.origin.y + list.size.height
}

fn entry_names(entries: Vec<catalog::Entry>) -> Vec<String> {
    entries.into_iter().map(|entry| entry.name).collect()
}

fn selected_ix(selected: Option<&str>, names: &[String]) -> Option<usize> {
    selected.and_then(|selected| names.iter().position(|name| name == selected))
}

fn expect_skill_focus(ix: usize) -> Expect {
    Box::new(move |studio: &Studio, window: &Window, cx: &App| {
        let names = entry_names(catalog::skills());
        assert_eq!(
            selected_ix(skills_state(studio, cx).selected.as_deref(), &names),
            Some(ix),
            "焦点项应为第 {ix} 项"
        );
        assert!(
            card_in_view(window, "skill-list", ix),
            "焦点项 {ix} 应在列表视口内"
        );
    })
}

fn settle_focus_in_view(list: &'static str, names: fn() -> Vec<String>, selected: fn(&Studio, &App) -> Option<String>) -> Step {
    settle_when("焦点项滚入列表视口", move |studio, window, cx| {
        let names = names();
        selected_ix(selected(studio, cx).as_deref(), &names)
            .is_some_and(|ix| card_in_view(window, list, ix))
    })
}

fn skills_selected(studio: &Studio, cx: &App) -> Option<String> {
    skills_state(studio, cx).selected.clone()
}

fn experts_selected(studio: &Studio, cx: &App) -> Option<String> {
    experts_state(studio, cx).selected.clone()
}

fn list_navigation_scenario() -> Scenario {
    let mut steps = vec![preset_list_skills(), settle_projects_loaded()];
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend([
        click("点击首个技能卡使列表持焦点", id("entry-card-0")),
        Step::ExpectState(expect_skill_focus(0)),
        Step::Snapshot("list-focus-first"),
        Step::Keystrokes { text: "down" },
        settle_focus_in_view("skill-list", || entry_names(catalog::skills()), skills_selected),
        Step::ExpectState(expect_skill_focus(1)),
        Step::Keystrokes { text: "down down down down" },
        settle_focus_in_view("skill-list", || entry_names(catalog::skills()), skills_selected),
        Step::ExpectState(expect_skill_focus(5)),
        Step::Snapshot("list-focus-down"),
        Step::Keystrokes { text: "up" },
        Step::ExpectState(expect_skill_focus(4)),
    ]);
    let last = move |studio: &Studio, cx: &App| {
        let names = entry_names(catalog::skills());
        assert_eq!(
            selected_ix(skills_state(studio, cx).selected.as_deref(), &names),
            Some(names.len() - 1),
            "首项再按 ↑ 回绕到末项"
        );
    };
    steps.extend([
        Step::Keystrokes { text: "up up up up up" },
        settle_focus_in_view("skill-list", || entry_names(catalog::skills()), skills_selected),
        Step::ExpectState(Box::new(move |studio, window, cx| {
            last(studio, cx);
            let names = entry_names(catalog::skills());
            assert!(
                card_in_view(window, "skill-list", names.len() - 1),
                "回绕到末项后应滚入视口"
            );
        })),
        Step::Snapshot("list-focus-wrap-bottom"),
        Step::Keystrokes { text: "down" },
        settle_focus_in_view("skill-list", || entry_names(catalog::skills()), skills_selected),
        Step::ExpectState(expect_skill_focus(0)),
        Step::Keystrokes { text: "enter" },
        Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
            let state = skills_state(studio, cx);
            assert_eq!(state.view, SkillView::Source, "Enter 打开焦点项源文");
            assert_eq!(
                selected_ix(state.selected.as_deref(), &entry_names(catalog::skills())),
                Some(0)
            );
        })),
        Step::Snapshot("list-enter-open"),
        click("聚焦技能搜索框", id("skills-search-input")),
        Step::Keystrokes { text: "down down" },
        Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
            assert_eq!(
                selected_ix(skills_state(studio, cx).selected.as_deref(), &entry_names(catalog::skills())),
                Some(0),
                "搜索框内的方向键归输入框，不移动列表焦点"
            );
        })),
        Step::Snapshot("list-search-input-keeps-arrows"),
    ]);
    scenario("keyboard-list-navigation", steps)
}

fn preset_list_experts() -> Step {
    Step::Act {
        describe: "预置自定义专家列表",
        action: Box::new(|_, _, _| {
            let dir = capability_home().join("capabilities").join("experts");
            std::fs::create_dir_all(&dir).expect("创建专家正本目录");
            for ix in 0..16 {
                let name = format!("kb-expert-{ix:02}");
                std::fs::write(
                    dir.join(format!("{name}.md")),
                    format!("---\nname: {name}\ndescription: 专家列表键盘走查 {ix:02}\n---\n\n正文 {ix:02}\n"),
                )
                .expect("写入专家正本");
            }
        }),
    }
}

fn expect_expert_focus(ix: usize) -> Expect {
    Box::new(move |studio: &Studio, window: &Window, cx: &App| {
        let names = entry_names(catalog::experts());
        assert_eq!(
            selected_ix(experts_state(studio, cx).selected.as_deref(), &names),
            Some(ix),
            "专家焦点项应为第 {ix} 项"
        );
        assert!(
            card_in_view(window, "expert-list", ix),
            "专家焦点项 {ix} 应在列表视口内"
        );
    })
}

fn experts_list_scenario() -> Scenario {
    let mut steps = vec![preset_list_experts(), settle_projects_loaded()];
    steps.extend(click_sidebar(PageId::Experts));
    steps.extend([
        settle_when("专家长列表加载完成", |_, window, _| {
            catalog::experts().len() >= 16 && window.try_find(ElementId::from("entry-card-0")).is_some()
        }),
        click("点击首个专家卡使列表持焦点", id("entry-card-0")),
        Step::ExpectState(expect_expert_focus(0)),
        Step::ExpectState(Box::new(|_, window, _| {
            let last_ix = catalog::experts().len() - 1;
            assert!(
                !card_in_view(window, "expert-list", last_ix),
                "专家长列表末项初始应溢出视口"
            );
        })),
        Step::Snapshot("experts-list-focus-first"),
        Step::Keystrokes { text: "down" },
        settle_focus_in_view("expert-list", || entry_names(catalog::experts()), experts_selected),
        Step::ExpectState(expect_expert_focus(1)),
        Step::Keystrokes { text: "down down down down" },
        settle_focus_in_view("expert-list", || entry_names(catalog::experts()), experts_selected),
        Step::ExpectState(expect_expert_focus(5)),
        Step::Snapshot("experts-list-focus-down"),
        Step::Keystrokes { text: "up" },
        Step::ExpectState(expect_expert_focus(4)),
        Step::Keystrokes { text: "up up up up up" },
        settle_focus_in_view("expert-list", || entry_names(catalog::experts()), experts_selected),
        Step::ExpectState(Box::new(|studio: &Studio, window: &Window, cx: &App| {
            let names = entry_names(catalog::experts());
            let last_ix = names.len() - 1;
            assert_eq!(
                selected_ix(experts_state(studio, cx).selected.as_deref(), &names),
                Some(last_ix),
                "首项再按 ↑ 回绕到末项"
            );
            assert!(
                card_in_view(window, "expert-list", last_ix),
                "回绕到末项后应滚入视口"
            );
        })),
        Step::Snapshot("experts-list-focus-wrap-bottom"),
        Step::Keystrokes { text: "down" },
        settle_focus_in_view("expert-list", || entry_names(catalog::experts()), experts_selected),
        Step::ExpectState(expect_expert_focus(0)),
        Step::Keystrokes { text: "enter" },
        Step::ExpectState(Box::new(|studio: &Studio, window: &Window, cx: &App| {
            let state = experts_state(studio, cx);
            assert_eq!(state.view, ExpertView::Source, "Enter 打开焦点项源文");
            assert_eq!(
                selected_ix(state.selected.as_deref(), &entry_names(catalog::experts())),
                Some(0)
            );
            assert!(window.find(ElementId::from("experts-view-seg-toolbar")).visible());
        })),
        Step::Snapshot("experts-list-enter-open"),
        click("聚焦专家搜索框", id("experts-search-input")),
        Step::Keystrokes { text: "down down" },
        Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
            assert_eq!(
                selected_ix(experts_state(studio, cx).selected.as_deref(), &entry_names(catalog::experts())),
                Some(0),
                "搜索框内的方向键归输入框，不移动专家列表焦点"
            );
        })),
        Step::Snapshot("experts-search-input-keeps-arrows"),
    ]);
    scenario("keyboard-experts-list-navigation", steps)
}

const TREE_KEY_COUNT: usize = 14;

struct SeedClock;
impl Clock for SeedClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

fn build_tree_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-kb-tree", "", "键盘左树项目");
    let conn = forge_compose::open_forge_db(&home, &SeedClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: String::new(),
                slug: "kb-rm".to_owned(),
                title: "键盘路线图".to_owned(),
                brief: None,
                ac_entries: None,
            },
            SeedClock.now(),
        )
        .expect("建键盘 roadmap");
    let mut first = None;
    for ix in 0..TREE_KEY_COUNT {
        let milestone = specs
            .create_milestone(
                &CreateMilestoneInput {
                    roadmap_id: roadmap.id.clone(),
                    title: format!("键盘里程碑 {ix}"),
                    brief: None,
                    ac_entries: None,
                },
                SeedClock.now(),
            )
            .expect("建键盘里程碑")
            .id;
        if ix == 0 {
            first = Some(milestone);
        }
    }
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: String::new(),
                slug: "kb-spec".to_owned(),
                title: "键盘 spec".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G".to_owned(),
                    brief: None,
                    acs: vec!["AC 一".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: first,
            },
            &writer,
            SeedClock.now(),
        )
        .expect("建键盘 spec");
}

fn highlighted_row_in_view(
    studio: &Studio,
    window: &Window,
    cx: &App,
) -> Option<(SharedString, bool)> {
    let rail = studio.rail().expect("左树在场");
    let row_id = rail.read(cx).selected_row_id(cx)?;
    let row = window.try_find(ElementId::Name(row_id.clone()))?;
    let rail_bounds = window.find(ElementId::from("tree-rail")).bounds();
    let bounds = row.bounds();
    let in_view = bounds.origin.y >= rail_bounds.origin.y
        && bounds.origin.y + bounds.size.height <= rail_bounds.origin.y + rail_bounds.size.height;
    Some((row_id, in_view))
}

fn settle_highlight_in_view() -> Step {
    settle_when("左树高亮行滚入视口", |studio, window, cx| {
        highlighted_row_in_view(studio, window, cx).is_some_and(|(_, in_view)| in_view)
    })
}

fn expect_highlight(expected: &'static str, key: TreeRowKey) -> Expect {
    Box::new(move |studio: &Studio, window: &Window, cx: &App| {
        let (row_id, in_view) = highlighted_row_in_view(studio, window, cx)
            .expect("左树应有高亮行");
        assert_eq!(row_id.as_ref(), expected, "高亮行应为 {expected}");
        assert!(in_view, "高亮行 {expected} 应在左树视口内");
        assert_eq!(
            studio.rail().expect("左树在场").read(cx).selected(),
            Some(&key),
            "左树 selected 跟随树高亮"
        );
    })
}

fn expect_tree_search_focused() -> Expect {
    Box::new(|studio: &Studio, window: &Window, cx: &App| {
        let rail = studio.rail().expect("左树在场");
        let search = window.find(ElementId::from("tree-search-input"));
        assert!(search.visible(), "左树搜索框应在场");
        let expected = rail.read(cx).search_focus_handle(cx).expect("左树搜索框已建");
        assert_eq!(window.focused(cx), Some(expected), "项目页 ⌘F 后左树搜索框持有焦点");
    })
}

fn expect_tree_selection(key: Option<TreeRowKey>) -> Expect {
    Box::new(move |studio: &Studio, _: &Window, cx: &App| {
        assert_eq!(studio.rail().expect("左树在场").read(cx).selected(), key.as_ref());
    })
}

fn expect_spec_opened() -> Expect {
    Box::new(|studio: &Studio, _: &Window, _: &App| {
        match studio.nav_stack().last() {
            Some(NavTarget::SpecDetail { slug, .. }) if slug == "kb-spec" => {}
            other => panic!("Enter 应打开焦点 spec，导航栈末项为 {other:?}"),
        }
    })
}

fn scroll_down_steps() -> Vec<Step> {
    (0..TREE_KEY_COUNT + 2)
        .flat_map(|_| [Step::Keystrokes { text: "down" }, settle_highlight_in_view()])
        .collect()
}

fn tree_navigation_scenario() -> Scenario {
    let mut steps = vec![
        fixture_act("左树键盘夹具", &[], build_tree_fixture),
        Step::Act {
            describe: "壳层左树重读内核",
            action: Box::new(|studio, _, cx| studio.update(cx, Studio::reload_tree)),
        },
        settle_when("左树 roadmap 行出现", |_, window, _| {
            window.try_find(ElementId::from("tree-rm-kb-rm")).is_some()
        }),
        click("点击 roadmap 行使左树持焦点", id("tree-rm-kb-rm")),
        Step::ExpectState(expect_highlight("tree-rm-kb-rm", TreeRowKey::Roadmap("kb-rm".to_owned()))),
        Step::Keystrokes { text: "enter" },
        settle_when("Enter 展开 roadmap 分支", |_, window, _| {
            window.try_find(ElementId::from("tree-ms-kb-rm-1")).is_some()
        }),
        Step::Snapshot("tree-enter-expand"),
        Step::Keystrokes { text: "down" },
        settle_highlight_in_view(),
        Step::ExpectState(Box::new(|studio: &Studio, window: &Window, cx: &App| {
            let (row_id, in_view) = highlighted_row_in_view(studio, window, cx).expect("高亮行");
            assert_eq!(row_id.as_ref(), "tree-ms-kb-rm-1", "↓ 高亮落到首个里程碑");
            assert!(in_view, "↓ 后高亮行应在视口内");
            assert!(matches!(
                studio.rail().expect("左树").read(cx).selected(),
                Some(TreeRowKey::Milestone { roadmap, .. }) if roadmap == "kb-rm"
            ));
        })),
        Step::Snapshot("tree-focus-down"),
        Step::Keystrokes { text: "enter" },
        settle_when("Enter 展开里程碑分支", |_, window, _| {
            window.try_find(ElementId::from("tree-spec-kb-spec")).is_some()
        }),
        Step::Keystrokes { text: "down" },
        settle_highlight_in_view(),
        Step::ExpectState(expect_highlight(
            "tree-spec-kb-spec",
            TreeRowKey::Spec {
                slug: "kb-spec".to_owned(),
                standalone: false,
            },
        )),
        Step::Snapshot("tree-focus-spec"),
        Step::Keystrokes { text: "enter" },
        Step::ExpectState(expect_spec_opened()),
        Step::Snapshot("tree-enter-open"),
        Step::Keystrokes { text: "up" },
        settle_highlight_in_view(),
        Step::ExpectState(Box::new(|studio: &Studio, window: &Window, cx: &App| {
            let (row_id, _) = highlighted_row_in_view(studio, window, cx).expect("高亮行");
            assert_eq!(row_id.as_ref(), "tree-ms-kb-rm-1", "↑ 回到上一项");
        })),
        Step::Snapshot("tree-focus-up"),
        Step::Keystrokes { text: "down down down down down down" },
        settle_highlight_in_view(),
        Step::ExpectState(Box::new(|studio: &Studio, window: &Window, cx: &App| {
            let (row_id, _) = highlighted_row_in_view(studio, window, cx).expect("高亮行");
            assert_eq!(row_id.as_ref(), "tree-more-rm-kb-rm", "↓ 落到展开更多行");
        })),
        Step::Snapshot("tree-focus-more"),
        Step::Keystrokes { text: "enter" },
        settle_when("Enter 在展开更多行收起该行", |_, window, _| {
            window.try_find(ElementId::from("tree-more-rm-kb-rm")).is_none()
        }),
        Step::Snapshot("tree-more-expanded"),
    ];
    steps.extend(scroll_down_steps());
    let tail = vec![
        Step::ExpectState(Box::new(|studio: &Studio, window: &Window, cx: &App| {
            let (row_id, in_view) = highlighted_row_in_view(studio, window, cx).expect("高亮行");
            assert_eq!(row_id.as_ref(), "tree-ms-kb-rm-14", "连续 ↓ 落到末项里程碑");
            assert!(in_view, "末项里程碑应滚入视口");
        })),
        Step::Snapshot("tree-focus-scrolled"),
    ];
    scenario_at(
        Size {
            width: px(1180.),
            height: px(620.),
        },
        "keyboard-tree-navigation",
        steps.into_iter().chain(tail).collect(),
    )
}

fn expect_search_focused(page: PageId) -> Expect {
    Box::new(move |studio: &Studio, window: &Window, cx: &App| {
        let expected = match page {
            PageId::Skills => page_of(studio, page)
                .downcast::<SkillsPage>()
                .expect("技能页视图类型")
                .read(cx)
                .search_focus_handle(cx),
            PageId::Experts => page_of(studio, page)
                .downcast::<ExpertsPage>()
                .expect("专家页视图类型")
                .read(cx)
                .search_focus_handle(cx),
            PageId::Integration => page_of(studio, page)
                .downcast::<IntegrationPage>()
                .expect("集成页视图类型")
                .read(cx)
                .search_focus_handle(cx),
            PageId::Ledger => page_of(studio, page)
                .downcast::<LedgerPage>()
                .expect("台账页视图类型")
                .read(cx)
                .search_focus_handle(cx),
            other => panic!("{other:?} 不在 ⌘F 用例内"),
        };
        assert_eq!(
            window.focused(cx),
            Some(expected),
            "{page:?} 页 ⌘F 后搜索框应持有焦点"
        );
    })
}

fn settle_edit_name(page: PageId, name: &'static str) -> Step {
    settle_when(
        "草稿名称已键入",
        move |studio, _, cx| {
            let editing = match page {
                PageId::Skills => skills_state(studio, cx).edit.as_ref().map(|draft| draft.name.clone()),
                PageId::Experts => experts_state(studio, cx).edit.as_ref().map(|draft| draft.name.clone()),
                other => panic!("{other:?} 不在 ⌘S 用例内"),
            };
            editing.as_deref() == Some(name)
        },
    )
}

fn settle_saved(
    page: PageId,
    name: &'static str,
    relative: &'static str,
    snapshot: &'static str,
) -> Vec<Step> {
    let saved_path = capability_home().join("capabilities").join(relative);
    vec![
        press_secondary(Action::Save),
        settle_when(
            "⌘S 保存后退出编辑态",
            move |studio, _, cx| match page {
                PageId::Skills => skills_state(studio, cx).edit.is_none() && !skills_state(studio, cx).busy,
                PageId::Experts => experts_state(studio, cx).edit.is_none() && !experts_state(studio, cx).busy,
                other => panic!("{other:?} 不在 ⌘S 用例内"),
            },
        ),
        Step::ExpectState(Box::new(move |_, _, _| {
            assert!(
                saved_path.is_file(),
                "⌘S 应把 {name} 正本落盘：{}",
                saved_path.display()
            );
        })),
        settle_when(
            "保存 toast 出现",
            |_, window, _| !window.find_all(ElementId::from("notification")).is_empty(),
        ),
        Step::Snapshot(snapshot),
    ]
}

fn save_and_find_scenario() -> Scenario {
    let mut steps = vec![preset_list_skills(), settle_projects_loaded()];
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend([
        click("点击首个技能卡使页面持焦点", id("entry-card-0")),
        press_secondary(Action::Find),
        Step::ExpectState(expect_search_focused(PageId::Skills)),
        Step::Snapshot("find-focuses-skills-search"),
        click("新建技能", id("skill-new")),
        click("技能标识输入框", id("skill-edit-name")),
        Step::Keystrokes {
            text: "walksaveskill",
        },
        settle_edit_name(PageId::Skills, "walksaveskill"),
    ]);
    steps.extend(settle_saved(
        PageId::Skills,
        "walksaveskill",
        "skills/walksaveskill/SKILL.md",
        "secondary-s-saves-skill",
    ));
    steps.extend(click_sidebar(PageId::Experts));
    steps.extend([
        click("新建专家", id("expert-new")),
        click("专家标识输入框", id("expert-edit-name")),
        Step::Keystrokes {
            text: "walksaveexpert",
        },
        settle_edit_name(PageId::Experts, "walksaveexpert"),
    ]);
    steps.extend(settle_saved(
        PageId::Experts,
        "walksaveexpert",
        "experts/walksaveexpert.md",
        "secondary-s-saves-expert",
    ));
    steps.extend([
        click("点击首个专家卡使页面持焦点", id("entry-card-0")),
        press_secondary(Action::Find),
        Step::ExpectState(expect_search_focused(PageId::Experts)),
        Step::Snapshot("find-focuses-experts-search"),
    ]);
    steps.extend(click_sidebar(PageId::Integration));
    steps.extend([
        press_secondary(Action::Find),
        Step::ExpectState(expect_search_focused(PageId::Integration)),
        Step::Snapshot("find-focuses-integration-search"),
    ]);
    steps.extend(super::ledger::nav_to_ledger());
    steps.extend([
        press_secondary(Action::Find),
        Step::ExpectState(expect_search_focused(PageId::Ledger)),
        Step::Snapshot("find-focuses-ledger-search"),
    ]);
    scenario("keyboard-save-and-find", steps)
}

fn tree_search_find_scenario() -> Scenario {
    let mut steps = vec![
        fixture_act("左树 ⌘F 夹具", &[], build_tree_fixture),
        Step::Act {
            describe: "壳层左树重读内核",
            action: Box::new(|studio, _, cx| studio.update(cx, Studio::reload_tree)),
        },
    ];
    steps.push(settle_when("总览页在场且左树 roadmap 行出现", |studio, window, _| {
        studio.current_page() == PageId::Overview
            && window.try_find(ElementId::from("tree-rm-kb-rm")).is_some()
    }));
    steps.extend([
        press_secondary(Action::Find),
        Step::ExpectState(expect_tree_search_focused()),
        Step::Snapshot("find-focuses-tree-search"),
        Step::Keystrokes { text: "down" },
        Step::ExpectState(expect_tree_search_focused()),
        Step::ExpectState(expect_tree_selection(Some(TreeRowKey::Overview))),
        click("点击 roadmap 行使左树持焦点", id("tree-rm-kb-rm")),
        Step::ExpectState(expect_highlight("tree-rm-kb-rm", TreeRowKey::Roadmap("kb-rm".to_owned()))),
    ]);
    steps.push(settle_when("roadmap 页已打开", |studio, _, _| {
        studio.current_page() == PageId::RoadmapXray
    }));
    steps.extend([
        press_secondary(Action::Find),
        Step::ExpectState(expect_tree_search_focused()),
        Step::Snapshot("find-focuses-tree-search-roadmap"),
        click("点击 roadmap 行回到树", id("tree-rm-kb-rm")),
        Step::Keystrokes { text: "enter" },
        settle_when("Enter 展开 roadmap 分支", |_, window, _| {
            window.try_find(ElementId::from("tree-ms-kb-rm-1")).is_some()
        }),
        Step::Keystrokes { text: "down" },
        settle_highlight_in_view(),
        Step::Keystrokes { text: "enter" },
        settle_when("Enter 展开里程碑分支", |_, window, _| {
            window.try_find(ElementId::from("tree-spec-kb-spec")).is_some()
        }),
        Step::Keystrokes { text: "down" },
        settle_highlight_in_view(),
        Step::ExpectState(expect_highlight(
            "tree-spec-kb-spec",
            TreeRowKey::Spec {
                slug: "kb-spec".to_owned(),
                standalone: false,
            },
        )),
        Step::Keystrokes { text: "enter" },
        Step::ExpectState(expect_spec_opened()),
        press_secondary(Action::Find),
        Step::ExpectState(expect_tree_search_focused()),
        Step::Snapshot("find-focuses-tree-search-spec"),
    ]);
    scenario("find-focuses-tree-search", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        nav_history_scenario(),
        command_palette_scenario(),
        panel_toggle_scenario(),
        list_navigation_scenario(),
        experts_list_scenario(),
        tree_navigation_scenario(),
        save_and_find_scenario(),
        tree_search_find_scenario(),
    ]
}
