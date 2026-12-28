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
use forge_ui::Studio;
use forge_ui::common::dialog_stack;
use forge_ui::pages::PageId;
use forge_ui::shell::command_palette::keystroke_source as palette_keystroke_source;
use forge_ui::shell::shortcuts::Action;
use forge_ui::shell::{
    EscapeExit, EscapeExits, EscapeLayer, NavDirection, secondary_keystroke_source,
};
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
    let window = cx.add_window(|window, cx| {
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
    press(window, &secondary_keystroke_source(action), cx);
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

    press_secondary(Action::ToggleLeftPanel, window, cx);
    press_secondary(Action::ToggleRightPanel, window, cx);
    press_secondary(Action::CommandPalette, window, cx);
    press_secondary(Action::Find, window, cx);
    press(window, &NavDirection::Back.keystroke_source(), cx);
    press(window, &NavDirection::Forward.keystroke_source(), cx);

    studio.read_with(cx, |studio, _| {
        assert_eq!(studio.left_tree_collapsed(), left, "模态在场 ⌘B 不穿透");
        assert_eq!(
            studio.right_drawer_collapsed(),
            right,
            "模态在场 ⌘⇧B 不穿透"
        );
        assert_eq!(studio.palette_open(), palette_open, "模态在场 ⌘K 不穿透");
        assert_eq!(studio.current_page(), page, "模态在场 ⌘[ / ⌘] 不穿透");
        assert_eq!(studio.can_go(NavDirection::Back), can_back, "历史栈原样");
    });
    let after = cx
        .update_window(window.into(), |_, window, cx| window.focused(cx))
        .expect("读焦点");
    assert_eq!(after, focused, "模态在场 ⌘F 不改焦点");
}

#[gpui_kit::test]
fn secondary_k_opens_palette_and_enter_jumps_to_the_highlighted_row(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);

    press(window, &palette_keystroke_source(), cx);
    assert!(has_dialog(window, cx), "⌘K 打开命令面板");
    assert_eq!(current_page(&studio, cx), PageId::Skills, "打开面板不导航");

    press(window, "down", cx);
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

    press(window, &palette_keystroke_source(), cx);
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

    press(window, &NavDirection::Back.keystroke_source(), cx);
    assert_eq!(current_page(&studio, cx), PageId::Skills, "⌘[ 后退一页");
    press(window, &NavDirection::Back.keystroke_source(), cx);
    assert_eq!(
        current_page(&studio, cx),
        PageId::Overview,
        "再按 ⌘[ 退到起点"
    );
    studio.read_with(cx, |studio, _| assert!(!studio.can_go(NavDirection::Back)));

    press(window, &NavDirection::Forward.keystroke_source(), cx);
    assert_eq!(current_page(&studio, cx), PageId::Skills, "⌘] 前进一页");
    press(window, &NavDirection::Forward.keystroke_source(), cx);
    assert_eq!(
        current_page(&studio, cx),
        PageId::Experts,
        "再按 ⌘] 回到最新页"
    );
    studio.read_with(cx, |studio, _| {
        assert!(!studio.can_go(NavDirection::Forward));
    });
}

#[gpui_kit::test]
fn secondary_b_and_shift_b_collapse_and_expand_both_drawers(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    studio.read_with(cx, |studio, _| {
        assert!(!studio.left_tree_collapsed());
        assert!(!studio.right_drawer_collapsed());
    });

    press_secondary(Action::ToggleLeftPanel, window, cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.left_tree_collapsed(), "⌘B 收起左树");
        assert!(!studio.right_drawer_collapsed());
    });
    press_secondary(Action::ToggleLeftPanel, window, cx);
    studio.read_with(cx, |studio, _| {
        assert!(!studio.left_tree_collapsed(), "再按 ⌘B 展开");
    });

    press_secondary(Action::ToggleRightPanel, window, cx);
    studio.read_with(cx, |studio, _| {
        assert!(studio.right_drawer_collapsed(), "⌘⇧B 收起右抽屉");
        assert!(!studio.left_tree_collapsed());
    });
    press_secondary(Action::ToggleRightPanel, window, cx);
    studio.read_with(cx, |studio, _| {
        assert!(!studio.right_drawer_collapsed(), "再按 ⌘⇧B 展开");
    });
}

#[gpui_kit::test]
fn arrow_keys_move_list_focus_and_enter_opens_the_focused_entry(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);
    let count = skills_visible_count(&studio, cx);
    assert!(count >= 2, "断言需至少两项，实际 {count} 项");

    click(window, "entry-card-0", cx);
    assert_eq!(skills_selected(&studio, cx), Some(0));
    press(window, "down", cx);
    assert_eq!(skills_selected(&studio, cx), Some(1), "↓ 下移焦点");
    assert_card_inside_list(window, 1, cx);
    press(window, "up", cx);
    assert_eq!(skills_selected(&studio, cx), Some(0), "↑ 上移焦点");
    press(window, "up", cx);
    assert_eq!(
        skills_selected(&studio, cx),
        Some(count - 1),
        "顶端回绕到末项"
    );

    press(window, "enter", cx);
    assert_eq!(
        skills_selected(&studio, cx),
        Some(count - 1),
        "Enter 打开当前焦点项"
    );
    assert_card_inside_list(window, count - 1, cx);
}

fn assert_card_inside_list(window: WindowHandle<Root>, ix: usize, cx: &mut TestAppContext) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let list = window.find("skill-list").bounds();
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

    focus_skills_search(window, &studio, cx);
    press(window, "down", cx);
    press(window, "up", cx);
    press(window, "enter", cx);
    assert_eq!(
        skills_selected(&studio, cx),
        Some(0),
        "搜索 Input 内 ↑↓ 不移动列表焦点"
    );
    let expected = skills_page(&studio, cx).read_with(cx, SkillsPage::search_focus_handle);
    assert_focused(window, Some(&expected), "搜索 Input 内 Enter 不改焦点", cx);

    begin_dirty_skill_edit(window, &studio, cx);
    click(window, "skill-edit-source", cx);
    let editor_focus = cx
        .update_window(window.into(), |_, window, cx| window.focused(cx))
        .expect("读焦点");
    let search_focus = skills_page(&studio, cx).read_with(cx, SkillsPage::search_focus_handle);
    assert_ne!(editor_focus, Some(search_focus), "编辑器 Textarea 持有焦点");
    press(window, "down", cx);
    press(window, "up", cx);
    press(window, "enter", cx);
    assert_eq!(
        skills_selected(&studio, cx),
        Some(0),
        "编辑器 Textarea 内 ↑↓ 不移动列表焦点"
    );
    assert!(
        skills_editing(&studio, cx),
        "编辑器 Textarea 内 Enter 不离开编辑态"
    );
    assert_focused(window, editor_focus.as_ref(), "焦点仍在编辑器", cx);

    press_secondary(Action::CommandPalette, window, cx);
    assert!(has_dialog(window, cx), "焦点在 Textarea 内 ⌘K 仍响应");
    press(window, "escape", cx);
    assert!(!has_dialog(window, cx), "焦点在 Textarea 内 Esc 仍关闭面板");
    assert!(skills_editing(&studio, cx), "关面板不退出编辑态");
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

#[gpui_kit::test]
fn escape_peels_one_layer_per_press_in_spec_order(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);

    let fired = Rc::new(std::cell::RefCell::new(Vec::new()));
    let filter_fired = Rc::clone(&fired);
    let filter_armed = Rc::new(std::cell::Cell::new(true));
    let armed = Rc::clone(&filter_armed);

    let filter_exit = studio.update(cx, |_, cx| {
        EscapeExits::register(
            EscapeLayer::Filter,
            cx,
            EscapeExit::new(
                move |_| armed.get(),
                move |_, _| {
                    filter_armed.set(false);
                    filter_fired.borrow_mut().push("filter");
                },
            ),
        )
    });
    let drawer_open = |studio: &Entity<Studio>, cx: &mut TestAppContext| {
        studio.read_with(cx, |studio, _| !studio.right_drawer_collapsed())
    };

    begin_dirty_skill_edit(window, &studio, cx);
    assert!(drawer_open(&studio, cx));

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
    assert!(fired.borrow().is_empty(), "弹窗层那一按不穿透");

    press(window, "escape", cx);
    assert!(!has_dialog(window, cx), "无返回栈时 Esc 关闭顶层弹窗");
    assert!(skills_editing(&studio, cx));
    assert!(fired.borrow().is_empty(), "关弹窗那一按不穿透");

    focus_skills_search(window, &studio, cx);
    press(window, "escape", cx);
    let search_focus = skills_page(&studio, cx).read_with(cx, SkillsPage::search_focus_handle);
    let focused = cx
        .update_window(window.into(), |_, window, cx| window.focused(cx))
        .expect("读焦点");
    assert_ne!(focused, Some(search_focus), "Esc 退输入框：搜索框失焦");
    assert!(skills_editing(&studio, cx));
    assert!(fired.borrow().is_empty(), "输入框那一按不穿透");

    press(window, "escape", cx);
    assert!(has_dialog(window, cx), "脏编辑态 Esc 先弹放弃确认");
    assert!(skills_editing(&studio, cx), "确认前停留编辑态");
    click(window, "unsaved-guard-discard", cx);
    assert!(!skills_editing(&studio, cx), "确认后退出编辑态");
    assert!(drawer_open(&studio, cx));
    assert!(fired.borrow().is_empty(), "编辑层那一按不穿透");

    press(window, "escape", cx);
    assert_eq!(*fired.borrow(), ["filter"], "登记层退 Filter");
    assert!(drawer_open(&studio, cx), "Filter 那一按不收抽屉");

    press(window, "escape", cx);
    assert!(drawer_open(&studio, cx), "技能页没有右栏");
    assert_eq!(*fired.borrow(), ["filter"], "登记层已空不重复触发");
    drop(filter_exit);
}

#[gpui_kit::test]
fn modal_dialog_blocks_shell_shortcuts_except_escape(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let home = tempfile::tempdir().expect("forge 根");
    let (window, studio) = open_studio(home.path(), cx);
    open_page(PageId::Skills, window, &studio, cx);
    studio.read_with(cx, |studio, _| assert!(studio.can_go(NavDirection::Back)));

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
    press(window, &palette_keystroke_source(), cx);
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

    press_secondary(Action::Save, window, cx);
    assert!(
        home.join("capabilities")
            .join("skills")
            .join("walksave")
            .join("SKILL.md")
            .is_file(),
        "⌘S 把新技能正本落盘到 {}",
        home.display()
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
    assert!(!studio.read_with(cx, |studio, _| studio.right_drawer_collapsed()));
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
    assert!(!studio.read_with(cx, |studio, _| studio.right_drawer_collapsed()));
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
    press(window, "escape", cx);
    assert!(current.read_with(cx, |page, _| page.filter().status.is_none()));
    assert_eq!(
        ledger
            .read_with(cx, |page, _| page.filter().status.clone())
            .as_deref(),
        Some("open")
    );
}
