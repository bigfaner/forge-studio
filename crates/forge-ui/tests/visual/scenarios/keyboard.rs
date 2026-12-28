//! 键盘走查：顶栏后退/前进按钮无历史时禁用、切页后启用并点击回退，
//! 快捷键沿历史前进/后退，脏编辑态回退先弹离开确认；⌘K 快速跳转面板在
//! 任意页打开并聚焦输入、键入过滤、回车直达；⌘B / ⌘⇧B 切换左树与右栏零竖条收起/展开；
//! 技能 / 专家列表持焦点时 ↑ / ↓ 移动焦点并滚入视口、Enter 打开，搜索框内的方向键归输入框。

use std::cell::RefCell;
use std::rc::Rc;

use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::shell::NavDirection;
use forge_ui::shell::shortcuts::Action;
use forge_ui::shell::secondary_keystroke_source;
use forge_ui::shell::command_palette::keystroke_source;
use forge_ui::skills_page::SkillView;
use gpui_kit::component::IndexPath;
use gpui_kit::test::TestWindowExt as _;
use forge_ui::Studio;
use gpui_kit::{App, ElementId, Point, SharedString, Window, px};

use super::support::{
    capability_home, click, click_sidebar, experts_state, scenario, settle_projects_loaded,
    skills_state,
};
use crate::harness::{Expect, Scenario, Step, frame, id, probe_point, settle_when};

fn palette_row_labels(window: &Window) -> Vec<String> {
    (0..64)
        .filter_map(|row| window.try_find(IndexPath::new(row)))
        .filter_map(|row| row.label().map(str::to_owned))
        .collect()
}

/// 面板在场：`Command` 容器可见、输入框持有窗口焦点、可见行含期望标签。
/// 列表是虚拟化的，只对首屏行做包含断言，不做全量相等。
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

/// 取顶栏图标钮中心的像素颜色：禁用态走 muted 半透明前景，启用态走正常前景。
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

/// 经真实入口进入脏编辑态：点新建 → 技能标识框键入名称。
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

fn command_palette_scenario() -> Scenario {
    let mut steps = vec![settle_projects_loaded()];
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend([
        settle_when("技能页收敛", |studio, _, _| {
            studio.current_page() == PageId::Skills
        }),
        Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
            assert!(
                window.find(ElementId::from("palette-trigger")).visible(),
                "顶栏常驻 ⌘K 按钮"
            );
            assert!(
                window.try_find(ElementId::from("command")).is_none(),
                "未按 ⌘K 前无面板"
            );
        })),
        press_palette_key(),
        settle_when("⌘K 面板在场且收敛", |_, window, _| {
            window
                .try_find(ElementId::from("command"))
                .is_some_and(|command| command.visible())
                && window.try_find(IndexPath::new(0)).is_some()
        }),
        Step::ExpectState(expect_palette([
            "概览走查项目",
            "切换到 首屏走查项目乙",
            "项目概览",
            "Bug 台账",
            "Agent · 集成总览",
            "Agent · 技能",
            "Agent · 专家",
            "Agent · MCP",
        ])),
        Step::Snapshot("command-palette-open"),
        Step::Keystrokes { text: "s e t" },
        settle_when("键入过滤后只剩设置", |_, window, _| {
            let rows = palette_row_labels(window);
            rows.len() == 1 && rows[0] == "设置"
        }),
        Step::ExpectState(expect_palette(["设置"])),
        Step::Snapshot("command-palette-filtered"),
        Step::Keystrokes { text: "enter" },
        settle_when("回车直达设置页且面板退场", |studio, window, _| {
            studio.current_page() == PageId::Settings
                && window.try_find(ElementId::from("command")).is_none()
        }),
        Step::ExpectState(Box::new(|studio: &Studio, window: &Window, _: &App| {
            assert!(
                window.try_find(ElementId::from("command")).is_none(),
                "确认后面板关闭"
            );
            assert!(!studio.palette_open(), "壳层面板态随显示收口");
            assert!(
                studio.can_go(NavDirection::Back),
                "面板跳转经 1.2 历史栈"
            );
        })),
        Step::Snapshot("command-palette-jumped"),
        press_palette_key(),
        settle_when("再次 ⌘K 打开面板", |_, window, _| {
            window
                .try_find(ElementId::from("command"))
                .is_some_and(|command| command.visible())
        }),
        Step::Keystrokes { text: "escape" },
        settle_when("Esc 关闭面板", |_, window, _| {
            window.try_find(ElementId::from("command")).is_none()
        }),
        Step::ExpectState(Box::new(|studio: &Studio, _: &Window, _: &App| {
            assert_eq!(studio.current_page(), PageId::Settings, "Esc 不导航");
            assert!(!studio.palette_open());
        })),
    ]);
    scenario("keyboard-command-palette", steps)
}

/// 1.1 `secondary` 系键位（⌘B / ⌘⇧B）按键，键位源与 `bind_keys` 注册同源。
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

/// 左树与右栏的显示态：收起 = 零宽 / 不在场，与壳层折叠位一致。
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
    ];
    scenario("keyboard-panel-toggles", steps)
}

/// 预置 16 个自定义技能，让技能列表溢出视口以验证焦点项滚动跟随。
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

/// 等到当前选中项（即列表焦点项）滚入列表视口。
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

fn experts_list_scenario() -> Scenario {
    let mut steps = vec![settle_projects_loaded()];
    steps.extend(click_sidebar(PageId::Experts));
    steps.extend([
        click("点击首个专家卡使列表持焦点", id("entry-card-0")),
        Step::Keystrokes { text: "down" },
        settle_focus_in_view("expert-list", || entry_names(catalog::experts()), experts_selected),
        Step::ExpectState(Box::new(|studio: &Studio, window: &Window, cx: &App| {
            let names = entry_names(catalog::experts());
            assert_eq!(
                selected_ix(experts_state(studio, cx).selected.as_deref(), &names),
                Some(1),
                "专家列表 ↓ 焦点落到第二项"
            );
            assert!(card_in_view(window, "expert-list", 1));
        })),
        Step::Snapshot("experts-list-focus-down"),
    ]);
    scenario("keyboard-experts-list-navigation", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        nav_history_scenario(),
        command_palette_scenario(),
        panel_toggle_scenario(),
        list_navigation_scenario(),
        experts_list_scenario(),
    ]
}
