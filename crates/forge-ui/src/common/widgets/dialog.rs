//! 对话框壳（ui-shape §0.3，最小宽 480）：拖动与改宽机制下沉在 gpui-kit Dialog 补丁（vendor/gpui-component），本模块只负责开启一次。

use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::{Dialog, DialogFooter, enable_dialog_surfaces};
use gpui_kit::{
    App, ClickEvent, ElementId, ParentElement as _, Pixels, SharedString, Styled as _, Window, px,
};

/// 对话框最小宽度（ui-shape §0.3）。
pub const DIALOG_MIN_WIDTH: f32 = 480.;
pub const DIALOG_DEFAULT_WIDTH: f32 = 720.;
pub const DIALOG_MAX_WIDTH: f32 = 1440.;
pub const DIALOG_VIEWPORT_RATIO: f32 = 0.90;
pub const DIALOG_WIDTH_STACKED: f32 = 1035.;
pub const DIALOG_WIDTH_WIDE: f32 = 1200.;

#[must_use]
pub fn dialog_max_width(viewport_width: Pixels) -> Pixels {
    px((viewport_width.as_f32() * DIALOG_VIEWPORT_RATIO).min(DIALOG_MAX_WIDTH))
}

pub fn enable_shell_dialogs(cx: &mut App) {
    enable_dialog_surfaces(cx, px(DIALOG_MIN_WIDTH));
}

#[must_use]
pub fn shell_dialog(dialog: Dialog, cx: &mut App) -> Dialog {
    enable_shell_dialogs(cx);
    dialog
}

#[must_use]
pub fn dialog_footer_buttons(
    cancel_id: impl Into<ElementId>,
    primary_id: impl Into<ElementId>,
    primary_label: impl Into<SharedString>,
    primary: impl FnOnce(Button) -> Button,
    on_primary: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> DialogFooter {
    DialogFooter::new()
        .gap_2()
        .child(
            Button::new(cancel_id)
                .small()
                .label("取消")
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(gpui_kit::base::actions::Cancel), cx);
                }),
        )
        .child(
            primary(Button::new(primary_id).small().label(primary_label)).on_click(
                move |event, window, cx| {
                    on_primary(event, window, cx);
                    window.close_dialog(cx);
                },
            ),
        )
}
