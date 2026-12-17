use gpui_kit::{AnyView, AppContext as _, Context, Window};

use crate::Studio;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PageId {
    Skills,
    Experts,
    Integration,
}

impl PageId {
    pub const ALL: [PageId; 3] = [PageId::Skills, PageId::Experts, PageId::Integration];
}

#[derive(Debug)]
pub struct PageMeta {
    pub id: PageId,
    pub display_name: &'static str,
    pub icon: gpui_kit::assets::IconName,
    pub group: &'static str,
    pub order: u32,
}

pub type PageBuilder = fn(&mut Window, &mut Context<Studio>) -> AnyView;

#[derive(Debug)]
pub struct PageEntry {
    pub meta: PageMeta,
    pub build: PageBuilder,
}

pub static PAGES: [PageEntry; 3] = [
    PageEntry {
        meta: PageMeta {
            id: PageId::Skills,
            display_name: "技能",
            icon: gpui_kit::assets::IconName::Star,
            group: "主导航",
            order: 10,
        },
        build: pending_build,
    },
    PageEntry {
        meta: PageMeta {
            id: PageId::Experts,
            display_name: "专家团",
            icon: gpui_kit::assets::IconName::User,
            group: "主导航",
            order: 20,
        },
        build: pending_build,
    },
    PageEntry {
        meta: PageMeta {
            id: PageId::Integration,
            display_name: "Agent 集成",
            icon: gpui_kit::assets::IconName::PanelRight,
            group: "主导航",
            order: 30,
        },
        build: pending_build,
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

struct PendingPage;

impl gpui_kit::Render for PendingPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
        gpui_kit::div()
    }
}

fn pending_build(_: &mut Window, cx: &mut Context<Studio>) -> AnyView {
    cx.new(|_| PendingPage).into()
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
}
