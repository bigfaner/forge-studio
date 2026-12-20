use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::breadcrumb::{Breadcrumb, BreadcrumbItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, FontWeight, Styled as _, px};

use crate::common::crumbs::Crumb;

/// 单级宽度与字号上限：普通 180 / 末级 220，等宽级 12px、普通 12.5px（ui-usage §2.3）。
const CRUMB_MAX_WIDTH: f32 = 180.;
const CRUMB_LAST_MAX_WIDTH: f32 = 220.;
const CRUMB_MONO_TEXT_SIZE: f32 = 12.;
const CRUMB_TEXT_SIZE: f32 = 12.5;

/// gpui-kit `Breadcrumb` 包装（ui-usage §2.3）：当前项 600 字重、slug / 文件名等宽、单级上限省略、非末级可点；`on_navigate(depth, cx)` 由调用方回跳到第 depth 级。
pub fn crumbs_bar(
    cx: &App,
    items: &[Crumb],
    on_navigate: impl Fn(usize, &mut App) + Clone + 'static,
) -> Breadcrumb {
    let mono_font = cx.theme().mono_font_family.clone();
    let foreground = cx.theme().foreground;
    let last = items.len().saturating_sub(1);
    let mut bar = Breadcrumb::new().text_size(px(CRUMB_TEXT_SIZE));
    for (depth, crumb) in items.iter().enumerate() {
        let is_last = depth == last;
        let navigate = on_navigate.clone();
        let item = BreadcrumbItem::new(crumb.label.clone())
            .text_ellipsis()
            .whitespace_nowrap()
            .max_w(px(if is_last {
                CRUMB_LAST_MAX_WIDTH
            } else {
                CRUMB_MAX_WIDTH
            }))
            .when(crumb.mono, |item| {
                item.font_family(mono_font.clone())
                    .text_size(px(CRUMB_MONO_TEXT_SIZE))
            })
            .when(is_last, |item| {
                item.font_weight(FontWeight::SEMIBOLD)
                    .text_color(foreground)
            })
            .disabled(is_last)
            .when(!is_last, move |item| {
                item.on_click(move |_, _, cx| navigate(depth, cx))
            });
        bar = bar.child(item);
    }
    bar
}
