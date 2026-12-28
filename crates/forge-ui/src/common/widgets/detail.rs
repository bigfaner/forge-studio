use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _,
    Window, div, px,
};

use super::tag::{PillVariant, pill};
use super::text::{mono_text_block, mono_text_lines};

pub type DetailAction = dyn Fn(&str, &mut Window, &mut App);

#[expect(clippy::too_many_arguments, reason = "详情头参数均为渲染所需上下文")]
pub fn detail_head(
    cx: &App,
    id_prefix: &'static str,
    name: &str,
    builtin: bool,
    enabled: bool,
    busy: bool,
    on_edit: Option<Rc<DetailAction>>,
    on_delete: Option<Rc<DetailAction>>,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let popover = theme.popover;
    let border = theme.border;
    let delete_id = SharedString::from(format!("{id_prefix}-delete-{name}"));
    let edit_id = SharedString::from(format!("{id_prefix}-edit-{name}"));
    let entry_name = name.to_owned();
    let entry_for_delete = entry_name.clone();
    let entry_for_edit = entry_name.clone();
    let origin_label = if builtin { "内置" } else { "自定义" };
    let status_row = h_flex()
        .gap_2()
        .child(pill(cx, PillVariant::Default, origin_label))
        .when(!builtin && !enabled, |row| {
            row.child(
                div()
                    .id(SharedString::from(format!("{id_prefix}-status-{name}")))
                    .test_support()
                    .aria_label("已禁用")
                    .child(pill(cx, PillVariant::Default, "已禁用")),
            )
        });
    v_flex()
        .flex_shrink_0()
        .px(px(16.))
        .py(px(12.))
        .gap_2()
        .bg(popover)
        .border_b_1()
        .border_color(border)
        .child(
            h_flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id(SharedString::from(format!("{id_prefix}-title")))
                        .test_support()
                        .font_family(mono)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(15.))
                        .child(entry_name),
                )
                .child(status_row)
                .child(
                    h_flex()
                        .ml_auto()
                        .items_center()
                        .gap_2()
                        .when(!builtin, |row| match on_edit {
                            Some(on_edit) => row.child(
                                Button::new(edit_id)
                                    .small()
                                    .ghost()
                                    .label("编辑")
                                    .disabled(busy)
                                    .on_click(move |_, window, cx| {
                                        on_edit(&entry_for_edit, window, cx);
                                    }),
                            ),
                            None => row,
                        })
                        .when(!builtin, |row| match on_delete {
                            Some(on_delete) => row.child(
                                Button::new(delete_id)
                                    .small()
                                    .outline()
                                    .label("删除")
                                    .disabled(busy)
                                    .on_click(move |_, window, cx| {
                                        on_delete(&entry_for_delete, window, cx);
                                    }),
                            ),
                            None => row,
                        }),
                ),
        )
        .into_any_element()
}

pub fn agent_render_block(
    cx: &App,
    unavailable: Option<String>,
    files: &[(String, String)],
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    if let Some(reason) = unavailable {
        return mono_text_block(cx, &reason).into_any_element();
    }
    v_flex()
        .children(files.iter().map(|(path, text)| {
            v_flex()
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_size(px(11.5))
                        .text_color(muted)
                        .px(px(16.))
                        .py(px(6.))
                        .child(path.clone()),
                )
                .child(mono_text_lines(cx, text))
        }))
        .into_any_element()
}

pub fn entry_toggle(
    id: impl Into<ElementId>,
    enabled: bool,
    on_toggle: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    Switch::new(id.into())
        .small()
        .checked(enabled)
        .tooltip("启用/禁用")
        .on_click(move |checked: &bool, window, cx: &mut App| on_toggle(checked, window, cx))
        .into_any_element()
}
