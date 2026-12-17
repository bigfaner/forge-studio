use std::collections::HashMap;

use gpui_kit::assets::IconName;
use gpui_kit::component::breadcrumb::{Breadcrumb, BreadcrumbItem};
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::sidebar::{Sidebar, SidebarCollapsible, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyView, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    px, rgb, rgba,
};

use crate::catalog;
use crate::integration_page::IntegrationPage;
use crate::pages::{ConfirmOverlay, NavEvent, PAGES, PageId, PageSeed};

const SIDEBAR_WIDTH: f32 = 168.;
const TOPBAR_HEIGHT: f32 = 40.;
const STATUS_BAR_HEIGHT: f32 = 26.;

pub struct Studio {
    current: PageId,
    views: HashMap<PageId, AnyView>,
    nav_collapsed: bool,
    pending_selection: Option<(PageId, String)>,
    pub(crate) pending_confirm: Option<ConfirmOverlay>,
    subscriptions: Vec<Subscription>,
}

impl std::fmt::Debug for Studio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Studio")
            .field("current", &self.current)
            .field("nav_collapsed", &self.nav_collapsed)
            .field("pending_selection", &self.pending_selection)
            .field(
                "pending_confirm",
                &self.pending_confirm.as_ref().map(|overlay| &overlay.title),
            )
            .finish_non_exhaustive()
    }
}

impl Studio {
    #[must_use]
    pub fn new(_: &mut Window, _: &mut Context<Self>) -> Self {
        Self {
            current: PAGES[0].meta.id,
            views: HashMap::new(),
            nav_collapsed: false,
            pending_selection: None,
            pending_confirm: None,
            subscriptions: Vec::new(),
        }
    }

    pub fn navigate(&mut self, event: &NavEvent) {
        let Some(page) = crate::pages::page_of(event.selection) else {
            return;
        };
        self.current = page;
        self.pending_selection = Some((page, event.name.clone()));
    }

    fn view(&mut self, page: PageId, window: &mut Window, cx: &mut Context<Self>) -> AnyView {
        let selection = match &self.pending_selection {
            Some((target, _)) if *target == page => self
                .pending_selection
                .take()
                .map(|(_, selection)| selection),
            _ => None,
        };
        if selection.is_some() {
            self.views.remove(&page);
        }
        if let Some(view) = self.views.get(&page) {
            return view.clone();
        }
        let Some(entry) = PAGES.iter().find(|entry| entry.meta.id == page) else {
            unreachable!("page is registered")
        };
        let mount = (entry.build)(window, cx, &PageSeed { selection });
        self.subscriptions.push(mount.nav_events);
        self.subscriptions.push(mount.confirm_events);
        self.views.insert(page, mount.view.clone());
        mount.view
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
        let confirm = self.pending_confirm.clone();
        v_flex()
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(topbar)
            .child(
                h_flex().flex_1().min_h_0().child(sidebar).child(
                    v_flex()
                        .flex_1()
                        .self_stretch()
                        .min_w_0()
                        .min_h_0()
                        .child(view),
                ),
            )
            .child(status_bar)
            .when_some(confirm, |root, overlay| {
                root.child(render_confirm_overlay(&overlay, cx))
            })
    }
}

fn render_confirm_overlay(
    overlay: &ConfirmOverlay,
    cx: &mut Context<Studio>,
) -> impl IntoElement + use<> {
    let theme = cx.theme().clone();
    let border = theme.border;
    let popover = theme.popover;
    div()
        .absolute()
        .inset_0()
        .occlude()
        .bg(rgba(0x0f_17_2a_5c))
        .flex()
        .items_center()
        .justify_center()
        .child(
            v_flex()
                .w(px(660.))
                .max_h(px(820.))
                .bg(popover)
                .border_1()
                .border_color(border)
                .rounded(px(12.))
                .overflow_hidden()
                .child(confirm_header(overlay, cx))
                .child(confirm_body(overlay, cx))
                .child(confirm_footer(overlay, border)),
        )
}

fn confirm_header(overlay: &ConfirmOverlay, cx: &mut Context<Studio>) -> impl IntoElement + use<> {
    let theme = cx.theme().clone();
    let page = overlay.page.clone();
    h_flex()
        .flex_shrink_0()
        .justify_between()
        .items_center()
        .px(px(16.))
        .py(px(12.))
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(overlay.title.clone()),
        )
        .child(
            Button::new("confirm-close")
                .ghost()
                .small()
                .label("✕")
                .on_click(move |_, _, cx| {
                    let _ = page.update(cx, IntegrationPage::cancel_confirm);
                }),
        )
}

fn confirm_body(overlay: &ConfirmOverlay, cx: &mut Context<Studio>) -> impl IntoElement + use<> {
    let theme = cx.theme().clone();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    v_flex()
        .p_4()
        .gap_2()
        .min_h_0()
        .id("confirm-body")
        .overflow_y_scroll()
        .child(div().text_size(px(12.)).child(overlay.note.clone()))
        .child(
            v_flex()
                .flex_shrink_0()
                .max_h(px(320.))
                .id("confirm-entries")
                .overflow_y_scroll()
                .gap_1()
                .children(
                    overlay
                        .entries
                        .iter()
                        .enumerate()
                        .map(|(ix, (name, path))| {
                            h_flex()
                                .flex_shrink_0()
                                .gap_2()
                                .id(SharedString::from(format!("confirm-entry-{ix}")))
                                .child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .w(px(140.))
                                        .text_ellipsis()
                                        .child(name.clone()),
                                )
                                .child(
                                    div()
                                        .font_family(mono.clone())
                                        .flex_1()
                                        .text_size(px(11.))
                                        .text_color(muted)
                                        .text_ellipsis()
                                        .child(path.clone()),
                                )
                        }),
                ),
        )
}

fn confirm_footer(overlay: &ConfirmOverlay, border: Hsla) -> impl IntoElement + use<> {
    let page = overlay.page.clone();
    let page_ok = overlay.page.clone();
    let agent_ix = overlay.agent_ix;
    let uninstall = overlay.uninstall;
    h_flex()
        .flex_shrink_0()
        .justify_end()
        .gap_2()
        .px(px(16.))
        .py(px(12.))
        .border_t_1()
        .border_color(border)
        .child(
            Button::new("confirm-cancel")
                .outline()
                .small()
                .label("取消")
                .on_click(move |_, _, cx| {
                    let _ = page.update(cx, IntegrationPage::cancel_confirm);
                }),
        )
        .child(
            Button::new("confirm-ok")
                .primary()
                .small()
                .label(overlay.ok_label.clone())
                .on_click(move |_, _, cx| {
                    let _ = page_ok.update(cx, |page, cx| {
                        page.begin_run(agent_ix, uninstall, cx);
                    });
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::{NavEvent, SelectionKind};

    fn studio() -> Studio {
        Studio {
            current: PAGES[0].meta.id,
            views: HashMap::new(),
            nav_collapsed: false,
            pending_selection: None,
            pending_confirm: None,
            subscriptions: Vec::new(),
        }
    }

    fn nav(selection: SelectionKind, name: &str) -> NavEvent {
        NavEvent {
            selection,
            name: name.to_string(),
        }
    }

    #[test]
    fn navigation_switches_page_and_parks_selection_by_registry() {
        let mut studio = studio();
        studio.navigate(&nav(SelectionKind::Expert, "grilling"));
        assert_eq!(studio.current, PageId::Experts);
        assert_eq!(
            studio.pending_selection,
            Some((PageId::Experts, "grilling".to_string()))
        );
    }

    #[test]
    fn navigation_to_skill_page_parks_selection() {
        let mut studio = studio();
        studio.navigate(&nav(SelectionKind::Skill, "to-spec"));
        assert_eq!(studio.current, PageId::Skills);
        assert_eq!(
            studio.pending_selection,
            Some((PageId::Skills, "to-spec".to_string()))
        );
    }

    #[test]
    fn pending_selection_is_consumed_once_per_navigation() {
        let mut studio = studio();
        studio.navigate(&nav(SelectionKind::Skill, "to-spec"));
        let first = match &studio.pending_selection {
            Some((PageId::Skills, _)) => studio
                .pending_selection
                .take()
                .map(|(_, selection)| selection),
            _ => None,
        };
        assert_eq!(first.as_deref(), Some("to-spec"));
        assert_eq!(studio.pending_selection, None);
    }

    #[test]
    fn pending_selection_stays_for_other_pages() {
        let mut studio = studio();
        studio.navigate(&nav(SelectionKind::Expert, "grilling"));
        assert_eq!(studio.current, PageId::Experts);
        assert_eq!(
            studio.pending_selection,
            Some((PageId::Experts, "grilling".to_string()))
        );
    }
}
