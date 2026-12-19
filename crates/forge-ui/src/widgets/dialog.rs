use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::{App, ClickEvent, ElementId, ParentElement as _, SharedString, Styled as _, Window};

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
                .on_click(|_, window, cx| window.close_dialog(cx)),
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
