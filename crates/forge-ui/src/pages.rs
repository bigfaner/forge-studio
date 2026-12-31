use std::path::PathBuf;
use std::rc::Rc;
use std::sync::LazyLock;

use gpui_kit::{AnyElement, AnyView, App, Context, EventEmitter, Subscription, WeakEntity, Window};

use forge_agents::Agent;

use crate::project_list::ProjectRow;

pub mod project;
pub mod settings;

pub use project::tree_source::load_tree_rail;

use crate::common::wire::{TreeRailState, TreeRowKey};
use crate::icons::NavIcon;
use crate::shell_counts::ShellStatus;
use crate::{Studio, experts_page, hooks_page, integration_page, mcp_page, skills_page};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PageId {
    Skills,
    Experts,
    Integration,
    Mcp,
    Hooks,
    Overview,
    RoadmapXray,
    SpecDetail,
    Ledger,
    Settings,
}

impl PageId {
    pub const ALL: [PageId; 10] = [
        PageId::Skills,
        PageId::Experts,
        PageId::Integration,
        PageId::Mcp,
        PageId::Hooks,
        PageId::Overview,
        PageId::RoadmapXray,
        PageId::SpecDetail,
        PageId::Ledger,
        PageId::Settings,
    ];
}

/// 「一个图标入口 → 多个子页」：项目管理组四子页共用一个侧栏入口。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PageGroup {
    Project,
    Main,
    System,
}

impl PageGroup {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Project => "项目管理",
            Self::Main => "Agent",
            Self::System => "系统",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpecView {
    AcLink,
    Evidence,
    Dag,
    Swimlane,
}

/// 跨页跳转的选中类别：只描述条目属于哪类正本，不携带具体应用。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SelectionKind {
    Skill,
    Expert,
}

/// 页面发出的导航目标；由应用壳记栈并注入目标页 seed。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavTarget {
    Overview,
    Roadmap { slug: String },
    Milestone { roadmap: String, id: String },
    SpecDetail { slug: String, view: SpecView },
    Ledger,
    Settings,
    Selection(SelectionKind),
    AgentIntegration { highlight: Option<String> },
    AgentHooks { expand: Option<String> },
    AgentMcp,
    BuiltinSkill(BuiltinSkillSeed),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltinSkillSeed {
    pub app: Agent,
    pub source_detail: String,
    pub entry_name: String,
    pub path: PathBuf,
}

impl BuiltinSkillSeed {
    #[must_use]
    pub fn readonly_title(&self) -> String {
        format!("只读 · {}内置", self.app.definition().identity.display_name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavEvent {
    pub target: NavTarget,
    pub selection: Option<String>,
}

#[must_use]
pub fn readonly_skill(nav: Option<&NavTarget>) -> Option<BuiltinSkillSeed> {
    match nav {
        Some(NavTarget::BuiltinSkill(seed)) => Some(seed.clone()),
        _ => None,
    }
}

/// 左树行键 → 跨页导航目标（透视页与里程碑页同形单源）。
#[must_use]
pub fn nav_target(key: &TreeRowKey) -> NavTarget {
    match key {
        TreeRowKey::Overview => NavTarget::Overview,
        TreeRowKey::Ledger => NavTarget::Ledger,
        TreeRowKey::Roadmap(slug) => NavTarget::Roadmap { slug: slug.clone() },
        TreeRowKey::Milestone { roadmap, id } => NavTarget::Milestone {
            roadmap: roadmap.clone(),
            id: id.clone(),
        },
        TreeRowKey::Spec { slug, .. } => NavTarget::SpecDetail {
            slug: slug.clone(),
            view: SpecView::AcLink,
        },
    }
}

#[derive(Debug)]
pub struct PageMeta {
    pub id: PageId,
    pub order: u32,
    pub label: &'static str,
    pub icon: NavIcon,
    pub group: PageGroup,
    pub selection: Option<SelectionKind>,
}

/// 注入种子：跨页跳转时由应用壳在目标页创建/激活时传入。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageSeed {
    pub project_key: Option<String>,
    /// 项目显示名（壳项目清单投影；右栏项目配置头部用）。
    pub project_name: Option<String>,
    /// 当前项目根（壳项目清单投影的 path；无选中项目时为空）。
    pub project_root: Option<PathBuf>,
    /// 壳项目清单快照（与顶栏弹层同源）。
    pub projects: Vec<ProjectRow>,
    pub nav: Option<NavTarget>,
    pub selection: Option<String>,
    pub selected_agent: Option<String>,
    pub readonly_skill: Option<BuiltinSkillSeed>,
    /// 壳层持有的左树实体（页面挂载只接线渲染，不自建）。
    pub rail: Option<WeakEntity<TreeRailState>>,
}

pub type HeaderActionsRenderer = Rc<dyn Fn(&App) -> Option<AnyElement>>;

pub struct PageMount {
    pub view: AnyView,
    pub nav_events: Subscription,
    pub shell_status: Subscription,
    pub header_actions: Option<HeaderActionsRenderer>,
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

fn mount_entity<E: EventEmitter<NavEvent> + EventEmitter<ShellStatus> + gpui_kit::Render>(
    page: gpui_kit::Entity<E>,
    cx: &mut Context<Studio>,
) -> PageMount {
    let nav_events = cx.subscribe(&page, |studio: &mut Studio, _, event: &NavEvent, _| {
        studio.navigate(event.target.clone(), event.selection.clone());
    });
    let shell_status = cx.subscribe(&page, |studio: &mut Studio, _, status: &ShellStatus, cx| {
        studio.invalidate(status.clone(), cx);
    });
    PageMount {
        view: page.into(),
        nav_events,
        shell_status,
        header_actions: None,
    }
}

fn mount<E: EventEmitter<NavEvent> + EventEmitter<ShellStatus> + gpui_kit::Render>(
    build: impl FnOnce(&mut Window, &mut Context<Studio>, &PageSeed) -> gpui_kit::Entity<E>,
    window: &mut Window,
    cx: &mut Context<Studio>,
    seed: &PageSeed,
) -> PageMount {
    mount_entity(build(window, cx, seed), cx)
}

fn mount_with_header_actions<
    E: EventEmitter<NavEvent> + EventEmitter<ShellStatus> + gpui_kit::Render,
>(
    build: impl FnOnce(&mut Window, &mut Context<Studio>, &PageSeed) -> gpui_kit::Entity<E>,
    header_actions: fn(&gpui_kit::Entity<E>, &App) -> AnyElement,
    window: &mut Window,
    cx: &mut Context<Studio>,
    seed: &PageSeed,
) -> PageMount {
    let page = build(window, cx, seed);
    let weak = page.downgrade();
    let mut mounted = mount_entity(page, cx);
    mounted.header_actions = Some(Rc::new(move |cx| {
        weak.upgrade().map(|page| header_actions(&page, cx))
    }));
    mounted
}

#[must_use]
pub fn page_of(selection: SelectionKind) -> Option<PageId> {
    PAGES
        .iter()
        .find(|entry| entry.meta.selection == Some(selection))
        .map(|entry| entry.meta.id)
}

#[must_use]
pub fn page_of_nav(target: &NavTarget) -> PageId {
    match target {
        NavTarget::Overview => PageId::Overview,
        NavTarget::Roadmap { .. } | NavTarget::Milestone { .. } => PageId::RoadmapXray,
        NavTarget::SpecDetail { .. } => PageId::SpecDetail,
        NavTarget::Ledger => PageId::Ledger,
        NavTarget::Settings => PageId::Settings,
        NavTarget::Selection(kind) => match page_of(*kind) {
            Some(page) => page,
            None => unreachable!("selection kind is registered"),
        },
        NavTarget::AgentIntegration { .. } => PageId::Integration,
        NavTarget::AgentHooks { .. } => PageId::Hooks,
        NavTarget::BuiltinSkill(_) => PageId::Skills,
        NavTarget::AgentMcp => PageId::Mcp,
    }
}

pub static PAGES: LazyLock<Vec<PageEntry>> = LazyLock::new(|| {
    vec![
        PageEntry {
            meta: PageMeta {
                id: PageId::Overview,
                order: 5,
                label: "概览",
                icon: NavIcon::Overview,
                group: PageGroup::Project,
                selection: None,
            },
            build: |window, cx, seed| mount(project::overview::build, window, cx, seed),
        },
        PageEntry {
            meta: PageMeta {
                id: PageId::RoadmapXray,
                order: 6,
                label: "路线图透视",
                icon: NavIcon::RoadmapXray,
                group: PageGroup::Project,
                selection: None,
            },
            build: |window, cx, seed| {
                if matches!(seed.nav.as_ref(), Some(NavTarget::Milestone { .. })) {
                    mount(project::milestone::build, window, cx, seed)
                } else {
                    mount(project::roadmap_xray::build, window, cx, seed)
                }
            },
        },
        PageEntry {
            meta: PageMeta {
                id: PageId::SpecDetail,
                order: 7,
                label: "规格详情",
                icon: NavIcon::SpecDetail,
                group: PageGroup::Project,
                selection: None,
            },
            build: |window, cx, seed| mount(project::spec_detail::build, window, cx, seed),
        },
        PageEntry {
            meta: PageMeta {
                id: PageId::Ledger,
                order: 8,
                label: "Bug 台账",
                icon: NavIcon::Ledger,
                group: PageGroup::Project,
                selection: None,
            },
            build: |window, cx, seed| mount(project::ledger::build, window, cx, seed),
        },
        PageEntry {
            meta: PageMeta {
                id: PageId::Integration,
                order: 10,
                label: "集成总览",
                icon: NavIcon::Integrations,
                group: PageGroup::Main,
                selection: None,
            },
            build: |window, cx, seed| mount(integration_page::build, window, cx, seed),
        },
        PageEntry {
            meta: PageMeta {
                id: PageId::Skills,
                order: 20,
                label: "技能",
                icon: NavIcon::Skills,
                group: PageGroup::Main,
                selection: Some(SelectionKind::Skill),
            },
            build: |window, cx, seed| {
                mount_with_header_actions(
                    skills_page::build,
                    skills_page::header_actions,
                    window,
                    cx,
                    seed,
                )
            },
        },
        PageEntry {
            meta: PageMeta {
                id: PageId::Experts,
                order: 30,
                label: "专家",
                icon: NavIcon::Experts,
                group: PageGroup::Main,
                selection: Some(SelectionKind::Expert),
            },
            build: |window, cx, seed| {
                mount_with_header_actions(
                    experts_page::build,
                    experts_page::header_actions,
                    window,
                    cx,
                    seed,
                )
            },
        },
        PageEntry {
            meta: PageMeta {
                id: PageId::Mcp,
                order: 40,
                label: "MCP",
                icon: NavIcon::Mcp,
                group: PageGroup::Main,
                selection: None,
            },
            build: |window, cx, seed| mount(mcp_page::build, window, cx, seed),
        },
        PageEntry {
            meta: PageMeta {
                id: PageId::Hooks,
                order: 50,
                label: "Hooks",
                icon: NavIcon::Hooks,
                group: PageGroup::Main,
                selection: None,
            },
            build: |window, cx, seed| mount(hooks_page::build, window, cx, seed),
        },
        PageEntry {
            meta: PageMeta {
                id: PageId::Settings,
                order: 90,
                label: "设置",
                icon: NavIcon::Integrations,
                group: PageGroup::System,
                selection: None,
            },
            build: |window, cx, seed| mount(settings::build, window, cx, seed),
        },
    ]
});

#[derive(Debug)]
pub struct PageGrouping {
    pub group: PageGroup,
    pub pages: Vec<&'static PageEntry>,
}

impl PageGrouping {
    #[must_use]
    pub fn sidebar_entries(&self) -> &[&'static PageEntry] {
        match self.group {
            PageGroup::Project | PageGroup::Main => &self.pages[..1],
            PageGroup::System => &self.pages,
        }
    }

    #[must_use]
    pub fn entry_label(&self, entry: &PageEntry) -> &'static str {
        match self.group {
            PageGroup::Project | PageGroup::Main => self.group.label(),
            PageGroup::System => entry.meta.label,
        }
    }

    #[must_use]
    pub fn highlights(&self, entry: &PageEntry, current: PageId) -> bool {
        match self.group {
            PageGroup::Project | PageGroup::Main => {
                self.pages.iter().any(|page| page.meta.id == current)
            }
            PageGroup::System => entry.meta.id == current,
        }
    }
}

#[must_use]
pub fn grouped_pages() -> Vec<PageGrouping> {
    let mut ordered: Vec<&PageEntry> = PAGES
        .iter()
        .filter(|entry| entry.meta.group != PageGroup::System)
        .collect();
    ordered.sort_by_key(|entry| entry.meta.order);

    let mut groups: Vec<PageGrouping> = Vec::new();
    for entry in ordered {
        match groups.last_mut() {
            Some(group) if group.group == entry.meta.group => group.pages.push(entry),
            _ => groups.push(PageGrouping {
                group: entry.meta.group,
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
    fn registrations_carry_label_group_and_builder() {
        for entry in PAGES.iter() {
            assert_ne!(entry.meta.label, "");
        }
    }

    #[test]
    fn project_group_holds_four_subpages() {
        let project: Vec<&PageEntry> = PAGES
            .iter()
            .filter(|entry| entry.meta.group == PageGroup::Project)
            .collect();
        let ids: Vec<PageId> = project.iter().map(|entry| entry.meta.id).collect();
        assert_eq!(
            ids,
            vec![
                PageId::Overview,
                PageId::RoadmapXray,
                PageId::SpecDetail,
                PageId::Ledger
            ]
        );
        assert_eq!(project[0].meta.group.label(), "项目管理");
    }

    #[test]
    fn main_group_holds_five_agent_subpages() {
        let main: Vec<PageId> = PAGES
            .iter()
            .filter(|entry| entry.meta.group == PageGroup::Main)
            .map(|entry| entry.meta.id)
            .collect();
        assert_eq!(
            main,
            vec![
                PageId::Integration,
                PageId::Skills,
                PageId::Experts,
                PageId::Mcp,
                PageId::Hooks
            ]
        );
    }

    #[test]
    fn main_group_sidebar_collapses_to_single_agent_entry() {
        let main = grouped_pages()
            .into_iter()
            .find(|group| group.group == PageGroup::Main)
            .expect("Agent 组注册");
        let entries = main.sidebar_entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].meta.id, PageId::Integration);
        assert_eq!(main.entry_label(entries[0]), "Agent");
        assert!(main.highlights(entries[0], PageId::Integration));
        assert!(main.highlights(entries[0], PageId::Skills));
        assert!(main.highlights(entries[0], PageId::Experts));
        assert!(main.highlights(entries[0], PageId::Mcp));
        assert!(main.highlights(entries[0], PageId::Hooks));
        assert!(!main.highlights(entries[0], PageId::Overview));
    }

    #[test]
    fn project_group_sidebar_collapses_to_one_entry() {
        let project = grouped_pages()
            .into_iter()
            .find(|group| group.group == PageGroup::Project)
            .expect("项目组注册");
        assert_eq!(project.sidebar_entries().len(), 1);
        assert_eq!(project.sidebar_entries()[0].meta.id, PageId::Overview);
        assert_eq!(
            project.entry_label(project.sidebar_entries()[0]),
            "项目管理"
        );
        assert!(project.highlights(project.sidebar_entries()[0], PageId::Ledger));
        assert!(!project.highlights(project.sidebar_entries()[0], PageId::Experts));
    }

    #[test]
    fn grouped_pages_orders_groups_by_their_first_entry() {
        let groups = grouped_pages();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].group, PageGroup::Project);
        assert_eq!(groups[0].pages[0].meta.id, PageId::Overview);
        assert_eq!(groups[1].group, PageGroup::Main);
        assert_eq!(groups[1].pages[0].meta.id, PageId::Integration);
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

    #[test]
    fn every_nav_target_maps_to_a_registered_page() {
        let targets = vec![
            NavTarget::Overview,
            NavTarget::Roadmap { slug: "r".into() },
            NavTarget::Milestone {
                roadmap: "r".into(),
                id: "m".into(),
            },
            NavTarget::SpecDetail {
                slug: "s".into(),
                view: SpecView::AcLink,
            },
            NavTarget::SpecDetail {
                slug: "s".into(),
                view: SpecView::Evidence,
            },
            NavTarget::SpecDetail {
                slug: "s".into(),
                view: SpecView::Dag,
            },
            NavTarget::SpecDetail {
                slug: "s".into(),
                view: SpecView::Swimlane,
            },
            NavTarget::Ledger,
            NavTarget::Settings,
            NavTarget::Selection(SelectionKind::Skill),
            NavTarget::Selection(SelectionKind::Expert),
            NavTarget::AgentIntegration {
                highlight: Some("my-skill".into()),
            },
            NavTarget::AgentHooks {
                expand: Some("PreToolUse".into()),
            },
            NavTarget::AgentMcp,
        ];
        for target in &targets {
            let page = page_of_nav(target);
            assert!(
                PAGES.iter().any(|entry| entry.meta.id == page),
                "{target:?} 映射到未注册页面 {page:?}"
            );
        }
    }

    #[test]
    fn nav_target_maps_by_group_member() {
        assert_eq!(page_of_nav(&NavTarget::Overview), PageId::Overview);
        assert_eq!(
            page_of_nav(&NavTarget::Roadmap { slug: "r".into() }),
            PageId::RoadmapXray
        );
        assert_eq!(
            page_of_nav(&NavTarget::Milestone {
                roadmap: "r".into(),
                id: "m".into()
            }),
            PageId::RoadmapXray
        );
        assert_eq!(
            page_of_nav(&NavTarget::SpecDetail {
                slug: "s".into(),
                view: SpecView::Dag
            }),
            PageId::SpecDetail
        );
        assert_eq!(page_of_nav(&NavTarget::Ledger), PageId::Ledger);
        assert_eq!(
            page_of_nav(&NavTarget::Selection(SelectionKind::Skill)),
            PageId::Skills
        );
        assert_eq!(
            page_of_nav(&NavTarget::Selection(SelectionKind::Expert)),
            PageId::Experts
        );
        assert_eq!(
            page_of_nav(&NavTarget::AgentIntegration { highlight: None }),
            PageId::Integration
        );
        assert_eq!(
            page_of_nav(&NavTarget::AgentHooks { expand: None }),
            PageId::Hooks
        );
        assert_eq!(page_of_nav(&NavTarget::AgentMcp), PageId::Mcp);
    }

    #[test]
    fn seed_defaults_to_empty() {
        let seed = PageSeed::default();
        assert_eq!(seed.project_key, None);
        assert_eq!(seed.nav, None);
        assert_eq!(seed.selection, None);
        assert!(seed.rail.is_none());
        assert_eq!(seed.project_root, None);
        assert!(seed.projects.is_empty(), "{:?}", seed.projects);
    }
}
