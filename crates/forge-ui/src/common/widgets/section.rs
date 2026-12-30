use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::description_list::{DescriptionItem, DescriptionList, DescriptionText};
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_kit::component::h_flex;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, base::TestTextExt as _, div, px,
};

use super::clipboard::copy_button;
use crate::soft_amber;

/// command_row：kv_row_w 定宽键列（与同卡 kv 行同宽 84），值列左缘对齐；
/// 长 command 单行省略（flex_1 挤压文本、复制按钮 flex_shrink_0 恒完整可见），
/// 悬停 tooltip 全文，复制值为完整命令。
#[must_use]
pub fn command_row(
    cx: &App,
    label: &str,
    id: &'static str,
    command: &str,
    amber: bool,
) -> AnyElement {
    let theme = cx.theme();
    let amber_text = soft_amber().text;
    let full_command = command.to_string();
    let value = h_flex()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(
            div()
                .id(ElementId::from(SharedString::from(format!("{id}-value"))))
                .test_support()
                .flex_1()
                .min_w_0()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(12.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .when(amber, |text| text.text_color(amber_text))
                .tooltip(move |window, cx| {
                    Tooltip::new(SharedString::from(full_command.clone())).build(window, cx)
                })
                .child(command.to_string()),
        )
        .child(
            div()
                .flex_shrink_0()
                .child(copy_button(id, command.to_string())),
        );
    kv_row_w(cx, 84., label, value)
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
    options: &[&str],
    selected: usize,
    on_click: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    TabBar::new(id)
        .segmented()
        .small()
        .children(options.iter().enumerate().map(|(index, label)| {
            Tab::new().label(*label).selected(index == selected).child(
                div()
                    .absolute()
                    .top(px(0.))
                    .right(px(0.))
                    .bottom(px(0.))
                    .left(px(0.))
                    .test_text(*label),
            )
        }))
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
