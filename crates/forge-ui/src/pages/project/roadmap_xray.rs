//! Roadmap 透视页 L5（ui-usage §1）：两栏 224 / 1fr、页头 Segmented 切换 +
//! roadmap Select（收缩到内容宽度、选项中文标题）+ 四项计数、画布四列节点卡
//! （caret 折叠下属区、卡内 AC 前 5 条共用折叠件）与逐列列窗口
//! （NODE_BATCH / 同一折叠开关）。读面装配经 `xray_data`，本文件不直接
//! 调内核读函数；连线层与悬浮高亮在本文件接线（取色 / 宽度 / highlight 复用
//! shell-common）；节点点击 → 摘要弹窗（§3）与「进入…」NavTarget 在本文件装配。

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use crate::Studio;
use crate::common::dialogs::{
    DetailAction, DetailDialogData, DetailDialogKind, DetailPill, DetailRow, TransitionDialogData,
    TransitionDialogState, TransitionEdge, TransitionEdgeVerdict, detail_dialog, transition_dialog,
};
use crate::common::highlight::{HighlightOut, NodeClass, NodeId, highlight};
use crate::common::status::{
    history_entries, objective_key, objective_status_of, objective_variant, spec_variant,
};
use crate::common::widgets::{
    AC_PREVIEW_LIMIT, ExpandToggleFace, PillVariant, TaskDialogLinks, TaskDialogState,
    ac_card_list, expand_toggle, history_card, pill, task_dialog, task_transition_edges,
};
use crate::common::wire::{
    AnchorMap, NODE_BATCH, TreeRailState, edge_classes, expanded_limit, node_card_colors,
    node_window, wire_layer,
};
use crate::pages::project::overview_data::LoadFailure;
use crate::pages::project::xray_data::{
    self, XrayColumn, XrayGraph, milestone_ac_rows, milestone_card, module_ac_row, product_ac_row,
    product_ac_rows, roadmap_card, spec_ac_row, spec_ac_rows, spec_card, task_ac_rows, task_card,
};
use crate::pages::{NavEvent, NavTarget, PageSeed, SpecView};
use crate::shell_counts::ShellStatus;
use crate::studio_read::{
    DecisionWrite, SharedReader, StudioDecisionFaces, StudioReaderHandle, decision_doc_root,
    decision_faces, stderr_diag_sink,
};
use crate::theme::{
    DIM_NODE_OPACITY, DIM_ROW_OPACITY, DOT_AMBER, DOT_GREEN, border_strong, dot_color, hl,
};
use forge_dispatch::studio_read::RoadmapXray;
use forge_spec::machines::ROADMAP_MACHINE;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{
    SearchableVec, Select, SelectEvent, SelectItem as SearchableListItem, SelectState,
};
use gpui_kit::component::theme::Theme;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, EventEmitter, FontWeight,
    Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, WeakEntity,
    Window, div, px, rgb,
};

/// 列头名（ui-usage §1 `.xr-col-h`）。
const COLUMN_LABELS: [&str; 4] = ["Roadmap", "Milestone", "Spec", "Task"];

/// 卡头状态显示规格：状态串 + 词色映射函数。
type StatusSpec<'a> = Option<(&'a str, StatusRender)>;

/// 卡头状态胶囊渲染件：词色 + 显示词两条映射；显示词一律经词表，不直渲原值。
#[derive(Clone, Copy)]
struct StatusRender {
    variant: fn(&str) -> PillVariant,
    label: fn(&str) -> &'static str,
}

fn objective_label(status: &str) -> &'static str {
    crate::common::labels::objective_status_label(status).label
}

fn spec_label(status: &str) -> &'static str {
    crate::common::labels::spec_status_label(status).label
}

fn task_label(status: &str) -> &'static str {
    crate::common::labels::task_status_label(status).label
}

const OBJECTIVE_RENDER: StatusRender = StatusRender {
    variant: objective_variant,
    label: objective_label,
};
const SPEC_RENDER: StatusRender = StatusRender {
    variant: spec_variant,
    label: spec_label,
};
const TASK_RENDER: StatusRender = StatusRender {
    variant: task_variant,
    label: task_label,
};

/// 可点状态胶囊的回调（Roadmap 卡 → 流转弹窗）。
type StatusClick = Rc<dyn Fn(&mut Window, &mut App)>;

/// AC 行：标识 / 文案 / 达标态（任务引用行文案为空、达标态 None、无状态点）。
/// `node` 为 Some 时该行是连线节点（悬浮种子 = 行锚）；None 为任务引用行，
/// 悬浮落到所属任务卡。`open` 为 Some 时行点击开对应摘要弹窗。
struct AcRow {
    id: String,
    text: String,
    met: Option<bool>,
    node: Option<NodeId>,
    open: Option<RowDialog>,
}

/// 行点击可开的摘要弹窗（ui-usage §3 五类中的三类行）。
#[derive(Clone, Copy)]
enum RowDialog {
    Product(usize),
    Module(usize, usize),
    Spec(usize, usize),
}

/// 卡点击可开的摘要弹窗（Roadmap / 里程碑 / Spec / Task 卡）。
#[derive(Clone, Copy)]
enum CardDialog {
    Roadmap,
    Milestone(usize),
    Spec(usize),
    Task(usize),
}

/// 节点弹窗请求：行 / 卡点击统一入口的载荷。
#[derive(Clone, Copy)]
enum NodeDialog {
    Roadmap,
    ProductAc(usize),
    ModuleAc(usize, usize),
    Milestone(usize),
    Spec(usize),
    SpecAc(usize, usize),
    Task(usize),
}

impl From<RowDialog> for NodeDialog {
    fn from(row: RowDialog) -> Self {
        match row {
            RowDialog::Product(ix) => Self::ProductAc(ix),
            RowDialog::Module(a, b) => Self::ModuleAc(a, b),
            RowDialog::Spec(a, b) => Self::SpecAc(a, b),
        }
    }
}

impl From<CardDialog> for NodeDialog {
    fn from(card: CardDialog) -> Self {
        match card {
            CardDialog::Roadmap => Self::Roadmap,
            CardDialog::Milestone(ix) => Self::Milestone(ix),
            CardDialog::Spec(ix) => Self::Spec(ix),
            CardDialog::Task(ix) => Self::Task(ix),
        }
    }
}

/// 每帧高亮上下文：`common::highlight` 输出 + 锚点实测几何。
struct HlFrame {
    out: HighlightOut,
    anchors: Rc<RefCell<AnchorMap>>,
}

/// 列容器子项实测回填：child[0] 为列头，其后按装配序为节点卡。
fn capture_cards(
    card_anchors: Vec<NodeId>,
    anchors: &Rc<RefCell<AnchorMap>>,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
    let anchors = Rc::clone(anchors);
    move |children: Vec<Bounds<Pixels>>, _, _| {
        let mut map = anchors.borrow_mut();
        for (anchor, bounds) in card_anchors.iter().zip(children.iter().skip(1)) {
            map.insert(*anchor, *bounds);
        }
    }
}

/// 卡容器子项实测回填：child[0] 为卡头，其后按装配序为 AC 行。
fn capture_rows(
    row_anchors: Vec<NodeId>,
    anchors: &Rc<RefCell<AnchorMap>>,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
    let anchors = Rc::clone(anchors);
    move |children: Vec<Bounds<Pixels>>, _, _| {
        let mut map = anchors.borrow_mut();
        for (anchor, bounds) in row_anchors.iter().zip(children.iter().skip(1)) {
            map.insert(*anchor, *bounds);
        }
    }
}

/// 行离场判定：指针仍在所属卡内时不抢清（卡片 hover 接管种子）。
fn pointer_in_card(window: &Window, anchors: &RefCell<AnchorMap>, card: NodeId) -> bool {
    anchors
        .borrow()
        .get(&card)
        .is_some_and(|bounds| bounds.contains(&window.mouse_position()))
}

/// caret 点击 → 折叠 / 展开该卡下属区。
fn toggle_caret_at(page: &WeakEntity<RoadmapXrayPage>, anchor: NodeId, cx: &mut App) {
    page.update(cx, |page, cx| page.toggle_caret(anchor, cx))
        .ok();
}

/// 透视页状态：激活路线图、读面图、悬浮锚点、caret 折叠集合、AC 展开集合
/// 与逐列窗口上限。
#[derive(Debug, Default)]
pub struct XrayState {
    pub active_roadmap: String,
    pub graph: Option<XrayGraph>,
    pub hover_anchor: Option<NodeId>,
    pub collapsed: HashSet<NodeId>,
    /// 卡内 AC 区已展开锚（共用折叠件状态，读面换图时整体复位）。
    pub expanded: HashSet<NodeId>,
    /// 逐列窗口上限（XrayColumn::code 序），读面换图时整体复位。
    pub limits: [usize; 4],
}

impl XrayState {
    fn limit_of(&self, column: XrayColumn) -> usize {
        self.limits[usize::try_from(column.code()).unwrap_or(0)]
    }

    fn set_limit(&mut self, column: XrayColumn, limit: usize) {
        self.limits[usize::try_from(column.code()).unwrap_or(0)] = limit;
    }
}

/// Select 选项：值 = slug（切换写径用），标题 = 中文路线图名——
/// 触发器与下拉行显示标题，不显示 slug。
#[derive(Clone, Debug, PartialEq, Eq)]
struct RoadmapOption {
    slug: String,
    title: String,
}

impl SearchableListItem for RoadmapOption {
    type Value = String;

    fn title(&self) -> SharedString {
        self.title.clone().into()
    }

    fn value(&self) -> &String {
        &self.slug
    }
}

/// 读面失败来源：同一失败槽由左树与图两个装配任务写，清失败只由来源方收口，
/// 避免并发装配相互覆盖（图成功不清左树失败，反之亦然）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailureFace {
    Tree,
    Graph,
}

pub struct RoadmapXrayPage {
    /// 壳层左树实体（seed 接线）：只渲染，不自建不装配模型。
    rail: Option<WeakEntity<TreeRailState>>,
    reader: SharedReader,
    faces: Arc<StudioDecisionFaces>,
    project_key: String,
    /// roadmap 候选（项目树 Roadmap slug 序，Select 选项同源；标题 = 中文名）。
    roadmaps: Vec<RoadmapOption>,
    /// 页顶 roadmap 切换 Select（选项随左树装配同步）。
    roadmap_select: Entity<SelectState<SearchableVec<RoadmapOption>>>,
    /// 已同步进 Select 的候选镜像（防每次渲染 set_items 抖动）。
    synced_roadmaps: Vec<RoadmapOption>,
    state: XrayState,
    failure: Option<LoadFailure>,
    failure_face: Option<FailureFace>,
    canvas_scroll: ScrollHandle,
    /// 任务详情浮层（Goal 4 共用件）：target = `slug/local_id`，点开按需读 1 次，
    /// 同任务缓存命中不重拉；装载与开窗在 render 收口（同 spec_detail 口径）。
    task_dialog: TaskDialogState,
    task_dialog_target: Option<String>,
    task_dialog_loaded: Option<String>,
}

impl std::fmt::Debug for RoadmapXrayPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoadmapXrayPage")
            .field("project_key", &self.project_key)
            .field("state", &self.state)
            .field("failure", &self.failure)
            .finish_non_exhaustive()
    }
}

/// 列节点总数：Roadmap 列恒一张卡，其余取读面行数。
#[must_use]
fn column_total(graph: &XrayGraph, column: XrayColumn) -> usize {
    match column {
        XrayColumn::Roadmap => 1,
        XrayColumn::Milestone => graph.data.milestones.len(),
        XrayColumn::Spec => graph.data.specs.len(),
        XrayColumn::Task => graph.data.tasks.len(),
    }
}

#[must_use]
fn task_variant(status: &str) -> PillVariant {
    crate::common::labels::task_status_label(status).variant
}

fn named(id: String) -> ElementId {
    ElementId::Name(id.into())
}

fn met_word(met: bool) -> &'static str {
    crate::common::labels::ac_status_label(if met { "met" } else { "unmet" }).label
}

fn objective_word(status: &str) -> SharedString {
    crate::common::labels::objective_status_label(status)
        .label
        .into()
}

fn spec_word(status: &str) -> SharedString {
    crate::common::labels::spec_status_label(status)
        .label
        .into()
}

#[expect(
    clippy::cast_precision_loss,
    reason = "AC 达标率展示用百分比，计数在此量级无精度风险"
)]
#[expect(
    clippy::cast_possible_truncation,
    reason = "round 后取值范围 0..=100，截断不发生"
)]
#[expect(clippy::cast_sign_loss, reason = "达标率恒为非负百分比")]
fn ac_pct(met: usize, total: usize) -> u64 {
    if total == 0 {
        0
    } else {
        (met as f32 / total as f32 * 100.).round() as u64
    }
}

fn joined_or_none(parts: &[String]) -> SharedString {
    if parts.is_empty() {
        "无".into()
    } else {
        parts.join("、").into()
    }
}

fn unique_of<'a>(items: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for item in items {
        if !item.is_empty() && !seen.contains(item) {
            seen.push(item.clone());
        }
    }
    seen
}

/// 「进入…」动作：关弹窗后经 NavEvent 上抛（页间零 import，壳记栈注入 seed）。
fn nav_action(
    page: &WeakEntity<RoadmapXrayPage>,
    id: &'static str,
    label: &'static str,
    target: NavTarget,
    selection: Option<String>,
) -> DetailAction {
    let page = page.clone();
    DetailAction {
        id,
        label: label.into(),
        on_click: Rc::new(move |_, window, cx| {
            window.close_dialog(cx);
            page.update(cx, |_: &mut RoadmapXrayPage, cx| {
                cx.emit(NavEvent {
                    target: target.clone(),
                    selection: selection.clone(),
                });
            })
            .ok();
        }),
    }
}

/// 可点击 pill（挂接 Spec → Spec 摘要 / 覆盖任务 → 任务详情入口）。
fn enter_pill(
    id: String,
    label: String,
    page: &WeakEntity<RoadmapXrayPage>,
    open: impl Fn(&mut RoadmapXrayPage, &mut Window, &mut Context<RoadmapXrayPage>) + 'static,
) -> DetailPill {
    let page = page.clone();
    DetailPill {
        id: id.into(),
        variant: PillVariant::Gray,
        label: label.into(),
        on_click: Some(Rc::new(move |_, window: &mut Window, cx: &mut App| {
            page.update(cx, |page, cx| open(page, window, cx)).ok();
        })),
    }
}

/// 五类摘要弹窗装配（ui-usage §3，字段全部来自已加载 RoadmapXray 缓存）：
/// 产品 AC / 模块 AC 无动作；里程碑 / Spec / Spec AC 带「进入…」主按钮。
#[expect(
    clippy::too_many_lines,
    reason = "五类弹窗同处一装配函数：字段清单与 §3 手册逐行对应，拆分会散落语义"
)]
fn node_dialog(
    kind: NodeDialog,
    data: &RoadmapXray,
    page: &WeakEntity<RoadmapXrayPage>,
) -> Option<DetailDialogData> {
    let stacked = DetailDialogKind::Stacked;
    match kind {
        NodeDialog::Roadmap => {
            let head = &data.roadmap;
            let counts = &data.counts;
            let met = head.product_acs.iter().filter(|ac| ac.met).count();
            let total = head.product_acs.len();
            // 产品 AC 段同卡片 AC 行口径（序号 + 文本 + 达标词）。
            let product_md = if head.product_acs.is_empty() {
                "—".to_owned()
            } else {
                head.product_acs
                    .iter()
                    .enumerate()
                    .map(|(index, ac)| format!("{}. {} · {}", index + 1, ac.text, met_word(ac.met)))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            // 里程碑序列段：M{i} 标识 + 标题 + 状态词表值。
            let milestone_md = if data.milestones.is_empty() {
                "—".to_owned()
            } else {
                data.milestones
                    .iter()
                    .enumerate()
                    .map(|(index, milestone)| {
                        format!(
                            "{}. M{} {} · {}",
                            index + 1,
                            index + 1,
                            milestone.title,
                            objective_word(&milestone.status)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            Some(DetailDialogData {
                headline: None,
                // 状态胶囊紧随标题（0.1）：词表中文 + 词色，badge 不再另置。
                status: Some((
                    objective_variant(&head.status),
                    objective_word(&head.status),
                )),
                copy_value: None,
                sections: vec![
                    ("产品 AC".into(), product_md.into()),
                    ("里程碑序列".into(), milestone_md.into()),
                ],
                title: head.title.clone().into(),
                badge: None,
                desc: None,
                kind: stacked,
                rows: vec![
                    DetailRow::text("标识", head.slug.clone()),
                    DetailRow::text(
                        "规模",
                        format!(
                            "{} 产品 AC · {} 里程碑 · {} Spec · {} 任务",
                            counts.product_acs, counts.milestones, counts.specs, counts.tasks
                        ),
                    ),
                    DetailRow::text("进度", format!("{met}/{total} 产品 AC")),
                ],
                markdown: None,
                action: Some(nav_action(
                    page,
                    "detail-action-roadmap",
                    "进入详情",
                    NavTarget::Roadmap {
                        slug: head.slug.clone(),
                    },
                    None,
                )),
            })
        }
        NodeDialog::Task(ix) => data.tasks.get(ix).map(|task| {
            let aligned: Vec<String> = data
                .specs
                .iter()
                .find(|spec| spec.slug == task.slug)
                .map_or_default(|spec| {
                    task_ac_rows(spec, task)
                        .into_iter()
                        .filter_map(|face| face.text)
                        .collect()
                });
            let slug = task.slug.clone();
            let local_id = task.local_id.clone();
            DetailDialogData {
                headline: None,
                status: None,
                copy_value: None,
                sections: Vec::new(),
                title: task.title.clone().into(),
                badge: Some(task.status.clone().into()),
                desc: None,
                kind: stacked,
                rows: vec![
                    DetailRow::text("所属 Spec", slug.clone()),
                    DetailRow::text("编号", local_id.clone()),
                    DetailRow::text("对齐 AC", joined_or_none(&aligned)),
                ],
                markdown: None,
                action: Some(nav_action(
                    page,
                    "detail-action-task",
                    "进入任务",
                    NavTarget::SpecDetail {
                        slug,
                        view: SpecView::Evidence,
                    },
                    Some(local_id),
                )),
            }
        }),
        NodeDialog::ProductAc(ix) => data.roadmap.product_acs.get(ix).map(|ac| {
            let holders: Vec<String> = data
                .milestones
                .iter()
                .filter(|milestone| {
                    milestone
                        .module_acs
                        .iter()
                        .any(|module| module.address == ac.id)
                })
                .map(|milestone| milestone.title.clone())
                .collect();
            DetailDialogData {
                headline: None,
                status: None,
                copy_value: None,
                sections: Vec::new(),
                title: format!("产品 AC #{}", ix + 1).into(),
                badge: Some(met_word(ac.met).into()),
                desc: Some(ac.text.clone().into()),
                kind: stacked,
                rows: vec![
                    DetailRow::text("所属路线图", data.roadmap.slug.clone()),
                    DetailRow::text("承接里程碑", joined_or_none(&holders)),
                ],
                markdown: None,
                action: None,
            }
        }),
        NodeDialog::ModuleAc(mi, ai) => data.milestones.get(mi).and_then(|milestone| {
            milestone.module_acs.get(ai).map(|module| DetailDialogData {
                headline: None,
                status: None,
                copy_value: None,
                sections: Vec::new(),
                title: format!("模块 AC #{}", ai + 1).into(),
                badge: Some(met_word(module.met).into()),
                desc: Some(module.text.clone().into()),
                kind: stacked,
                rows: vec![
                    DetailRow::text("所属里程碑", milestone.title.clone()),
                    {
                        let address: SharedString = if module.address.is_empty() {
                            "—".into()
                        } else {
                            module.address.clone().into()
                        };
                        DetailRow::text("承接产品 AC", address)
                    },
                    DetailRow::text("挂接 Spec", joined_or_none(&module.spec_slugs)),
                ],
                markdown: None,
                action: None,
            })
        }),
        NodeDialog::Milestone(ix) => data.milestones.get(ix).map(|milestone| {
            let met = milestone
                .module_acs
                .iter()
                .filter(|module| module.met)
                .count();
            let holders = unique_of(milestone.module_acs.iter().map(|module| &module.address));
            // 挂接 Spec = 里程碑直接挂接（spec.milestone_id）∪ 模块 AC 推导。
            let hooked = unique_of(
                data.specs
                    .iter()
                    .filter(|spec| spec.milestone_id.as_deref() == Some(milestone.id.as_str()))
                    .map(|spec| &spec.slug)
                    .chain(
                        milestone
                            .module_acs
                            .iter()
                            .flat_map(|module| &module.spec_slugs),
                    ),
            );
            let spec_pills: Vec<DetailPill> = if hooked.is_empty() {
                vec![
                    DetailPill {
                        id: "xr-dlg-hook-empty".into(),
                        variant: PillVariant::Gray,
                        label: "尚未挂接".into(),
                        on_click: None,
                    },
                    enter_pill(
                        "xr-dlg-hook-enter".to_owned(),
                        "进入里程碑".to_owned(),
                        page,
                        {
                            let roadmap = data.roadmap.slug.clone();
                            let milestone_id = milestone.id.clone();
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                cx.emit(NavEvent {
                                    target: NavTarget::Milestone {
                                        roadmap: roadmap.clone(),
                                        id: milestone_id.clone(),
                                    },
                                    selection: None,
                                });
                            }
                        },
                    ),
                ]
            } else {
                hooked
                    .iter()
                    .map(|slug| {
                        enter_pill(format!("xr-dlg-spec-{slug}"), slug.clone(), page, {
                            let slug = slug.clone();
                            move |page, window, cx| page.open_spec_by_slug(&slug, window, cx)
                        })
                    })
                    .collect()
            };
            // 模块 AC 列表段：序号 + 文本 + 达标点；承接产品 AC 段：address 解析
            // 到产品 AC 的序号 + 文本，悬空引用整行不渲染。
            let module_md = if milestone.module_acs.is_empty() {
                "本里程碑暂无模块 AC".to_owned()
            } else {
                milestone
                    .module_acs
                    .iter()
                    .enumerate()
                    .map(|(index, module)| {
                        format!("{}. {} · {}", index + 1, module.text, met_word(module.met))
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            let addressed: Vec<String> = milestone
                .module_acs
                .iter()
                .filter_map(|module| {
                    data.roadmap
                        .product_acs
                        .iter()
                        .position(|ac| ac.id == module.address)
                        .map(|position| {
                            format!(
                                "{}. {}",
                                position + 1,
                                data.roadmap.product_acs[position].text
                            )
                        })
                })
                .collect();
            let addressed_md = if addressed.is_empty() {
                "—".to_owned()
            } else {
                addressed.join("\n\n")
            };
            DetailDialogData {
                headline: None,
                // 状态胶囊紧随标题（0.1）：词表中文 + 词色。
                status: Some((
                    objective_variant(&milestone.status),
                    objective_word(&milestone.status),
                )),
                copy_value: None,
                title: milestone.title.clone().into(),
                badge: None,
                desc: milestone
                    .brief
                    .as_deref()
                    .filter(|brief| !brief.trim().is_empty())
                    .map(SharedString::from),
                kind: stacked,
                rows: vec![
                    DetailRow::text("标识", format!("M{}", ix + 1)),
                    DetailRow::text("模块 AC", format!("{}/{}", met, milestone.module_acs.len())),
                    DetailRow::text("承接产品 AC", joined_or_none(&holders)),
                    DetailRow {
                        label: "挂接 Spec".into(),
                        value: crate::common::dialogs::DetailValue::Pills(spec_pills),
                    },
                ],
                sections: vec![
                    ("模块 AC".into(), module_md.into()),
                    ("承接产品 AC".into(), addressed_md.into()),
                ],
                markdown: None,
                action: Some(nav_action(
                    page,
                    "detail-action-milestone",
                    "进入里程碑",
                    NavTarget::Milestone {
                        roadmap: data.roadmap.slug.clone(),
                        id: milestone.id.clone(),
                    },
                    None,
                )),
            }
        }),
        NodeDialog::Spec(ix) => data.specs.get(ix).map(|spec| {
            let holders: Vec<String> = data
                .milestones
                .iter()
                .filter(|milestone| {
                    milestone
                        .module_acs
                        .iter()
                        .any(|module| module.spec_slugs.iter().any(|known| known == &spec.slug))
                })
                .map(|milestone| milestone.title.clone())
                .collect();
            let met = spec.acs.iter().filter(|ac| ac.met).count();
            let tasks: Vec<&_> = data
                .tasks
                .iter()
                .filter(|task| task.slug == spec.slug)
                .collect();
            let done = tasks
                .iter()
                .filter(|task| task.status == "completed")
                .count();
            // 归属链：roadmap › 里程碑 › spec；独立 Spec 无里程碑段。
            let holder = holders.first().map_or_else(
                || "独立 Spec".to_owned(),
                |milestone| format!("{} › {}", milestone, spec.slug),
            );
            // 目标清单：承接该 spec 的里程碑模块 AC 所 address 的产品 AC 文本
            //（去重保序）；悬空 address 不渲染。
            let mut goals: Vec<String> = Vec::new();
            for milestone in &data.milestones {
                if !milestone
                    .module_acs
                    .iter()
                    .any(|module| module.spec_slugs.iter().any(|known| known == &spec.slug))
                {
                    continue;
                }
                for module in &milestone.module_acs {
                    if let Some(product) = data
                        .roadmap
                        .product_acs
                        .iter()
                        .find(|ac| ac.id == module.address)
                        && !goals.contains(&product.text)
                    {
                        goals.push(product.text.clone());
                    }
                }
            }
            let goals_md = if goals.is_empty() {
                "—".to_owned()
            } else {
                goals
                    .iter()
                    .enumerate()
                    .map(|(index, text)| format!("{}. {text}", index + 1))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            let acs_md = if spec.acs.is_empty() {
                "—".to_owned()
            } else {
                spec.acs
                    .iter()
                    .enumerate()
                    .map(|(index, ac)| format!("{}. {} · {}", index + 1, ac.text, met_word(ac.met)))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            let tasks_md = if tasks.is_empty() {
                "—".to_owned()
            } else {
                let mut grouped: Vec<String> = Vec::new();
                for status in [
                    "pending",
                    "in_progress",
                    "blocked",
                    "suspended",
                    "interrupted",
                    "completed",
                    "skipped",
                    "rejected",
                ] {
                    let group: Vec<String> = tasks
                        .iter()
                        .filter(|task| task.status == status)
                        .map(|task| format!("- {} {}", task.local_id, task.title))
                        .collect();
                    if !group.is_empty() {
                        let label = crate::common::labels::task_status_label(status).label;
                        grouped.push(format!("**{label}**\n\n{}", group.join("\n")));
                    }
                }
                if grouped.is_empty() {
                    "—".to_owned()
                } else {
                    grouped.join("\n\n")
                }
            };
            DetailDialogData {
                headline: None,
                status: None,
                copy_value: None,
                sections: vec![
                    ("目标清单".into(), goals_md.into()),
                    ("AC 列表".into(), acs_md.into()),
                    ("任务组".into(), tasks_md.into()),
                ],
                title: spec.slug.clone().into(),
                badge: Some(spec_word(&spec.status)),
                desc: Some(spec.title.clone().into()),
                kind: stacked,
                rows: vec![
                    DetailRow::text("标题", spec.title.clone()),
                    DetailRow::text("归属链", holder),
                    DetailRow::text(
                        "AC 达标",
                        format!(
                            "{}/{} ({}%)",
                            met,
                            spec.acs.len(),
                            ac_pct(met, spec.acs.len())
                        ),
                    ),
                    DetailRow::text("任务进度", format!("{}/{}", done, tasks.len())),
                    DetailRow {
                        label: "文档".into(),
                        value: crate::common::dialogs::DetailValue::Pills(vec![enter_pill(
                            format!("xr-dlg-spec-docs-{}", spec.slug),
                            "查看文档".to_owned(),
                            page,
                            {
                                let slug = spec.slug.clone();
                                move |page, window, cx| page.open_spec_docs(&slug, window, cx)
                            },
                        )]),
                    },
                ],
                markdown: None,
                action: Some(nav_action(
                    page,
                    "detail-action-spec",
                    "进入 Spec",
                    NavTarget::SpecDetail {
                        slug: spec.slug.clone(),
                        view: SpecView::AcLink,
                    },
                    None,
                )),
            }
        }),
        NodeDialog::SpecAc(si, ai) => data.specs.get(si).and_then(|spec| {
            spec.acs.get(ai).map(|ac| {
                let task_pills = data
                    .tasks
                    .iter()
                    .filter(|task| {
                        task.slug == spec.slug && task.ac_ids.iter().any(|known| known == &ac.id)
                    })
                    .map(|task| {
                        let local_id = task.local_id.clone();
                        let slug = spec.slug.clone();
                        enter_pill(
                            format!("xr-dlg-task-{local_id}"),
                            format!("任务 {local_id}"),
                            page,
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                // 任务详情弹窗属 studio-spec-detail：这里只把
                                // 入口上抛到 Spec 详情（证据视图承载任务详情）。
                                cx.emit(NavEvent {
                                    target: NavTarget::SpecDetail {
                                        slug: slug.clone(),
                                        view: SpecView::Evidence,
                                    },
                                    selection: Some(local_id.clone()),
                                });
                            },
                        )
                    })
                    .collect();
                DetailDialogData {
                    headline: None,
                    status: None,
                    copy_value: None,
                    sections: Vec::new(),
                    title: format!("Spec AC #{} · {}", ai + 1, spec.title).into(),
                    badge: Some(met_word(ac.met).into()),
                    desc: Some(ac.text.clone().into()),
                    kind: stacked,
                    rows: vec![
                        DetailRow::text("所属 Spec", spec.slug.clone()),
                        DetailRow {
                            label: "覆盖任务".into(),
                            value: crate::common::dialogs::DetailValue::Pills(task_pills),
                        },
                        DetailRow::text("提交哈希", "—"),
                        DetailRow::text("质量门", "—"),
                    ],
                    markdown: None,
                    action: Some(nav_action(
                        page,
                        "detail-action-spec",
                        "进入 Spec",
                        NavTarget::SpecDetail {
                            slug: spec.slug.clone(),
                            view: SpecView::AcLink,
                        },
                        None,
                    )),
                }
            })
        }),
    }
}

impl RoadmapXrayPage {
    /// 透视状态读数（走查断言用）。
    #[must_use]
    pub fn xray(&self) -> &XrayState {
        &self.state
    }
    /// Segmented 候选读数（走查断言与点击锚用），slug 序。
    #[must_use]
    pub fn roadmaps(&self) -> Vec<String> {
        self.roadmaps.iter().map(|o| o.slug.clone()).collect()
    }

    /// 读面失败码读数（走查诊断用）。
    #[must_use]
    pub fn failure_code(&self) -> Option<&'static str> {
        self.failure.as_ref().map(|failure| failure.code)
    }

    /// 失败槽按来源写入 / 清除：同一槽由左树与图两个装配任务并发写，
    /// 清失败只由来源方收口，避免另一面成功读覆盖本面失败态。
    fn set_load_failure(&mut self, face: FailureFace, failure: Option<LoadFailure>) {
        match failure {
            Some(load_failure) => {
                self.failure = Some(load_failure);
                self.failure_face = Some(face);
            }
            None => {
                if self.failure_face == Some(face) {
                    self.failure = None;
                    self.failure_face = None;
                }
            }
        }
    }

    /// 路线图清单装配：`project_tree` 一次调用（左树模型归壳层）；未带 seed
    /// slug 时落到首条 Roadmap。
    pub fn reload_tree(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let reader = Arc::clone(&self.reader);
        let project_key = self.project_key.clone();
        cx.spawn(async move |_, cx| {
            let tree = match reader.project_tree(&forge_dispatch::studio_read::ProjectTreeInput {
                project_key: project_key.clone(),
            }) {
                Ok(tree) => tree,
                Err(error) => {
                    let failure = LoadFailure {
                        code: error.code(),
                        detail: error.to_string(),
                    };
                    page.update(cx, |page, cx| {
                        page.set_load_failure(FailureFace::Tree, Some(failure));
                        cx.notify();
                    })
                    .ok();
                    return;
                }
            };
            let roadmaps: Vec<RoadmapOption> = tree
                .roadmaps
                .iter()
                .map(|roadmap| RoadmapOption {
                    slug: roadmap.slug.clone(),
                    title: roadmap.title.clone(),
                })
                .collect();
            page.update(cx, |page, cx| {
                page.roadmaps = roadmaps;
                page.set_load_failure(FailureFace::Tree, None);
                let fallback = page
                    .state
                    .active_roadmap
                    .is_empty()
                    .then(|| page.roadmaps.first().map(|o| o.slug.clone()))
                    .flatten();
                if let Some(slug) = fallback {
                    page.set_active_roadmap(slug, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 透视读面装配：`roadmap_xray` 一次调用（经 xray_data 装配边与亲缘）。
    pub fn reload_graph(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let reader = Arc::clone(&self.reader);
        let slug = self.state.active_roadmap.clone();
        cx.spawn(async move |_, cx| {
            let mut loaded = None;
            let mut failure = None;
            if !slug.is_empty() {
                match xray_data::load_xray_graph(&reader, &slug) {
                    Ok(graph) => loaded = Some(graph),
                    Err(load_failure) => failure = Some(load_failure),
                }
            }
            page.update(cx, |page, cx| {
                page.set_load_failure(FailureFace::Graph, failure);
                page.state.graph = loaded;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Select Confirm → 按选中 slug 切换激活路线图（与左树切换同径）。
    fn on_roadmap_confirmed(
        &mut self,
        _: &Entity<SelectState<SearchableVec<RoadmapOption>>>,
        event: &SelectEvent<SearchableVec<RoadmapOption>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let SelectEvent::Confirm(Some(slug)) = event {
            self.set_active_roadmap(slug.clone(), cx);
        }
    }

    /// 页头 Select 与读面状态同步（渲染期收口）：候选变化才 set_items、
    /// 选中漂移才 set_selected_value——稳定帧零通知，避免渲染自激。
    fn sync_roadmap_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.synced_roadmaps != self.roadmaps {
            let items = SearchableVec::new(self.roadmaps.clone());
            self.synced_roadmaps.clone_from(&self.roadmaps);
            self.roadmap_select.update(cx, |select, cx| {
                select.set_items(items, window, cx);
            });
        }
        let active = self.state.active_roadmap.clone();
        self.roadmap_select.update(cx, |select, cx| {
            if select.selected_value().map(String::as_str) != Some(active.as_str()) {
                select.set_selected_value(&active, window, cx);
            }
        });
    }

    /// 左树 / Select 切换激活路线图：窗口与折叠复位后重装配。
    pub fn set_active_roadmap(&mut self, slug: String, cx: &mut Context<Self>) {
        if self.state.active_roadmap == slug {
            return;
        }
        self.state.active_roadmap = slug;
        self.state.collapsed.clear();
        self.state.expanded.clear();
        self.state.limits = [NODE_BATCH; 4];
        self.state.hover_anchor = None;
        self.reload_graph(cx);
        cx.notify();
    }

    fn toggle_caret(&mut self, anchor: NodeId, cx: &mut Context<Self>) {
        if !self.state.collapsed.remove(&anchor) {
            self.state.collapsed.insert(anchor);
        }
        cx.notify();
    }

    /// 卡内 AC 区折叠开关（共用折叠件状态：收起态尾部开关放量 / 展开态收起）。
    fn toggle_ac_expand(&mut self, anchor: NodeId, cx: &mut Context<Self>) {
        if !self.state.expanded.remove(&anchor) {
            self.state.expanded.insert(anchor);
        }
        cx.notify();
    }

    fn set_hover(&mut self, anchor: Option<NodeId>, cx: &mut Context<Self>) {
        if self.state.hover_anchor != anchor {
            self.state.hover_anchor = anchor;
            cx.notify();
        }
    }

    /// 离场清种子只在当前仍指向该锚时生效：后入场的锚不被前离场清掉。
    fn clear_hover_if(&mut self, was: NodeId, cx: &mut Context<Self>) {
        if self.state.hover_anchor == Some(was) {
            self.state.hover_anchor = None;
            cx.notify();
        }
    }

    fn expand_column(&mut self, column: XrayColumn, cx: &mut Context<Self>) {
        let Some(graph) = self.state.graph.as_ref() else {
            return;
        };
        let next = expanded_limit(self.state.limit_of(column), column_total(graph, column));
        if next != self.state.limit_of(column) {
            self.state.set_limit(column, next);
            cx.notify();
        }
    }

    /// 页头状态 pill → Roadmap 流转弹窗：边表取内核 `ROADMAP_MACHINE`（显示 =
    /// 实际可切换边），确认直落 `transition_roadmap` 写径；成功后重装配图与壳计数。
    fn open_transition_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(graph) = self.state.graph.as_ref() else {
            return;
        };
        let Some(status) = objective_status_of(&graph.data.roadmap.status) else {
            return;
        };
        let slug = graph.data.roadmap.slug.clone();
        let project_key = self.project_key.clone();
        let page = cx.entity().downgrade();
        let edges: Vec<TransitionEdge> = ROADMAP_MACHINE
            .available_transitions(status)
            .into_iter()
            .map(|(to, meta)| TransitionEdge {
                id: SharedString::from(format!("xr-tr-{}", objective_key(to))),
                from_label: status.label().into(),
                from_variant: objective_variant(objective_key(status)),
                to_label: to.label().into(),
                to_variant: objective_variant(objective_key(to)),
                verdict: if meta.note_required {
                    TransitionEdgeVerdict::NoteRequired
                } else {
                    TransitionEdgeVerdict::Switchable
                },
                description: if meta.note_required {
                    "退回须填说明（记入审计台账）。".into()
                } else {
                    "可切换。".into()
                },
                blocked_reason: None,
            })
            .collect();
        let faces = Arc::clone(&self.faces);
        let data = TransitionDialogData {
            title: format!("状态流转 · roadmap {slug}").into(),
            status_variant: objective_variant(objective_key(status)),
            status_label: status.label().into(),
            checks: Vec::new(),
            docs: Vec::new(),
            edges,
            on_confirm: Some(Rc::new(
                move |edge: &TransitionEdge, note: &str, window: &mut Window, cx| {
                    let Some(to) = edge.id.strip_prefix("xr-tr-").and_then(objective_status_of)
                    else {
                        return;
                    };
                    match faces.transition_roadmap_status(&project_key, &slug, to, note) {
                        Ok(()) => {
                            window.push_notification(
                                Notification::success(format!("已流转 {slug} → {}", to.label())),
                                cx,
                            );
                            page.update(cx, |page: &mut RoadmapXrayPage, cx| {
                                cx.emit(ShellStatus::Pending);
                                page.reload_graph(cx);
                            })
                            .ok();
                        }
                        Err(failure) => window.push_notification(
                            Notification::error(format!("状态流转失败：{failure}")),
                            cx,
                        ),
                    }
                    window.close_dialog(cx);
                },
            )),
            on_docs: None,
        };
        let state = TransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            transition_dialog(&state, window, cx)
        });
    }

    /// 节点点击 → 摘要弹窗（ui-usage §3）：装配只读已加载缓存，不二次读盘；
    /// Task 卡点开共用任务详情浮层（common::widgets::task_detail）。
    fn open_node(&mut self, kind: NodeDialog, window: &mut Window, cx: &mut Context<Self>) {
        if let NodeDialog::Task(ix) = kind {
            self.open_task_overlay(ix, cx);
            return;
        }
        let Some(graph) = self.state.graph.as_ref() else {
            return;
        };
        let page = cx.entity().downgrade();
        let Some(data) = node_dialog(kind, &graph.data, &page) else {
            return;
        };
        window.open_dialog(cx, move |_, window, cx| detail_dialog(&data, window, cx));
    }

    /// Spec 摘要弹窗「查看文档」pill → 规格目录文档序列弹窗（spec.md 在前）。
    fn open_spec_docs(&self, slug: &str, window: &mut Window, cx: &mut Context<Self>) {
        let files =
            crate::common::dialogs::spec_dir_doc_files(&decision_doc_root(&self.project_key), slug);
        if files.is_empty() {
            window.push_notification(Notification::info("该规格暂无文档"), cx);
            return;
        }
        let state = crate::common::dialogs::DocSequenceState::new(files, |_, _, _| (), cx);
        window.open_dialog(cx, move |_, window, cx| {
            crate::common::dialogs::doc_sequence_dialog(&state, window, cx)
        });
    }

    /// Task 卡 → 共用任务详情浮层：写 target，装载与开窗在 render 收口。
    fn open_task_overlay(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(graph) = self.state.graph.as_ref() else {
            return;
        };
        let Some(task) = graph.data.tasks.get(ix) else {
            return;
        };
        let target = format!("{}/{}", task.slug, task.local_id);
        if self.task_dialog_target.as_deref() != Some(target.as_str()) {
            self.task_dialog_target = Some(target);
            cx.notify();
        }
    }

    /// 浮层状态 pill → 任务流转弹窗：边表 = 本页写缝（人工面转中断一条边），
    /// 确认经组合根写缝落内核写径；成功后失效浮层缓存并重装配图。
    fn open_task_transition(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.task_dialog.current() else {
            return;
        };
        let status = card.query.task.task_status;
        let task_id = card.query.task.task_id.clone();
        let label = format!("{}#{}", card.query.container_slug, card.query.task.local_id);
        let faces = Arc::clone(&self.faces);
        let project_key = self.project_key.clone();
        let page = cx.entity().downgrade();
        let status_label = crate::common::labels::task_status_label(status.as_str());
        let data = TransitionDialogData {
            title: format!("状态流转 · task {label}").into(),
            status_variant: status_label.variant,
            status_label: SharedString::from(status_label.label),
            checks: Vec::new(),
            docs: Vec::new(),
            edges: task_transition_edges(status),
            on_confirm: Some(Rc::new(move |_, note, window, cx| {
                match faces.interrupt_task(&project_key, &task_id, note) {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(format!("已流转 {label} → 已中断")),
                            cx,
                        );
                        page.update(cx, |page: &mut RoadmapXrayPage, cx| {
                            cx.emit(ShellStatus::Pending);
                            page.task_dialog.invalidate();
                            page.task_dialog_target = None;
                            page.task_dialog_loaded = None;
                            page.reload_graph(cx);
                        })
                        .ok();
                    }
                    Err(failure) => window.push_notification(
                        Notification::error(format!("状态流转失败：{failure}")),
                        cx,
                    ),
                }
                window.close_dialog(cx);
            })),
            on_docs: None,
        };
        let state = TransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            transition_dialog(&state, window, cx)
        });
    }

    /// 里程碑弹窗「挂接 Spec」pill → Spec 摘要（按 slug 反查列内序号）。
    fn open_spec_by_slug(&mut self, slug: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(graph) = self.state.graph.as_ref() else {
            return;
        };
        let Some(ix) = graph.data.specs.iter().position(|spec| spec.slug == slug) else {
            return;
        };
        self.open_node(NodeDialog::Spec(ix), window, cx);
    }

    /// 页头筛选行：roadmap Select 收缩到内容宽度（选项 = 中文标题），右侧不再
    /// 重复下方 Roadmap 卡已有的标题与状态胶囊，行尾只留读面计数。
    fn header(&self, theme: &Theme, _cx: &App) -> AnyElement {
        let counts = self.state.graph.as_ref().map(|graph| {
            let c = &graph.data.counts;
            format!(
                "{} 产品 AC · {} 里程碑 · {} Spec · {} 任务",
                c.product_acs, c.milestones, c.specs, c.tasks
            )
        });
        h_flex()
            .id("xr-filter-row")
            .test_support()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(10.))
            .bg(theme.popover)
            .border_b_1()
            .border_color(theme.border)
            // 中间层收口 Select 的 w_full：内容定宽，不再占满整行。
            .child(div().flex_shrink_0().child(
                Select::new(&self.roadmap_select)
                    .id("xr-roadmap-select")
                    .small()
                    .menu_width(px(320.)),
            ))
            .child(div().flex_1())
            .children(counts.map(|counts| {
                div()
                    .id("xr-counts")
                    .test_support()
                    .flex_shrink_0()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.5))
                    .text_color(theme.muted_foreground)
                    .child(counts)
            }))
            .into_any_element()
    }

    /// AC 行（ui-usage §1 `.xr-ac`）：状态行带达标点（met），任务引用行不带点。
    /// 行悬浮写行锚（引用行落到所属卡）；行遮蔽卡片 hitbox（卡级事件只在
    /// 事件目标是卡片本身时处理），hl 行取四态底色（色值只在 theme.rs）。
    fn ac_row(
        theme: &Theme,
        ctx: &HlFrame,
        page: &WeakEntity<Self>,
        card_anchor: NodeId,
        card_class: NodeClass,
        row: &AcRow,
    ) -> AnyElement {
        let anchor = row.node.unwrap_or(card_anchor);
        let class = row
            .node
            .and_then(|node| ctx.out.node_state.get(&node))
            .copied()
            .unwrap_or(card_class);
        let page_hover = page.clone();
        let card_bounds = Rc::clone(&ctx.anchors);
        let mut el = h_flex()
            .block_mouse_except_scroll()
            .id(named(format!("xr-ac-{card_anchor}-{}", row.id)))
            .test_support()
            .items_center()
            .gap(px(6.))
            .py(px(5.))
            .px(px(10.))
            .when(class == NodeClass::Dim, |row| row.opacity(DIM_ROW_OPACITY))
            .when(node_card_colors(class).is_some(), |row| {
                row.bg(Hsla::from(rgb(hl::HL.1)))
            })
            .on_hover(move |hovering, window, cx| {
                let in_card = pointer_in_card(window, &card_bounds, card_anchor);
                page_hover
                    .update(cx, |page: &mut RoadmapXrayPage, cx| {
                        if *hovering {
                            page.set_hover(Some(anchor), cx);
                        } else if !in_card {
                            page.clear_hover_if(anchor, cx);
                        }
                    })
                    .ok();
            });
        if let Some(kind) = row.open {
            let page_click = page.clone();
            el = el.on_click(move |_, window, cx| {
                cx.stop_propagation();
                page_click
                    .update(cx, |page: &mut RoadmapXrayPage, cx| {
                        page.open_node(kind.into(), window, cx);
                    })
                    .ok();
            });
        }
        if !row.text.is_empty() {
            let full_text = row.text.clone();
            el = el.tooltip(move |window, cx| Tooltip::new(full_text.clone()).build(window, cx));
        }
        if let Some(met) = row.met {
            el = el.child(
                div()
                    .size(px(7.))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(dot_color(if met { DOT_GREEN } else { DOT_AMBER })),
            );
        }
        el.child(
            div()
                .font_family(theme.mono_font_family.clone())
                .test_text(row.id.clone())
                .text_size(px(10.5))
                .text_color(theme.muted_foreground)
                .flex_shrink_0()
                .child(row.id.clone()),
        )
        .when(!row.text.is_empty(), |el| {
            el.child(
                div()
                    .min_w_0()
                    .test_text(row.text.clone())
                    .text_size(px(11.5))
                    .text_color(theme.secondary_foreground)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(row.text.clone()),
            )
        })
        .into_any_element()
    }

    /// 节点卡（ui-usage §1 `.xr-node`）：圆角 8、边 `--bd-2`、头 = caret + 标题 +
    /// slug 等宽 + 状态 pill，下属区 = AC 行（caret 折叠；默认前 5 条共用折叠件）。
    /// 悬浮四态边框 / dim 透明度由 highlight 输出驱动（本页只接
    #[expect(
        clippy::too_many_arguments,
        reason = "四类卡共用的装配：锚点 / 头字段 / AC 行 / 状态 / 折叠一次给全"
    )]
    fn node_card(
        cx: &App,
        theme: &Theme,
        frame: &HlFrame,
        page: &WeakEntity<Self>,
        anchor: NodeId,
        title: &str,
        sub: Option<&str>,
        status: StatusSpec<'_>,
        with_caret: bool,
        collapsed: bool,
        ac_expanded: bool,
        rows: &[AcRow],
        on_open: Option<CardDialog>,
        status_click: Option<&StatusClick>,
    ) -> AnyElement {
        let class = frame
            .out
            .node_state
            .get(&anchor)
            .copied()
            .unwrap_or(NodeClass::Normal);
        let (border, background) = node_card_colors(class)
            .map_or((border_strong(), theme.popover), |(border, background)| {
                (rgb(border).into(), rgb(background).into())
            });
        let page_hover = page.clone();
        let visible_rows = if collapsed {
            &[][..]
        } else if ac_expanded {
            rows
        } else {
            &rows[..rows.len().min(AC_PREVIEW_LIMIT)]
        };
        let row_anchors: Vec<NodeId> = visible_rows.iter().filter_map(|row| row.node).collect();
        let capture = capture_rows(row_anchors, &frame.anchors);
        let mut card = v_flex()
            .on_children_prepainted(capture)
            .id(named(format!("xr-node-{anchor}")))
            .test_support()
            .w_full()
            .flex_shrink_0()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(background)
            .p(px(10.))
            .gap(px(2.))
            .when(class == NodeClass::Dim, |card| {
                card.opacity(DIM_NODE_OPACITY)
            })
            .on_hover(move |hovering, _, cx| {
                page_hover
                    .update(cx, |page: &mut RoadmapXrayPage, cx| {
                        if *hovering {
                            page.set_hover(Some(anchor), cx);
                        } else {
                            page.clear_hover_if(anchor, cx);
                        }
                    })
                    .ok();
            })
            .child(Self::card_head(
                cx,
                theme,
                page,
                anchor,
                title,
                sub,
                status,
                with_caret,
                collapsed,
                status_click,
            ));
        if let Some(kind) = on_open {
            let page_click = page.clone();
            card = card.on_click(move |_, window, cx| {
                page_click
                    .update(cx, |page: &mut RoadmapXrayPage, cx| {
                        page.open_node(kind.into(), window, cx);
                    })
                    .ok();
            });
        }
        if !collapsed {
            let page_toggle = page.clone();
            let toggle_anchor = anchor;
            card = card.children(ac_card_list(
                rows.iter()
                    .map(|row| Self::ac_row(theme, frame, page, anchor, class, row))
                    .collect(),
                ac_expanded,
                &format!("xr-ac-more-{toggle_anchor}"),
                move |_, cx| {
                    page_toggle
                        .update(cx, |page: &mut RoadmapXrayPage, cx| {
                            page.toggle_ac_expand(toggle_anchor, cx);
                        })
                        .ok();
                },
            ));
        }
        card.into_any_element()
    }

    /// 卡头（ui-usage §1 `.xr-node-h`）：caret + 标题 + slug 等宽 + 状态 pill；
    /// `status_click` 为 Some 时胶囊可点（阻断卡点击，Roadmap 卡流转入口）。
    #[expect(
        clippy::too_many_arguments,
        reason = "卡头字段一次给全，与 node_card 同口径"
    )]
    fn card_head(
        cx: &App,
        theme: &Theme,
        page: &WeakEntity<Self>,
        anchor: NodeId,
        title: &str,
        sub: Option<&str>,
        status: StatusSpec<'_>,
        with_caret: bool,
        collapsed: bool,
        status_click: Option<&StatusClick>,
    ) -> AnyElement {
        let page_caret = page.clone();
        let mut head = h_flex().items_center().gap(px(6.)).min_w_0();
        if with_caret {
            head = head.child(
                div()
                    .id(named(format!("xr-caret-{anchor}")))
                    .test_support()
                    .flex()
                    .size(px(18.))
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .rounded(px(4.))
                    .text_color(theme.muted_foreground)
                    .hover(|this| this.bg(theme.list_hover))
                    .child(if collapsed {
                        Icon::new(IconName::ChevronRight).size_3()
                    } else {
                        Icon::new(IconName::ChevronDown).size_3()
                    })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        toggle_caret_at(&page_caret, anchor, cx);
                    }),
            );
        }
        head = head.child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(title.to_owned()),
        );
        if let Some(sub) = sub {
            head = head.child(
                div()
                    .flex_shrink_0()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.))
                    .text_color(theme.muted_foreground)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(sub.to_owned()),
            );
        }
        if let Some((status, render)) = status {
            let pill = pill(cx, (render.variant)(status), (render.label)(status));
            head = head.child(match status_click {
                Some(click) => {
                    let click = Rc::clone(click);
                    div()
                        .id(named(format!("xr-status-click-{anchor}")))
                        .test_support()
                        .flex_shrink_0()
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            click(window, cx);
                        })
                        .child(pill)
                        .into_any_element()
                }
                None => pill.into_any_element(),
            });
        }
        head.into_any_element()
    }

    /// 单列装配：列头（名称 + 计数）+ 可见卡 + 列窗口折叠开关；Spec / Task 列空态。
    #[expect(
        clippy::too_many_lines,
        reason = "四列各自装配与空态 / 列窗口头同处一函数，拆分会散落列语义"
    )]
    fn column(
        &self,
        cx: &App,
        theme: &Theme,
        page: &WeakEntity<Self>,
        column: XrayColumn,
        frame: &HlFrame,
    ) -> AnyElement {
        let code = usize::try_from(column.code()).unwrap_or(0);
        let Some(graph) = self.state.graph.as_ref() else {
            return v_flex().into_any_element();
        };
        let total = column_total(graph, column);
        let (visible, hidden) = node_window(total, self.state.limit_of(column));
        let collapsed = |anchor: NodeId| self.state.collapsed.contains(&anchor);
        let ac_expanded = |anchor: NodeId| self.state.expanded.contains(&anchor);
        // Roadmap 卡状态胶囊 → 流转弹窗（筛选行不再重复状态胶囊，入口收进卡内）。
        let status_click: Option<StatusClick> = match column {
            XrayColumn::Roadmap => {
                let page_status = page.clone();
                Some(Rc::new(move |window: &mut Window, cx: &mut App| {
                    page_status
                        .update(cx, |page: &mut RoadmapXrayPage, cx| {
                            page.open_transition_dialog(window, cx);
                        })
                        .ok();
                }))
            }
            _ => None,
        };
        let mut card_anchors: Vec<NodeId> = Vec::new();
        let cards: Vec<AnyElement> = match column {
            XrayColumn::Roadmap => {
                let faces = product_ac_rows(&graph.data.roadmap);
                let rows: Vec<AcRow> = graph
                    .data
                    .roadmap
                    .product_acs
                    .iter()
                    .enumerate()
                    .map(|(ix, ac)| {
                        let face = &faces[ix];
                        AcRow {
                            id: face.ordinal.to_string(),
                            text: face.text.clone(),
                            met: Some(ac.met),
                            node: Some(product_ac_row(ix)),
                            open: Some(RowDialog::Product(ix)),
                        }
                    })
                    .collect();
                card_anchors.push(roadmap_card());
                vec![Self::node_card(
                    cx,
                    theme,
                    frame,
                    page,
                    roadmap_card(),
                    &graph.data.roadmap.title,
                    Some(&graph.data.roadmap.slug),
                    Some((&graph.data.roadmap.status, OBJECTIVE_RENDER)),
                    true,
                    collapsed(roadmap_card()),
                    ac_expanded(roadmap_card()),
                    &rows,
                    Some(CardDialog::Roadmap),
                    status_click.as_ref(),
                )]
            }
            XrayColumn::Milestone => graph.data.milestones[..visible]
                .iter()
                .enumerate()
                .map(|(ix, milestone)| {
                    let faces = milestone_ac_rows(milestone);
                    let rows: Vec<AcRow> = milestone
                        .module_acs
                        .iter()
                        .zip(&faces)
                        .enumerate()
                        .map(|(ac_ix, (ac, face))| AcRow {
                            id: face.ordinal.to_string(),
                            text: face.text.clone(),
                            met: Some(ac.met),
                            node: Some(module_ac_row(ix, ac_ix)),
                            open: Some(RowDialog::Module(ix, ac_ix)),
                        })
                        .collect();
                    let sub = format!("M{}", ix + 1);
                    let anchor = milestone_card(ix);
                    card_anchors.push(anchor);
                    Self::node_card(
                        cx,
                        theme,
                        frame,
                        page,
                        anchor,
                        &milestone.title,
                        Some(&sub),
                        Some((&milestone.status, OBJECTIVE_RENDER)),
                        true,
                        collapsed(anchor),
                        ac_expanded(anchor),
                        &rows,
                        Some(CardDialog::Milestone(ix)),
                        None,
                    )
                })
                .collect(),
            XrayColumn::Spec => graph.data.specs[..visible]
                .iter()
                .enumerate()
                .map(|(ix, spec)| {
                    let anchor = spec_card(ix);
                    card_anchors.push(anchor);
                    let faces = spec_ac_rows(spec);
                    let rows: Vec<AcRow> = spec
                        .acs
                        .iter()
                        .zip(&faces)
                        .enumerate()
                        .map(|(ac_ix, (ac, face))| AcRow {
                            id: face.ordinal.to_string(),
                            text: face.text.clone(),
                            met: Some(ac.met),
                            node: Some(spec_ac_row(ix, ac_ix)),
                            open: Some(RowDialog::Spec(ix, ac_ix)),
                        })
                        .collect();
                    Self::node_card(
                        cx,
                        theme,
                        frame,
                        page,
                        anchor,
                        &spec.title,
                        Some(&spec.slug),
                        Some((&spec.status, SPEC_RENDER)),
                        true,
                        collapsed(anchor),
                        ac_expanded(anchor),
                        &rows,
                        Some(CardDialog::Spec(ix)),
                        None,
                    )
                })
                .collect(),
            XrayColumn::Task => graph.data.tasks[..visible]
                .iter()
                .enumerate()
                .map(|(ix, task)| {
                    let anchor = task_card(ix);
                    card_anchors.push(anchor);
                    // 对齐 AC 行（§3）：ac_ids 经 ac_index_of 解析为序号 + 文本；
                    // 悬空引用（解析失败）整行不渲染，不落 uuid 兜底。
                    let rows: Vec<AcRow> = graph
                        .data
                        .specs
                        .iter()
                        .find(|spec| spec.slug == task.slug)
                        .map_or_else(Vec::new, |spec| task_ac_rows(spec, task))
                        .into_iter()
                        .filter_map(|face| {
                            face.ordinal.zip(face.text).map(|(ordinal, text)| AcRow {
                                id: ordinal.to_string(),
                                text,
                                met: None,
                                node: None,
                                open: None,
                            })
                        })
                        .collect();
                    Self::node_card(
                        cx,
                        theme,
                        frame,
                        page,
                        anchor,
                        &task.title,
                        Some(&format!("{}#{}", task.slug, task.local_id)),
                        Some((&task.status, TASK_RENDER)),
                        false,
                        false,
                        ac_expanded(anchor),
                        &rows,
                        Some(CardDialog::Task(ix)),
                        None,
                    )
                })
                .collect(),
        };
        let capture = capture_cards(card_anchors, &frame.anchors);

        let body: Vec<AnyElement> = match column {
            XrayColumn::Spec if total == 0 => {
                vec![Self::column_empty(theme, code, "暂无挂接 Spec")]
            }
            XrayColumn::Task if total == 0 => vec![Self::column_empty(theme, code, "暂无任务")],
            _ => cards,
        };
        // 列窗口折叠（WireCanvas 同款先例）：计数与折叠开关置于列头避免被推出可点区。
        let more = hidden.map(|count| {
            let page_more = page.clone();
            let toggle_id = format!("xr-more-{code}");
            expand_toggle(
                &ExpandToggleFace {
                    id: &toggle_id,
                    hidden: count,
                    unit: "个",
                },
                false,
                move |_, cx| {
                    page_more
                        .update(cx, |page: &mut RoadmapXrayPage, cx| {
                            page.expand_column(column, cx);
                        })
                        .ok();
                },
            )
        });

        v_flex()
            .on_children_prepainted(capture)
            .min_w(px(190.))
            .flex_1()
            .min_w_0()
            .gap(px(8.))
            .child(
                h_flex()
                    .id(named(format!("xr-col-head-{code}")))
                    .test_support()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.muted_foreground)
                            .child(COLUMN_LABELS[code]),
                    )
                    .child(
                        h_flex().items_center().gap(px(6.)).children(more).child(
                            div()
                                .id(named(format!("xr-col-count-{code}")))
                                .test_support()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(11.))
                                .text_color(theme.muted_foreground)
                                .test_text(format!("{total}"))
                                .child(format!("{total}")),
                        ),
                    ),
            )
            .children(body)
            .into_any_element()
    }

    fn column_empty(theme: &Theme, code: usize, text: &str) -> AnyElement {
        div()
            .id(named(format!("xr-empty-{code}")))
            .test_support()
            .w_full()
            .py(px(14.))
            .text_size(px(12.))
            .text_color(theme.muted_foreground)
            .child(text.to_owned())
            .into_any_element()
    }

    /// 兜底文案容器（读失败 / 装配中），走查断言锚 `xr-load-state`。
    fn load_state(theme: &Theme, text: &'static str) -> AnyElement {
        h_flex()
            .child(
                div()
                    .id(named("xr-load-state".to_owned()))
                    .test_support()
                    .py(px(14.))
                    .text_size(px(12.))
                    .text_color(theme.muted_foreground)
                    .child(text),
            )
            .into_any_element()
    }

    /// 画布区（ui-usage §1 `.xr-canvas`）：连线层（绝对定位、画在网格下层）+
    /// 四列网格；离开画布区清悬浮种子由卡 / 行离场各自收口。
    fn graph_board(
        &self,
        app: &App,
        theme: &Theme,
        page: &WeakEntity<Self>,
        graph: &XrayGraph,
        frame: &HlFrame,
    ) -> AnyElement {
        let classes = edge_classes(&graph.edges, &frame.out);
        div()
            .id(named("xr-board".to_owned()))
            .relative()
            .w_full()
            .child(wire_layer(&graph.edges, &classes, &frame.anchors))
            .child(
                h_flex()
                    .items_start()
                    .gap(px(28.))
                    .child(self.column(app, theme, page, XrayColumn::Roadmap, frame))
                    .child(self.column(app, theme, page, XrayColumn::Milestone, frame))
                    .child(self.column(app, theme, page, XrayColumn::Spec, frame))
                    .child(self.column(app, theme, page, XrayColumn::Task, frame)),
            )
            .into_any_element()
    }

    fn canvas(
        &self,
        page: &WeakEntity<Self>,
        theme: &Theme,
        frame: &HlFrame,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let app: &App = cx;
        let header = self.header(theme, cx);
        // 三态互斥（里程碑页同款）：读失败 ≠ 装配中 ≠ 已加载；读失败优先于图，
        // 即使图面代理读成功，画布也不呈现半装载数据。
        let grid = if self.failure.is_some() {
            Self::load_state(theme, "读取失败，请重试")
        } else {
            match self.state.graph.as_ref() {
                Some(graph) => self.graph_board(app, theme, page, graph, frame),
                None => Self::load_state(theme, "装配中…"),
            }
        };
        let page_retry = page.clone();
        let retry = self.failure.is_some().then(|| {
            Button::new("xr-retry")
                .xsmall()
                .outline()
                .label("重试")
                .on_click(move |_, _, cx| {
                    page_retry
                        .update(cx, |page: &mut RoadmapXrayPage, cx| {
                            // 只重拉失败来源的读面：另一面数据未失败，不重装也不清。
                            let face = page.failure_face;
                            page.failure = None;
                            page.failure_face = None;
                            match face {
                                Some(FailureFace::Tree) => page.reload_tree(cx),
                                _ => page.reload_graph(cx),
                            }
                        })
                        .ok();
                })
        });
        // 页头入滚动内容（概览画布同款：主列即滚动容器，页头随内容滚动）。
        v_flex()
            .id("xray-canvas")
            .test_support()
            .self_stretch()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll() // ast-grep-ignore: forge-ui-no-overflow-scroll-y
            .track_scroll(&self.canvas_scroll)
            .vertical_scrollbar(&self.canvas_scroll)
            .bg(theme.background)
            .child(header)
            .child(
                v_flex()
                    .flex_shrink_0()
                    .m(px(16.))
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .p(px(14.))
                    .gap(px(10.))
                    .child(grid)
                    .children(retry),
            )
            // 画布下方「修订记录」卡（ui-usage §1，与里程碑页共用 shell-common 卡）。
            .child(
                history_card(
                    app,
                    &self
                        .state
                        .graph
                        .as_ref()
                        .map_or_else(Vec::new, |graph| history_entries(&graph.data.history)),
                ),
            )
            .into_any_element()
    }
    /// 每帧高亮上下文：悬浮种子 → shell-common `highlight` 纯函数（本页只接
    /// state 与重绘，不做高亮推导）。
    fn hl_frame(&self) -> HlFrame {
        match self.state.graph.as_ref() {
            Some(graph) => HlFrame {
                out: highlight(&graph.edges, self.state.hover_anchor, &graph.kinship),
                anchors: Rc::default(),
            },
            None => HlFrame {
                out: HighlightOut::default(),
                anchors: Rc::default(),
            },
        }
    }
}

/// 共用任务详情浮层装配：spec_detail 与路线图页同一张浮层，
/// 跳缝由本页注入——状态 pill → 任务流转弹窗；依赖 / 修复来源 pill → 换 target。
fn open_task_dialog(page: &WeakEntity<RoadmapXrayPage>, window: &mut Window, cx: &mut App) {
    let page = page.clone();
    window.open_dialog(cx, move |_, _, cx| {
        let close_page = page.clone();
        task_dialog_of_page(&page, cx).on_close(move |_, _, cx| {
            close_page
                .update(cx, |page: &mut RoadmapXrayPage, _| {
                    page.task_dialog_target = None;
                    page.task_dialog_loaded = None;
                })
                .ok();
        })
    });
}

fn task_dialog_of_page(page: &WeakEntity<RoadmapXrayPage>, cx: &mut App) -> Dialog {
    let Some(entity) = page.upgrade() else {
        return Dialog::new(cx);
    };
    let Some(card) = entity.read(cx).task_dialog.current_shared() else {
        return Dialog::new(cx);
    };
    let links = task_dialog_links(&entity);
    task_dialog(&card, &links, cx)
}

fn task_dialog_links(entity: &Entity<RoadmapXrayPage>) -> TaskDialogLinks {
    let status_page = entity.downgrade();
    let dep_page = entity.downgrade();
    TaskDialogLinks {
        on_status_pill: Rc::new(move |window: &mut Window, cx: &mut App| {
            let _ = status_page.update(cx, |page: &mut RoadmapXrayPage, cx| {
                page.open_task_transition(window, cx);
            });
        }),
        on_dep_pill: Rc::new(
            move |slug: &str, local_id: &str, _: &mut Window, cx: &mut App| {
                let _ = dep_page.update(cx, |page: &mut RoadmapXrayPage, cx| {
                    let target = format!("{slug}/{local_id}");
                    if page.task_dialog_target.as_deref() != Some(target.as_str()) {
                        page.task_dialog_target = Some(target);
                        cx.notify();
                    }
                });
            },
        ),
    }
}

impl Render for RoadmapXrayPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_roadmap_select(window, cx);
        if !window.has_active_dialog(cx) && self.task_dialog_loaded.is_some() {
            self.task_dialog_target = None;
            self.task_dialog_loaded = None;
        }
        // 任务详情浮层（Goal 4 共用件）：target 装载（同任务缓存不重拉）→
        // 无在开弹窗时开窗；内容闭包随页面 state 重读换绑（不发 NavTarget）。
        if let Some(target) = self.task_dialog_target.clone()
            && self.task_dialog_loaded.as_deref() != Some(target.as_str())
        {
            self.task_dialog_loaded = Some(target.clone());
            let loaded = target.split_once('/').is_some_and(|(slug, local_id)| {
                self.task_dialog
                    .load(&self.reader, slug, local_id, stderr_diag_sink())
                    .is_some()
            });
            if loaded && !window.has_active_dialog(cx) {
                open_task_dialog(&cx.entity().downgrade(), window, cx);
            }
        }
        let theme = cx.theme().clone();
        let page = cx.entity().downgrade();
        let frame = self.hl_frame();
        let canvas = self.canvas(&page, &theme, &frame, cx);
        let rail_element = self.rail.clone().and_then(|rail| rail.upgrade());
        h_flex()
            .id("xray-root")
            .test_support()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .when_some(rail_element, gpui_kit::ParentElement::child)
            .child(canvas)
    }
}

impl EventEmitter<NavEvent> for RoadmapXrayPage {}
impl EventEmitter<crate::pages::ScopeEvent> for RoadmapXrayPage {}

impl EventEmitter<ShellStatus> for RoadmapXrayPage {}

pub fn build(
    window: &mut Window,
    cx: &mut Context<Studio>,
    seed: &PageSeed,
) -> Entity<RoadmapXrayPage> {
    let project_key = seed.project_key.clone().unwrap_or_default();
    let reader = Arc::clone(&cx.global::<StudioReaderHandle>().0);
    let faces = decision_faces(cx);
    let initial_slug = match seed.nav.as_ref() {
        Some(NavTarget::Roadmap { slug }) => slug.clone(),
        Some(NavTarget::Milestone { roadmap, .. }) => roadmap.clone(),
        _ => String::new(),
    };
    cx.new(|cx| {
        let rail = seed.rail.clone();
        let roadmap_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::<RoadmapOption>::new(Vec::new()),
                None,
                window,
                cx,
            )
        });
        cx.subscribe_in(
            &roadmap_select,
            window,
            RoadmapXrayPage::on_roadmap_confirmed,
        )
        .detach();
        let mut page = RoadmapXrayPage {
            rail,
            reader,
            faces,
            project_key,
            roadmaps: Vec::new(),
            roadmap_select,
            synced_roadmaps: Vec::new(),
            state: XrayState {
                active_roadmap: initial_slug,
                limits: [NODE_BATCH; 4],
                ..XrayState::default()
            },
            failure: None,
            failure_face: None,
            canvas_scroll: ScrollHandle::default(),
            task_dialog: TaskDialogState::default(),
            task_dialog_target: None,
            task_dialog_loaded: None,
        };
        page.reload_tree(cx);
        if !page.state.active_roadmap.is_empty() {
            page.reload_graph(cx);
        }
        page
    })
}
