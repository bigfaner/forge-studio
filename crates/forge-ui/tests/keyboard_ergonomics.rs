//! 桌面键鼠：`TestAppContext` 起真实窗口与焦点树，逐组验证 6 组快捷键与焦点仲裁。

#![expect(clippy::expect_used, reason = "夹具与断言失败即红，不静默降级")]
#![expect(clippy::panic, reason = "夹具与断言失败即红，不静默降级")]
#![expect(
    clippy::default_trait_access,
    reason = "装载器类型未经 crate 根 re-export，按既有壳测试口径写 Default"
)]

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use forge_infra::ports::Clock;
use forge_spec::milestone::CreateMilestoneInput;
use forge_spec::roadmap::CreateRoadmapInput;
use forge_spec::service::SpecService;
use forge_ui::Studio;
use forge_ui::common::{dialog_stack, wire::TreeRowKey};

#[path = "support/project_seed.rs"]
mod project_seed;
use forge_ui::experts_page::{ExpertView, ExpertsPage};
use forge_ui::pages::PageId;
use forge_ui::shell::NavDirection;
use forge_ui::shell::shortcuts::Action;
use forge_ui::skills_page::SkillsPage;
use forge_ui::studio_read::{
    StudioReaderHandle, list_projects, production_reader, stderr_diag_sink,
};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Entity, FocusHandle, Keystroke, ParentElement as _, SharedString,
    TestAppContext, WindowHandle, div, px,
};

const ISOLATED_MARKER: &str = "FORGE_KEYBOARD_ERGONOMICS_ISOLATED";

struct WallClock;

impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc::now()
    }
}

fn open_studio(home: &Path, cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<Studio>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
    });
    let reader = production_reader(home);
    let mut studio = None;
    let window = cx.open_window(gpui_kit::size(px(1440.), px(1000.)), |window, cx| {
        let entity = cx.new(|cx| {
            Studio::with_loaders_at(
                home,
                Arc::new(|_, _| Default::default()),
                Arc::new(|root, reader| list_projects(root, &reader, stderr_diag_sink())),
                Arc::new(|_, _| Default::default()),
                Arc::new(|reader, key| {
                    forge_ui::pages::project::tree_source::load_tree_rail(
                        reader,
                        key,
                        stderr_diag_sink(),
                    )
                }),
                cx,
            )
        });
        studio = Some(entity.clone());
        Root::new(entity, window, cx)
    });
    let studio = studio.expect("壳实体应在开窗时构造");
    cx.update(|cx| cx.set_global(StudioReaderHandle(Arc::clone(&reader))));
    cx.run_until_parked();
    (window, studio)
}

fn render(window: WindowHandle<Root>, cx: &mut TestAppContext) {
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .expect("渲染窗口");
    cx.run_until_parked();
}

fn open_page(
    page: PageId,
    window: WindowHandle<Root>,
    studio: &Entity<Studio>,
    cx: &mut TestAppContext,
) {
    studio.update(cx, |studio, cx| {
        studio.open_page(page);
        cx.notify();
    });
    render(window, cx);
    render(window, cx);
}

fn press(window: WindowHandle<Root>, source: &str, cx: &mut TestAppContext) {
    cx.update_window(window.into(), |_, window, cx| {
        let key = Keystroke::parse_with_os(source, cx.platform_info().os)
            .unwrap_or_else(|_| panic!("按键 {source} 应是合法 keystroke"));
        window.dispatch_keystroke(key, cx);
        window.render_frame(cx);
    })
    .expect("按键分发");
    cx.run_until_parked();
}

fn press_secondary(action: Action, window: WindowHandle<Root>, cx: &mut TestAppContext) {
    let source = match action {
        Action::CommandPalette => "secondary-k",
        Action::ToggleLeftPanel => "secondary-b",
        Action::ToggleRightPanel => "secondary-shift-b",
        Action::Save => "secondary-s",
        Action::Find => "secondary-f",
        Action::Refresh => "secondary-r",
        Action::Back if cfg!(target_os = "macos") => "secondary-[",
        Action::Forward if cfg!(target_os = "macos") => "secondary-]",
        Action::Back => "alt-left",
        Action::Forward => "alt-right",
    };
    press(window, source, cx);
}

fn has_dialog(window: WindowHandle<Root>, cx: &mut TestAppContext) -> bool {
    cx.update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
        .expect("读对话框态")
}

fn current_page(studio: &Entity<Studio>, cx: &mut TestAppContext) -> PageId {
    studio.read_with(cx, |studio, _| studio.current_page())
}

fn skills_page(studio: &Entity<Studio>, cx: &mut TestAppContext) -> Entity<SkillsPage> {
    studio
        .read_with(cx, |studio, _| studio.page_view(PageId::Skills))
        .expect("技能页已挂载")
        .downcast::<SkillsPage>()
        .expect("技能页类型匹配")
}

fn experts_page(studio: &Entity<Studio>, cx: &mut TestAppContext) -> Entity<ExpertsPage> {
    studio
        .read_with(cx, |studio, _| studio.page_view(PageId::Experts))
        .expect("专家页已挂载")
        .downcast::<ExpertsPage>()
        .expect("专家页类型匹配")
}

fn experts_selected(studio: &Entity<Studio>, cx: &mut TestAppContext) -> Option<usize> {
    experts_page(studio, cx).read_with(cx, |page, _| {
        let entries = page.scan_entries();
        let visible = page.state().visible(&entries);
        page.state()
            .selected
            .as_ref()
            .and_then(|name| visible.iter().position(|entry| &entry.name == name))
    })
}

fn experts_visible_count(studio: &Entity<Studio>, cx: &mut TestAppContext) -> usize {
    experts_page(studio, cx).read_with(cx, |page, _| {
        page.state().visible(&page.scan_entries()).len()
    })
}

fn skills_selected(studio: &Entity<Studio>, cx: &mut TestAppContext) -> Option<usize> {
    skills_page(studio, cx).read_with(cx, |page, _| {
        let entries = page.scan_entries();
        let visible = page.state().visible(&entries);
        page.state()
            .selected
            .as_ref()
            .and_then(|name| visible.iter().position(|entry| &entry.name == name))
    })
}

fn skills_visible_count(studio: &Entity<Studio>, cx: &mut TestAppContext) -> usize {
    skills_page(studio, cx).read_with(cx, |page, _| {
        page.state().visible(&page.scan_entries()).len()
    })
}

fn skills_editing(studio: &Entity<Studio>, cx: &mut TestAppContext) -> bool {
    skills_page(studio, cx).read_with(cx, |page, _| page.is_editing())
}

fn click(window: WindowHandle<Root>, id: &'static str, cx: &mut TestAppContext) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
        window.render_frame(cx);
    })
    .expect("点击元素");
    cx.run_until_parked();
}

fn focus_skills_search(
    window: WindowHandle<Root>,
    studio: &Entity<Studio>,
    cx: &mut TestAppContext,
) {
    click(window, "skills-search-input", cx);
    let expected = skills_page(studio, cx).read_with(cx, SkillsPage::search_focus_handle);
    let focused = cx
        .update_window(window.into(), |_, window, cx| window.focused(cx))
        .expect("读焦点");
    assert_eq!(focused, Some(expected), "技能搜索框应持有焦点");
}

fn begin_dirty_skill_edit(
    window: WindowHandle<Root>,
    studio: &Entity<Studio>,
    cx: &mut TestAppContext,
) {
    let page = skills_page(studio, cx);
    cx.update_window(window.into(), |_, window, cx| {
        page.update(cx, |page, cx| page.begin_new(window, cx));
        window.render_frame(cx);
        window.click("skill-edit-source", cx);
        window.input("# 未保存技能", cx);
        window.render_frame(cx);
    })
    .expect("进入脏编辑态");
    cx.run_until_parked();
    assert!(skills_dirty(studio, cx), "键入后进入未保存态");
}

fn skills_dirty(studio: &Entity<Studio>, cx: &mut TestAppContext) -> bool {
    skills_page(studio, cx).read_with(cx, |page, _| page.has_unsaved_changes())
}

fn assert_shortcuts_blocked_by_modal(
    window: WindowHandle<Root>,
    studio: &Entity<Studio>,
    cx: &mut TestAppContext,
) {
    let (page, left, right, can_back) = studio.read_with(cx, |studio, _| {
        (
            studio.current_page(),
            studio.left_tree_collapsed(),
            studio.right_drawer_collapsed(),
            studio.can_go(NavDirection::Back),
        )
    });
    let focused = cx
        .update_window(window.into(), |_, window, cx| window.focused(cx))
        .expect("读焦点");
    let palette_open = studio.read_with(cx, |studio, _| studio.palette_open());

    let can_forward = studio.read_with(cx, |studio, _| studio.can_go(NavDirection::Forward));
    let draft = skills_page(studio, cx).read_with(cx, |page, _| page.state().edit.clone());
    let dirty = skills_dirty(studio, cx);
    for action in [
        Action::ToggleLeftPanel,
        Action::ToggleRightPanel,
        Action::CommandPalette,
        Action::Find,
        Action::Back,
        Action::Forward,
        Action::Save,
    ] {
        press_secondary(action, window, cx);
        assert!(has_dialog(window, cx), "{action:?} 应保留模态");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.left_tree_collapsed(), left, "{action:?}");
            assert_eq!(studio.right_drawer_collapsed(), right, "{action:?}");
            assert_eq!(studio.palette_open(), palette_open, "{action:?}");
            assert_eq!(studio.current_page(), page, "{action:?}");
            assert_eq!(studio.can_go(NavDirection::Back), can_back, "{action:?}");
            assert_eq!(
                studio.can_go(NavDirection::Forward),
                can_forward,
                "{action:?}"
            );
        });
        assert_focused(window, focused.as_ref(), "模态焦点不变", cx);
        assert_eq!(skills_dirty(studio, cx), dirty, "{action:?}");
        assert_eq!(
            skills_page(studio, cx).read_with(cx, |page, _| page.state().edit.clone()),
            draft,
            "{action:?}"
        );
    }
}

#[gpui_kit::test]
fn secondary_k_opens_palette_and_enter_jumps_to_the_highlighted_row(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);

    press_secondary(Action::CommandPalette, window, cx);
    assert!(has_dialog(window, cx), "⌘K 打开命令面板");
    assert_eq!(current_page(&studio, cx), PageId::Skills, "打开面板不导航");
    let focus = studio
        .read_with(cx, Studio::palette_focus_handle)
        .expect("面板输入");
    assert_focused(window, Some(&focus), "面板输入框持焦点", cx);

    press(window, "down", cx);
    assert_eq!(current_page(&studio, cx), PageId::Skills);
    assert!(has_dialog(window, cx));
    press(window, "enter", cx);
    assert_eq!(
        current_page(&studio, cx),
        PageId::Ledger,
        "↓ + Enter 直达第二行 Bug 台账"
    );
    assert!(!has_dialog(window, cx), "确认后面板关闭");
    studio.read_with(cx, |studio, _| {
        assert!(!studio.palette_open());
        assert!(studio.can_go(NavDirection::Back), "面板跳转经历史栈");
    });

    press_secondary(Action::CommandPalette, window, cx);
    assert!(has_dialog(window, cx), "再次 ⌘K 打开");
    press(window, "escape", cx);
    assert!(!has_dialog(window, cx), "Esc 关闭面板");
    assert_eq!(
        current_page(&studio, cx),
        PageId::Ledger,
        "Esc 关面板不导航"
    );
}

#[gpui_kit::test]
fn secondary_brackets_walk_history_back_and_forward(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    assert_eq!(current_page(&studio, cx), PageId::Overview);
    studio.read_with(cx, |studio, _| {
        assert!(!studio.can_go(NavDirection::Back));
        assert!(!studio.can_go(NavDirection::Forward));
    });
    open_page(PageId::Skills, window, &studio, cx);
    open_page(PageId::Experts, window, &studio, cx);

    press_secondary(Action::Back, window, cx);
    assert_eq!(current_page(&studio, cx), PageId::Skills, "⌘[ 后退一页");
    press_secondary(Action::Back, window, cx);
    assert_eq!(
        current_page(&studio, cx),
        PageId::Overview,
        "再按 ⌘[ 退到起点"
    );
    studio.read_with(cx, |studio, _| assert!(!studio.can_go(NavDirection::Back)));

    press_secondary(Action::Forward, window, cx);
    assert_eq!(current_page(&studio, cx), PageId::Skills, "⌘] 前进一页");
    press_secondary(Action::Forward, window, cx);
    assert_eq!(
        current_page(&studio, cx),
        PageId::Experts,
        "再按 ⌘] 回到最新页"
    );
    studio.read_with(cx, |studio, _| {
        assert!(!studio.can_go(NavDirection::Forward));
    });
}

fn assert_rail_collapsed(window: WindowHandle<Root>, collapsed: bool, cx: &mut TestAppContext) {
    render(window, cx);
    cx.update_window(window.into(), |_, window, _| {
        assert_eq!(
            window.find("tree-rail").bounds().size.width == px(0.),
            collapsed
        );
    })
    .expect("左树宽度");
}

#[gpui_kit::test]
fn secondary_b_and_shift_b_collapse_and_expand_both_drawers(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    project_seed::seed_project_row(home.path(), "panels", "panels", "抽屉项目");
    let (window, studio) = open_studio(home.path(), cx);
    render(window, cx);
    render(window, cx);
    studio.read_with(cx, |studio, _| {
        assert!(!studio.left_tree_collapsed());
        assert!(!studio.right_drawer_collapsed());
    });

    assert_rail_collapsed(window, false, cx);
    press_secondary(Action::ToggleLeftPanel, window, cx);
    assert_rail_collapsed(window, true, cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.left_tree_collapsed(), "⌘B 收起左树");
        assert!(!studio.right_drawer_collapsed());
    });
    press_secondary(Action::ToggleLeftPanel, window, cx);
    assert_rail_collapsed(window, false, cx);
    studio.read_with(cx, |studio, _| {
        assert!(!studio.left_tree_collapsed(), "再按 ⌘B 展开");
    });

    assert_visible(window, "ov-inspector", true, cx);
    press_secondary(Action::ToggleRightPanel, window, cx);
    assert_visible(window, "ov-inspector", false, cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.right_drawer_collapsed(), "⌘⇧B 收起右抽屉");
        assert!(!studio.left_tree_collapsed());
    });
    press_secondary(Action::ToggleRightPanel, window, cx);
    assert_visible(window, "ov-inspector", true, cx);
    studio.read_with(cx, |studio, _| {
        assert!(!studio.right_drawer_collapsed(), "再按 ⌘⇧B 展开");
    });
}

#[gpui_kit::test]
fn arrow_keys_move_list_focus_and_scroll_into_view(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);
    let count = skills_visible_count(&studio, cx);
    assert!(count >= 2, "断言需至少两项，实际 {count} 项");

    click(window, "entry-card-0", cx);
    assert_eq!(skills_selected(&studio, cx), Some(0));
    press(window, "down", cx);
    assert_eq!(skills_selected(&studio, cx), Some(1), "↓ 下移焦点");
    assert_card_inside_list(window, "skill-list", 1, cx);
    press(window, "up", cx);
    assert_eq!(skills_selected(&studio, cx), Some(0), "↑ 上移焦点");
    press(window, "up", cx);
    assert_eq!(
        skills_selected(&studio, cx),
        Some(count - 1),
        "顶端回绕到末项"
    );

    assert_card_inside_list(window, "skill-list", count - 1, cx);
}

#[gpui_kit::test]
fn tree_enter_expands_and_opens_the_keyboard_selected_milestone(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    project_seed::seed_project_row(home.path(), "keyboard", "keyboard", "键盘项目");
    let conn = forge_compose::open_forge_db(home.path(), &WallClock).expect("建库");
    let specs = SpecService::from_shared(conn);
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: "keyboard".to_owned(),
                slug: "keyboard-roadmap".to_owned(),
                title: "键盘路线图".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("路线图");
    let milestone = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id,
                title: "键盘里程碑".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("里程碑");
    let (window, studio) = open_studio(home.path(), cx);
    render(window, cx);
    render(window, cx);
    click(window, "tree-rm-keyboard-roadmap", cx);
    let rail = studio
        .read_with(cx, |studio, _| studio.rail())
        .expect("真实左树");
    assert_eq!(
        rail.read_with(cx, |rail, _| rail.selected().cloned()),
        Some(TreeRowKey::Roadmap("keyboard-roadmap".into()))
    );
    assert_visible(window, "tree-ms-keyboard-roadmap-1", false, cx);
    press(window, "enter", cx);
    assert_visible(window, "tree-ms-keyboard-roadmap-1", true, cx);
    press(window, "down", cx);
    let target = TreeRowKey::Milestone {
        roadmap: "keyboard-roadmap".into(),
        id: milestone.id.clone(),
    };
    assert_eq!(
        rail.read_with(cx, |rail, _| rail.selected().cloned()),
        Some(target.clone())
    );
    press(window, "up", cx);
    assert_eq!(
        rail.read_with(cx, |rail, _| rail.selected().cloned()),
        Some(TreeRowKey::Roadmap("keyboard-roadmap".into()))
    );
    press(window, "down", cx);
    assert_eq!(
        rail.read_with(cx, |rail, _| rail.selected().cloned()),
        Some(target)
    );
    press(window, "enter", cx);
    assert!(studio.read_with(cx, |studio, _| matches!(studio.nav_stack().last(), Some(forge_ui::pages::NavTarget::Milestone { id, .. }) if id == &milestone.id)));
}

#[gpui_kit::test]
fn tree_cross_zone_click_keeps_page_and_highlight_consistent(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    project_seed::seed_project_row(home.path(), "keyboard", "keyboard", "键盘项目");
    let conn = forge_compose::open_forge_db(home.path(), &WallClock).expect("建库");
    let specs = SpecService::from_shared(conn);
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: "keyboard".to_owned(),
                slug: "keyboard-roadmap".to_owned(),
                title: "键盘路线图".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("路线图");
    let milestone = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id,
                title: "键盘里程碑".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("里程碑");
    let (window, studio) = open_studio(home.path(), cx);
    render(window, cx);
    render(window, cx);

    click(window, "tree-rm-keyboard-roadmap", cx);
    let rail = studio
        .read_with(cx, |studio, _| studio.rail())
        .expect("真实左树");
    assert_eq!(
        rail.read_with(cx, |rail, _| rail.selected().cloned()),
        Some(TreeRowKey::Roadmap("keyboard-roadmap".into()))
    );

    click(window, "tree-overview", cx);
    assert_eq!(current_page(&studio, cx), PageId::Overview);
    assert_eq!(
        rail.read_with(cx, |rail, _| rail.selected().cloned()),
        Some(TreeRowKey::Overview)
    );
    assert!(rail.read_with(cx, |rail, cx| rail.selected_row_id(cx).is_none()));

    press(window, "enter", cx);
    assert_eq!(current_page(&studio, cx), PageId::Overview);
    assert_eq!(
        rail.read_with(cx, |rail, _| rail.selected().cloned()),
        Some(TreeRowKey::Overview)
    );

    click(window, "tree-ledger", cx);
    assert_eq!(current_page(&studio, cx), PageId::Ledger);
    assert_eq!(
        rail.read_with(cx, |rail, _| rail.selected().cloned()),
        Some(TreeRowKey::Ledger)
    );
    assert!(rail.read_with(cx, |rail, cx| rail.selected_row_id(cx).is_none()));

    press(window, "down", cx);
    assert_eq!(
        rail.read_with(cx, |rail, _| rail.selected().cloned()),
        Some(TreeRowKey::Roadmap("keyboard-roadmap".into()))
    );
    press(window, "enter", cx);
    press(window, "down", cx);
    press(window, "enter", cx);
    assert!(studio.read_with(cx, |studio, _| matches!(
        studio.nav_stack().last(),
        Some(forge_ui::pages::NavTarget::Milestone { id, .. }) if id == &milestone.id
    )));
}

fn card_inside_list(window: &mut gpui_kit::Window, list_id: &'static str, ix: usize) -> bool {
    let list = window.find(list_id).bounds();
    let card = window
        .find(gpui_kit::ElementId::from(SharedString::from(format!(
            "entry-card-{ix}"
        ))))
        .bounds();
    card.origin.y >= list.origin.y
        && card.origin.y + card.size.height <= list.origin.y + list.size.height
}

fn assert_card_inside_list(
    window: WindowHandle<Root>,
    list_id: &'static str,
    ix: usize,
    cx: &mut TestAppContext,
) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let list = window.find(list_id).bounds();
        let card = window
            .find(gpui_kit::ElementId::from(SharedString::from(format!(
                "entry-card-{ix}"
            ))))
            .bounds();
        assert!(
            card.origin.y >= list.origin.y
                && card.origin.y + card.size.height <= list.origin.y + list.size.height,
            "焦点项 {ix} 应滚入视口：list {list:?} card {card:?}"
        );
    })
    .expect("焦点项视口断言");
}

#[gpui_kit::test]
fn arrows_and_enter_inside_input_and_textarea_stay_with_the_field(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);
    click(window, "entry-card-0", cx);
    assert_eq!(skills_selected(&studio, cx), Some(0));

    begin_dirty_skill_edit(window, &studio, cx);
    focus_skills_search(window, &studio, cx);
    let search = skills_page(&studio, cx).read_with(cx, SkillsPage::search_focus_handle);
    let before = focused_field(window, cx);
    assert!(!before.1, "搜索框为单行 Input");
    for key in ["down", "up", "enter"] {
        press(window, key, cx);
        assert_eq!(skills_selected(&studio, cx), Some(0), "{key}");
        assert_focused(window, Some(&search), key, cx);
        assert_eq!(focused_field(window, cx), before, "{key}");
        assert!(skills_editing(&studio, cx), "{key}");
        assert!(skills_dirty(&studio, cx), "{key}");
        assert!(!has_dialog(window, cx), "{key}");
    }

    assert_textarea_keeps_arrow_and_enter_keys(window, &studio, cx);

    press_secondary(Action::CommandPalette, window, cx);
    assert!(has_dialog(window, cx), "焦点在 Textarea 内 ⌘K 仍响应");
    press(window, "escape", cx);
    assert!(!has_dialog(window, cx), "焦点在 Textarea 内 Esc 仍关闭面板");
    assert!(skills_editing(&studio, cx), "关面板不退出编辑态");
}

fn assert_textarea_keeps_arrow_and_enter_keys(
    window: WindowHandle<Root>,
    studio: &Entity<Studio>,
    cx: &mut TestAppContext,
) {
    click(window, "skill-edit-source", cx);
    let before = focused_field(window, cx);
    assert!(before.1, "Textarea 持有真实输入焦点");
    for key in ["down", "up", "enter"] {
        press(window, key, cx);
        assert_eq!(skills_selected(studio, cx), Some(0), "{key}");
        assert!(skills_editing(studio, cx), "{key}");
        assert!(!has_dialog(window, cx), "{key}");
        let after = focused_field(window, cx);
        assert_eq!(after.0, before.0, "{key} 焦点保持");
        assert!(after.1);
        if key == "enter" {
            assert_eq!(
                after.2.matches('\n').count(),
                before.2.matches('\n').count() + 1
            );
        } else {
            assert_eq!(after.2, before.2, "{key}");
        }
    }
}

fn focused_field(
    window: WindowHandle<Root>,
    cx: &mut TestAppContext,
) -> (FocusHandle, bool, SharedString) {
    cx.update_window(window.into(), |_, window, cx| {
        let field = window.focused_input(cx).expect("真实输入框持焦点");
        (
            field.focus_handle(cx),
            field.as_textarea().is_some(),
            field.value(cx),
        )
    })
    .expect("读取输入框")
}

fn assert_focused(
    window: WindowHandle<Root>,
    expected: Option<&FocusHandle>,
    what: &str,
    cx: &mut TestAppContext,
) {
    let focused = cx
        .update_window(window.into(), |_, window, cx| window.focused(cx))
        .expect("读焦点");
    assert_eq!(focused.as_ref(), expected, "{what}");
}

fn assert_visible(
    window: WindowHandle<Root>,
    id: &'static str,
    expected: bool,
    cx: &mut TestAppContext,
) {
    render(window, cx);
    cx.update_window(window.into(), |_, window, _| {
        assert_eq!(
            window.try_find(id).is_some_and(|element| element.visible()),
            expected,
            "{id}"
        );
    })
    .expect("检查可见控件");
}

#[gpui_kit::test]
fn escape_unwinds_dialog_stack_then_input_and_dirty_edit_then_overview_drawer(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);

    begin_dirty_skill_edit(window, &studio, cx);

    let reopened = Rc::new(std::cell::Cell::new(0_u32));
    let hit = Rc::clone(&reopened);
    cx.update_window(window.into(), |_, window, cx| {
        dialog_stack::clear_in(cx);
        window.open_dialog(cx, |dialog, _, _| dialog.title("来源弹窗").child(div()));
        window.render_frame(cx);
        window.close_dialog(cx);
        dialog_stack::push_frame(cx, move |window, cx| {
            hit.set(hit.get() + 1);
            window.open_dialog(cx, |dialog, _, _| dialog.title("来源弹窗").child(div()));
        });
        window.open_dialog(cx, |dialog, _, _| dialog.title("目标弹窗").child(div()));
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
    })
    .expect("压栈打开目标弹窗");

    press(window, "escape", cx);
    assert_eq!(reopened.get(), 1, "Esc 先退弹窗返回栈：回到来源弹窗");
    assert!(has_dialog(window, cx), "来源弹窗在场");
    assert!(skills_dirty(&studio, cx));

    press(window, "escape", cx);
    assert!(!has_dialog(window, cx), "无返回栈时 Esc 关闭顶层弹窗");
    assert!(skills_editing(&studio, cx));
    assert!(skills_dirty(&studio, cx));

    focus_skills_search(window, &studio, cx);
    press(window, "escape", cx);
    let search_focus = skills_page(&studio, cx).read_with(cx, SkillsPage::search_focus_handle);
    let focused = cx
        .update_window(window.into(), |_, window, cx| window.focused(cx))
        .expect("读焦点");
    assert_ne!(focused, Some(search_focus), "Esc 退输入框：搜索框失焦");
    assert!(!has_dialog(window, cx));
    assert!(skills_editing(&studio, cx));
    assert!(skills_dirty(&studio, cx));

    press(window, "escape", cx);
    assert!(has_dialog(window, cx), "脏编辑态 Esc 先弹放弃确认");
    assert!(skills_editing(&studio, cx), "确认前停留编辑态");
    click(window, "unsaved-guard-discard", cx);
    assert!(!skills_editing(&studio, cx), "确认后退出编辑态");
    assert!(!has_dialog(window, cx));
    open_page(PageId::Overview, window, &studio, cx);
    assert_visible(window, "ov-inspector", true, cx);
    press(window, "escape", cx);
    assert_visible(window, "ov-inspector", false, cx);
    assert!(studio.read_with(cx, |studio, _| studio.right_drawer_collapsed()));
}

#[gpui_kit::test]
fn escape_closes_real_agent_select_without_changing_page_state(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);
    click(window, "entry-card-0", cx);
    cx.update_window(window.into(), |_, window, cx| {
        window
            .within("skills-view-seg")
            .click(gpui_kit::ElementId::Integer(2), cx);
        window.render_frame(cx);
    })
    .expect("Agent 渲染视图");
    let before = skills_page(&studio, cx).read_with(cx, |page, _| page.state().clone());
    click(window, "skills-agent-select", cx);
    let row = "list-item-IndexPath(section: 0, row: 0, column: 0)";
    assert_visible(window, row, true, cx);
    press(window, "escape", cx);
    assert_visible(window, row, false, cx);
    assert_eq!(
        skills_page(&studio, cx).read_with(cx, |page, _| page.state().clone()),
        before
    );
}

#[gpui_kit::test]
fn modal_dialog_blocks_shell_shortcuts_except_escape(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);
    open_page(PageId::Experts, window, &studio, cx);
    press_secondary(Action::Back, window, cx);
    assert_eq!(current_page(&studio, cx), PageId::Skills);
    studio.read_with(cx, |studio, _| {
        assert!(studio.can_go(NavDirection::Back));
        assert!(studio.can_go(NavDirection::Forward));
    });
    cx.update_window(window.into(), |_, window, cx| {
        dialog_stack::clear_in(cx);
        window.open_dialog(cx, |dialog, _, _| {
            dialog
                .title("放弃未保存的修改？")
                .w(px(480.))
                .overlay(true)
                .child(div())
        });
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
    })
    .expect("打开模态弹窗");

    assert_shortcuts_blocked_by_modal(window, &studio, cx);
    assert!(has_dialog(window, cx), "被挡下的按键不关弹窗");

    press(window, "escape", cx);
    assert!(!has_dialog(window, cx), "Esc 关闭模态");
    press_secondary(Action::ToggleLeftPanel, window, cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.left_tree_collapsed(), "弹窗关闭后 ⌘B 恢复响应");
    });
}

#[gpui_kit::test]
fn open_command_palette_is_modal_to_other_shortcuts(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);
    press_secondary(Action::CommandPalette, window, cx);
    assert!(has_dialog(window, cx));

    assert_shortcuts_blocked_by_modal(window, &studio, cx);
    assert!(has_dialog(window, cx), "面板仍打开");
}

#[gpui_kit::test]
fn secondary_f_focuses_the_current_page_search(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);
    let search_focus = skills_page(&studio, cx).read_with(cx, SkillsPage::search_focus_handle);
    let before = cx
        .update_window(window.into(), |_, window, cx| window.focused(cx))
        .expect("读焦点");
    assert_ne!(before, Some(search_focus.clone()));

    press_secondary(Action::Find, window, cx);
    let focused = cx
        .update_window(window.into(), |_, window, cx| window.focused(cx))
        .expect("读焦点");
    assert_eq!(focused, Some(search_focus), "⌘F 聚焦技能页搜索框");
}

#[gpui_kit::test]
fn secondary_s_saves_the_dirty_editor_in_isolated_process() {
    let home = tempfile::tempdir().expect("forge 根");
    std::fs::create_dir_all(home.path().join("db").join("forge")).expect("创建临时库目录");
    forge_compose::open_forge_db(home.path(), &WallClock).expect("临时 FORGE_HOME 建库");
    let exe = std::env::current_exe().expect("定位测试可执行文件");
    let status = std::process::Command::new(&exe)
        .arg("--exact")
        .arg("secondary_s_saves_the_dirty_editor")
        .env(ISOLATED_MARKER, "1")
        .env("FORGE_HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("HOME", home.path())
        .status()
        .expect("启动隔离子进程");
    assert!(status.success(), "⌘S 落盘用例在隔离进程内失败");
}

#[gpui_kit::test]
fn secondary_s_saves_the_dirty_editor(cx: &mut TestAppContext) {
    if std::env::var_os(ISOLATED_MARKER).is_none() {
        return;
    }
    let home = forge_ui::catalog::forge_home();
    let (window, studio) = open_studio(&home, cx);
    open_page(PageId::Skills, window, &studio, cx);

    let page = skills_page(&studio, cx);
    cx.update_window(window.into(), |_, window, cx| {
        page.update(cx, |page, cx| page.begin_new(window, cx));
        window.render_frame(cx);
        window.click("skill-edit-name", cx);
        window.input("walksave", cx);
        window.click("skill-edit-source", cx);
        window.input("# 未保存技能", cx);
    })
    .expect("进入新建编辑态并填名");
    cx.run_until_parked();
    assert!(skills_dirty(&studio, cx), "新技能键入后进入未保存态");

    let path = home
        .join("capabilities")
        .join("skills")
        .join("walksave")
        .join("SKILL.md");
    assert!(!path.exists());
    let before = focused_field(window, cx).2;
    cx.update_window(window.into(), |_, window, cx| {
        window.open_dialog(cx, |dialog, _, _| {
            dialog.title("保存拦截").overlay(true).child(div())
        });
        window.render_frame(cx);
    })
    .expect("打开模态");
    assert_shortcuts_blocked_by_modal(window, &studio, cx);
    assert!(!path.exists(), "模态中的保存键不能落盘");
    assert!(skills_dirty(&studio, cx));
    press(window, "escape", cx);
    assert!(!has_dialog(window, cx));
    assert!(skills_dirty(&studio, cx));
    press_secondary(Action::Save, window, cx);
    assert_eq!(
        std::fs::read_to_string(&path).expect("保存正本"),
        before.as_ref()
    );
    assert!(!skills_editing(&studio, cx), "保存后退出编辑态");
}

#[gpui_kit::test]
fn secondary_s_outside_editor_has_no_effect(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);
    assert!(!skills_editing(&studio, cx));
    press_secondary(Action::Save, window, cx);
    assert!(!skills_editing(&studio, cx), "编辑器不在场时 ⌘S 无落点");
    assert_eq!(current_page(&studio, cx), PageId::Skills);
}

#[gpui_kit::test]
fn escape_clean_editor_exits_without_confirmation(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);
    let page = skills_page(&studio, cx);
    cx.update_window(window.into(), |_, window, cx| {
        page.update(cx, |page, cx| page.begin_new(window, cx));
        window.render_frame(cx);
        window.blur(cx);
    })
    .expect("新建干净编辑器");
    assert!(skills_editing(&studio, cx));
    assert!(!skills_dirty(&studio, cx));
    press(window, "escape", cx);
    assert!(!skills_editing(&studio, cx));
    assert!(!has_dialog(window, cx));
}

#[gpui_kit::test]
fn escape_clears_only_current_ledger_filter(cx: &mut TestAppContext) {
    use forge_ui::pages::project::ledger::LedgerPage;
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Ledger, window, &studio, cx);
    let ledger = studio
        .read_with(cx, |studio, _| studio.page_view(PageId::Ledger))
        .expect("台账页")
        .downcast::<LedgerPage>()
        .expect("台账类型");
    cx.update_window(window.into(), |_, window, cx| {
        window
            .within("ledger-status-seg")
            .click(gpui_kit::ElementId::Integer(1), cx);
        window.render_frame(cx);
    })
    .expect("点击状态筛选");
    cx.run_until_parked();
    assert_eq!(
        ledger
            .read_with(cx, |page, _| page.filter().status.clone())
            .as_deref(),
        Some("open")
    );
    click(window, "proj-switch", cx);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.find("proj-pop-content").visible());
    })
    .expect("项目弹层在场");
    press(window, "escape", cx);
    render(window, cx);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find("proj-pop-content").is_none());
    })
    .expect("项目弹层关闭");
    assert_eq!(
        ledger
            .read_with(cx, |page, _| page.filter().status.clone())
            .as_deref(),
        Some("open")
    );
    open_page(PageId::Skills, window, &studio, cx);
    click(window, "entry-card-0", cx);
    press(window, "escape", cx);
    assert_eq!(
        ledger
            .read_with(cx, |page, _| page.filter().status.clone())
            .as_deref(),
        Some("open")
    );
    open_page(PageId::Ledger, window, &studio, cx);
    let current = studio
        .read_with(cx, |studio, _| studio.page_view(PageId::Ledger))
        .expect("新台账页")
        .downcast::<LedgerPage>()
        .expect("台账类型");
    cx.update_window(window.into(), |_, window, cx| {
        window
            .within("ledger-status-seg")
            .click(gpui_kit::ElementId::Integer(2), cx);
        window.render_frame(cx);
    })
    .expect("点击当前状态筛选");
    cx.run_until_parked();
    assert_eq!(
        current
            .read_with(cx, |page, _| page.filter().status.clone())
            .as_deref(),
        Some("fixed")
    );
    press_secondary(Action::Find, window, cx);
    let search = current.read_with(cx, LedgerPage::search_focus_handle);
    assert_focused(window, Some(&search), "台账搜索聚焦", cx);
    press(window, "escape", cx);
    assert_eq!(
        current
            .read_with(cx, |page, _| page.filter().status.clone())
            .as_deref(),
        Some("fixed")
    );
    cx.update_window(window.into(), |_, window, cx| {
        assert!(!search.is_focused(window));
        assert!(!window.has_focused_input(cx));
    })
    .expect("输入层先退");
    press(window, "escape", cx);
    assert!(current.read_with(cx, |page, _| page.filter().status.is_none()));
    assert_eq!(
        ledger
            .read_with(cx, |page, _| page.filter().status.clone())
            .as_deref(),
        Some("open")
    );
}

#[gpui_kit::test]
fn experts_arrow_keys_move_list_focus_and_scroll_into_view_in_isolated_process() {
    let home = tempfile::tempdir().expect("forge 根");
    std::fs::create_dir_all(home.path().join("db").join("forge")).expect("创建临时库目录");
    forge_compose::open_forge_db(home.path(), &WallClock).expect("临时 FORGE_HOME 建库");
    let experts_dir = home.path().join("capabilities").join("experts");
    std::fs::create_dir_all(&experts_dir).expect("创建专家正本目录");
    for ix in 0..16 {
        let name = format!("kb-expert-{ix:02}");
        std::fs::write(
            experts_dir.join(format!("{name}.md")),
            format!(
                "---\nname: {name}\ndescription: 专家列表键盘测试 {ix:02}\n---\n\n正文 {ix:02}\n"
            ),
        )
        .expect("写入专家正本");
    }
    let exe = std::env::current_exe().expect("定位测试可执行文件");
    let status = std::process::Command::new(&exe)
        .arg("--exact")
        .arg("experts_arrow_keys_move_list_focus_and_scroll_into_view")
        .env(ISOLATED_MARKER, "1")
        .env("FORGE_HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("HOME", home.path())
        .status()
        .expect("启动隔离子进程");
    assert!(status.success(), "专家长列表键盘导航用例在隔离进程内失败");
}

#[gpui_kit::test]
fn experts_arrow_keys_move_list_focus_and_scroll_into_view(cx: &mut TestAppContext) {
    if std::env::var_os(ISOLATED_MARKER).is_none() {
        return;
    }
    let home = forge_ui::catalog::forge_home();
    let (window, studio) = open_studio(&home, cx);
    open_page(PageId::Experts, window, &studio, cx);
    let count = experts_visible_count(&studio, cx);
    assert!(
        count >= 16,
        "专家长列表应至少 16 项以溢出视口，实际 {count} 项"
    );

    click(window, "entry-card-0", cx);
    assert_eq!(experts_selected(&studio, cx), Some(0));
    assert_card_inside_list(window, "expert-list", 0, cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            !card_inside_list(window, "expert-list", count - 1),
            "长列表末项初始应溢出视口"
        );
    })
    .expect("初始末项溢出检查");

    press(window, "down", cx);
    assert_eq!(experts_selected(&studio, cx), Some(1), "↓ 下移焦点");
    assert_card_inside_list(window, "expert-list", 1, cx);

    for _ in 0..4 {
        press(window, "down", cx);
    }
    assert_eq!(experts_selected(&studio, cx), Some(5), "连续 ↓ 移至第 5 项");
    assert_card_inside_list(window, "expert-list", 5, cx);

    press(window, "up", cx);
    assert_eq!(experts_selected(&studio, cx), Some(4), "↑ 上移焦点");
    assert_card_inside_list(window, "expert-list", 4, cx);

    for _ in 0..5 {
        press(window, "up", cx);
    }
    assert_eq!(
        experts_selected(&studio, cx),
        Some(count - 1),
        "顶端按 ↑ 回绕到末项"
    );
    assert_card_inside_list(window, "expert-list", count - 1, cx);

    press(window, "down", cx);
    assert_eq!(
        experts_selected(&studio, cx),
        Some(0),
        "末项按 ↓ 回绕到首项"
    );
    assert_card_inside_list(window, "expert-list", 0, cx);

    press(window, "enter", cx);
    experts_page(&studio, cx).read_with(cx, |page, _| {
        assert_eq!(
            page.state().view,
            ExpertView::Source,
            "Enter 打开焦点项源文"
        );
        let names = page.scan_entries();
        let expected = names.first().map(|entry| entry.name.as_str());
        assert_eq!(page.state().selected.as_deref(), expected);
    });
    assert_visible(window, "experts-view-seg-toolbar", true, cx);

    click(window, "experts-search-input", cx);
    press(window, "down", cx);
    press(window, "down", cx);
    assert_eq!(
        experts_selected(&studio, cx),
        Some(0),
        "搜索框内方向键归输入框，不移动专家列表焦点"
    );
}
