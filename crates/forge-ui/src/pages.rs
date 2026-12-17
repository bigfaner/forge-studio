use gpui_kit::{AnyView, Context, EventEmitter, Subscription, WeakEntity, Window};

use crate::{Studio, experts_page, integration_page, skills_page};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PageId {
    Skills,
    Experts,
    Integration,
}

impl PageId {
    pub const ALL: [PageId; 3] = [PageId::Skills, PageId::Experts, PageId::Integration];
}

/// 跨页跳转的选中类别：只描述条目属于哪类正本，不携带具体应用。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SelectionKind {
    Skill,
    Expert,
}

/// 页面发出的跨页跳转请求：跳到某类正本所在页并选中某条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavEvent {
    pub selection: SelectionKind,
    pub name: String,
}

/// 确认对话框的呈现数据：页面侧组装，应用壳以全窗口遮罩呈现。
///
/// 上游 gpui-kit Dialog 的 popup 呈现路径在本机 1493×1072 release 下
/// 含中文按钮即整面不绘制（最小复现见走查记录），因此确认对话框改为
/// 应用壳普通绘制路径承载，不走 Dialog。
#[derive(Debug, Clone)]
pub struct ConfirmOverlay {
    pub title: String,
    pub note: String,
    pub entries: Vec<(String, String)>,
    pub ok_label: String,
    pub page: WeakEntity<integration_page::IntegrationPage>,
    pub agent_ix: Option<usize>,
    pub uninstall: bool,
}

/// 页面发出的确认对话框生命周期事件。
#[derive(Debug)]
pub enum ConfirmEvent {
    Opened(Box<ConfirmOverlay>),
    Closed,
}

#[derive(Debug)]
pub struct PageMeta {
    pub id: PageId,
    pub display_name: &'static str,
    pub icon: gpui_kit::assets::IconName,
    pub group: &'static str,
    pub order: u32,
    pub selection: Option<SelectionKind>,
}

/// 选中项注入种子：跨页跳转时由应用壳在目标页创建/激活时传入。
#[derive(Debug)]
pub struct PageSeed {
    pub selection: Option<String>,
}

pub struct PageMount {
    pub view: AnyView,
    pub nav_events: Subscription,
    pub confirm_events: Subscription,
}

impl std::fmt::Debug for PageMount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageMount")
            .field("view", &self.view)
            .finish_non_exhaustive()
    }
}

pub type PageMounter = fn(&mut Window, &mut Context<Studio>, &PageSeed) -> PageMount;

#[derive(Debug)]
pub struct PageEntry {
    pub meta: PageMeta,
    pub build: PageMounter,
}

fn mount<E>(
    build: impl FnOnce(&mut Window, &mut Context<Studio>, &PageSeed) -> gpui_kit::Entity<E>,
    window: &mut Window,
    cx: &mut Context<Studio>,
    seed: &PageSeed,
) -> PageMount
where
    E: EventEmitter<NavEvent> + EventEmitter<ConfirmEvent> + gpui_kit::Render,
{
    let page = build(window, cx, seed);
    let nav_events = cx.subscribe(&page, |studio: &mut Studio, _, event: &NavEvent, _| {
        studio.navigate(event);
    });
    let confirm_events = cx.subscribe_in(
        &page,
        window,
        |studio: &mut Studio,
         _,
         event: &ConfirmEvent,
         _window: &mut Window,
         cx: &mut Context<Studio>| match event {
            ConfirmEvent::Opened(overlay) => {
                studio.pending_confirm = Some((**overlay).clone());
                cx.notify();
            }
            ConfirmEvent::Closed => {
                studio.pending_confirm = None;
                cx.notify();
            }
        },
    );
    PageMount {
        view: page.into(),
        nav_events,
        confirm_events,
    }
}

#[must_use]
pub fn page_of(selection: SelectionKind) -> Option<PageId> {
    PAGES
        .iter()
        .find(|entry| entry.meta.selection == Some(selection))
        .map(|entry| entry.meta.id)
}

pub static PAGES: [PageEntry; 3] = [
    PageEntry {
        meta: PageMeta {
            id: PageId::Skills,
            display_name: "技能",
            icon: gpui_kit::assets::IconName::Star,
            group: "主导航",
            order: 10,
            selection: Some(SelectionKind::Skill),
        },
        build: |window, cx, seed| mount(skills_page::build, window, cx, seed),
    },
    PageEntry {
        meta: PageMeta {
            id: PageId::Experts,
            display_name: "专家团",
            icon: gpui_kit::assets::IconName::User,
            group: "主导航",
            order: 20,
            selection: Some(SelectionKind::Expert),
        },
        build: |window, cx, seed| mount(experts_page::build, window, cx, seed),
    },
    PageEntry {
        meta: PageMeta {
            id: PageId::Integration,
            display_name: "Agent 集成",
            icon: gpui_kit::assets::IconName::PanelRight,
            group: "主导航",
            order: 30,
            selection: None,
        },
        build: |window, cx, seed| mount(integration_page::build, window, cx, seed),
    },
];

#[derive(Debug)]
pub struct PageGroup {
    pub name: &'static str,
    pub pages: Vec<&'static PageEntry>,
}

#[must_use]
pub fn grouped_pages() -> Vec<PageGroup> {
    let mut ordered: Vec<&PageEntry> = PAGES.iter().collect();
    ordered.sort_by_key(|entry| entry.meta.order);

    let mut groups: Vec<PageGroup> = Vec::new();
    for entry in ordered {
        match groups.last_mut() {
            Some(group) if group.name == entry.meta.group => group.pages.push(entry),
            _ => groups.push(PageGroup {
                name: entry.meta.group,
                pages: vec![entry],
            }),
        }
    }

    groups.sort_by_key(|group| group.pages[0].meta.order);
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries_by_id() -> Vec<PageId> {
        PAGES.iter().map(|entry| entry.meta.id).collect()
    }

    #[test]
    fn every_page_id_is_registered_exactly_once() {
        assert_eq!(PAGES.len(), PageId::ALL.len());
        let mut ids = entries_by_id();
        ids.sort_by_key(|id| *id);
        let mut expected = PageId::ALL;
        expected.sort_by_key(|id| *id);
        assert_eq!(ids, expected);
    }

    #[test]
    fn registrations_are_ordered_by_order_field() {
        let orders: Vec<u32> = PAGES.iter().map(|entry| entry.meta.order).collect();
        let mut sorted = orders.clone();
        sorted.sort_unstable();
        assert_eq!(orders, sorted);
    }

    #[test]
    fn registrations_carry_display_name_group_and_builder() {
        for entry in &PAGES {
            assert_ne!(entry.meta.display_name, "");
            assert_ne!(entry.meta.group, "");
        }
    }

    #[test]
    fn grouped_pages_keeps_one_group_in_order() {
        let groups = grouped_pages();
        assert_eq!(groups.len(), 1);
        let group = &groups[0];
        assert_eq!(group.name, "主导航");
        let display_names: Vec<&str> = group
            .pages
            .iter()
            .map(|entry| entry.meta.display_name)
            .collect();
        assert_eq!(display_names, vec!["技能", "专家团", "Agent 集成"]);
    }

    #[test]
    fn grouped_pages_sorts_entries_by_order_within_group() {
        let groups = grouped_pages();
        let orders: Vec<u32> = groups[0]
            .pages
            .iter()
            .map(|entry| entry.meta.order)
            .collect();
        assert_eq!(orders, vec![10, 20, 30]);
    }

    #[test]
    fn grouped_pages_orders_groups_by_their_first_entry() {
        let groups = grouped_pages();
        let first_orders: Vec<u32> = groups
            .iter()
            .map(|group| group.pages[0].meta.order)
            .collect();
        let mut sorted = first_orders.clone();
        sorted.sort_unstable();
        assert_eq!(first_orders, sorted);
    }

    #[test]
    fn selection_kind_maps_to_registered_page() {
        assert_eq!(page_of(SelectionKind::Skill), Some(PageId::Skills));
        assert_eq!(page_of(SelectionKind::Expert), Some(PageId::Experts));
    }

    #[test]
    fn selection_kinds_are_paged_without_app_variants() {
        assert_ne!(SelectionKind::Skill, SelectionKind::Expert);
    }
}
