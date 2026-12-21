use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::description_list::{DescriptionItem, DescriptionList, DescriptionText};
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_kit::component::h_flex;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, TestSupportExt as _, Window, div, px,
};

use super::clipboard::copy_button;
use crate::soft_amber;

#[must_use]
pub fn command_row(
    cx: &App,
    label: &str,
    id: impl Into<ElementId>,
    command: &str,
    amber: bool,
) -> AnyElement {
    let id = id.into();
    let theme = cx.theme();
    let amber_text = soft_amber().text;
    h_flex()
        .items_center()
        .gap_2()
        .px(px(14.))
        .py(px(8.))
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(theme.muted_foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .id(id.clone())
                .flex_1()
                .min_w_0()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(12.))
                .when(amber, |row| row.text_color(amber_text))
                .child(command.to_string()),
        )
        .child(copy_button(id, command.to_string()))
        .into_any_element()
}

#[must_use]
pub fn section_block(
    cx: &App,
    title: &str,
    tools: AnyElement,
    body: impl IntoElement,
) -> AnyElement {
    let foreground = cx.theme().foreground;
    let head = h_flex()
        .flex_1()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(foreground)
                .child(title.to_string()),
        )
        .child(tools);
    div()
        .id(SharedString::from(format!("card-{title}")))
        .test_support()
        .child(GroupBox::new().outline().title(head).child(body))
        .into_any_element()
}

/// 卡头右上计数（原型 `.card-head .sub`：等宽 11.5px `--tx-3`）。
#[must_use]
pub fn head_count(cx: &App, id: impl Into<ElementId>, text: impl Into<SharedString>) -> AnyElement {
    div()
        .id(id.into())
        .test_support()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(11.5))
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
        .into_any_element()
}

#[must_use]
pub fn segmented(
    id: &'static str,
    options: &[&'static str],
    selected: usize,
    on_click: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    TabBar::new(id)
        .segmented()
        .small()
        .children(
            options
                .iter()
                .enumerate()
                .map(|(index, label)| Tab::new().label(*label).selected(index == selected)),
        )
        .on_click(on_click)
}

/// KvRow：默认键列宽 84（hooks / mcp 元信息口径）。
#[must_use]
pub fn kv_row(cx: &App, key: &str, value: impl IntoElement) -> AnyElement {
    kv_row_w(cx, 84., key, value)
}

/// KvRow 指定键列宽（右栏检查点指标 / 标题盒对齐 68，ui-usage §3.7）。
#[must_use]
pub fn kv_row_w(_cx: &App, key_width: f32, key: &str, value: impl IntoElement) -> AnyElement {
    let label = div()
        .id(ElementId::from(SharedString::from(format!("kv-key-{key}"))))
        .test_support()
        .w(px(key_width))
        .child(key.to_string());
    DescriptionList::horizontal()
        .bordered(false)
        .columns(1)
        .label_width(px(key_width))
        .child(
            DescriptionItem::new(DescriptionText::AnyElement(label.into_any_element()))
                .value(DescriptionText::AnyElement(value.into_any_element())),
        )
        .into_any_element()
}
