//! 左树 TreeRail（L3 公共复合，ui-usage §4）：三区项目上下文栏。
//!
//! 连线画布与节点卡（WireCanvas / NodeCard）由 6.1 同文件续作。
//! 本模块只依赖 gpui-kit 与自身数据结构；内核类型由页面模块转换后喂入
//! （读面装配在 `pages/project/tree_source.rs`）。行点击经 `TreeRowKey`
//! 回调上抛，树内不直接挂页。

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::theme::Theme;
use gpui_kit::component::tree::{TreeEntry, TreeItem, TreeState, tree};
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, WeakEntity, Window, div, px,
    rgb,
};

use crate::common::sort::sort_by_rank;
use crate::common::widgets::{PillVariant, pill_preset};
use crate::theme::{DOT_AMBER, DOT_GREEN, DOT_NEUTRAL, TX_PLACEHOLDER, dot_color};

/// 每层子节点先露个数，超出显示「展开更多（还有 n 项）」（裁决 22）。
pub const CHILD_BATCH: usize = 5;

/// 左树行宽（ui-usage §4）。
pub const TREE_RAIL_WIDTH: f32 = 224.;

/// 独立 Spec 分区在展开集合里的合成键。
const STANDALONE_KEY: &str = "standalone";
/// Roadmap 根列表在展开集合里的合成键。
const ROADMAPS_KEY: &str = "roadmaps";

type RowMap = HashMap<SharedString, RowView>;

/// 区行右侧徽标（pill 变体 + 文案）。
type ZoneBadge = (PillVariant, String);

/// 状态点四态：琥珀等待 / 转圈运行 / 灰中性 / 绿完成。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeStatus {
    Waiting,
    Running,
    Neutral,
    Completed,
}

impl TreeStatus {
    /// 排序秩：同级未完成在前（待评审 / 待验收 0 → 进行中 1 → 待开始 / 草稿 2
    /// → 已完成 / 已废弃 3）。内核状态 → 本态的映射由读面装配提供。
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::Waiting => 0,
            Self::Running => 1,
            Self::Neutral => 2,
            Self::Completed => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecNode {
    pub slug: String,
    pub status: TreeStatus,
    /// AC 汇总（done, total）；三级行不渲染，里程碑行聚合后渲染。
    pub ac_done: u64,
    pub ac_total: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MilestoneNode {
    pub id: String,
    pub seq: i64,
    pub title: String,
    pub status: TreeStatus,
    pub specs: Vec<SpecNode>,
}

impl MilestoneNode {
    #[must_use]
    pub fn ac_done(&self) -> u64 {
        self.specs.iter().map(|spec| spec.ac_done).sum()
    }

    #[must_use]
    pub fn ac_total(&self) -> u64 {
        self.specs.iter().map(|spec| spec.ac_total).sum()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadmapNode {
    pub slug: String,
    pub status: TreeStatus,
    pub milestones: Vec<MilestoneNode>,
}

/// 左树读面模型（内核无关）：三区数据。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeRailModel {
    pub overview_pending: u64,
    pub overview_specs: u64,
    pub ledger_open: u64,
    pub ledger_total: u64,
    pub roadmaps: Vec<RoadmapNode>,
    pub standalone: Vec<SpecNode>,
}

/// 行点击上抛键：装配层映射为 `NavTarget`，树内不直接挂页。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeRowKey {
    Overview,
    Ledger,
    Roadmap(String),
    Milestone { roadmap: String, id: String },
    Spec { slug: String, standalone: bool },
}

pub type RowClickHandler = Rc<dyn Fn(&TreeRowKey, &mut Window, &mut App)>;

/// 窗口化纯函数：返回（可见数，隐藏数）；点「展开更多」一次全展开。
#[must_use]
pub fn child_window(total: usize, show_all: bool) -> (usize, Option<usize>) {
    if total <= CHILD_BATCH || show_all {
        (total, None)
    } else {
        (CHILD_BATCH, Some(total - CHILD_BATCH))
    }
}

/// 一条树行的展示快照（键、文案、点、meta、箭头 id）。
struct RowView {
    row_id: SharedString,
    key: Option<TreeRowKey>,
    label: SharedString,
    mono: bool,
    semibold: bool,
    text_size: f32,
    status: Option<TreeStatus>,
    meta: Option<String>,
    caret_id: Option<SharedString>,
}

fn spec_row_id(slug: &str) -> SharedString {
    SharedString::from(format!("tree-spec-{slug}"))
}

fn more_view(parent: &str, hidden: usize) -> (SharedString, RowView) {
    let item_id = SharedString::from(format!("more-{parent}"));
    let view = RowView {
        row_id: SharedString::from(format!("tree-more-{parent}")),
        key: None,
        label: SharedString::from(format!("展开更多（还有 {hidden} 项）")),
        mono: false,
        semibold: false,
        text_size: 11.5,
        status: None,
        meta: None,
        caret_id: None,
    };
    (item_id, view)
}

fn ranked<T: Clone>(input: &[T], rank_of: impl Fn(&T) -> u8) -> Vec<T> {
    let mut items = input.to_vec();
    sort_by_rank(&mut items, rank_of);
    items
}

fn push_spec_rows(
    milestone: &MilestoneNode,
    ms_id: &str,
    expanded_more: &HashSet<String>,
    rows: &mut RowMap,
) -> (Vec<TreeItem>, Option<usize>) {
    let specs = ranked(&milestone.specs, |spec| spec.status.rank());
    let (visible, hidden) = child_window(specs.len(), expanded_more.contains(ms_id));
    let mut items = Vec::new();
    for spec in &specs[..visible] {
        let sp_id = format!("sp-{}", spec.slug);
        rows.insert(
            SharedString::from(sp_id.clone()),
            RowView {
                row_id: spec_row_id(&spec.slug),
                key: Some(TreeRowKey::Spec {
                    slug: spec.slug.clone(),
                    standalone: false,
                }),
                label: SharedString::from(spec.slug.clone()),
                mono: true,
                semibold: false,
                text_size: 11.5,
                status: Some(spec.status),
                meta: None,
                caret_id: None,
            },
        );
        items.push(TreeItem::new(sp_id, spec.slug.clone()));
    }
    (items, hidden)
}

fn push_milestone_rows(
    parent_key: &str,
    roadmap: &RoadmapNode,
    expanded: &HashSet<String>,
    expanded_more: &HashSet<String>,
    rows: &mut RowMap,
) -> (Vec<TreeItem>, Option<usize>) {
    let milestones = ranked(&roadmap.milestones, |milestone| milestone.status.rank());
    let (visible, hidden) = child_window(milestones.len(), expanded_more.contains(parent_key));
    let mut items = Vec::new();
    for milestone in &milestones[..visible] {
        let ms_id = format!("ms-{}-{}", roadmap.slug, milestone.seq);
        rows.insert(
            SharedString::from(ms_id.clone()),
            RowView {
                row_id: SharedString::from(format!("tree-{ms_id}")),
                key: Some(TreeRowKey::Milestone {
                    roadmap: roadmap.slug.clone(),
                    id: milestone.id.clone(),
                }),
                label: SharedString::from(milestone.title.clone()),
                mono: false,
                semibold: false,
                text_size: 12.5,
                status: Some(milestone.status),
                meta: Some(format!("{}/{}", milestone.ac_done(), milestone.ac_total())),
                caret_id: Some(SharedString::from(format!("tree-caret-{ms_id}"))),
            },
        );
        let (spec_items, hidden_specs) = push_spec_rows(milestone, &ms_id, expanded_more, rows);
        let mut ms_item = TreeItem::new(ms_id.clone(), milestone.title.clone())
            .expanded(expanded.contains(&ms_id))
            .children(spec_items);
        if let Some(hidden) = hidden_specs {
            let (more_id, view) = more_view(&ms_id, hidden);
            rows.insert(more_id.clone(), view);
            ms_item = ms_item.child(TreeItem::new(more_id, SharedString::from("")));
        }
        items.push(ms_item);
    }
    (items, hidden)
}

/// 模型 → 树项：同级先经秩排序，再逐层窗口化（每批 5 + 展开更多）。
/// 折叠集合由调用方保持（会话内），重建时按集合恢复展开态。
fn build_items(
    model: &TreeRailModel,
    expanded: &HashSet<String>,
    expanded_more: &HashSet<String>,
) -> (Vec<TreeItem>, RowMap) {
    let mut rows = RowMap::new();
    let roadmaps = ranked(&model.roadmaps, |roadmap| roadmap.status.rank());
    let (visible_roads, hidden_roads) =
        child_window(roadmaps.len(), expanded_more.contains(ROADMAPS_KEY));
    let mut items = Vec::new();
    for roadmap in &roadmaps[..visible_roads] {
        let rm_id = format!("rm-{}", roadmap.slug);
        rows.insert(
            SharedString::from(rm_id.clone()),
            RowView {
                row_id: SharedString::from(format!("tree-rm-{}", roadmap.slug)),
                key: Some(TreeRowKey::Roadmap(roadmap.slug.clone())),
                label: SharedString::from(roadmap.slug.clone()),
                mono: true,
                semibold: true,
                text_size: 12.,
                status: None,
                meta: None,
                caret_id: Some(SharedString::from(format!(
                    "tree-caret-rm-{}",
                    roadmap.slug
                ))),
            },
        );
        let (milestone_items, hidden_ms) =
            push_milestone_rows(&rm_id, roadmap, expanded, expanded_more, &mut rows);
        let mut rm_item = TreeItem::new(rm_id.clone(), roadmap.slug.clone())
            .expanded(expanded.contains(&rm_id))
            .children(milestone_items);
        if let Some(hidden) = hidden_ms {
            let (more_id, view) = more_view(&rm_id, hidden);
            rows.insert(more_id.clone(), view);
            rm_item = rm_item.child(TreeItem::new(more_id, SharedString::from("")));
        }
        items.push(rm_item);
    }
    if let Some(hidden) = hidden_roads {
        let (more_id, view) = more_view(ROADMAPS_KEY, hidden);
        rows.insert(more_id.clone(), view);
        items.push(TreeItem::new(more_id, SharedString::from("")));
    }
    (items, rows)
}

pub struct TreeRailState {
    model: Rc<TreeRailModel>,
    rows: Rc<RowMap>,
    expanded: HashSet<String>,
    expanded_more: HashSet<String>,
    selected: Option<TreeRowKey>,
    on_row_click: RowClickHandler,
    tree: Entity<TreeState>,
    items: Vec<TreeItem>,
}

impl std::fmt::Debug for TreeRailState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TreeRailState")
            .field("selected", &self.selected)
            .field("expanded", &self.expanded)
            .field("expanded_more", &self.expanded_more)
            .finish_non_exhaustive()
    }
}

impl TreeRailState {
    pub fn new(
        model: TreeRailModel,
        on_row_click: RowClickHandler,
        cx: &mut Context<Self>,
    ) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        let mut state = Self {
            model: Rc::new(model),
            rows: Rc::default(),
            expanded: HashSet::new(),
            expanded_more: HashSet::new(),
            selected: None,
            on_row_click,
            tree,
            items: Vec::new(),
        };
        state.rebuild(cx);
        state
    }

    /// 读面装配入口：模型替换后重建树项（折叠 / 展开集合保持）。
    pub fn set_model(&mut self, model: TreeRailModel, cx: &mut Context<Self>) {
        self.model = Rc::new(model);
        self.rebuild(cx);
    }

    #[must_use]
    pub fn selected(&self) -> Option<&TreeRowKey> {
        self.selected.as_ref()
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let (items, rows) = build_items(&self.model, &self.expanded, &self.expanded_more);
        self.tree
            .update(cx, |state, cx| state.set_items(items.clone(), cx));
        self.items = items;
        self.rows = Rc::new(rows);
        cx.notify();
    }

    fn toggle_expand(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id.to_owned());
        }
        self.rebuild(cx);
    }

    fn expand_more(&mut self, parent: &str, cx: &mut Context<Self>) {
        if self.expanded_more.insert(parent.to_owned()) {
            self.rebuild(cx);
        }
    }

    fn select(&mut self, key: &TreeRowKey, cx: &mut Context<Self>) {
        if self.selected.as_ref() != Some(key) {
            self.selected = Some(key.clone());
            cx.notify();
        }
    }

    fn handle_click(&mut self, key: &TreeRowKey, window: &mut Window, cx: &mut Context<Self>) {
        self.select(key, cx);
        (self.on_row_click)(key, window, cx);
    }

    fn zone_overview_row(
        &self,
        theme: &Theme,
        rail: &WeakEntity<Self>,
    ) -> impl IntoElement + use<> {
        let pill = (self.model.overview_pending > 0).then(|| {
            (
                PillVariant::Amber,
                format!("{} 待裁决", self.model.overview_pending),
            )
        });
        let meta =
            (self.model.overview_pending == 0).then(|| self.model.overview_specs.to_string());
        zone_row(
            theme,
            rail.clone(),
            "tree-overview",
            &TreeRowKey::Overview,
            "概览",
            meta,
            pill,
        )
    }

    fn zone_ledger_row(&self, theme: &Theme, rail: &WeakEntity<Self>) -> impl IntoElement + use<> {
        let pill = (self.model.ledger_open > 0)
            .then(|| (PillVariant::Red, format!("{}", self.model.ledger_open)));
        let meta = (self.model.ledger_open == 0).then(|| self.model.ledger_total.to_string());
        zone_row(
            theme,
            rail.clone(),
            "tree-ledger",
            &TreeRowKey::Ledger,
            "Bug 台账",
            meta,
            pill,
        )
    }

    /// 第二区：Roadmap 三级树。折叠由本 state 管理并在会话内保持；
    /// 点击行上抛导航，点击箭头只折叠（行点击 stop_propagation，
    /// TreeState 的点击展开路径不会被触达）。
    fn zone_roadmap(&self, theme: &Theme, rail: &WeakEntity<Self>) -> impl IntoElement + use<> {
        let rows = Rc::clone(&self.rows);
        let on_row_click = Rc::clone(&self.on_row_click);
        let selected = self.selected.clone();
        let title = rail_title(theme, "Roadmap", self.model.roadmaps.len());
        let theme = theme.clone();
        let rail = rail.clone();
        let tree = tree(&self.tree, move |_, entry: &TreeEntry, _, _window, _cx| {
            tree_row(
                entry,
                &rows,
                selected.as_ref(),
                &on_row_click,
                &rail,
                &theme,
            )
        })
        .w_full()
        .flex_1()
        .min_h_0();
        v_flex().flex_1().min_h_0().child(title).child(tree)
    }

    /// 第三区：独立 Spec 行（样式同三级、无树线），空态灰字，
    /// 超出「展开更多」点一次全展开。
    fn zone_standalone(&self, theme: &Theme, rail: &WeakEntity<Self>) -> impl IntoElement + use<> {
        let (visible, hidden) = child_window(
            self.model.standalone.len(),
            self.expanded_more.contains(STANDALONE_KEY),
        );
        let specs = &self.model.standalone[..visible];
        let mut zone = v_flex().child(rail_title(theme, "独立 Spec", self.model.standalone.len()));
        if specs.is_empty() {
            zone = zone.child(
                div()
                    .pl(px(6.))
                    .py(px(6.))
                    .text_size(px(12.))
                    .text_color(theme.muted_foreground)
                    .child("暂无独立 Spec"),
            );
        }
        for row in standalone_rows(theme, specs, self.selected.as_ref(), &self.on_row_click) {
            zone = zone.child(row);
        }
        if let Some(hidden) = hidden {
            let rail = rail.clone();
            zone = zone.child(
                div().pl(px(20.)).pt(px(2.)).child(
                    Button::new("tree-more-standalone")
                        .ghost()
                        .xsmall()
                        .label(format!("展开更多（还有 {hidden} 项）"))
                        .on_click(move |_, _, cx| {
                            rail.update(cx, |rail, cx| rail.expand_more(STANDALONE_KEY, cx))
                                .ok();
                        }),
                ),
            );
        }
        zone
    }
}

impl Render for TreeRailState {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let rail = cx.entity().downgrade();
        let overview = self.zone_overview_row(&theme, &rail);
        let ledger = self.zone_ledger_row(&theme, &rail);
        let roadmap = self.zone_roadmap(&theme, &rail);
        let standalone = self.zone_standalone(&theme, &rail);
        v_flex()
            .id("tree-rail")
            .test_support()
            .w(px(TREE_RAIL_WIDTH))
            .h_full()
            .flex_shrink_0()
            .p(px(12.))
            .bg(theme.popover)
            .border_r_1()
            .border_color(theme.border)
            .child(overview)
            .child(ledger)
            .child(section_divider(&theme))
            .child(roadmap)
            .child(section_divider(&theme))
            .child(standalone)
    }
}

fn section_divider(theme: &Theme) -> impl IntoElement + use<> {
    div()
        .mt(px(14.))
        .mb(px(12.))
        .h(px(1.))
        .w_full()
        .bg(theme.border)
}

fn rail_title(theme: &Theme, label: &str, count: usize) -> impl IntoElement + use<> {
    div()
        .pl(px(6.))
        .pt(px(2.))
        .pb(px(6.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.muted_foreground)
        .child(format!("{label} · {count}"))
}

/// 区行（第一区）：padding 6×8、圆角 5、12.5px `--tx-2`；右侧 meta 或 pill。
fn zone_row(
    theme: &Theme,
    rail: WeakEntity<TreeRailState>,
    row_id: &'static str,
    key: &TreeRowKey,
    label: &'static str,
    meta: Option<String>,
    pill: Option<ZoneBadge>,
) -> ListItem {
    let key = key.clone();
    ListItem::new(row_id)
        .py(px(6.))
        .px(px(8.))
        .rounded(px(5.))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap(px(6.))
                .min_w_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.5))
                        .text_color(theme.secondary_foreground)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(label),
                )
                .children(meta.map(|meta| {
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .text_color(Hsla::from(rgb(TX_PLACEHOLDER)))
                        .child(meta)
                }))
                .children(pill.map(|(variant, text)| pill_preset(variant).tag().child(text))),
        )
        .on_click(move |_, window, cx| {
            rail.update(cx, |rail, cx| rail.handle_click(&key, window, cx))
                .ok();
        })
}

/// 独立 Spec 行（样式同三级、无树线）：点、等宽 slug，行点击上抛导航。
fn standalone_rows(
    theme: &Theme,
    specs: &[SpecNode],
    selected: Option<&TreeRowKey>,
    on_row_click: &RowClickHandler,
) -> Vec<AnyElement> {
    let mono = theme.mono_font_family.clone();
    let tx2 = theme.secondary_foreground;
    let mut rows = Vec::new();
    for spec in specs {
        let key = TreeRowKey::Spec {
            slug: spec.slug.clone(),
            standalone: true,
        };
        let is_selected = selected == Some(&key);
        let on_row_click = Rc::clone(on_row_click);
        let slug = spec.slug.clone();
        rows.push(
            ListItem::new(spec_row_id(&spec.slug))
                .selected(is_selected)
                .py(px(6.))
                .px(px(8.))
                .rounded(px(5.))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(6.))
                        .min_w_0()
                        .child(status_dot(spec.status))
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_size(px(11.5))
                                .text_color(tx2)
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(slug),
                        ),
                )
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_row_click(&key, window, cx);
                })
                .into_any_element(),
        );
    }
    rows
}
/// 树行渲染：一级 slug（缩进 6）/ 二级标题+AC 计数（缩进 20，树线 13px）/
/// 三级 slug（缩进 62，树线 13、47px）。
fn tree_row(
    entry: &TreeEntry,
    rows: &RowMap,
    selected: Option<&TreeRowKey>,
    on_row_click: &RowClickHandler,
    rail: &WeakEntity<TreeRailState>,
    theme: &Theme,
) -> ListItem {
    let id = entry.item().id.clone();
    let Some(view) = rows.get(&id) else {
        return ListItem::new(SharedString::from(format!("tree-{id}")));
    };
    let depth = entry.depth();
    let indent = match depth {
        0 => 6.,
        1 => 20.,
        _ => 62.,
    };
    let tree_lines: &[f32] = match depth {
        1 => &[13.],
        2 => &[13., 47.],
        _ => &[],
    };

    let mut row = ListItem::new(view.row_id.clone())
        .py(px(6.))
        .px(px(8.))
        .rounded(px(5.))
        .pl(px(indent))
        .relative();

    if view.key.is_none() {
        let rail = rail.clone();
        let parent = id.strip_prefix("more-").unwrap_or_default().to_owned();
        return row
            .text_size(px(11.5))
            .text_color(theme.muted_foreground)
            .child(view.label.clone())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                rail.update(cx, |rail, cx| rail.expand_more(&parent, cx))
                    .ok();
            });
    }

    let Some(key) = view.key.clone() else {
        return row;
    };
    if selected == Some(&key) {
        row = row.font_weight(FontWeight::SEMIBOLD);
    }

    let content = tree_row_content(entry, view, &id, theme, rail, tree_lines);
    let on_row_click = Rc::clone(on_row_click);
    row.child(content).on_click(move |_, window, cx| {
        cx.stop_propagation();
        on_row_click(&key, window, cx);
    })
}

/// 树行内容装配：折叠箭头 + 状态点 + 标签 + meta + 树线。
fn tree_row_content(
    entry: &TreeEntry,
    view: &RowView,
    id: &SharedString,
    theme: &Theme,
    rail: &WeakEntity<TreeRailState>,
    tree_lines: &[f32],
) -> AnyElement {
    let mut content = h_flex().w_full().items_center().gap(px(6.)).min_w_0();
    if let Some(caret_id) = view.caret_id.clone() {
        let expanded = entry.is_expanded();
        let rail = rail.clone();
        let id = id.clone();
        content = content.child(
            div()
                .id(ElementId::from(caret_id))
                .test_support()
                .flex()
                .size(px(16.))
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .rounded(px(4.))
                .text_color(theme.muted_foreground)
                .hover(|this| this.bg(theme.list_hover))
                .child(if expanded {
                    Icon::new(IconName::ChevronDown).size_3()
                } else {
                    Icon::new(IconName::ChevronRight).size_3()
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    rail.update(cx, |rail, cx| rail.toggle_expand(&id, cx)).ok();
                }),
        );
    }
    if let Some(status) = view.status {
        content = content.child(status_dot(status));
    }
    content = content.child(
        div()
            .when(view.mono, |this| {
                this.font_family(theme.mono_font_family.clone())
            })
            .text_size(px(view.text_size))
            .text_color(theme.secondary_foreground)
            .font_weight(if view.semibold {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .min_w_0()
            .flex_1()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(view.label.clone()),
    );
    if let Some(meta) = &view.meta {
        content = content.child(
            div()
                .flex_shrink_0()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.))
                .text_color(Hsla::from(rgb(TX_PLACEHOLDER)))
                .child(meta.clone()),
        );
    }
    for line_x in tree_lines {
        content = content.child(
            div()
                .absolute()
                .left(px(*line_x))
                .top(px(0.))
                .bottom(px(0.))
                .w(px(1.))
                .bg(theme.border),
        );
    }
    content.into_any_element()
}
/// 状态点：绿 / 琥珀 / 灰实心点，运行中转圈。
fn status_dot(status: TreeStatus) -> AnyElement {
    match status {
        TreeStatus::Running => div()
            .size(px(7.))
            .flex_shrink_0()
            .child(Spinner::new().color(dot_color(DOT_GREEN)).small())
            .into_any_element(),
        TreeStatus::Completed => plain_dot(dot_color(DOT_GREEN)),
        TreeStatus::Waiting => plain_dot(dot_color(DOT_AMBER)),
        TreeStatus::Neutral => plain_dot(dot_color(DOT_NEUTRAL)),
    }
}

fn plain_dot(color: Hsla) -> AnyElement {
    div()
        .size(px(7.))
        .rounded_full()
        .flex_shrink_0()
        .bg(color)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(slug: &str, status: TreeStatus) -> SpecNode {
        SpecNode {
            slug: slug.to_owned(),
            status,
            ac_done: 0,
            ac_total: 0,
        }
    }

    #[test]
    fn child_window_shows_batch_with_hidden_count() {
        assert_eq!(child_window(5, false), (5, None));
        assert_eq!(child_window(6, false), (5, Some(1)));
        assert_eq!(child_window(12, true), (12, None));
        assert_eq!(child_window(0, false), (0, None));
    }

    #[test]
    fn unfinished_specs_sort_first_within_siblings() {
        let mut specs = vec![
            spec("done", TreeStatus::Completed),
            spec("waiting", TreeStatus::Waiting),
            spec("running", TreeStatus::Running),
            spec("done-2", TreeStatus::Completed),
            spec("neutral", TreeStatus::Neutral),
        ];
        sort_by_rank(&mut specs, |spec| spec.status.rank());
        let slugs: Vec<&str> = specs.iter().map(|spec| spec.slug.as_str()).collect();
        assert_eq!(
            slugs,
            vec!["waiting", "running", "neutral", "done", "done-2"]
        );
    }

    fn windowed_model() -> TreeRailModel {
        let mut specs: Vec<SpecNode> = (0..7)
            .map(|ix| spec(&format!("spec-{ix}"), TreeStatus::Neutral))
            .collect();
        specs.push(spec("done", TreeStatus::Completed));
        TreeRailModel {
            roadmaps: vec![RoadmapNode {
                slug: "roadmap-a".to_owned(),
                status: TreeStatus::Neutral,
                milestones: vec![MilestoneNode {
                    id: "m1".to_owned(),
                    seq: 1,
                    title: "M1".to_owned(),
                    status: TreeStatus::Neutral,
                    specs,
                }],
            }],
            ..TreeRailModel::default()
        }
    }

    #[test]
    fn windowing_applies_after_sorting_in_build_items() {
        let (items, rows) = build_items(&windowed_model(), &HashSet::new(), &HashSet::new());
        assert_eq!(items.len(), 1);
        let ms = &items[0].children[0];
        let ids: Vec<String> = ms.children.iter().map(|item| item.id.to_string()).collect();
        // 排序在前：已完成沉底；窗口截前 5 个 + 展开更多行。
        assert_eq!(
            ids,
            vec![
                "sp-spec-0",
                "sp-spec-1",
                "sp-spec-2",
                "sp-spec-3",
                "sp-spec-4",
                "more-ms-roadmap-a-1",
            ]
        );
        // 已完成排末位并被窗口截掉，不进可见行集。
        assert!(!rows.contains_key("sp-done"));
        assert!(rows.contains_key("sp-spec-4"));
        assert_eq!(rows["more-ms-roadmap-a-1"].label, "展开更多（还有 3 项）");
    }

    #[test]
    fn expand_more_rebuilds_with_all_children() {
        let model = windowed_model();
        let mut expanded = HashSet::new();
        expanded.insert("rm-roadmap-a".to_owned());
        expanded.insert("ms-roadmap-a-1".to_owned());
        let mut more = HashSet::new();
        more.insert("ms-roadmap-a-1".to_owned());
        let (items, _) = build_items(&model, &expanded, &more);
        let ms = &items[0].children[0];
        assert_eq!(ms.children.len(), 8, "全展开后 8 条 spec，无 more 行");
        assert!(items[0].is_expanded());
    }

    #[test]
    fn milestone_meta_aggregates_spec_ac_counts() {
        let milestone = MilestoneNode {
            id: "m1".to_owned(),
            seq: 1,
            title: "M1".to_owned(),
            status: TreeStatus::Neutral,
            specs: vec![
                SpecNode {
                    slug: "a".into(),
                    status: TreeStatus::Neutral,
                    ac_done: 2,
                    ac_total: 5,
                },
                SpecNode {
                    slug: "b".into(),
                    status: TreeStatus::Neutral,
                    ac_done: 3,
                    ac_total: 7,
                },
            ],
        };
        assert_eq!(milestone.ac_done(), 5);
        assert_eq!(milestone.ac_total(), 12);
    }
}
