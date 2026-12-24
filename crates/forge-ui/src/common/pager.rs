use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::pagination::Pagination;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    SharedString, Styled as _, TestSupportExt as _, Window, div, px,
};

use crate::theme::head_surface;

pub const DEFAULT_PAGE_SIZE: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagerState {
    pub page: usize,
    pub size: usize,
    pub total: u64,
}

impl PagerState {
    #[must_use]
    pub fn new(total: u64) -> Self {
        Self {
            page: 1,
            size: DEFAULT_PAGE_SIZE,
            total,
        }
    }

    #[must_use]
    pub fn with_page(mut self, page: usize) -> Self {
        self.page = page;
        self
    }

    #[must_use]
    pub fn with_size(mut self, size: usize) -> Self {
        self.size = size.max(1);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageWindow {
    pub offset: u64,
    pub total_pages: usize,
    pub first: bool,
    pub last: bool,
}

#[must_use]
pub fn window(state: &PagerState) -> PageWindow {
    let size = state.size.max(1) as u64;
    let raw_pages = state.total.div_ceil(size);
    let total_pages = usize::try_from(raw_pages).unwrap_or(usize::MAX);
    let page = state.page.clamp(1, total_pages.max(1));
    PageWindow {
        offset: (page as u64 - 1) * size,
        total_pages,
        first: page <= 1,
        last: page >= total_pages.max(1),
    }
}

/// 列表卡滚动容器上限（ui-usage §0.D）。
pub const LIST_CAP_MAX_H: Pixels = px(392.);

/// `DataTable` 例外上限（表头固定由 DataTable 自带）。
pub const TABLE_CAP_MAX_H: Pixels = px(460.);

/// 左栏 Agent 列表宽度（hooks / mcp / integration 同一左栏口径）。
pub const LEFT_RAIL_WIDTH: Pixels = px(285.);

/// ListCap / ListCap 容器：外层持 `max_h`（布局高被截断，走查按 bounds 断言），
/// 内层 `Scrollable` 以 `size_full` 填满并在超出时滚动；显式 `id` 隔离各卡滚动位置。
#[must_use]
pub fn scroll_cap(
    id: &'static str,
    max_h: Pixels,
    rows: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    v_flex()
        .id(id)
        .test_support()
        .w_full()
        .max_h(max_h)
        .child(
            v_flex()
                .overflow_y_scrollbar()
                .id(SharedString::from(id))
                .children(rows),
        )
        .into_any_element()
}

#[must_use]
pub fn list_cap(id: &'static str, rows: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    scroll_cap(id, LIST_CAP_MAX_H, rows)
}

#[must_use]
pub fn table_cap(id: &'static str, rows: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    scroll_cap(id, TABLE_CAP_MAX_H, rows)
}

/// Pager 分页条：「第 i / n 页」+ gpui-kit Pagination（compact），单页不渲染；
/// 首末页禁用由 Pagination 内部承担。
#[must_use]
pub fn pager_bar(
    cx: &App,
    id: &'static str,
    state: &PagerState,
    on_page: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> Option<AnyElement> {
    pager_bar_with(cx, id, state, None, on_page)
}

/// Pager 分页条（可选左翼控件，如页大小下拉）：收拢在右下（ui-shape §6.1）——
/// 页大小控件与「页码 + 翻页」同置右缘紧凑簇（间距 4 < 常规 8），多页时簇内含
/// 「第 i / n 页」+ Pagination（compact），单页仅页大小控件在场；两者皆无不渲染。
#[must_use]
pub fn pager_bar_with(
    cx: &App,
    id: &'static str,
    state: &PagerState,
    leading: Option<AnyElement>,
    on_page: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> Option<AnyElement> {
    let total_pages = window(state).total_pages;
    if total_pages <= 1 && leading.is_none() {
        return None;
    }
    let theme = cx.theme();
    let pager_body = (total_pages > 1).then(|| {
        h_flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .id(SharedString::from(format!("{id}-label")))
                    .test_support()
                    .child(SharedString::from(format!(
                        "第 {} / {} 页",
                        state.page, total_pages
                    ))),
            )
            .child(
                Pagination::new(id)
                    .current_page(state.page)
                    .total_pages(total_pages)
                    .compact()
                    .on_click(on_page),
            )
            .into_any_element()
    });
    let cluster = h_flex()
        .id(SharedString::from(format!("{id}-cluster")))
        .test_support()
        .items_center()
        .gap(px(4.))
        .children(leading)
        .children(pager_body);
    Some(
        h_flex()
            .id(SharedString::from(format!("{id}-bar")))
            .test_support()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .px(px(14.))
            .py(px(8.))
            .border_t_1()
            .border_color(theme.border)
            .bg(head_surface())
            .text_size(px(11.5))
            .text_color(theme.muted_foreground)
            .child(cluster)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{PagerState, window};

    #[test]
    fn zero_total_yields_single_empty_window() {
        let w = window(&PagerState::new(0));
        assert_eq!(w.total_pages, 0);
        assert_eq!(w.offset, 0);
        assert!(w.first && w.last);
    }

    #[test]
    fn exact_pages_last_page_marks_last() {
        let w = window(&PagerState::new(20).with_page(2));
        assert_eq!(w.total_pages, 2);
        assert_eq!(w.offset, 10);
        assert!(w.last && !w.first);
    }

    #[test]
    fn oversized_page_clamps_to_last_page() {
        let w = window(&PagerState::new(20).with_page(99));
        assert_eq!(w.offset, 10);
        assert_eq!(w.total_pages, 2);
        assert!(w.last);
    }

    #[test]
    fn remainder_total_adds_one_page() {
        let w = window(&PagerState::new(21));
        assert_eq!(w.total_pages, 3);
        assert_eq!(w.offset, 0);
        assert!(w.first && !w.last);
    }

    #[test]
    fn middle_page_is_neither_first_nor_last() {
        let w = window(&PagerState::new(50).with_page(3));
        assert_eq!(w.offset, 20);
        assert!(!w.first && !w.last);
    }
}
