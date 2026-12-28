//! 键盘与导航历史走查：顶栏后退/前进按钮无历史时禁用、切页后启用并点击回退，
//! 快捷键沿历史前进/后退，脏编辑态回退先弹离开确认。

use std::cell::RefCell;
use std::rc::Rc;

use forge_ui::pages::PageId;
use forge_ui::shell::NavDirection;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Point, Window};

use super::support::{click, click_sidebar, scenario, settle_projects_loaded, skills_state};
use crate::harness::{Expect, Scenario, Step, frame, id, probe_point, settle_when};

fn expect_history(page: PageId, back: bool, forward: bool) -> Expect {
    Box::new(move |studio: &forge_ui::Studio, window: &Window, _: &gpui_kit::App| {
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

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![nav_history_scenario()]
}
