use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::breadcrumb::{Breadcrumb, BreadcrumbItem};
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::sidebar::{Sidebar, SidebarCollapsible, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyView, Context, FontWeight, Hsla, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div, px, rgb,
};

use crate::catalog;
use crate::pages::{PAGES, PageId, PageSeed};

const SIDEBAR_WIDTH: f32 = 168.;
const TOPBAR_HEIGHT: f32 = 40.;
const STATUS_BAR_HEIGHT: f32 = 26.;

#[derive(Debug)]
pub struct Studio {
    current: PageId,
    views: HashMap<PageId, AnyView>,
    nav_collapsed: bool,
    pending_selection: Option<(PageId, String)>,
}

impl Studio {
    #[must_use]
    pub fn new(_: &mut Window, _: &mut Context<Self>) -> Self {
        Self {
            current: PAGES[0].meta.id,
            views: HashMap::new(),
            nav_collapsed: false,
            pending_selection: None,
        }
    }

    pub fn request_navigation(&mut self, page: PageId, selection: &str) {
        self.pending_selection = Some((page, selection.to_string()));
        self.current = page;
    }

    pub fn take_pending_selection(&mut self, page: PageId) -> Option<String> {
        if self
            .pending_selection
            .as_ref()
            .is_some_and(|(target, _)| *target == page)
        {
            self.pending_selection
                .take()
                .map(|(_, selection)| selection)
        } else {
            None
        }
    }

    fn view(&mut self, page: PageId, window: &mut Window, cx: &mut Context<Self>) -> AnyView {
        if let Some(view) = self.views.get(&page) {
            return view.clone();
        }
        let Some(entry) = PAGES.iter().find(|entry| entry.meta.id == page) else {
            unreachable!("page is registered")
        };
        let selection = match &self.pending_selection {
            Some((target, _)) if *target == page => self
                .pending_selection
                .take()
                .map(|(_, selection)| selection.clone()),
            _ => None,
        };
        let view = (entry.build)(window, cx, &PageSeed { selection });
        self.views.insert(page, view.clone());
        view
    }

    fn render_topbar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let current_name = page_display_name(self.current);
        let mono = theme.mono_font_family.clone();
        let crumb_mono = theme.mono_font_family.clone();
        h_flex()
            .h(px(TOPBAR_HEIGHT))
            .flex_shrink_0()
            .px(px(12.))
            .items_center()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .size(px(20.))
                            .rounded(px(5.))
                            .bg(theme.foreground)
                            .items_center()
                            .justify_center()
                            .font_family(mono)
                            .text_size(px(11.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xff_ff_ff))
                            .child("F"),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Forge Studio"),
                    ),
            )
            .child(
                div().ml(px(6.)).child(
                    Breadcrumb::new().child(
                        BreadcrumbItem::new(current_name)
                            .font_family(crumb_mono)
                            .text_size(px(12.))
                            .h(px(24.))
                            .px(px(9.))
                            .rounded_full()
                            .border_1()
                            .border_color(bd2())
                            .bg(theme.popover)
                            .text_color(theme.foreground),
                    ),
                ),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let collapsed = self.nav_collapsed;
        let current = self.current;
        let menu = PAGES.iter().fold(SidebarMenu::new(), |menu, entry| {
            let page = entry.meta.id;
            menu.child(
                SidebarMenuItem::new(entry.meta.display_name)
                    .id(SharedString::from(format!("nav-{}", entry.meta.order)))
                    .icon(Icon::new(entry.meta.icon))
                    .active(page == current)
                    .on_click(cx.listener(move |studio, _, _, _| studio.current = page)),
            )
        });
        let footer = if collapsed {
            Button::new("toggle-nav")
                .ghost()
                .small()
                .icon(Icon::new(IconName::PanelLeftOpen))
                .on_click(cx.listener(|studio, _, _, _| studio.nav_collapsed = false))
        } else {
            Button::new("toggle-nav")
                .ghost()
                .small()
                .icon(Icon::new(IconName::PanelLeftClose))
                .label("收起")
                .on_click(cx.listener(|studio, _, _, _| studio.nav_collapsed = true))
        };
        Sidebar::new("studio-sidebar")
            .collapsible(SidebarCollapsible::Icon)
            .collapsed(collapsed)
            .w(px(SIDEBAR_WIDTH))
            .footer(footer)
            .child(menu)
    }

    fn render_status_bar() -> impl IntoElement + use<> {
        let names = catalog::agent_display_names().join(" · ");
        StatusBar::new()
            .right(format!("已接入：{names}"))
            .h(px(STATUS_BAR_HEIGHT))
            .text_size(px(11.5))
    }
}

fn page_display_name(page: PageId) -> &'static str {
    PAGES
        .iter()
        .find(|entry| entry.meta.id == page)
        .map_or("", |entry| entry.meta.display_name)
}

fn bd2() -> Hsla {
    rgb(0xd1_d5db).into()
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let current = self.current;
        let view = self.view(current, window, cx);
        let topbar = self.render_topbar(cx);
        let status_bar = Self::render_status_bar();
        let sidebar = self.render_sidebar(cx);
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(topbar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(sidebar)
                    .child(v_flex().flex_1().min_w_0().min_h_0().child(view)),
            )
            .child(status_bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studio() -> Studio {
        Studio {
            current: PAGES[0].meta.id,
            views: HashMap::new(),
            nav_collapsed: false,
            pending_selection: None,
        }
    }

    #[test]
    fn request_navigation_switches_page_and_parks_selection() {
        let mut studio = studio();
        let target = PAGES[1].meta.id;
        studio.request_navigation(target, "to-spec");
        assert_eq!(studio.current, target);
        assert_eq!(
            studio.take_pending_selection(target).as_deref(),
            Some("to-spec")
        );
    }

    #[test]
    fn pending_selection_is_consumed_once() {
        let mut studio = studio();
        let target = PAGES[2].meta.id;
        studio.request_navigation(target, "grilling");
        assert_eq!(
            studio.take_pending_selection(target),
            Some("grilling".to_string())
        );
        assert_eq!(studio.take_pending_selection(target), None);
    }

    #[test]
    fn pending_selection_stays_for_other_pages() {
        let mut studio = studio();
        let target = PAGES[1].meta.id;
        let other = PAGES[2].meta.id;
        studio.request_navigation(target, "to-spec");
        assert_eq!(studio.take_pending_selection(other), None);
        assert_eq!(
            studio.take_pending_selection(target).as_deref(),
            Some("to-spec")
        );
    }
}
