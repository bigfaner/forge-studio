//! 左树 TreeRail（L3 公共复合，ui-usage §4）：三区项目上下文栏。
//!
//! 连线画布与节点卡（WireCanvas / NodeCard）由 6.1 同文件续作。
//! 本模块只依赖 gpui-kit 与自身数据结构；内核类型由页面模块转换后喂入
//! （读面装配在 `pages/project/tree_source.rs`）。行点击经 `TreeRowKey`
//! 回调上抛，树内不直接挂页。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::base::actions::Confirm;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::theme::Theme;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::tree::{TreeEntry, TreeEvent, TreeItem, TreeState, tree};
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, FocusHandle,
    Focusable as _, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Path, PathBuilder, Pixels, Point, Render, SharedString, Size, StatefulInteractiveElement as _,
    Styled as _, Subscription, TestSupportExt as _, WeakEntity, Window, canvas, div, point, px,
    rgb, size,
};

use crate::common::graph::{DagTask, layer, lifted_endpoint, stagger};
use crate::common::highlight::{
    Edge as HlEdge, EdgeClass, EdgeKey, EdgeStatus, HighlightMemo, HighlightOut, Kinship, MemoKey,
    NodeClass, NodeId,
};
use crate::common::sort::sort_by_rank;
use crate::common::widgets::{PillVariant, chip, pill_preset};
use crate::theme::{
    DIM_NODE_OPACITY, DOT_AMBER, DOT_GREEN, DOT_NEUTRAL, DOT_RED, TX_PLACEHOLDER, border_strong,
    dot_color, hl, wire,
};

/// 每层子节点先露个数，超出显示「展开更多（还有 n 项）」（裁决 22）。
pub const CHILD_BATCH: usize = 5;

/// 左树行宽（ui-usage §4）。
pub const TREE_RAIL_WIDTH: f32 = 224.;

/// 左树拖动宽度域（ui-shape §0.4：项目树 ≥200）。
pub const RAIL_MIN_WIDTH: f32 = 200.;
pub const RAIL_MAX_WIDTH: f32 = 420.;
#[derive(Clone, Copy)]
struct RailResize;

struct RailResizeGhost;

impl Render for RailResizeGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// 独立 Spec 分区在展开集合里的合成键。
const STANDALONE_KEY: &str = "standalone";

/// 左树容器键位上下文：↑ / ↓ 走 gpui-kit Tree 原生绑定，Enter 由壳在此上下文注册。
pub const TREE_RAIL_KEY_CONTEXT: &str = "ProjectTreeRail";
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
    pub title: String,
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
    pub title: String,
    pub status: TreeStatus,
    pub milestones: Vec<MilestoneNode>,
}

/// 左树读面模型（内核无关）：三区数据 + 读失败标记（页面层折叠内核读 `Result` 得出；
/// 失败态与空数据互斥可辨）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeRailModel {
    pub read_failed: bool,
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

/// 左树读失败重试回调（页面层注入：重新装配读面）。
pub type RailRetryHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// 窗口化纯函数：返回（可见数，隐藏数）；点「展开更多」一次全展开。
#[must_use]
pub fn child_window(total: usize, show_all: bool) -> (usize, Option<usize>) {
    if total <= CHILD_BATCH || show_all {
        (total, None)
    } else {
        (CHILD_BATCH, Some(total - CHILD_BATCH))
    }
}

/// 一条树行的展示快照（键、文案、点、箭头 id、悬停提示）。
#[derive(Clone)]
struct RowView {
    row_id: SharedString,
    key: Option<TreeRowKey>,
    label: SharedString,
    tooltip: Option<SharedString>,
    mono: bool,
    semibold: bool,
    text_size: f32,
    status: Option<TreeStatus>,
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
        tooltip: None,
        mono: false,
        semibold: false,
        text_size: 11.5,
        status: None,
        caret_id: None,
    };
    (item_id, view)
}

fn ranked<T: Clone>(input: &[T], rank_of: impl Fn(&T) -> u8) -> Vec<T> {
    let mut items = input.to_vec();
    sort_by_rank(&mut items, rank_of);
    items
}

fn spec_row_view(spec: &SpecNode, standalone: bool) -> RowView {
    RowView {
        row_id: spec_row_id(&spec.slug),
        key: Some(TreeRowKey::Spec {
            slug: spec.slug.clone(),
            standalone,
        }),
        label: SharedString::from(spec.slug.clone()),
        tooltip: (!spec.title.is_empty()).then(|| SharedString::from(spec.title.clone())),
        mono: true,
        semibold: false,
        text_size: 11.5,
        status: Some(spec.status),
        caret_id: None,
    }
}

fn push_spec_rows(
    milestone: &MilestoneNode,
    ms_id: &str,
    expanded_more: &HashSet<String>,
    show_all: bool,
    rows: &mut RowMap,
) -> (Vec<TreeItem>, Option<usize>) {
    let specs = ranked(&milestone.specs, |spec| spec.status.rank());
    let (visible, hidden) = child_window(specs.len(), show_all || expanded_more.contains(ms_id));
    let mut items = Vec::new();
    for spec in &specs[..visible] {
        let sp_id = format!("sp-{}", spec.slug);
        rows.insert(
            SharedString::from(sp_id.clone()),
            spec_row_view(spec, false),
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
    show_all: bool,
    rows: &mut RowMap,
) -> (Vec<TreeItem>, Option<usize>) {
    let milestones = ranked(&roadmap.milestones, |milestone| milestone.status.rank());
    let (visible, hidden) = child_window(
        milestones.len(),
        show_all || expanded_more.contains(parent_key),
    );
    let mut items = Vec::new();
    for milestone in &milestones[..visible] {
        let ms_id = format!("ms-{}-{}", roadmap.slug, milestone.seq);
        let label = format!("M{} · {}", milestone.seq, milestone.title);
        rows.insert(
            SharedString::from(ms_id.clone()),
            RowView {
                row_id: SharedString::from(format!("tree-{ms_id}")),
                key: Some(TreeRowKey::Milestone {
                    roadmap: roadmap.slug.clone(),
                    id: milestone.id.clone(),
                }),
                label: SharedString::from(label.clone()),
                tooltip: Some(SharedString::from(label.clone())),
                mono: false,
                semibold: false,
                text_size: 12.5,
                status: Some(milestone.status),
                caret_id: Some(SharedString::from(format!("tree-caret-{ms_id}"))),
            },
        );
        let (spec_items, hidden_specs) =
            push_spec_rows(milestone, &ms_id, expanded_more, show_all, rows);
        let mut ms_item = TreeItem::new(ms_id.clone(), label)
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

#[must_use]
pub fn filter_tree_model(model: &TreeRailModel, query: &str) -> (TreeRailModel, HashSet<String>) {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (model.clone(), HashSet::new());
    }
    let mut auto_expanded = HashSet::new();
    let matches_spec = |spec: &SpecNode| {
        spec.slug.to_lowercase().contains(&q) || spec.title.to_lowercase().contains(&q)
    };
    let matches_milestone = |ms: &MilestoneNode| {
        ms.title.to_lowercase().contains(&q)
            || format!("m{} · {}", ms.seq, ms.title)
                .to_lowercase()
                .contains(&q)
    };
    let matches_roadmap = |rm: &RoadmapNode| {
        rm.slug.to_lowercase().contains(&q) || rm.title.to_lowercase().contains(&q)
    };

    let mut roadmaps = Vec::new();
    for roadmap in &model.roadmaps {
        let rm_match = matches_roadmap(roadmap);
        let rm_id = format!("rm-{}", roadmap.slug);
        let mut milestones = Vec::new();
        for milestone in &roadmap.milestones {
            let ms_match = matches_milestone(milestone);
            let ms_id = format!("ms-{}-{}", roadmap.slug, milestone.seq);
            let matched_specs: Vec<SpecNode> = milestone
                .specs
                .iter()
                .filter(|spec| matches_spec(spec))
                .cloned()
                .collect();
            if !matched_specs.is_empty() {
                auto_expanded.insert(rm_id.clone());
                auto_expanded.insert(ms_id);
                let mut ms = milestone.clone();
                ms.specs = matched_specs;
                milestones.push(ms);
            } else if ms_match {
                auto_expanded.insert(rm_id.clone());
                milestones.push(milestone.clone());
            } else if rm_match {
                milestones.push(milestone.clone());
            }
        }
        if rm_match || !milestones.is_empty() {
            let mut rm = roadmap.clone();
            rm.milestones = milestones;
            roadmaps.push(rm);
        }
    }

    let standalone = model
        .standalone
        .iter()
        .filter(|spec| matches_spec(spec))
        .cloned()
        .collect();

    (
        TreeRailModel {
            roadmaps,
            standalone,
            ..model.clone()
        },
        auto_expanded,
    )
}

/// 模型 → 树项：同级先经秩排序，再逐层窗口化（每批 5 + 展开更多）。
/// 折叠集合由调用方保持（会话内），重建时按集合恢复展开态。
#[cfg(test)]
fn build_items(
    model: &TreeRailModel,
    expanded: &HashSet<String>,
    expanded_more: &HashSet<String>,
) -> (Vec<TreeItem>, RowMap) {
    build_items_with_limit(model, expanded, expanded_more, false)
}

fn build_items_with_limit(
    model: &TreeRailModel,
    expanded: &HashSet<String>,
    expanded_more: &HashSet<String>,
    show_all: bool,
) -> (Vec<TreeItem>, RowMap) {
    let mut rows = RowMap::new();
    let roadmaps = ranked(&model.roadmaps, |roadmap| roadmap.status.rank());
    let (visible_roads, hidden_roads) = child_window(
        roadmaps.len(),
        show_all || expanded_more.contains(ROADMAPS_KEY),
    );
    let mut items = Vec::new();
    for roadmap in &roadmaps[..visible_roads] {
        let rm_id = format!("rm-{}", roadmap.slug);
        let rm_label = if roadmap.title.is_empty() {
            roadmap.slug.clone()
        } else {
            roadmap.title.clone()
        };
        rows.insert(
            SharedString::from(rm_id.clone()),
            RowView {
                row_id: SharedString::from(format!("tree-rm-{}", roadmap.slug)),
                key: Some(TreeRowKey::Roadmap(roadmap.slug.clone())),
                label: SharedString::from(rm_label.clone()),
                tooltip: Some(SharedString::from(rm_label.clone())),
                mono: false,
                semibold: true,
                text_size: 12.,
                status: Some(roadmap.status),
                caret_id: Some(SharedString::from(format!(
                    "tree-caret-rm-{}",
                    roadmap.slug
                ))),
            },
        );
        let (milestone_items, hidden_ms) = push_milestone_rows(
            &rm_id,
            roadmap,
            expanded,
            expanded_more,
            show_all,
            &mut rows,
        );
        let mut rm_item = TreeItem::new(rm_id.clone(), rm_label)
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
    if !model.standalone.is_empty() {
        items.push(standalone_group(model, expanded_more, show_all, &mut rows));
    }
    (items, rows)
}

/// 独立 Spec 合成根组：进树流紧跟最后一个 Roadmap 节点；空列表时不占位。
fn standalone_group(
    model: &TreeRailModel,
    expanded_more: &HashSet<String>,
    show_all: bool,
    rows: &mut RowMap,
) -> TreeItem {
    rows.insert(
        SharedString::from(STANDALONE_KEY),
        RowView {
            row_id: SharedString::from("tree-title-standalone"),
            key: None,
            label: SharedString::from(format!("独立 Spec · {}", model.standalone.len())),
            tooltip: None,
            mono: false,
            semibold: true,
            text_size: 11.,
            status: None,
            caret_id: None,
        },
    );
    let group = TreeItem::new(STANDALONE_KEY, SharedString::from("")).expanded(true);
    let specs = ranked(&model.standalone, |spec| spec.status.rank());
    let (visible, hidden) = child_window(
        specs.len(),
        show_all || expanded_more.contains(STANDALONE_KEY),
    );
    let mut group = group;
    for spec in &specs[..visible] {
        let sp_id = format!("sp-{}", spec.slug);
        rows.insert(SharedString::from(sp_id.clone()), spec_row_view(spec, true));
        group = group.child(TreeItem::new(sp_id, spec.slug.clone()));
    }
    if let Some(hidden) = hidden {
        let (more_id, view) = more_view(STANDALONE_KEY, hidden);
        rows.insert(more_id.clone(), view);
        group = group.child(TreeItem::new(more_id, SharedString::from("")));
    }
    group
}

pub struct TreeRailState {
    model: Rc<TreeRailModel>,
    rows: Rc<RowMap>,
    expanded: HashSet<String>,
    expanded_more: HashSet<String>,
    selected: Option<TreeRowKey>,
    on_row_click: RowClickHandler,
    on_retry: Option<RailRetryHandler>,
    tree: Entity<TreeState>,
    items: Vec<TreeItem>,
    filter_query: String,
    search_input: Option<Entity<InputState>>,
    subscriptions: Vec<Subscription>,
    rail_width: f32,
    manual_width: bool,
    collapsed: bool,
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
        let tree_sub = cx.subscribe(&tree, |state, _, event: &TreeEvent, _| match event {
            TreeEvent::Expanded(id) => {
                state.expanded.insert(id.to_string());
            }
            TreeEvent::Collapsed(id) => {
                state.expanded.remove(id.as_ref());
            }
        });
        let mut state = Self {
            model: Rc::new(model),
            rows: Rc::default(),
            expanded: HashSet::new(),
            expanded_more: HashSet::new(),
            selected: None,
            on_row_click,
            on_retry: None,
            tree,
            items: Vec::new(),
            filter_query: String::new(),
            search_input: None,
            subscriptions: vec![tree_sub],
            rail_width: TREE_RAIL_WIDTH,
            manual_width: false,
            collapsed: false,
        };
        state.rebuild(cx);
        state
    }

    /// 当前读面模型（壳层持有实体后，页面侧只读不装配）。
    #[must_use]
    pub fn model(&self) -> &TreeRailModel {
        &self.model
    }

    /// 读面装配入口：模型替换后重建树项（折叠 / 展开集合保持）。
    pub fn set_model(&mut self, model: TreeRailModel, cx: &mut Context<Self>) {
        self.model = Rc::new(model);
        self.rebuild(cx);
    }

    /// 读失败重试回调注入（页面层装配后链式挂接）。
    #[must_use]
    pub fn on_retry(mut self, handler: RailRetryHandler) -> Self {
        self.on_retry = Some(handler);
        self
    }

    #[must_use]
    pub fn selected(&self) -> Option<&TreeRowKey> {
        self.selected.as_ref()
    }

    /// 程序化选中回填（页面按当前对象高亮，非点击路径）。
    pub fn set_selected(&mut self, key: Option<TreeRowKey>, cx: &mut Context<Self>) {
        let target_id = key
            .as_ref()
            .and_then(|key| self.row_id_for(key))
            .filter(|id| self.tree.read(cx).index_of(id).is_some());
        let current_id = self
            .tree
            .read(cx)
            .selected_entry()
            .map(|entry| entry.item().id.clone());
        if self.selected != key || current_id != target_id {
            self.selected = key;
            self.sync_tree_selection(cx);
            cx.notify();
        }
    }

    /// 树当前选中行（键盘 ↑ / ↓ 落点）的元素 id；无选中或选中行不可点为 None。
    #[must_use]
    pub fn selected_row_id(&self, cx: &App) -> Option<SharedString> {
        self.tree
            .read(cx)
            .selected_entry()
            .and_then(|entry| self.rows.get(&entry.item().id))
            .map(|view| view.row_id.clone())
    }

    /// 响应式收窄（概览页主区 <1120 左树收至 200）：宽度不变时不触发重绘。
    pub fn set_rail_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if (self.rail_width - width).abs() > f32::EPSILON {
            self.rail_width = width;
            cx.notify();
        }
    }

    pub fn set_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        if self.collapsed != collapsed {
            self.collapsed = collapsed;
            cx.notify();
        }
    }

    pub fn drag_rail_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.manual_width = true;
        self.set_rail_width(width.clamp(RAIL_MIN_WIDTH, RAIL_MAX_WIDTH), cx);
    }

    #[must_use]
    pub fn manual_width(&self) -> bool {
        self.manual_width
    }

    #[must_use]
    pub fn width(&self) -> f32 {
        self.rail_width
    }

    /// 左树搜索框持焦；折叠态尚未建搜索框时无落点。
    pub fn focus_search(&self, window: &mut Window, cx: &mut App) {
        if let Some(input) = &self.search_input {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    #[must_use]
    pub fn search_focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        self.search_input
            .as_ref()
            .map(|input| input.read(cx).focus_handle(cx))
    }

    pub fn set_filter(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        let query = query.into();
        if self.filter_query != query {
            self.filter_query = query;
            self.rebuild(cx);
        }
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        // 键盘 ↑ / ↓ 只改树自身的选中索引，不回流 `selected`；重建前先以树当前选中覆盖，
        // 否则 `set_items` 清空选中后会弹回上一次点击 / 回填的行。
        self.selected = self.render_selection(cx);
        let filtering = !self.filter_query.trim().is_empty();
        let (filtered_model, auto_expanded) = filter_tree_model(&self.model, &self.filter_query);
        let effective_expanded: HashSet<String> = if filtering {
            self.expanded.union(&auto_expanded).cloned().collect()
        } else {
            self.expanded.clone()
        };
        let (items, rows) = build_items_with_limit(
            &filtered_model,
            &effective_expanded,
            &self.expanded_more,
            filtering,
        );
        self.tree
            .update(cx, |state, cx| state.set_items(items.clone(), cx));
        self.items = items;
        self.rows = Rc::new(rows);
        self.sync_tree_selection(cx);
        cx.notify();
    }

    /// 树选中以 `TreeState` 为准：行点击、程序化回填与重建后都把当前键落到树选中索引。
    fn sync_tree_selection(&mut self, cx: &mut Context<Self>) {
        let row_id = self.selected.as_ref().and_then(|key| self.row_id_for(key));
        self.tree.update(cx, |state, cx| {
            state.set_selected_index(row_id.as_ref().and_then(|id| state.index_of(id)), cx);
        });
    }

    fn row_id_for(&self, key: &TreeRowKey) -> Option<SharedString> {
        self.rows
            .iter()
            .find(|(_, view)| view.key.as_ref() == Some(key))
            .map(|(id, _)| id.clone())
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
        self.set_selected(Some(key.clone()), cx);
    }

    fn handle_click(&mut self, key: &TreeRowKey, window: &mut Window, cx: &mut Context<Self>) {
        self.select(key, cx);
        if matches!(key, TreeRowKey::Overview | TreeRowKey::Ledger) {
            self.tree.update(cx, |tree, cx| tree.focus(window, cx));
        }
        (self.on_row_click)(key, window, cx);
    }

    /// Enter 落在树当前选中行：叶子等同行点击；「展开更多」行全展开；
    /// 分支返回 false 交给树原生 Confirm 展开 / 折叠。
    fn confirm_tree_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(entry) = self
            .tree
            .read(cx)
            .selected_entry()
            .map(|entry| (entry.item().id.clone(), entry.is_folder()))
        else {
            return false;
        };
        let (id, is_folder) = entry;
        if is_folder {
            return false;
        }
        let view = self.rows.get(&id).cloned();
        match view.and_then(|view| view.key) {
            Some(key) => {
                self.handle_click(&key, window, cx);
                true
            }
            None if id.starts_with("more-") => {
                self.expand_more(id.trim_start_matches("more-"), cx);
                true
            }
            None => false,
        }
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
            self.selected.as_ref(),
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
            self.selected.as_ref(),
            "Bug 台账",
            meta,
            pill,
        )
    }

    /// 第二区：Roadmap 三级树 + 独立 Spec 合成根组（组内行随树流滚动，
    /// 紧跟最后一个 Roadmap 节点）。折叠由本 state 管理并在会话内保持；
    /// 点击行上抛导航，点击箭头只折叠（行点击 stop_propagation，
    /// TreeState 的点击展开路径不会被触达）。
    fn zone_roadmap(
        &self,
        theme: &Theme,
        rail: &WeakEntity<Self>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let rows = Rc::clone(&self.rows);
        let on_row_click = Rc::clone(&self.on_row_click);
        let tree_state = self.tree.clone();
        let confirm_rail = rail.clone();
        let selected = self.render_selection(cx);
        let title = rail_title(
            theme,
            "tree-title-roadmap",
            "Roadmap",
            self.model.roadmaps.len(),
        );
        let theme = theme.clone();
        let rail = rail.clone();
        let tree = tree(
            &self.tree,
            move |_, entry: &TreeEntry, tree_selected, _window, _cx| {
                tree_row(
                    entry,
                    &rows,
                    selected.as_ref(),
                    tree_selected,
                    &on_row_click,
                    &tree_state,
                    &rail,
                    &theme,
                )
            },
        )
        .w_full()
        .flex_1()
        .min_h_0();
        v_flex()
            .key_context(TREE_RAIL_KEY_CONTEXT)
            .capture_action({
                let rail = confirm_rail;
                move |_: &Confirm, window, cx| {
                    let handled = rail
                        .update(cx, |rail, cx| rail.confirm_tree_selection(window, cx))
                        .is_ok_and(|handled| handled);
                    if handled {
                        cx.stop_propagation();
                    }
                }
            })
            .flex_1()
            .min_h_0()
            .child(title)
            .child(tree)
    }

    /// 渲染高亮源：树有选中行时取其键，否则沿用页面回填的 `selected`。
    fn render_selection(&self, cx: &App) -> Option<TreeRowKey> {
        self.tree.read(cx).selected_entry().map_or_else(
            || self.selected.clone(),
            |entry| {
                self.rows
                    .get(&entry.item().id)
                    .and_then(|view| view.key.clone())
            },
        )
    }
}

impl Render for TreeRailState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.collapsed {
            return div()
                .id("tree-rail")
                .test_support()
                .w(px(0.))
                .h_full()
                .flex_shrink_0()
                .into_any_element();
        }
        if self.search_input.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("过滤项目导航…"));
            let sub = cx.subscribe(&input, |state, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input.read(cx).value().to_string();
                    state.set_filter(query, cx);
                }
            });
            self.search_input = Some(input);
            self.subscriptions.push(sub);
        }
        self.selected = self.render_selection(cx);
        let theme = cx.theme().clone();
        let rail = cx.entity().downgrade();
        let mut root = v_flex()
            .id("tree-rail")
            .test_support()
            .relative()
            .w(px(self.rail_width))
            .h_full()
            .flex_shrink_0()
            .p(px(12.))
            .bg(theme.popover)
            .border_r_1()
            .border_color(theme.border);
        // 读失败三态互斥：失败时整树区替换为失败行（红点 + 文案 + 重试），
        // 空数据仍走下方树区空态文案。
        if self.model.read_failed {
            root = root
                .child(rail_failure_row(&theme, self.on_retry.clone()))
                .child(section_divider(&theme));
        } else {
            let search_bar = self.search_input.as_ref().map(|input| {
                div()
                    .id("tree-search-head")
                    .test_support()
                    .pb(px(8.))
                    .mb(px(6.))
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        Input::new(input)
                            .id("tree-search-input")
                            .small()
                            .cleanable(true),
                    )
            });
            let overview = self.zone_overview_row(&theme, &rail);
            let ledger = self.zone_ledger_row(&theme, &rail);
            let roadmap = self.zone_roadmap(&theme, &rail, cx);
            root = root
                .children(search_bar)
                .child(overview)
                .child(ledger)
                .child(section_divider(&theme))
                .child(roadmap);
        }
        root.child(
            gpui_kit::component::resizable::resize_handle::<RailResize, RailResizeGhost>(
                "rail-resize-handle",
                gpui_kit::Axis::Horizontal,
            )
            .inside(gpui_kit::component::resizable::HandleEdge::Trailing)
            .on_drag(RailResize, |_, _, _, cx| cx.new(|_| RailResizeGhost)),
        )
        .on_drag_move(move |event: &gpui_kit::DragMoveEvent<RailResize>, _, cx| {
            rail.update(cx, |state, cx| {
                state.drag_rail_width((event.event.position.x - event.bounds.left()).as_f32(), cx);
            })
            .ok();
        })
        .into_any_element()
    }
}

/// 读失败行（overview failure_row 同范式）：红点 + 「读取失败，请重试」+ 重试按钮。
fn rail_failure_row(theme: &Theme, on_retry: Option<RailRetryHandler>) -> AnyElement {
    h_flex()
        .id("rail-failure")
        .test_support()
        .aria_label("读取失败，请重试")
        .items_center()
        .gap(px(10.))
        .px(px(6.))
        .py(px(9.))
        .child(
            div()
                .w(px(7.))
                .h(px(7.))
                .rounded_full()
                .bg(dot_color(DOT_RED)),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(theme.muted_foreground)
                .child("读取失败，请重试"),
        )
        .child(
            Button::new("rail-retry")
                .xsmall()
                .outline()
                .label("重试")
                .on_click(move |_, window, cx| {
                    if let Some(handler) = on_retry.as_ref() {
                        handler(window, cx);
                    }
                }),
        )
        .into_any_element()
}

fn section_divider(theme: &Theme) -> impl IntoElement + use<> {
    div()
        .mt(px(14.))
        .mb(px(12.))
        .h(px(1.))
        .w_full()
        .bg(theme.border)
}

fn rail_title(
    theme: &Theme,
    id: &'static str,
    label: &str,
    count: usize,
) -> impl IntoElement + use<> {
    let title = format!("{label} · {count}");
    div()
        .id(id)
        .test_support()
        .aria_label(SharedString::from(title.clone()))
        .pl(px(6.))
        .pt(px(2.))
        .pb(px(6.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.muted_foreground)
        .child(title)
}

/// 区行（第一区）：padding 6×8、圆角 5、12.5px `--tx-2`；右侧 meta 或 pill。
#[expect(
    clippy::too_many_arguments,
    reason = "第一区行装配需要主题、回调、选中态与计数"
)]
fn zone_row(
    theme: &Theme,
    rail: WeakEntity<TreeRailState>,
    row_id: &'static str,
    key: &TreeRowKey,
    selected: Option<&TreeRowKey>,
    label: &'static str,
    meta: Option<String>,
    pill: Option<ZoneBadge>,
) -> ListItem {
    let is_selected = selected == Some(key);
    let key = key.clone();
    let count_text = meta
        .clone()
        .or_else(|| pill.as_ref().map(|(_, text)| text.clone()))
        .unwrap_or_default();
    ListItem::new(row_id)
        .accessibility_label(SharedString::from(format!("{label} {count_text}")))
        .py(px(6.))
        .px(px(8.))
        .rounded(px(5.))
        .when(is_selected, |this| {
            this.bg(theme.list_active).font_weight(FontWeight::SEMIBOLD)
        })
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
                .children(pill.map(|(variant, text)| {
                    chip(format!("rail-pill-{text}"), pill_preset(variant), text)
                })),
        )
        .on_click(move |_, window, cx| {
            rail.update(cx, |rail, cx| rail.handle_click(&key, window, cx))
                .ok();
        })
}

#[expect(
    clippy::too_many_arguments,
    reason = "行渲染一次取齐高亮、点击与主题输入"
)]
fn tree_row(
    entry: &TreeEntry,
    rows: &RowMap,
    selected: Option<&TreeRowKey>,
    tree_selected: bool,
    on_row_click: &RowClickHandler,
    tree: &Entity<TreeState>,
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

    let mut row = ListItem::new(view.row_id.clone())
        .accessibility_label(view.label.clone())
        .py(px(6.))
        .px(px(8.))
        .rounded(px(5.))
        .pl(px(indent))
        .relative();

    if view.key.is_none() {
        let rail = rail.clone();
        let parent = id.strip_prefix("more-").unwrap_or_default().to_owned();
        let mut plain = row
            .text_size(px(view.text_size))
            .text_color(theme.muted_foreground)
            .when(view.semibold, |this| this.font_weight(FontWeight::SEMIBOLD))
            .child(view.label.clone());
        if !parent.is_empty() {
            plain = plain.on_click(move |_, _, cx| {
                cx.stop_propagation();
                rail.update(cx, |rail, cx| rail.expand_more(&parent, cx))
                    .ok();
            });
        }
        return plain;
    }

    let Some(key) = view.key.clone() else {
        return row;
    };
    if tree_selected || selected == Some(&key) {
        row = row.bg(theme.list_active).font_weight(FontWeight::SEMIBOLD);
    }

    let content = tree_row_content(entry, view, &id, theme, rail);
    let on_row_click = Rc::clone(on_row_click);
    if let Some(tip) = view.tooltip.clone() {
        row = row.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
    }
    let tree = tree.clone();
    let rail = rail.clone();
    row.child(content).on_click(move |_, window, cx| {
        cx.stop_propagation();
        tree.update(cx, |state, cx| {
            state.set_selected_index(state.index_of(&id), cx);
        });
        rail.update(cx, |rail, cx| rail.select(&key, cx)).ok();
        on_row_click(&key, window, cx);
    })
}

fn tree_row_content(
    entry: &TreeEntry,
    view: &RowView,
    id: &SharedString,
    theme: &Theme,
    rail: &WeakEntity<TreeRailState>,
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
    content.into_any_element()
}
fn status_dot(status: TreeStatus) -> AnyElement {
    match status {
        TreeStatus::Running => div()
            .size(px(7.))
            .rounded_full()
            .flex_shrink_0()
            .border_2()
            .border_color(dot_color(DOT_GREEN))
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

// ===================== 连线画布与节点卡（ui-usage §5 / spec G6） =====================

/// 节点列窗口默认个数；「展开更多」点一次放量一批（裁决 22 / 25）。
pub const NODE_BATCH: usize = 20;

/// 节点卡尺寸与列 / 行间距（layout 几何）。
pub const CARD_WIDTH: f32 = 208.;
pub const CARD_HEIGHT: f32 = 58.;
pub const COLUMN_GAP: f32 = 72.;
pub const ROW_GAP: f32 = 16.;

/// 箭头小三角几何。
pub const ARROW_LENGTH: f32 = 7.;
pub const ARROW_HALF_HEIGHT: f32 = 4.;

/// 边宽四档：压暗 1 / DAG 默认 1.15 / 默认 1.3 / 高亮 1.4。
pub const WIRE_WIDTH_DIM: f32 = 1.0;
pub const DAG_WIRE_WIDTH: f32 = 1.15;
pub const WIRE_WIDTH_IDLE: f32 = 1.3;
pub const WIRE_WIDTH_LIT: f32 = 1.4;

/// DAG 纵向布局几何（ui-usage §3.3）：节点 215 宽、行距 36、同行间距 16。
pub const DAG_NODE_WIDTH: f32 = 215.;
pub const DAG_NODE_HEIGHT: f32 = 70.;
pub const DAG_ROW_GAP: f32 = 36.;
pub const DAG_COL_GAP: f32 = 16.;

/// 节点卡两型（ui-usage §3.1）：DAG 单型沿用 label/sub；二分布局分 AC / 任务两型，
/// id 形如 `node-ac-{id}` / `node-task-{id}`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WireNodeKind {
    #[default]
    Dag,
    Ac,
    Task,
}

/// 连线画布节点（内核无关）：页面模块把内核任务 / spec 转换后喂入。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireNode {
    pub id: NodeId,
    /// 等宽代号：AC = AC-x.y，任务 = local_id。
    pub label: String,
    /// 次行摘要：任务 = `专家 · 提交短码` 元信息行；AC = 判据正文（两行省略）。
    pub sub: Option<String>,
    pub kind: WireNodeKind,
    /// 状态 pill（变体, 文案）。
    pub pill: Option<(PillVariant, String)>,
    /// 任务标题（500）；AC / DAG 节点无。
    pub title: Option<String>,
}

impl WireNode {
    #[must_use]
    pub fn dag(
        id: NodeId,
        local_id: impl Into<String>,
        title: impl Into<String>,
        meta: Option<String>,
    ) -> Self {
        Self {
            id,
            label: local_id.into(),
            sub: meta,
            kind: WireNodeKind::Dag,
            pill: None,
            title: Some(title.into()),
        }
    }

    /// AC 节点：编号 + 判据正文（两行省略，悬停 tooltip 全文），无证据行。
    #[must_use]
    pub fn ac(
        id: NodeId,
        code: impl Into<String>,
        pill: Option<(PillVariant, String)>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            id,
            label: code.into(),
            sub: Some(text.into()),
            kind: WireNodeKind::Ac,
            pill,
            title: None,
        }
    }

    /// 任务节点：首行 标题 … 状态胶囊，次行 local_id + 可读元信息。
    #[must_use]
    pub fn task(
        id: NodeId,
        code: impl Into<String>,
        pill: Option<(PillVariant, String)>,
        title: impl Into<String>,
        meta: Option<String>,
    ) -> Self {
        Self {
            id,
            label: code.into(),
            sub: meta,
            kind: WireNodeKind::Task,
            pill,
            title: Some(title.into()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireEdge {
    pub from: NodeId,
    pub to: NodeId,
    pub from_status: EdgeStatus,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WireModel {
    pub nodes: Vec<WireNode>,
    pub edges: Vec<WireEdge>,
}

/// 列窗口纯函数：默认前 `limit` 个，超出返回隐藏数。
#[must_use]
pub fn node_window(total: usize, limit: usize) -> (usize, Option<usize>) {
    let visible = total.min(limit);
    (visible, (total > visible).then(|| total - visible))
}

/// 「展开更多」点一次放量一批（裁决 25：逐批，非一次全展开）。
#[must_use]
pub fn expanded_limit(limit: usize, total: usize) -> usize {
    total.min(limit + NODE_BATCH)
}

/// 节点卡几何盒（画布容器局部坐标）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeBox {
    pub id: NodeId,
    pub origin: Point<Pixels>,
    pub size: Size<Pixels>,
}

/// DAG 分层布局：依赖最长路径分列，同列按层内顺序纵排。
#[must_use]
#[expect(clippy::cast_precision_loss, reason = "UI 规模行列序号，f32 精度足够")]
pub fn layout(model: &WireModel, visible: usize) -> Vec<NodeBox> {
    let tasks: Vec<DagTask> = model
        .nodes
        .iter()
        .map(|node| DagTask {
            id: node.id,
            deps: model
                .edges
                .iter()
                .filter(|edge| edge.to == node.id)
                .map(|edge| edge.from)
                .collect(),
        })
        .collect();
    let columns = layer(&tasks);
    let shown: HashSet<NodeId> = model
        .nodes
        .iter()
        .take(visible)
        .map(|node| node.id)
        .collect();
    let mut boxes = Vec::new();
    for (column, ids) in columns.iter().enumerate() {
        for (row, id) in ids.iter().enumerate() {
            if !shown.contains(id) {
                continue;
            }
            boxes.push(NodeBox {
                id: *id,
                origin: point(
                    px(column as f32 * (CARD_WIDTH + COLUMN_GAP)),
                    px(row as f32 * (CARD_HEIGHT + ROW_GAP)),
                ),
                size: size(px(CARD_WIDTH), px(CARD_HEIGHT)),
            });
        }
    }
    boxes
}

/// 二分节点卡固定高与两列间距（里程碑手册 §2.3 link-grid 列距 56；节点高按
/// AC / 任务两型内容一致取 64）。
pub const BIPARTITE_NODE_HEIGHT: f32 = 64.;
pub const BIPARTITE_COLUMN_GAP: f32 = 56.;
/// 两列 fr 比（ui-usage §3.1：左 AC 列 1.15fr / 右任务列 0.95fr）。
pub const BIPARTITE_LEFT_FR: f32 = 1.15;
pub const BIPARTITE_RIGHT_FR: f32 = 0.95;

/// 二分布局几何：列宽按容器实测宽扣列距后按 fr 折算。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BipartiteGeom {
    pub left_width: f32,
    pub right_width: f32,
}

#[must_use]
pub fn bipartite_geom(container_width: f32) -> BipartiteGeom {
    let inner = (container_width - BIPARTITE_COLUMN_GAP).max(1.);
    let total = BIPARTITE_LEFT_FR + BIPARTITE_RIGHT_FR;
    BipartiteGeom {
        left_width: inner * BIPARTITE_LEFT_FR / total,
        right_width: inner * BIPARTITE_RIGHT_FR / total,
    }
}

/// 二分布局：左列 AC 节点、右列任务节点，各列自上而下固定高等距纵排；
/// 节点缺失或不属两型的跳过。不窗口化——AC 连线面节点规模由页面数据决定，
/// 不走列窗口头（裁决 22 的「展开更多」只用于单列长列表）。
#[must_use]
#[expect(clippy::cast_precision_loss, reason = "UI 规模行列序号，f32 精度足够")]
pub fn bipartite_layout(model: &WireModel, geom: &BipartiteGeom) -> Vec<NodeBox> {
    let mut left_rows = 0usize;
    let mut right_rows = 0usize;
    let mut boxes = Vec::new();
    for node in &model.nodes {
        let (column, row) = match node.kind {
            WireNodeKind::Ac => (0., {
                let row = left_rows;
                left_rows += 1;
                row
            }),
            WireNodeKind::Task => (geom.left_width + BIPARTITE_COLUMN_GAP, {
                let row = right_rows;
                right_rows += 1;
                row
            }),
            WireNodeKind::Dag => continue,
        };
        let width = if node.kind == WireNodeKind::Ac {
            geom.left_width
        } else {
            geom.right_width
        };
        boxes.push(NodeBox {
            id: node.id,
            origin: point(
                px(column),
                px(row as f32 * (BIPARTITE_NODE_HEIGHT + ROW_GAP)),
            ),
            size: size(px(width), px(BIPARTITE_NODE_HEIGHT)),
        });
    }
    boxes
}

/// DAG 分层布局（ui-usage §3.3）：分层行 = 依赖最长路径（`graph::layer`，同层
/// 按前置在上一层的顺序），行距 36、同行间距 16，每行相对最宽行居中；只分层
/// 前 `visible` 个节点（列窗口），引用窗口外前置的边不参与分层。
#[must_use]
#[expect(clippy::cast_precision_loss, reason = "UI 规模行列序号，f32 精度足够")]
pub fn dag_layout(model: &WireModel, visible: usize) -> Vec<NodeBox> {
    let shown: HashSet<NodeId> = model
        .nodes
        .iter()
        .take(visible)
        .map(|node| node.id)
        .collect();
    let tasks: Vec<DagTask> = model
        .nodes
        .iter()
        .take(visible)
        .map(|node| DagTask {
            id: node.id,
            deps: model
                .edges
                .iter()
                .filter(|edge| edge.to == node.id && shown.contains(&edge.from))
                .map(|edge| edge.from)
                .collect(),
        })
        .collect();
    let layers = layer(&tasks);
    let widest = layers
        .iter()
        .map(|row| dag_row_width(row.len()))
        .fold(0.0_f32, f32::max);
    let mut boxes = Vec::new();
    for (row_index, ids) in layers.iter().enumerate() {
        let offset_x = (widest - dag_row_width(ids.len())) / 2.;
        for (column, id) in ids.iter().enumerate() {
            boxes.push(NodeBox {
                id: *id,
                origin: point(
                    px(offset_x + column as f32 * (DAG_NODE_WIDTH + DAG_COL_GAP)),
                    px(row_index as f32 * (DAG_NODE_HEIGHT + DAG_ROW_GAP)),
                ),
                size: size(px(DAG_NODE_WIDTH), px(DAG_NODE_HEIGHT)),
            });
        }
    }
    boxes
}

#[must_use]
#[expect(clippy::cast_precision_loss, reason = "UI 规模列序号，f32 精度足够")]
fn dag_row_width(count: usize) -> f32 {
    (count as f32 * DAG_NODE_WIDTH) + count.saturating_sub(1) as f32 * DAG_COL_GAP
}

/// DAG 边锚点（ui-usage §3.3）：前置底边中心 → 后继顶边中心 − 7（`graph::lifted_endpoint`）；
/// 多出端点按出边序、多入端点按入边序横向错开（`graph::stagger`，26px）。
#[must_use]
pub fn dag_edge_anchors(
    boxes: &[NodeBox],
    edges: &[WireEdge],
) -> Vec<(Point<Pixels>, Point<Pixels>)> {
    let by_id: HashMap<NodeId, NodeBox> = boxes.iter().map(|node| (node.id, *node)).collect();
    let mut out_total: HashMap<NodeId, usize> = HashMap::new();
    let mut in_total: HashMap<NodeId, usize> = HashMap::new();
    for edge in edges {
        if by_id.contains_key(&edge.from) && by_id.contains_key(&edge.to) {
            *out_total.entry(edge.from).or_default() += 1;
            *in_total.entry(edge.to).or_default() += 1;
        }
    }
    let mut out_seen: HashMap<NodeId, usize> = HashMap::new();
    let mut in_seen: HashMap<NodeId, usize> = HashMap::new();
    edges
        .iter()
        .filter_map(|edge| {
            let (from, to) = (by_id.get(&edge.from)?, by_id.get(&edge.to)?);
            let drawable = from.size.width > px(0.)
                && from.size.height > px(0.)
                && to.size.width > px(0.)
                && to.size.height > px(0.);
            if !drawable {
                return None;
            }
            let out_index = out_seen.entry(edge.from).or_default();
            let out_offset = stagger(*out_total.get(&edge.from).unwrap_or(&1))
                .get(*out_index)
                .copied()
                .unwrap_or(0.);
            *out_index += 1;
            let in_index = in_seen.entry(edge.to).or_default();
            let in_offset = stagger(*in_total.get(&edge.to).unwrap_or(&1))
                .get(*in_index)
                .copied()
                .unwrap_or(0.);
            *in_index += 1;
            let start = point(
                from.origin.x + from.size.width / 2. + px(out_offset),
                from.origin.y + from.size.height,
            );
            let end = point(
                to.origin.x + to.size.width / 2. + px(in_offset),
                px(lifted_endpoint(to.origin.y.as_f32())),
            );
            Some((start, end))
        })
        .collect()
}

/// DAG 默认边样式（ui-usage §3.3）：按前置状态染色，宽 1.15。
#[must_use]
pub fn dag_idle_style(status: EdgeStatus) -> (u32, f32) {
    let color = match status {
        EdgeStatus::Completed => wire::UP_PASS,
        EdgeStatus::Blocked => wire::UP_BLOCK,
        EdgeStatus::Other => wire::DAG_IDLE,
    };
    (color, DAG_WIRE_WIDTH)
}

/// 边锚点几何：只跨卡片画线，端点缺失或尺寸为 0 的边不画。
#[must_use]
pub fn edge_anchors(boxes: &[NodeBox], edges: &[WireEdge]) -> Vec<(Point<Pixels>, Point<Pixels>)> {
    let by_id: HashMap<NodeId, NodeBox> = boxes.iter().map(|node| (node.id, *node)).collect();
    edges
        .iter()
        .filter_map(|edge| {
            let (from, to) = (by_id.get(&edge.from)?, by_id.get(&edge.to)?);
            let drawable = from.size.width > px(0.)
                && from.size.height > px(0.)
                && to.size.width > px(0.)
                && to.size.height > px(0.);
            drawable.then(|| {
                let start = point(
                    from.origin.x + from.size.width,
                    from.origin.y + from.size.height * 0.5,
                );
                let end = point(to.origin.x, to.origin.y + to.size.height * 0.5);
                (start, end)
            })
        })
        .collect()
}

/// 边样式：EdgeClass → (颜色, 宽度)，取色全部出自 theme.rs。
#[must_use]
pub fn edge_style(class: EdgeClass) -> (u32, f32) {
    match class {
        EdgeClass::Idle => (wire::IDLE, WIRE_WIDTH_IDLE),
        EdgeClass::Up { status } => (
            match status {
                EdgeStatus::Completed => wire::UP_PASS,
                EdgeStatus::Blocked => wire::UP_BLOCK,
                EdgeStatus::Other => wire::UP_WAIT,
            },
            WIRE_WIDTH_LIT,
        ),
        EdgeClass::Down | EdgeClass::Sibling => (wire::DOWN, WIRE_WIDTH_LIT),
        EdgeClass::Dimmed => (wire::DIM, WIRE_WIDTH_DIM),
    }
}

/// 节点卡四态色对（边框, 底色）；Normal / Dim 走常规卡面色。
#[must_use]
pub fn node_card_colors(class: NodeClass) -> Option<(u32, u32)> {
    match class {
        NodeClass::Hl => Some(hl::HL),
        NodeClass::HlPass => Some(hl::HL_PASS),
        NodeClass::HlWait => Some(hl::HL_WAIT),
        NodeClass::HlBlock => Some(hl::HL_BLOCK),
        NodeClass::Dim | NodeClass::Normal => None,
    }
}

/// 连线锚点实测几何（prepaint 回填、paint 期消费），窗口坐标。
pub type AnchorMap = HashMap<NodeId, Bounds<Pixels>>;

/// 边分类（highlight 输出缺项按 Idle 兜底）。
#[must_use]
pub fn edge_classes(edges: &[HlEdge], out: &HighlightOut) -> Vec<EdgeClass> {
    edges
        .iter()
        .map(|edge| {
            out.edge_class
                .get(&EdgeKey {
                    from: edge.from,
                    to: edge.to,
                })
                .copied()
                .unwrap_or(EdgeClass::Idle)
        })
        .collect()
}

/// 连线几何（ui-usage §1 `M x1 y1 C cx y1, cx y2, x2 y2`，cx = 中点）。
#[must_use]
pub fn wire_path(start: Point<Pixels>, end: Point<Pixels>, width: f32) -> Option<Path> {
    stroke_path(start, end, width)
}

/// 边端点：出边右缘中点 → 入边左缘中点（ui-usage §1 只跨卡）。
#[must_use]
pub fn edge_endpoints(
    from: &Bounds<Pixels>,
    to: &Bounds<Pixels>,
) -> (Point<Pixels>, Point<Pixels>) {
    (
        point(
            from.origin.x + from.size.width,
            from.origin.y + from.size.height * 0.5,
        ),
        point(to.origin.x, to.origin.y + to.size.height * 0.5),
    )
}

/// 连线层（ui-usage §1 `drawBipartiteWires`）：画在网格下层，两端锚缺失或零尺寸
/// 的边不画；取色 / 宽度出自 `edge_style`。
pub fn wire_layer(
    edges: &[HlEdge],
    classes: &[EdgeClass],
    anchors: &Rc<RefCell<AnchorMap>>,
) -> AnyElement {
    let anchors = Rc::clone(anchors);
    let edges = edges.to_vec();
    let classes = classes.to_vec();
    canvas(
        move |_, _, _| {},
        move |_, (), window, _| {
            let map = anchors.borrow();
            for (edge, class) in edges.iter().zip(&classes) {
                let Some((from, to)) = map.get(&edge.from).zip(map.get(&edge.to)) else {
                    continue;
                };
                let drawable = [from, to]
                    .iter()
                    .all(|b| b.size.width > px(0.) && b.size.height > px(0.));
                if !drawable {
                    continue;
                }
                let (start, end) = edge_endpoints(from, to);
                let (color, width) = edge_style(*class);
                let paint: Hsla = rgb(color).into();
                if let Some(path) = wire_path(start, end, width) {
                    window.paint_path(path, paint);
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// 一条边的绘制快照：渲染期派生，画线期只读。
#[derive(Clone, Copy, Debug)]
struct EdgePaint {
    start: Point<Pixels>,
    end: Point<Pixels>,
    color: Hsla,
    width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GeomKey {
    width: f32,
    height: f32,
    origin_x: f32,
    origin_y: f32,
    edge_rev: u64,
    layout_rev: u64,
}

/// 每条边缓存三档宽度的描边 path 与箭头 fill path；悬浮只换色与档位，不重建几何。
struct CachedEdge {
    start: Point<Pixels>,
    end: Point<Pixels>,
    strokes: [Option<Path>; 4],
    arrow: Option<Path>,
}

#[derive(Default)]
struct PathCache {
    key: Option<GeomKey>,
    edges: Vec<CachedEdge>,
}

const WIRE_WIDTH_SLOTS: [f32; 4] = [
    WIRE_WIDTH_DIM,
    DAG_WIRE_WIDTH,
    WIRE_WIDTH_IDLE,
    WIRE_WIDTH_LIT,
];

#[must_use]
fn width_slot(width: f32) -> usize {
    if width <= WIRE_WIDTH_DIM {
        0
    } else if width <= DAG_WIRE_WIDTH {
        1
    } else if width <= WIRE_WIDTH_IDLE {
        2
    } else {
        3
    }
}

/// 横向线终点收至三角底边中点（三角几何见 `arrow_path`）。
fn stroke_end(end: Point<Pixels>, arrow_length: f32) -> Point<Pixels> {
    point(end.x - px(arrow_length), end.y)
}

/// 纵向线终点收至三角底边中点（三角几何见 `dag_arrow_path`）。
fn dag_stroke_end(end: Point<Pixels>, arrow_length: f32) -> Point<Pixels> {
    point(end.x, end.y - px(arrow_length))
}

/// 三次贝塞尔：控制点取中点垂直切线（两端控制点共享中点 x，各自 y）。
fn stroke_path(start: Point<Pixels>, end: Point<Pixels>, width: f32) -> Option<Path> {
    let mut builder = PathBuilder::stroke(px(width));
    builder.move_to(start);
    let end = stroke_end(end, ARROW_LENGTH);
    let mid_x = px(f32::midpoint(start.x.as_f32(), end.x.as_f32()));
    builder.cubic_bezier_to(end, point(mid_x, start.y), point(mid_x, end.y));
    builder.build().ok()
}

/// 纵向变体：控制点共享中点 y，各自 x（前置底边 → 后继顶边的竖向连线）。
fn dag_stroke_path(start: Point<Pixels>, end: Point<Pixels>, width: f32) -> Option<Path> {
    let mut builder = PathBuilder::stroke(px(width));
    builder.move_to(start);
    let end = dag_stroke_end(end, ARROW_LENGTH);
    let mid_y = px(f32::midpoint(start.y.as_f32(), end.y.as_f32()));
    builder.cubic_bezier_to(end, point(start.x, mid_y), point(end.x, mid_y));
    builder.build().ok()
}

fn arrow_path(end: Point<Pixels>) -> Option<Path> {
    let mut builder = PathBuilder::fill();
    builder.add_polygon(
        &[
            end,
            point(end.x - px(ARROW_LENGTH), end.y - px(ARROW_HALF_HEIGHT)),
            point(end.x - px(ARROW_LENGTH), end.y + px(ARROW_HALF_HEIGHT)),
        ],
        true,
    );
    builder.build().ok()
}

/// 纵向线尾空心三角（描边三角，非填充；指向下方，尾点在 lifted_endpoint）。
fn dag_arrow_path(end: Point<Pixels>, width: f32) -> Option<Path> {
    let mut builder = PathBuilder::stroke(px(width));
    builder.add_polygon(
        &[
            end,
            point(end.x - px(ARROW_HALF_HEIGHT), end.y - px(ARROW_LENGTH)),
            point(end.x + px(ARROW_HALF_HEIGHT), end.y - px(ARROW_LENGTH)),
        ],
        true,
    );
    builder.build().ok()
}

fn ensure_paths(
    cache: &mut PathCache,
    key: GeomKey,
    vertical: bool,
    origin: Point<Pixels>,
    paints: &[EdgePaint],
) {
    let unchanged = cache.key == Some(key)
        && cache.edges.len() == paints.len()
        && cache
            .edges
            .iter()
            .zip(paints)
            .all(|(cached, paint)| cached.start == paint.start && cached.end == paint.end);
    if unchanged {
        return;
    }
    cache.key = Some(key);
    cache.edges = paints
        .iter()
        .map(|paint| {
            // paint_path 以窗口坐标绘制（content_mask 裁到画布 bounds）：
            // path 按画布局部坐标 + 画布原点构建，与绝对定位的节点卡对齐。
            let start = point(paint.start.x + origin.x, paint.start.y + origin.y);
            let end = point(paint.end.x + origin.x, paint.end.y + origin.y);
            CachedEdge {
                start: paint.start,
                end: paint.end,
                strokes: WIRE_WIDTH_SLOTS.map(|width| {
                    if vertical {
                        dag_stroke_path(start, end, width)
                    } else {
                        stroke_path(start, end, width)
                    }
                }),
                arrow: if vertical {
                    dag_arrow_path(end, paint.width)
                } else {
                    arrow_path(end)
                },
            }
        })
        .collect();
}

/// 节点点击上抛（任务详情弹窗目标由页面侧写入 state，弹窗由后续任务实现）。
pub type NodeClickHandler = Rc<dyn Fn(NodeId, &mut Window, &mut App)>;

/// 连线画布 state：悬浮锚点与列窗口归属页面实体；highlight 结果按
/// (锚点, 边集版本) memo，path 按 (画布尺寸, 边集版本, 布局版本) 缓存。
pub struct WireCanvasState {
    model: WireModel,
    kin: Kinship,
    hover: Option<NodeId>,
    pin: Option<NodeId>,
    edge_rev: u64,
    layout_rev: u64,
    limit: usize,
    /// 二分布局开关：Some = AC/任务两列模式（ui-usage §3.1），None = DAG 分层。
    /// 列宽在绘制前按画布容器实测宽折算（窗口缩放跟随，首帧用兜底宽）。
    bipartite: Option<BipartiteGeom>,
    /// 纵向 DAG 布局开关（ui-usage §3.3）：边竖向、端点错开、线尾空心三角。
    vertical: bool,
    /// 二分容器实测宽（prepaint 期回填；宽度变化触发一次重排）。
    measured_width: Rc<RefCell<Option<f32>>>,
    on_node_click: Option<NodeClickHandler>,
    memo: HighlightMemo,
    paths: Rc<RefCell<PathCache>>,
}

impl std::fmt::Debug for WireCanvasState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WireCanvasState")
            .field("hover", &self.hover)
            .field("edge_rev", &self.edge_rev)
            .field("layout_rev", &self.layout_rev)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl WireCanvasState {
    pub fn new(model: WireModel, _cx: &mut Context<Self>) -> Self {
        Self {
            model,
            kin: Kinship::default(),
            hover: None,
            pin: None,
            edge_rev: 0,
            layout_rev: 0,
            limit: NODE_BATCH,
            bipartite: None,
            vertical: false,
            measured_width: Rc::default(),
            on_node_click: None,
            memo: HighlightMemo::default(),
            paths: Rc::default(),
        }
    }

    /// 读面装配入口：模型替换后边集版本 +1，悬浮锚点清零。
    pub fn set_model(&mut self, model: WireModel, kin: Kinship, cx: &mut Context<Self>) {
        self.model = model;
        self.kin = kin;
        self.edge_rev += 1;
        self.layout_rev += 1;
        self.hover = None;
        self.pin = None;
        self.limit = NODE_BATCH;
        cx.notify();
    }

    /// 二分布局开关：开启后列宽按画布容器实测宽折算（1.15fr / 0.95fr）。
    pub fn set_bipartite(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let next = enabled.then(|| bipartite_geom(self.measured_width.borrow().unwrap_or(0.)));
        if self.bipartite != next {
            self.bipartite = next;
            self.layout_rev += 1;
            cx.notify();
        }
    }

    /// 纵向 DAG 布局开关（ui-usage §3.3）：开启后节点行距 36、同行间距 16 居中，
    /// 边从前置底边到后继顶边 − 7、端点错开 26、线尾空心三角箭头。
    pub fn set_vertical_dag(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.vertical != enabled {
            self.vertical = enabled;
            self.layout_rev += 1;
            cx.notify();
        }
    }

    /// 纵向 DAG 当前窗口的内容宽：页面据此居中与横向滚动。
    #[must_use]
    pub fn dag_content_width(&self) -> f32 {
        let visible = node_window(self.model.nodes.len(), self.limit).0;
        dag_layout(&self.model, visible)
            .iter()
            .map(|node| node.origin.x.as_f32() + node.size.width.as_f32())
            .fold(0.0_f32, f32::max)
    }

    /// 节点点击回调（页面侧把任务详情弹窗目标写入 state）。
    pub fn set_on_node_click(&mut self, handler: Option<NodeClickHandler>) {
        self.on_node_click = handler;
    }

    /// 走查读数：当前模型节点 label 序与边数（KPI 筛选一致性断言用）。
    #[must_use]
    pub fn model_labels(&self) -> Vec<String> {
        self.model
            .nodes
            .iter()
            .map(|node| node.label.clone())
            .collect()
    }

    #[must_use]
    pub fn edge_count(&self) -> usize {
        self.model.edges.len()
    }

    #[must_use]
    pub fn has_pin(&self) -> bool {
        self.pin.is_some()
    }

    pub fn clear_pin(&mut self, cx: &mut Context<Self>) {
        self.pin = None;
        self.hover = None;
        cx.notify();
    }

    fn toggle_pin(&mut self, anchor: NodeId, cx: &mut Context<Self>) {
        self.pin = (self.pin != Some(anchor)).then_some(anchor);
        cx.notify();
    }

    fn set_hover(&mut self, anchor: Option<NodeId>, cx: &mut Context<Self>) {
        if self.hover != anchor {
            self.hover = anchor;
            cx.notify();
        }
    }

    fn expand_more(&mut self, cx: &mut Context<Self>) {
        let next = expanded_limit(self.limit, self.model.nodes.len());
        if next != self.limit {
            self.limit = next;
            self.layout_rev += 1;
            cx.notify();
        }
    }
}

fn record_bipartite_width(
    measured: &Rc<RefCell<Option<f32>>>,
    width: f32,
    weak: &WeakEntity<WireCanvasState>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut slot = measured.borrow_mut();
    if width <= 1. || slot.is_some_and(|prev| (prev - width).abs() <= 0.5) {
        return;
    }
    *slot = Some(width);
    let weak = weak.clone();
    window.defer(cx, move |_, cx| {
        let _ = weak.update(cx, |_, cx| cx.notify());
    });
}

impl Render for WireCanvasState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let this = cx.entity().downgrade();
        let highlight = self.highlight_out();
        let (boxes, visible, anchors) = if self.vertical {
            let visible = node_window(self.model.nodes.len(), self.limit).0;
            let boxes = dag_layout(&self.model, visible);
            let anchors = dag_edge_anchors(&boxes, &self.model.edges);
            (boxes, visible, anchors)
        } else if self.bipartite.is_some() {
            let width = self
                .measured_width
                .borrow()
                .as_ref()
                .copied()
                .filter(|w| *w > 1.)
                .unwrap_or_else(|| (window.viewport_size().width.as_f32() - 560.).max(480.));
            let geom = bipartite_geom(width);
            let boxes = bipartite_layout(&self.model, &geom);
            let anchors = edge_anchors(&boxes, &self.model.edges);
            (boxes, self.model.nodes.len(), anchors)
        } else {
            let visible = node_window(self.model.nodes.len(), self.limit).0;
            let boxes = layout(&self.model, visible);
            let anchors = edge_anchors(&boxes, &self.model.edges);
            (boxes, visible, anchors)
        };
        let paints = self.edge_paints(&highlight, &anchors);
        let area = self.canvas_area(&highlight, &paints, &boxes, visible, &theme, &this);

        let mut root = v_flex().w_full();
        // 列窗口头：默认纵向链与 DAG 纵向布局都接窗口（二分布局不分窗）。
        if self.bipartite.is_none()
            && let Some(hidden) = node_window(self.model.nodes.len(), self.limit).1
        {
            root = root.child(self.window_header(&theme, visible, hidden, this));
        }
        root.child(area)
    }
}

impl WireCanvasState {
    fn highlight_out(&mut self) -> HighlightOut {
        let hl_edges: Vec<HlEdge> = self
            .model
            .edges
            .iter()
            .map(|edge| HlEdge {
                from: edge.from,
                to: edge.to,
                from_status: edge.from_status,
            })
            .collect();
        self.memo
            .highlight(
                &hl_edges,
                MemoKey {
                    anchor: self.pin.or(self.hover),
                    edge_rev: self.edge_rev,
                },
                &self.kin,
            )
            .clone()
    }

    fn edge_paints(
        &self,
        highlight: &HighlightOut,
        anchors: &[(Point<Pixels>, Point<Pixels>)],
    ) -> Vec<EdgePaint> {
        self.model
            .edges
            .iter()
            .zip(anchors)
            .map(|(edge, (start, end))| {
                let class = highlight
                    .edge_class
                    .get(&EdgeKey {
                        from: edge.from,
                        to: edge.to,
                    })
                    .copied()
                    .unwrap_or(EdgeClass::Idle);
                let (color, width) = match class {
                    EdgeClass::Idle if self.vertical => dag_idle_style(edge.from_status),
                    _ => edge_style(class),
                };
                EdgePaint {
                    start: *start,
                    end: *end,
                    color: rgb(color).into(),
                    width,
                }
            })
            .collect()
    }

    /// 画布区：先画连线（canvas），再叠节点卡；几何 key = (画布尺寸, 边集版本, 布局版本)。
    fn canvas_area(
        &self,
        highlight: &HighlightOut,
        paints: &[EdgePaint],
        boxes: &[NodeBox],
        visible: usize,
        theme: &Theme,
        this: &WeakEntity<Self>,
    ) -> AnyElement {
        let area_width = boxes
            .iter()
            .map(|node| node.origin.x.as_f32() + node.size.width.as_f32())
            .fold(0.0_f32, f32::max);
        let area_height = boxes
            .iter()
            .map(|node| node.origin.y.as_f32() + node.size.height.as_f32())
            .fold(0.0_f32, f32::max);
        let prepaint_cache = Rc::clone(&self.paths);
        let paint_cache = Rc::clone(&self.paths);
        let prepaint_paints = paints.to_vec();
        let paint_paints = paints.to_vec();
        let bipartite = self.bipartite.is_some();
        let vertical = self.vertical;
        let edge_rev = self.edge_rev;
        let layout_rev = self.layout_rev;
        let measured = Rc::clone(&self.measured_width);
        let weak_for_measure = this.clone();
        let wires = canvas(
            move |bounds, window, cx| {
                if bipartite {
                    record_bipartite_width(
                        &measured,
                        bounds.size.width.as_f32(),
                        &weak_for_measure,
                        window,
                        cx,
                    );
                }
                // 几何 key 含画布原点：容器滚动 / 缩放改原点时重建窗口坐标 path。
                let geom_key = GeomKey {
                    width: bounds.size.width.as_f32(),
                    height: bounds.size.height.as_f32(),
                    origin_x: bounds.origin.x.as_f32(),
                    origin_y: bounds.origin.y.as_f32(),
                    edge_rev,
                    layout_rev,
                };
                ensure_paths(
                    &mut prepaint_cache.borrow_mut(),
                    geom_key,
                    vertical,
                    bounds.origin,
                    &prepaint_paints,
                );
            },
            move |_, (), window, _| {
                let cache = paint_cache.borrow();
                for (cached, paint) in cache.edges.iter().zip(&paint_paints) {
                    if let Some(stroke) = cached.strokes[width_slot(paint.width)].clone() {
                        window.paint_path(stroke, paint.color);
                    }
                    if let Some(arrow) = cached.arrow.clone() {
                        window.paint_path(arrow, paint.color);
                    }
                }
            },
        );
        // 二分模式画布层铺满容器宽（容器宽即列宽折算源）；DAG 保持内容宽。
        let wires = if bipartite {
            wires.w_full()
        } else {
            wires.w(px(area_width.max(1.)))
        }
        .h(px(area_height.max(1.)));

        let mut area = div().relative().w_full().child(wires);
        for node in &self.model.nodes[..visible] {
            let Some(node_box) = boxes.iter().find(|box_ref| box_ref.id == node.id) else {
                continue;
            };
            let class = highlight
                .node_state
                .get(&node.id)
                .copied()
                .unwrap_or(NodeClass::Normal);
            area = area.child(node_card(
                node,
                *node_box,
                class,
                theme,
                this.clone(),
                self.on_node_click.as_ref(),
                vertical,
            ));
        }
        area.into_any_element()
    }

    /// 列窗口头：计数与「展开更多」置于画布上方，避免超视口画布把按钮推出可点区。
    fn window_header(
        &self,
        theme: &Theme,
        visible: usize,
        hidden: usize,
        this: WeakEntity<Self>,
    ) -> impl IntoElement + use<> {
        h_flex()
            .justify_between()
            .items_center()
            .pb(px(8.))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "共 {} 个节点，已显示 {}",
                        self.model.nodes.len(),
                        visible
                    )),
            )
            .child(
                Button::new("wire-more")
                    .ghost()
                    .xsmall()
                    .label(format!("展开更多（还有 {hidden} 个）"))
                    .on_click(move |_, _, cx| {
                        this.update(cx, WireCanvasState::expand_more).ok();
                    }),
            )
    }
}

/// 节点卡：圆角 8、边 --bd-2、四态高亮换边框与底色、dim 整卡 .22；二分模式
/// 固定节点高、文案省略（ui-usage §3.1）。卡级 mouseenter 只在事件目标是卡片
/// 本身时生效：卡内可悬浮子行由页面侧 `.occlude_mouse()` 遮蔽卡片 hitbox
/// （GPUI hover 语义），不在卡上过滤坐标。节点点击经 `on_click` 上抛页面。
#[expect(
    clippy::too_many_lines,
    reason = "三型卡（DAG / AC / 任务）一处成卡保持同构形态，拆分会散落同一装配"
)]
fn node_card(
    node: &WireNode,
    node_box: NodeBox,
    class: NodeClass,
    theme: &Theme,
    canvas: WeakEntity<WireCanvasState>,
    on_click: Option<&NodeClickHandler>,
    vertical: bool,
) -> AnyElement {
    let id_prefix = match node.kind {
        WireNodeKind::Dag => format!("node-{}", node.id),
        WireNodeKind::Ac => format!("node-ac-{}", node.id),
        WireNodeKind::Task => format!("node-task-{}", node.id),
    };
    let element_id = ElementId::from(SharedString::from(id_prefix.clone()));
    let (border, background) = node_card_colors(class)
        .map_or((border_strong(), theme.popover), |(border, background)| {
            (rgb(border).into(), rgb(background).into())
        });
    let anchor = node.id;
    let pin_canvas = canvas.clone();
    let mut card = div()
        .id(element_id)
        .test_support()
        .absolute()
        .left(node_box.origin.x)
        .top(node_box.origin.y)
        .w(node_box.size.width)
        .rounded(px(8.))
        .border_1()
        .border_color(border)
        .bg(background)
        .px(px(if vertical { 11. } else { 10. }))
        .py(px(if vertical { 9. } else { 8. }))
        .when(class == NodeClass::Dim, |card| {
            card.opacity(DIM_NODE_OPACITY)
        })
        .on_hover(move |hovering, _, cx| {
            canvas
                .update(cx, |state, cx| {
                    state.set_hover(hovering.then_some(anchor), cx);
                })
                .ok();
        });
    if node.kind == WireNodeKind::Task || node.kind == WireNodeKind::Ac || vertical {
        let height = if vertical {
            DAG_NODE_HEIGHT
        } else {
            BIPARTITE_NODE_HEIGHT
        };
        card = card.h(px(height)).overflow_hidden().cursor_pointer();
        if node.kind == WireNodeKind::Ac {
            card = card.on_click(move |_, _, cx| {
                let _ = pin_canvas.update(cx, |canvas, cx| canvas.toggle_pin(anchor, cx));
            });
        } else if let Some(on_click) = on_click.cloned() {
            card = card.on_click(move |_, window, cx| on_click(anchor, window, cx));
        }
    }
    // 任务 / DAG 卡两行装配共用 wire_card（泳道卡同源）。
    match node.kind {
        WireNodeKind::Dag | WireNodeKind::Task => card
            .children(crate::common::widgets::wire_task_card_rows(
                &crate::common::widgets::WireTaskCardFace {
                    id_prefix: &id_prefix,
                    label: &node.label,
                    title: node.title.as_deref().unwrap_or_default(),
                    meta: node.sub.as_deref(),
                    pill: node
                        .pill
                        .as_ref()
                        .map(|(variant, text)| (*variant, text.as_str())),
                },
                theme,
            ))
            .into_any_element(),
        WireNodeKind::Ac => card
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .child(
                        div()
                            .id(ElementId::from(SharedString::from(format!(
                                "{id_prefix}-code"
                            ))))
                            .test_support()
                            .flex_shrink_0()
                            .font_family(theme.mono_font_family.clone())
                            .text_size(px(11.5))
                            .text_color(theme.secondary_foreground)
                            .child(SharedString::from(node.label.clone())),
                    )
                    .child({
                        let text = node.sub.clone().unwrap_or_default();
                        let tooltip_text = text.clone();
                        div()
                            .id(ElementId::from(SharedString::from(format!(
                                "{id_prefix}-text"
                            ))))
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(theme.secondary_foreground)
                            // 正文两行省略，悬停 tooltip 全文（ui-shape §0.2）。
                            .line_clamp(2)
                            .tooltip(move |window, cx| {
                                Tooltip::new(tooltip_text.clone())
                                    .build(window, cx)
                            })
                            .child(SharedString::from(text))
                    })
                    .children(node.pill.clone().map(|(variant, text)| {
                        chip(
                            format!("{id_prefix}-pill-{text}"),
                            pill_preset(variant),
                            SharedString::from(text),
                        )
                    })),
            )
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(slug: &str, status: TreeStatus) -> SpecNode {
        SpecNode {
            slug: slug.to_owned(),
            title: String::new(),
            status,
            ac_done: 0,
            ac_total: 0,
        }
    }

    #[test]
    fn stroke_end_pulls_to_arrow_base_midpoint() {
        let end = point(px(100.), px(50.));
        assert_eq!(stroke_end(end, ARROW_LENGTH), point(px(93.), px(50.)));
        assert_eq!(dag_stroke_end(end, ARROW_LENGTH), point(px(100.), px(43.)));
    }

    #[test]
    fn stroke_end_with_zero_arrow_length_keeps_endpoint() {
        let end = point(px(100.), px(50.));
        assert_eq!(stroke_end(end, 0.), end);
        assert_eq!(dag_stroke_end(end, 0.), end);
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
                title: "路线图甲".to_owned(),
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

    #[gpui_kit::test]
    fn rebuild_keeps_selection_moved_by_arrow_keys(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::base::actions::SelectDown;
        use gpui_kit::test::TestWindowExt;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut model = windowed_model();
        model.standalone = (0..7)
            .map(|ix| spec(&format!("free-{ix}"), TreeStatus::Neutral))
            .collect();
        let (rail, cx) = cx
            .add_window_view(|_, cx| TreeRailState::new(model.clone(), Rc::new(|_, _, _| {}), cx));
        let tree = rail.read_with(cx, |rail, _| rail.tree.clone());
        cx.update(|window, cx| {
            tree.update(cx, |tree, cx| tree.focus(window, cx));
            window.render_frame(cx);
        });
        let moved = TreeRowKey::Spec {
            slug: "free-1".to_owned(),
            standalone: true,
        };
        for _ in 0..10 {
            if rail.read_with(cx, TreeRailState::render_selection) == Some(moved.clone()) {
                break;
            }
            cx.dispatch_action(SelectDown);
            cx.update(TestWindowExt::render_frame);
        }
        rail.read_with(cx, |rail, cx| {
            assert_eq!(rail.render_selection(cx), Some(moved.clone()));
        });

        // 树原生 ↑ / ↓ 只改 `selected_ix`（上面按键即经此落点）；不重渲染直接 rebuild
        // （数据重读 / 筛选 / 展开更多 / chevron 折叠），选中须停在键盘落点，不弹回旧行。
        let next = TreeRowKey::Spec {
            slug: "free-2".to_owned(),
            standalone: true,
        };
        cx.update(|_, cx| {
            tree.update(cx, |tree, cx| {
                let ix = tree.index_of(&SharedString::from("sp-free-2"));
                tree.set_selected_index(ix, cx);
            });
            rail.update(cx, |rail, cx| {
                assert_eq!(rail.selected(), Some(&moved), "重建前尚未回流");
                rail.set_model(model, cx);
            });
        });
        rail.read_with(cx, |rail, cx| {
            assert_eq!(rail.selected(), Some(&next));
            assert_eq!(rail.render_selection(cx), Some(next.clone()));
            assert_eq!(
                rail.tree
                    .read(cx)
                    .selected_entry()
                    .map(|e| e.item().id.clone()),
                Some(SharedString::from("sp-free-2"))
            );
        });
    }

    #[gpui_kit::test]
    fn cross_zone_selection_clears_tree_and_preserves_scroll_on_rebuild_and_keys(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::base::ScrollbarHandle;
        use gpui_kit::base::actions::{Confirm, SelectDown};
        use gpui_kit::test::TestWindowExt;
        use std::cell::RefCell;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut model = windowed_model();
        model.standalone = (0..12)
            .map(|ix| spec(&format!("free-{ix}"), TreeStatus::Neutral))
            .collect();
        let clicked = Rc::new(RefCell::new(Vec::<TreeRowKey>::new()));
        let clicked_cb = Rc::clone(&clicked);
        let (rail, cx) = cx.add_window_view(|_, cx| {
            TreeRailState::new(
                model.clone(),
                Rc::new(move |key, _, _| clicked_cb.borrow_mut().push(key.clone())),
                cx,
            )
        });
        let tree = rail.read_with(cx, |rail, _| rail.tree.clone());
        cx.update(|window, cx| {
            tree.update(cx, |tree, cx| {
                tree.focus(window, cx);
                tree.scroll_to_item(2, gpui::ScrollStrategy::Top);
            });
            window.render_frame(cx);
        });
        cx.update(|window, cx| {
            tree.update(cx, |tree, cx| {
                let ix = tree.index_of(&SharedString::from("sp-free-1"));
                tree.set_selected_index(ix, cx);
            });
            window.render_frame(cx);
        });
        let offset_before =
            rail.read_with(cx, |rail, cx| rail.tree.read(cx).scroll_handle().offset());

        cx.update(|window, cx| {
            rail.update(cx, |rail, cx| {
                rail.handle_click(&TreeRowKey::Overview, window, cx);
            });
            window.render_frame(cx);
        });
        rail.read_with(cx, |rail, cx| {
            assert_eq!(rail.selected(), Some(&TreeRowKey::Overview));
            assert_eq!(rail.render_selection(cx), Some(TreeRowKey::Overview));
            assert!(rail.tree.read(cx).selected_entry().is_none());
            assert_eq!(rail.tree.read(cx).scroll_handle().offset(), offset_before);
        });

        cx.update(|_, cx| {
            tree.update(cx, |tree, cx| {
                let ix = tree.index_of(&SharedString::from("sp-free-2"));
                tree.set_selected_index(ix, cx);
            });
            rail.update(cx, |rail, cx| {
                rail.set_selected(Some(TreeRowKey::Overview), cx);
            });
        });
        rail.read_with(cx, |rail, cx| {
            assert!(rail.tree.read(cx).selected_entry().is_none());
            assert_eq!(rail.tree.read(cx).scroll_handle().offset(), offset_before);
        });

        cx.update(|window, cx| {
            rail.update(cx, |rail, cx| rail.set_model(model.clone(), cx));
            window.render_frame(cx);
        });
        rail.read_with(cx, |rail, cx| {
            assert_eq!(rail.selected(), Some(&TreeRowKey::Overview));
            assert!(rail.tree.read(cx).selected_entry().is_none());
        });

        clicked.borrow_mut().clear();
        cx.dispatch_action(Confirm { secondary: false });
        cx.update(TestWindowExt::render_frame);
        assert!(clicked.borrow().is_empty());

        cx.dispatch_action(SelectDown);
        cx.update(TestWindowExt::render_frame);
        let expected_first = TreeRowKey::Roadmap("roadmap-a".to_owned());
        rail.read_with(cx, |rail, cx| {
            assert_eq!(rail.render_selection(cx), Some(expected_first.clone()));
        });
    }

    #[test]
    fn windowing_applies_after_sorting_in_build_items() {
        let (items, rows) = build_items(&windowed_model(), &HashSet::new(), &HashSet::new());
        assert_eq!(items.len(), 1, "仅 Roadmap 根（空独立 Spec 不占位）");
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
    fn standalone_group_follows_roadmap_nodes_in_tree_flow() {
        let mut model = windowed_model();
        model.standalone = (0..7)
            .map(|ix| spec(&format!("free-{ix}"), TreeStatus::Neutral))
            .collect();
        let (items, rows) = build_items(&model, &HashSet::new(), &HashSet::new());
        let group = items.last().expect("独立 Spec 根组");
        assert_eq!(
            group.id.to_string(),
            STANDALONE_KEY,
            "根组紧跟 Roadmap 节点"
        );
        let ids: Vec<String> = group
            .children
            .iter()
            .map(|item| item.id.to_string())
            .collect();
        assert_eq!(
            ids,
            vec![
                "sp-free-0",
                "sp-free-1",
                "sp-free-2",
                "sp-free-3",
                "sp-free-4",
                "more-standalone",
            ],
            "组内行窗口化：前 5 + 展开更多"
        );
        assert_eq!(rows[STANDALONE_KEY].label, "独立 Spec · 7");
        assert_eq!(rows[STANDALONE_KEY].key, None, "组标题行不可导航");
    }

    #[test]
    fn empty_standalone_is_omitted() {
        let (items, rows) = build_items(&windowed_model(), &HashSet::new(), &HashSet::new());
        assert_eq!(items.len(), 1);
        assert!(!rows.contains_key(STANDALONE_KEY));
        assert!(!rows.contains_key("standalone-empty"));
    }

    #[test]
    fn milestone_row_carries_seq_and_title_without_ac_count() {
        let (items, rows) = build_items(&windowed_model(), &HashSet::new(), &HashSet::new());
        let ms = &items[0].children[0];
        assert_eq!(
            rows[ms.id.to_string().as_str()].label,
            "M1 · M1",
            "里程碑行带 M{{seq}} · title，无 AC 计数"
        );
    }

    #[test]
    fn filter_tree_model_matches_slug_and_title_and_auto_expands() {
        let mut model = windowed_model();
        model.roadmaps[0].milestones[0].specs[0].title = "搜索标题".to_owned();
        model.standalone = vec![SpecNode {
            slug: "free-alpha".into(),
            title: "独立能力".into(),
            status: TreeStatus::Neutral,
            ac_done: 0,
            ac_total: 0,
        }];

        let (filtered, expanded) = filter_tree_model(&model, "搜索标题");
        assert_eq!(filtered.roadmaps.len(), 1);
        assert_eq!(filtered.roadmaps[0].milestones[0].specs.len(), 1);
        assert_eq!(filtered.roadmaps[0].milestones[0].specs[0].slug, "spec-0");
        assert_eq!(filtered.standalone, Vec::new());
        assert!(expanded.contains("rm-roadmap-a"));
        assert!(expanded.contains("ms-roadmap-a-1"));

        let (standalone_filtered, standalone_expanded) = filter_tree_model(&model, "free-alpha");
        assert_eq!(standalone_filtered.roadmaps, Vec::new());
        assert_eq!(standalone_filtered.standalone.len(), 1);
        assert_eq!(standalone_expanded, HashSet::new());
    }

    #[test]
    fn filter_tree_model_handles_blank_case_milestone_roadmap_and_miss() {
        let mut model = windowed_model();
        model.read_failed = true;
        model.overview_pending = 3;
        model.overview_specs = 9;
        model.ledger_open = 2;
        model.ledger_total = 5;
        model.roadmaps[0].milestones[0].title = "AlphaMilestone".to_owned();
        model.roadmaps[0].milestones.push(MilestoneNode {
            id: "m2".to_owned(),
            seq: 2,
            title: "BetaStage".to_owned(),
            status: TreeStatus::Running,
            specs: vec![spec("beta-spec", TreeStatus::Running)],
        });
        model.standalone = vec![SpecNode {
            slug: "solo-one".to_owned(),
            title: "SoloTitle".to_owned(),
            status: TreeStatus::Neutral,
            ac_done: 0,
            ac_total: 0,
        }];

        let (blank_model, blank_expanded) = filter_tree_model(&model, "   ");
        assert_eq!(blank_model, model);
        assert!(blank_expanded.is_empty());

        let (ms_model, ms_expanded) = filter_tree_model(&model, "  m2 · betastage ");
        assert_eq!(ms_model.roadmaps.len(), 1);
        assert_eq!(ms_model.roadmaps[0].milestones.len(), 1);
        assert_eq!(ms_model.roadmaps[0].milestones[0].id, "m2");
        assert_eq!(ms_model.roadmaps[0].milestones[0].specs.len(), 1);
        assert!(ms_expanded.contains("rm-roadmap-a"));
        assert!(!ms_expanded.contains("ms-roadmap-a-2"));

        let (rm_model, rm_expanded) = filter_tree_model(&model, "路线图甲");
        assert_eq!(rm_model.roadmaps.len(), 1);
        assert_eq!(rm_model.roadmaps[0].milestones.len(), 2);
        assert!(rm_expanded.is_empty());

        let (miss_model, miss_expanded) = filter_tree_model(&model, "no-such-node");
        assert_eq!(miss_model.roadmaps, Vec::new());
        assert_eq!(miss_model.standalone, Vec::new());
        assert!(miss_expanded.is_empty());
        assert!(miss_model.read_failed);
        assert_eq!(miss_model.overview_pending, 3);
        assert_eq!(miss_model.overview_specs, 9);
        assert_eq!(miss_model.ledger_open, 2);
        assert_eq!(miss_model.ledger_total, 5);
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
                    title: String::new(),
                    status: TreeStatus::Neutral,
                    ac_done: 2,
                    ac_total: 5,
                },
                SpecNode {
                    slug: "b".into(),
                    title: String::new(),
                    status: TreeStatus::Neutral,
                    ac_done: 3,
                    ac_total: 7,
                },
            ],
        };
        assert_eq!(milestone.ac_done(), 5);
        assert_eq!(milestone.ac_total(), 12);
    }

    mod wire_canvas {
        use super::*;

        fn wire_node(id: NodeId) -> WireNode {
            WireNode::dag(id, format!("node-{id}"), format!("节点 {id}"), None)
        }

        fn wire_edge(from: NodeId, to: NodeId, from_status: EdgeStatus) -> WireEdge {
            WireEdge {
                from,
                to,
                from_status,
            }
        }

        fn chain_model(node_count: NodeId) -> WireModel {
            WireModel {
                nodes: (1..=node_count).map(wire_node).collect(),
                edges: (1..node_count)
                    .map(|id| wire_edge(id, id + 1, EdgeStatus::Other))
                    .collect(),
            }
        }

        #[test]
        fn node_window_batches_by_twenty() {
            assert_eq!(node_window(63, NODE_BATCH), (20, Some(43)));
            assert_eq!(node_window(20, NODE_BATCH), (20, None));
            assert_eq!(node_window(7, NODE_BATCH), (7, None));
            assert_eq!(node_window(0, NODE_BATCH), (0, None));
        }

        #[test]
        fn expand_more_advances_one_batch_per_click() {
            assert_eq!(expanded_limit(NODE_BATCH, 63), 40);
            assert_eq!(expanded_limit(40, 63), 60);
            assert_eq!(expanded_limit(60, 63), 63);
            assert_eq!(expanded_limit(60, 20), 20);
        }

        #[test]
        fn layout_columns_follow_dependency_depth() {
            let boxes = layout(&chain_model(3), 3);
            assert_eq!(boxes.len(), 3);
            assert_eq!(boxes[0].origin.x.as_f32(), 0.);
            assert_eq!(
                boxes[1].origin.x.as_f32(),
                CARD_WIDTH + COLUMN_GAP,
                "链式依赖逐列排布"
            );
            assert_eq!(boxes[0].size.width.as_f32(), CARD_WIDTH);
            assert_eq!(boxes[0].size.height.as_f32(), CARD_HEIGHT);
        }

        #[test]
        fn layout_shows_only_windowed_nodes() {
            let boxes = layout(&chain_model(63), NODE_BATCH);
            assert_eq!(boxes.len(), 20, "首帧渲染节点数与总量无关");
        }

        #[test]
        fn edge_anchors_skip_missing_and_zero_size_endpoints() {
            let model = chain_model(3);
            let boxes = layout(&model, 3);
            let full = edge_anchors(&boxes, &model.edges);
            assert_eq!(full.len(), 2);
            assert_eq!(full[0].0.x.as_f32(), CARD_WIDTH, "起点在源卡右缘中点");
            assert_eq!(
                full[0].1.x.as_f32(),
                CARD_WIDTH + COLUMN_GAP,
                "终点在目标卡左缘"
            );

            let collapsed = vec![NodeBox {
                id: 1,
                origin: point(px(0.), px(0.)),
                size: size(px(0.), px(0.)),
            }];
            let skipped = edge_anchors(&collapsed, &[wire_edge(1, 2, EdgeStatus::Other)]);
            assert!(skipped.is_empty(), "两端尺寸为 0 的边不画");

            let missing = edge_anchors(&boxes, &[wire_edge(1, 99, EdgeStatus::Other)]);
            assert!(missing.is_empty(), "端点不在画布内的边不画");
        }

        #[test]
        fn edge_style_covers_all_classes() {
            assert_eq!(edge_style(EdgeClass::Idle), (wire::IDLE, WIRE_WIDTH_IDLE));
            assert_eq!(
                edge_style(EdgeClass::Up {
                    status: EdgeStatus::Completed
                }),
                (wire::UP_PASS, WIRE_WIDTH_LIT)
            );
            assert_eq!(
                edge_style(EdgeClass::Up {
                    status: EdgeStatus::Blocked
                }),
                (wire::UP_BLOCK, WIRE_WIDTH_LIT)
            );
            assert_eq!(
                edge_style(EdgeClass::Up {
                    status: EdgeStatus::Other
                }),
                (wire::UP_WAIT, WIRE_WIDTH_LIT)
            );
            assert_eq!(edge_style(EdgeClass::Down), (wire::DOWN, WIRE_WIDTH_LIT));
            assert_eq!(edge_style(EdgeClass::Sibling), (wire::DOWN, WIRE_WIDTH_LIT));
            assert_eq!(edge_style(EdgeClass::Dimmed), (wire::DIM, WIRE_WIDTH_DIM));
        }

        #[test]
        fn node_card_colors_cover_four_states() {
            assert_eq!(node_card_colors(NodeClass::Hl), Some(hl::HL));
            assert_eq!(node_card_colors(NodeClass::HlPass), Some(hl::HL_PASS));
            assert_eq!(node_card_colors(NodeClass::HlWait), Some(hl::HL_WAIT));
            assert_eq!(node_card_colors(NodeClass::HlBlock), Some(hl::HL_BLOCK));
            assert_eq!(node_card_colors(NodeClass::Dim), None);
            assert_eq!(node_card_colors(NodeClass::Normal), None);
        }

        #[test]
        fn highlight_four_states_flow_through_layout_pipeline() {
            let model = chain_model(5);
            let hl_edges: Vec<HlEdge> = model
                .edges
                .iter()
                .map(|edge| HlEdge {
                    from: edge.from,
                    to: edge.to,
                    from_status: edge.from_status,
                })
                .collect();
            let out = crate::common::highlight::highlight(&hl_edges, Some(4), &Kinship::default());
            assert_eq!(out.node_state[&1], NodeClass::HlWait);
            assert_eq!(out.node_state[&4], NodeClass::Hl);
            assert_eq!(out.node_state[&5], NodeClass::Hl);
        }

        #[test]
        fn width_slot_orders_dim_dag_idle_lit() {
            assert_eq!(width_slot(WIRE_WIDTH_DIM), 0);
            assert_eq!(width_slot(DAG_WIRE_WIDTH), 1);
            assert_eq!(width_slot(WIRE_WIDTH_IDLE), 2);
            assert_eq!(width_slot(WIRE_WIDTH_LIT), 3);
        }

        fn diamond_model() -> WireModel {
            WireModel {
                nodes: (1..=5).map(wire_node).collect(),
                edges: vec![
                    wire_edge(1, 2, EdgeStatus::Completed),
                    wire_edge(1, 3, EdgeStatus::Blocked),
                    wire_edge(2, 4, EdgeStatus::Completed),
                    wire_edge(3, 4, EdgeStatus::Blocked),
                    wire_edge(4, 5, EdgeStatus::Other),
                ],
            }
        }

        #[test]
        fn dag_layout_layers_rows_and_centers_each_row() {
            let boxes = dag_layout(&diamond_model(), NODE_BATCH);
            assert_eq!(boxes.len(), 5);
            let of = |id| boxes.iter().find(|node| node.id == id).expect("节点盒");
            assert_eq!(of(1).size.width.as_f32(), DAG_NODE_WIDTH, "节点 215 宽");
            assert_eq!(of(1).size.height.as_f32(), DAG_NODE_HEIGHT);
            assert_eq!(
                of(2).origin.y.as_f32(),
                DAG_NODE_HEIGHT + DAG_ROW_GAP,
                "行距 36"
            );
            assert_eq!(
                of(4).origin.y.as_f32(),
                2. * (DAG_NODE_HEIGHT + DAG_ROW_GAP)
            );
            assert_eq!(
                of(5).origin.y.as_f32(),
                3. * (DAG_NODE_HEIGHT + DAG_ROW_GAP)
            );
            // 最宽行（两节点）= 215×2 + 16；单节点行相对其居中。
            let widest = 2. * DAG_NODE_WIDTH + DAG_COL_GAP;
            assert_eq!(of(2).origin.x.as_f32(), 0.);
            assert_eq!(
                of(3).origin.x.as_f32(),
                DAG_NODE_WIDTH + DAG_COL_GAP,
                "同行间距 16"
            );
            assert_eq!(
                of(1).origin.x.as_f32(),
                (widest - DAG_NODE_WIDTH) / 2.,
                "单行居中"
            );
            assert_eq!(of(4).origin.x.as_f32(), (widest - DAG_NODE_WIDTH) / 2.);
            assert_eq!(of(5).origin.x.as_f32(), (widest - DAG_NODE_WIDTH) / 2.);
        }

        #[test]
        fn dag_layout_shows_only_windowed_nodes() {
            let model = chain_model(63);
            let boxes = dag_layout(&model, NODE_BATCH);
            assert_eq!(boxes.len(), NODE_BATCH, "DAG 纵向首帧只渲染窗口内节点");
            let shown: HashSet<NodeId> = boxes.iter().map(|node| node.id).collect();
            assert!(!shown.contains(&63), "窗口外节点不进分层");
        }

        #[test]
        fn dag_edge_anchors_stagger_multi_endpoints_and_lift() {
            let model = diamond_model();
            let boxes = dag_layout(&model, model.nodes.len());
            let anchors = dag_edge_anchors(&boxes, &model.edges);
            assert_eq!(anchors.len(), 5);
            let a_bottom = DAG_NODE_HEIGHT;
            let b_top = DAG_NODE_HEIGHT + DAG_ROW_GAP;
            let widest = 2. * DAG_NODE_WIDTH + DAG_COL_GAP;
            let (s12, e12) = anchors[0];
            assert_eq!(
                s12.x.as_f32(),
                widest / 2. - 13.,
                "双出端点按出边序错开 -13"
            );
            assert_eq!(s12.y.as_f32(), a_bottom, "起点在前置底边");
            assert_eq!(e12.x.as_f32(), 0.5 * DAG_NODE_WIDTH, "单入端点不偏移");
            assert_eq!(e12.y.as_f32(), b_top - 7., "终点抬高 7");
            let (s13, _) = anchors[1];
            assert_eq!(
                s13.x.as_f32(),
                widest / 2. + 13.,
                "双出端点按出边序错开 +13"
            );
            let d_top = 2. * (DAG_NODE_HEIGHT + DAG_ROW_GAP);
            let (_, e24) = anchors[2];
            assert_eq!(
                e24.x.as_f32(),
                widest / 2. - 13.,
                "双入端点按入边序错开 -13"
            );
            assert_eq!(e24.y.as_f32(), d_top - 7.);
            let (_, e34) = anchors[3];
            assert_eq!(
                e34.x.as_f32(),
                widest / 2. + 13.,
                "双入端点按入边序错开 +13"
            );
        }

        #[test]
        fn dag_edge_anchors_skip_missing_endpoints() {
            let model = diamond_model();
            let boxes = dag_layout(&model, model.nodes.len());
            let edges = vec![wire_edge(1, 99, EdgeStatus::Other)];
            assert_eq!(dag_edge_anchors(&boxes, &edges).len(), 0);
        }

        #[test]
        fn dag_idle_style_colors_by_predecessor_status() {
            assert_eq!(
                dag_idle_style(EdgeStatus::Completed),
                (wire::UP_PASS, DAG_WIRE_WIDTH)
            );
            assert_eq!(
                dag_idle_style(EdgeStatus::Blocked),
                (wire::UP_BLOCK, DAG_WIRE_WIDTH)
            );
            assert_eq!(
                dag_idle_style(EdgeStatus::Other),
                (wire::DAG_IDLE, DAG_WIRE_WIDTH)
            );
        }

        #[test]
        fn bipartite_layout_stacks_two_columns_with_fixed_height() {
            let model = WireModel {
                nodes: vec![
                    WireNode::ac(1, "AC-1.1", None, "判据"),
                    WireNode::task(2, "t-1", None, "任务一", None),
                    WireNode::ac(3, "AC-1.2", None, "判据二"),
                    WireNode::task(4, "t-2", None, "任务二", None),
                ],
                edges: vec![wire_edge(1, 2, EdgeStatus::Other)],
            };
            let geom = BipartiteGeom {
                left_width: 540.,
                right_width: 440.,
            };
            let boxes = bipartite_layout(&model, &geom);
            assert_eq!(boxes.len(), 4, "DAG 类节点跳过，其余两列纵排");
            let ac = |id| boxes.iter().find(|node| node.id == id).expect("节点盒");
            let first = ac(1);
            let second = ac(3);
            assert_eq!(first.size.width.as_f32(), 540., "左列取 AC 列宽");
            assert_eq!(
                second.origin.y.as_f32(),
                BIPARTITE_NODE_HEIGHT + ROW_GAP,
                "同列纵向等距"
            );
            let task = ac(2);
            assert_eq!(task.size.width.as_f32(), 440., "右列取任务列宽");
            assert_eq!(
                task.origin.x.as_f32(),
                540. + BIPARTITE_COLUMN_GAP,
                "右列起点 = 左列宽 + 列距"
            );
        }

        #[test]
        fn bipartite_edges_cross_from_right_edge_to_left_edge() {
            let model = WireModel {
                nodes: vec![
                    WireNode::ac(1, "AC-1.1", None, "判据"),
                    WireNode::task(2, "t-1", None, "任务", None),
                ],
                edges: vec![wire_edge(1, 2, EdgeStatus::Other)],
            };
            let geom = BipartiteGeom {
                left_width: 100.,
                right_width: 80.,
            };
            let boxes = bipartite_layout(&model, &geom);
            let anchors = edge_anchors(&boxes, &model.edges);
            assert_eq!(anchors.len(), 1);
            assert_eq!(anchors[0].0.x.as_f32(), 100., "起点在 AC 卡右缘");
            assert_eq!(
                anchors[0].1.x.as_f32(),
                100. + BIPARTITE_COLUMN_GAP,
                "终点在任务卡左缘"
            );
        }

        #[gpui_kit::test]
        fn bipartite_first_frame_is_wide_and_snaps_to_measured_width(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::test::TestWindowExt;

            cx.update(|cx| {
                gpui_kit::init(cx);
                crate::apply_studio_theme(cx);
            });
            let model = WireModel {
                nodes: vec![
                    WireNode::ac(
                        1,
                        "AC-1.1",
                        None,
                        "一条较长的验收判据文案用于验证首帧即展开而不是缩成窄条",
                    ),
                    WireNode::task(2, "1.1", None, "对应实现任务卡", Some("已完成".to_owned())),
                ],
                edges: vec![wire_edge(1, 2, EdgeStatus::Other)],
            };
            let window = cx.open_window(crate::DEFAULT_WINDOW_SIZE, |_, cx| {
                let mut state = WireCanvasState::new(model, cx);
                state.set_bipartite(true, cx);
                state
            });
            let wire = window.entity(cx).expect("WireCanvasState");

            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                let left = window.find(ElementId::Name("node-ac-1".into())).bounds();
                let right = window.find(ElementId::Name("node-task-2".into())).bounds();
                assert!(
                    left.size.width.as_f32() > 180.,
                    "首帧左列不得缩成窄条，实测 {}",
                    left.size.width.as_f32()
                );
                assert!(
                    right.size.width.as_f32() > 140.,
                    "首帧右列不得缩成窄条，实测 {}",
                    right.size.width.as_f32()
                );
                assert!(
                    right.origin.x.as_f32() > left.right().as_f32() + 40.,
                    "首帧两列之间应留出连线间距"
                );
            })
            .expect("首帧断言");

            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                let measured = wire
                    .read(cx)
                    .measured_width
                    .borrow()
                    .expect("二帧后应落盘实测宽");
                assert!(
                    measured > 900.,
                    "1280 视口下实测画布宽应 > 900px，实测 {measured}"
                );
                let left = window.find(ElementId::Name("node-ac-1".into())).bounds();
                let right = window.find(ElementId::Name("node-task-2".into())).bounds();
                let span = right.right().as_f32() - left.origin.x.as_f32();
                assert!(
                    (span - measured).abs() < 4.,
                    "二帧后两列总宽({span})应自动对齐实测容器宽({measured})"
                );
            })
            .expect("二帧对齐断言");
        }
    }
}
