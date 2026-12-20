use std::collections::HashMap;

use gpui_kit::component::TitleBar;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::sidebar::{Sidebar, SidebarCollapsible, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyView, AppContext as _, Axis, Context, DragMoveEvent, FontWeight, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _, Pixels, Render,
    SharedString, Styled as _, Subscription, Window, div, px,
};

use crate::catalog;
use crate::icons::NavIcon;
use crate::pages::{NavTarget, PAGES, PageGroup, PageId, PageSeed, page_of_nav};

pub const SIDEBAR_DEFAULT_WIDTH: f32 = 168.;
pub const SIDEBAR_MIN_WIDTH: f32 = 54.;
pub const SIDEBAR_MAX_WIDTH: f32 = 320.;
pub const SIDEBAR_COLLAPSED_WIDTH: f32 = 48.;
const TITLE_BAR_HEIGHT: f32 = 40.;
const STATUS_BAR_HEIGHT: f32 = 26.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidebarLayout {
    pub width: f32,
    pub collapsed: bool,
}

#[must_use]
pub fn apply_sidebar_width(dragged: f32) -> SidebarLayout {
    if dragged < SIDEBAR_MIN_WIDTH {
        SidebarLayout {
            width: SIDEBAR_COLLAPSED_WIDTH,
            collapsed: true,
        }
    } else {
        SidebarLayout {
            width: dragged.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH),
            collapsed: false,
        }
    }
}

#[must_use]
pub fn expand_sidebar(width: f32) -> SidebarLayout {
    if width <= SIDEBAR_COLLAPSED_WIDTH {
        SidebarLayout {
            width: SIDEBAR_DEFAULT_WIDTH,
            collapsed: false,
        }
    } else {
        SidebarLayout {
            width,
            collapsed: false,
        }
    }
}

struct SidebarResize;

struct SidebarResizeGhost;

impl Render for SidebarResizeGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub struct Studio {
    current: PageId,
    nav_stack: Vec<NavTarget>,
    views: HashMap<PageId, AnyView>,
    nav_collapsed: bool,
    sidebar_width: f32,
    resizing: Option<(Pixels, Pixels)>,
    pending_seed: Option<(PageId, PageSeed)>,
    subscriptions: Vec<Subscription>,
}

impl std::fmt::Debug for Studio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Studio")
            .field("current", &self.current)
            .field("nav_collapsed", &self.nav_collapsed)
            .field("sidebar_width", &self.sidebar_width)
            .field("resizing", &self.resizing)
            .field("nav_stack", &self.nav_stack)
            .field("pending_seed", &self.pending_seed)
            .finish_non_exhaustive()
    }
}

impl Studio {
    #[must_use]
    pub fn new(_: &mut Window, _: &mut Context<Self>) -> Self {
        Self {
            current: PAGES[0].meta.id,
            nav_stack: Vec::new(),
            views: HashMap::new(),
            nav_collapsed: false,
            sidebar_width: SIDEBAR_DEFAULT_WIDTH,
            resizing: None,
            pending_seed: None,
            subscriptions: Vec::new(),
        }
    }

    #[must_use]
    pub fn current_page(&self) -> PageId {
        self.current
    }

    #[must_use]
    pub fn nav_collapsed(&self) -> bool {
        self.nav_collapsed
    }

    #[must_use]
    pub fn sidebar_width(&self) -> f32 {
        if self.nav_collapsed {
            SIDEBAR_COLLAPSED_WIDTH
        } else {
            self.sidebar_width
        }
    }

    #[must_use]
    pub fn page_view(&self, page: PageId) -> Option<AnyView> {
        self.views.get(&page).cloned()
    }

    #[must_use]
    pub fn nav_stack(&self) -> &[NavTarget] {
        &self.nav_stack
    }

    pub fn navigate(&mut self, target: NavTarget, selection: Option<String>) {
        let page = page_of_nav(&target);
        self.nav_stack.push(target.clone());
        self.current = page;
        self.pending_seed = Some((
            page,
            PageSeed {
                project_key: None,
                nav: Some(target),
                selection,
            },
        ));
    }

    fn view(&mut self, page: PageId, window: &mut Window, cx: &mut Context<Self>) -> AnyView {
        let seed = match &self.pending_seed {
            Some((target, _)) if *target == page => self.pending_seed.take().map(|(_, seed)| seed),
            _ => None,
        };
        if seed.is_some() {
            self.views.remove(&page);
        }
        if let Some(view) = self.views.get(&page) {
            return view.clone();
        }
        let Some(entry) = PAGES.iter().find(|entry| entry.meta.id == page) else {
            unreachable!("page is registered")
        };
        let mount = (entry.build)(window, cx, &seed.unwrap_or_default());
        self.subscriptions.push(mount.nav_events);
        self.views.insert(page, mount.view.clone());
        mount.view
    }

    fn drag_sidebar_width(&mut self, dragged: f32) {
        if self.nav_collapsed {
            return;
        }
        let layout = apply_sidebar_width(dragged);
        self.sidebar_width = layout.width;
        self.nav_collapsed = layout.collapsed;
    }

    fn render_title_bar(cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let mono = theme.mono_font_family.clone();
        TitleBar::new()
            .h(px(TITLE_BAR_HEIGHT))
            .bg(theme.title_bar)
            .border_color(theme.border)
            .text_color(theme.foreground)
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
                            .text_color(theme.background)
                            .child("F"),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Forge Studio"),
                    ),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let collapsed = self.nav_collapsed;
        let current = self.current;
        let menu = PAGES
            .iter()
            .filter(|entry| entry.meta.group == PageGroup::Main)
            .fold(SidebarMenu::new(), |menu, entry| {
                let page = entry.meta.id;
                menu.child(
                    SidebarMenuItem::new(entry.meta.label)
                        .id(SharedString::from(format!("nav-{}", entry.meta.order)))
                        .icon(Icon::new(entry.meta.icon))
                        .collapsed(collapsed)
                        .active(page == current)
                        .on_click(cx.listener(move |studio, _, _, _| studio.current = page)),
                )
            });
        let footer = if collapsed {
            Button::new("toggle-nav")
                .ghost()
                .small()
                .icon(Icon::new(NavIcon::Expand))
                .on_click(cx.listener(|studio, _, _, _| {
                    let layout = expand_sidebar(studio.sidebar_width);
                    studio.sidebar_width = layout.width;
                    studio.nav_collapsed = layout.collapsed;
                }))
        } else {
            Button::new("toggle-nav")
                .ghost()
                .small()
                .icon(Icon::new(NavIcon::Collapse))
                .label("收起")
                .on_click(cx.listener(|studio, _, _, _| studio.nav_collapsed = true))
        };
        Sidebar::new("studio-sidebar")
            .collapsible(SidebarCollapsible::Icon)
            .collapsed(collapsed)
            .w(px(self.sidebar_width))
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

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let current = self.current;
        let view = self.view(current, window, cx);
        let title_bar = Self::render_title_bar(cx);
        let status_bar = Self::render_status_bar();
        let sidebar = self.render_sidebar(cx);
        let resizer = resize_handle("sidebar-resizer", Axis::Horizontal)
            .inside(HandleEdge::Leading)
            .on_drag(SidebarResize, |_, _, _, cx| cx.new(|_| SidebarResizeGhost))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|studio, event: &MouseDownEvent, _, _| {
                    studio.resizing = Some((event.position.x, px(studio.sidebar_width)));
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|studio, _: &MouseUpEvent, _, _| studio.resizing = None),
            );
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(title_bar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .on_drag_move(cx.listener(
                        |studio, event: &DragMoveEvent<SidebarResize>, _, _| {
                            let Some((origin_x, start_width)) = studio.resizing else {
                                return;
                            };
                            let dragged = start_width + (event.event.position.x - origin_x);
                            studio.drag_sidebar_width(dragged.as_f32());
                        },
                    ))
                    .child(sidebar)
                    .child(
                        v_flex()
                            .flex_1()
                            .self_stretch()
                            .min_w_0()
                            .min_h_0()
                            .relative()
                            .child(resizer)
                            .child(view),
                    ),
            )
            .child(status_bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::{SelectionKind, SpecView};

    fn studio() -> Studio {
        Studio {
            current: PAGES[0].meta.id,
            nav_stack: Vec::new(),
            views: HashMap::new(),
            nav_collapsed: false,
            sidebar_width: SIDEBAR_DEFAULT_WIDTH,
            resizing: None,
            pending_seed: None,
            subscriptions: Vec::new(),
        }
    }

    fn nav(selection: SelectionKind, _name: &str) -> NavTarget {
        NavTarget::Selection(selection)
    }

    #[test]
    fn navigation_switches_page_and_parks_selection_by_registry() {
        let mut studio = studio();
        studio.navigate(
            nav(SelectionKind::Expert, "grilling"),
            Some("grilling".into()),
        );
        assert_eq!(studio.current, PageId::Experts);
        let (_, seed) = studio.pending_seed.as_ref().expect("seed parked");
        assert_eq!(seed.selection.as_deref(), Some("grilling"));
        assert_eq!(seed.nav, Some(NavTarget::Selection(SelectionKind::Expert)));
    }

    #[test]
    fn navigation_to_skill_page_parks_selection() {
        let mut studio = studio();
        studio.navigate(nav(SelectionKind::Skill, "to-spec"), Some("to-spec".into()));
        assert_eq!(studio.current, PageId::Skills);
        let (_, seed) = studio.pending_seed.as_ref().expect("seed parked");
        assert_eq!(seed.selection.as_deref(), Some("to-spec"));
    }

    #[test]
    fn pending_seed_is_consumed_once_per_navigation() {
        let mut studio = studio();
        studio.navigate(nav(SelectionKind::Skill, "to-spec"), Some("to-spec".into()));
        let seed = studio.pending_seed.take().expect("seed parked").1;
        assert_eq!(seed.selection.as_deref(), Some("to-spec"));
        assert_eq!(studio.pending_seed, None);
    }

    #[test]
    fn pending_seed_stays_for_other_pages() {
        let mut studio = studio();
        studio.navigate(
            nav(SelectionKind::Expert, "grilling"),
            Some("grilling".into()),
        );
        assert_eq!(studio.current, PageId::Experts);
        let (_, seed) = studio.pending_seed.as_ref().expect("seed parked");
        assert_eq!(seed.selection.as_deref(), Some("grilling"));
        assert_eq!(seed.nav, Some(NavTarget::Selection(SelectionKind::Expert)));
    }

    #[test]
    fn navigation_records_nav_stack_and_seed_payload() {
        let mut studio = studio();
        studio.navigate(
            NavTarget::SpecDetail {
                slug: "studio-shell-common".into(),
                view: SpecView::AcLink,
            },
            None,
        );
        assert_eq!(studio.current, PageId::SpecDetail);
        assert_eq!(
            studio.nav_stack(),
            &[NavTarget::SpecDetail {
                slug: "studio-shell-common".into(),
                view: SpecView::AcLink,
            }]
        );
        let (_, seed) = studio.pending_seed.as_ref().expect("seed parked");
        assert_eq!(
            seed.nav,
            Some(NavTarget::SpecDetail {
                slug: "studio-shell-common".into(),
                view: SpecView::AcLink,
            })
        );
        studio.navigate(NavTarget::Ledger, None);
        assert_eq!(studio.nav_stack().len(), 2);
        assert_eq!(studio.current, PageId::Ledger);
    }

    #[test]
    fn dragging_below_collapse_threshold_collapses_to_icon_width() {
        let layout = apply_sidebar_width(SIDEBAR_MIN_WIDTH - 0.1);
        assert_eq!(
            layout,
            SidebarLayout {
                width: SIDEBAR_COLLAPSED_WIDTH,
                collapsed: true
            }
        );
    }

    #[test]
    fn dragging_above_threshold_stays_expanded_in_range() {
        let layout = apply_sidebar_width(200.);
        assert_eq!(
            layout,
            SidebarLayout {
                width: 200.,
                collapsed: false
            }
        );
    }

    #[test]
    fn dragging_over_max_width_clamps() {
        let layout = apply_sidebar_width(SIDEBAR_MAX_WIDTH + 100.);
        assert_eq!(
            layout,
            SidebarLayout {
                width: SIDEBAR_MAX_WIDTH,
                collapsed: false
            }
        );
    }

    #[test]
    fn expanding_from_drag_collapse_restores_default_width() {
        let layout = expand_sidebar(SIDEBAR_COLLAPSED_WIDTH);
        assert_eq!(
            layout,
            SidebarLayout {
                width: SIDEBAR_DEFAULT_WIDTH,
                collapsed: false
            }
        );
    }

    #[test]
    fn expanding_keeps_a_user_resized_width() {
        let layout = expand_sidebar(240.);
        assert_eq!(
            layout,
            SidebarLayout {
                width: 240.,
                collapsed: false
            }
        );
    }

    #[test]
    fn collapsed_width_query_reports_icon_width() {
        let mut studio = studio();
        studio.nav_collapsed = true;
        studio.sidebar_width = 240.;
        assert_eq!(studio.sidebar_width(), SIDEBAR_COLLAPSED_WIDTH);
        studio.nav_collapsed = false;
        assert_eq!(studio.sidebar_width(), 240.);
    }

    #[test]
    fn dragging_below_threshold_collapses_without_dragging_wider_afterwards() {
        let mut studio = studio();
        studio.sidebar_width = 240.;
        studio.drag_sidebar_width(SIDEBAR_MIN_WIDTH - 0.1);
        assert!(studio.nav_collapsed);
        assert_eq!(studio.sidebar_width, SIDEBAR_COLLAPSED_WIDTH);
        studio.drag_sidebar_width(200.);
        assert!(studio.nav_collapsed);
        assert_eq!(studio.sidebar_width, SIDEBAR_COLLAPSED_WIDTH);
    }
}
