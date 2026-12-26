//! Bug 台账页（ui-usage §1）：两栏 224 / 1fr 骨架 + 三张分布图行 + 全表卡头、筛选条与
//! DataTable 表体。左栏挂壳级 TreeRail（wire.rs 正本）；图表点击接同一份筛选 state
//! （ledger_filter 描述符），任何筛选变化回第 1 页；行点击置 dialog target（详情弹窗
//! 由后续卡承接）。

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use forge_dispatch::studio_read::{BugStats, BugStatsInput, GetBugResponse, ListBugsInput};
use forge_project::BugRow;
use gpui_kit::Div;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableEvent, TableState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, ParentElement as _, Pixels,
    Render, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, WeakEntity, Window, canvas, div, px, rgb,
};

use crate::Studio;
use crate::common::bug_read::{BugDetailCache, new_detail_cache, open_bug};
use crate::common::charts::{DonutChart, DonutSlice, TypeRow, TypeRowChart};
use crate::common::dialogs::{
    CommitDetailDialogState, CommitDialogHost, DetailLinkAction, bug_dialog_data, detail_dialog,
    status_pill,
};
use crate::common::labels::{short_id, time_label};
use crate::common::pager::{DEFAULT_PAGE_SIZE, PagerState, pager_bar_with};
use crate::common::widgets::{self as widgets, next_step_button};
use crate::common::widgets::{PillVariant, empty_state, head_count, pill, search_input, segmented};
use crate::common::wire::TreeRailState;
use crate::pages::NavEvent;
use crate::pages::project::ledger_data::LedgerSnapshot;
use crate::pages::project::ledger_filter::{
    LedgerFilter, recurrence_segments, status_segments, type_bar_chart,
};
use crate::pages::project::overview_data::LoadFailure;
use crate::pages::{NavTarget, PageSeed, SpecView};
use crate::shell_counts::ShellStatus;
use crate::studio_read::stderr_diag_sink;
use crate::studio_read::{
    ReadDiagSink, SharedReader, StudioReaderHandle, report_degraded, source_task_label,
};
use crate::theme::{DOT_AMBER, DOT_GREEN, DOT_NEUTRAL, DOT_RED, dot_color, soft_amber};
use gpui_kit::base::TestTextExt as _;

/// 状态环形图四段：固定顺序 待修复 / 已修复 / 无法复现 / 已关闭（ui-usage §1.1）。
const STATUS_LABELS: [&str; 4] = ["待修复", "已修复", "无法复现", "已关闭"];
const STATUS_COLORS: [u32; 4] = [DOT_RED, DOT_GREEN, DOT_AMBER, DOT_NEUTRAL];

/// 复发链环形图两段：复发（琥珀）/ 首次登记（绿）。
const RECURRENCE_LABELS: [&str; 2] = ["复发", "首次登记"];
const RECURRENCE_COLORS: [u32; 2] = [DOT_AMBER, DOT_GREEN];

/// 筛选条状态分段（ui-usage §1.2）：全部 + 内核四状态，序与 `STATUS_KEYS` 对齐。
const STATUS_SEG_LABELS: [&str; 5] = ["全部", "待修复", "已修复", "无法复现", "已关闭"];
const STATUS_KEYS: [&str; 4] = ["open", "fixed", "unresolved", "closed"];

const FILTER_BAR_BACKGROUND: u32 = 0xfa_fb_fc;
/// 台账内容区左右/下缘的常规间距（ui-usage §4.3）。
pub const CARD_GAP: f32 = 24.;
/// 顶部间距：统计卡贴内容区顶（差 ≤ 常规内边距 12）。
pub const CARD_GAP_TOP: f32 = 12.;
const TYPE_COMBOBOX_WIDTH: f32 = 180.;
const SEARCH_INPUT_WIDTH: f32 = 220.;
const PAGE_SIZE_SELECT_WIDTH: f32 = 110.;

/// 页大小选项与默认（ui-usage §9.1）：Bug 列表每页默认 30，分页条上可调。
const PAGE_SIZE_DEFAULT: u64 = 30;
const PAGE_SIZE_OPTIONS: [u64; 3] = [10, 30, 50];
const PAGE_SIZE_LABELS: [&str; 3] = ["每页 10", "每页 30", "每页 50"];

/// 错误类型多选项：值 = 类型名，行与触发器文案带计数 `name (n)`。
#[derive(Clone, Debug, PartialEq, Eq)]
struct ErrorTypeItem {
    name: String,
    count: u64,
}

impl SearchableListItem for ErrorTypeItem {
    type Value = String;

    fn title(&self) -> SharedString {
        SharedString::from(format!("{} ({})", self.name, self.count))
    }

    fn value(&self) -> &String {
        &self.name
    }
}

type ErrorTypeCombobox = ComboboxState<SearchableVec<ErrorTypeItem>>;

/// 页大小下拉项：值 = 页大小。
#[derive(Clone, Debug, PartialEq, Eq)]
struct PageSizeItem {
    label: &'static str,
    size: u64,
}

impl SearchableListItem for PageSizeItem {
    type Value = u64;

    fn title(&self) -> SharedString {
        SharedString::from(self.label)
    }

    fn value(&self) -> &u64 {
        &self.size
    }
}

fn page_size_items() -> Vec<PageSizeItem> {
    PAGE_SIZE_OPTIONS
        .iter()
        .zip(PAGE_SIZE_LABELS)
        .map(|(&size, label)| PageSizeItem { label, size })
        .collect()
}

type PageSizeSelect = SelectState<SearchableVec<PageSizeItem>>;

fn error_type_items(stats: &BugStats) -> Vec<ErrorTypeItem> {
    stats
        .by_error_type
        .iter()
        .map(|row| ErrorTypeItem {
            name: row.error_type.clone(),
            count: row.total,
        })
        .collect()
}

/// 全表（ui-usage §1.2）：DataTable.small() 行高 30（gpui-kit sizing 正本），
/// 最大高 460 表头固定；空态占位高给「无匹配 Bug」一个可视面。
pub const TABLE_ROW_HEIGHT: f32 = 30.;
const TABLE_EMPTY_MIN_H: f32 = 160.;
const TABLE_MAX_H: f32 = 460.;
const TABLE_EMPTY_STATE_H: f32 = 240.;

/// 表体数据：行集 = 当前筛选 + 页窗口的内核回执，页内不重排（排序交内核 sort=active）。
#[derive(Debug)]
struct BugTableDelegate {
    rows: Vec<BugRow>,
    /// 表体容器上一帧实测宽（width_recorder 写入），0 = 未测回落 1200。
    slot: Rc<Cell<f32>>,
}

const TRIGGER_COL_MIN_W: f32 = 120.;
const TIME_COL_W: f32 = 160.;
const RECURRENCE_COL_W: f32 = 96.;

impl BugTableDelegate {
    fn layout_width(&self) -> f32 {
        let measured = self.slot.get();
        if measured > 0.0 { measured } else { 1200.0 }
    }

    /// 列宽分配：表体宽按实测容器宽扣留纵向滚动条余量后铺满；摘要 = 22% 夹 [220, 420]
    /// 优先保宽，状态/类型/复发/时间固定，触发/修复均分剩余。
    fn column_widths(&self) -> [f32; 7] {
        const SCROLLBAR_ALLOWANCE: f32 = 16.0;
        let total = (self.layout_width() - SCROLLBAR_ALLOWANCE).max(720.0);
        let summary = (total * 0.22).clamp(220.0, 420.0);
        let fixed_rest = 84.0 + 132.0 + RECURRENCE_COL_W + TIME_COL_W;
        let share = ((total - summary - fixed_rest) / 2.0).max(TRIGGER_COL_MIN_W);
        [
            summary,
            84.0,
            132.0,
            share,
            share,
            RECURRENCE_COL_W,
            TIME_COL_W,
        ]
    }
}

#[expect(
    clippy::indexing_slicing,
    reason = "row_ix / col_ix 由 TableState 以 rows_count / columns_count 约束"
)]
impl TableDelegate for BugTableDelegate {
    fn columns_count(&self, _: &App) -> usize {
        7
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let widths = self.column_widths();
        match col_ix {
            0 => Column::new("summary", "摘要")
                .width(px(widths[0]))
                .resizable(true)
                .min_width(px(220.)),
            1 => Column::new("status", "状态").width(px(widths[1])),
            2 => Column::new("error-type", "错误类型").width(px(widths[2])),
            3 => Column::new("trigger", "触发方式").width(px(widths[3])),
            4 => Column::new("fix", "修复方式").width(px(widths[4])),
            5 => Column::new("recurrence", "复发").width(px(widths[5])),
            _ => Column::new("created-at", "登记时间").width(px(widths[6])),
        }
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        div()
            .id(SharedString::from(format!("ledger-bug-row-{row_ix}")))
            .cursor_pointer()
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        h_flex()
            .id("ledger-table-no-match")
            .test_support()
            .size_full()
            .justify_center()
            .py(px(22.))
            .text_size(px(12.))
            .text_color(cx.theme().muted_foreground)
            .child("无匹配 Bug")
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let row = self.rows[row_ix].clone();
        match col_ix {
            0 => {
                let tooltip = row.summary.clone();
                div()
                    .id(SharedString::from(format!("ledger-bug-cell-{row_ix}-0")))
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12.))
                    .text_ellipsis()
                    .test_text(SharedString::from(tooltip.clone()))
                    .tooltip(move |window, cx| {
                        Tooltip::new(SharedString::from(tooltip.clone())).build(window, cx)
                    })
                    .child(row.summary)
                    .into_any_element()
            }
            1 => {
                let (label, variant) = status_pill(row.bug_status);
                h_flex()
                    .min_w_0()
                    .child(pill(cx, variant, label))
                    .into_any_element()
            }
            2 => h_flex()
                .min_w_0()
                .child(match row.error_type {
                    Some(error_type) => {
                        let tooltip = error_type.clone();
                        div()
                            .id(SharedString::from(format!("ledger-bug-cell-{row_ix}-2")))
                            .min_w_0()
                            .text_ellipsis()
                            .tooltip(move |window, cx| {
                                Tooltip::new(SharedString::from(tooltip.clone())).build(window, cx)
                            })
                            .child(pill(cx, PillVariant::Default, error_type))
                            .into_any_element()
                    }
                    None => muted_dash(theme.muted_foreground),
                })
                .into_any_element(),
            3 => cell_or_dash(
                format!("ledger-bug-cell-{row_ix}-3"),
                trimmed_field(row.trigger_desc.lines().next()),
                &theme,
            ),
            4 => cell_or_dash(
                format!("ledger-bug-cell-{row_ix}-4"),
                trimmed_field(row.fix_approach.as_deref()),
                &theme,
            ),
            5 => h_flex()
                .min_w_0()
                .child(match row.recurrence_of {
                    Some(predecessor) => {
                        let tooltip = predecessor.clone();
                        div()
                            .id(SharedString::from(format!("ledger-bug-cell-{row_ix}-5")))
                            .font_family(theme.mono_font_family.clone())
                            .text_size(px(11.))
                            .text_color(soft_amber().text)
                            .text_ellipsis()
                            .tooltip(move |window, cx| {
                                Tooltip::new(SharedString::from(tooltip.clone())).build(window, cx)
                            })
                            .child(SharedString::from(format!("↩ {}", short_id(&predecessor))))
                            .into_any_element()
                    }
                    None => muted_dash(theme.muted_foreground),
                })
                .into_any_element(),
            _ => {
                let tooltip = row.created_at.clone();
                let displayed = time_label(&row.created_at);
                div()
                    .id(SharedString::from(format!("ledger-bug-cell-{row_ix}-6")))
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.5))
                    .text_color(theme.muted_foreground)
                    .text_ellipsis()
                    .test_text(SharedString::from(displayed.clone()))
                    .tooltip(move |window, cx| {
                        Tooltip::new(SharedString::from(tooltip.clone())).build(window, cx)
                    })
                    .child(displayed)
                    .into_any_element()
            }
        }
    }
}

/// 触发方式取 trigger_desc 首行（ui-shape §6.1 口径：怎么复现的一句话）；空串按未填。
fn trimmed_field(line: Option<&str>) -> Option<String> {
    line.map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
}

/// 截断单元格（触发/修复列）：单行省略，悬停 tooltip 全文；未填渲染「—」。
fn cell_or_dash(
    key: String,
    text: Option<String>,
    theme: &gpui_kit::component::theme::Theme,
) -> AnyElement {
    let Some(text) = text else {
        return muted_dash(theme.muted_foreground);
    };
    let tooltip = text.clone();
    div()
        .id(SharedString::from(key))
        .min_w_0()
        .text_size(px(12.))
        .text_color(theme.foreground)
        .text_ellipsis()
        .test_text(SharedString::from(tooltip.clone()))
        .tooltip(move |window, cx| {
            Tooltip::new(SharedString::from(tooltip.clone())).build(window, cx)
        })
        .child(text)
        .into_any_element()
}

fn muted_dash(color: gpui_kit::Hsla) -> AnyElement {
    div()
        .text_size(px(12.))
        .text_color(color)
        .child("—")
        .into_any_element()
}

/// 台账读面装配 + 失败降级诊断：stats / list 逐面 `report_degraded`
/// （face=bug_stats / bug_list，typed 码），失败上抛渲染错误条、Err 不再静默吞。
pub fn load_ledger_snapshot(
    reader: &SharedReader,
    stats_input: &BugStatsInput,
    list_input: &ListBugsInput,
    project_key: &str,
    sink: &ReadDiagSink,
) -> Result<LedgerSnapshot, LoadFailure> {
    let mut failure: Option<LoadFailure> = None;
    let stats = match reader.bug_stats(stats_input) {
        Ok(stats) => Some(stats),
        Err(error) => {
            report_degraded(
                sink,
                "bug_stats",
                project_key,
                error.code(),
                &error.to_string(),
            );
            failure = failure.or_else(|| {
                Some(LoadFailure {
                    code: error.code(),
                    detail: error.to_string(),
                })
            });
            None
        }
    };
    let rows = match reader.bug_list(list_input) {
        Ok(rows) => Some(rows),
        Err(error) => {
            report_degraded(
                sink,
                "bug_list",
                project_key,
                error.code(),
                &error.to_string(),
            );
            failure = failure.or_else(|| {
                Some(LoadFailure {
                    code: error.code(),
                    detail: error.to_string(),
                })
            });
            None
        }
    };
    match (stats, rows, failure) {
        (Some(stats), Some(rows), _) => Ok(LedgerSnapshot { stats, rows }),
        (_, _, Some(failure)) => Err(failure),
        (None, _, _) => Err(LoadFailure {
            code: "ERR_STUDIO_READ_INTERNAL",
            detail: "bug_stats 装配失败".to_owned(),
        }),
        (_, None, _) => Err(LoadFailure {
            code: "ERR_STUDIO_READ_INTERNAL",
            detail: "bug_list 装配失败".to_owned(),
        }),
    }
}

/// Bug 详情读缝（bug_read 缓存）+ 失败降级诊断：详情弹窗与前序 pill 共用，
/// 失败输出 face=bug_detail 诊断并返回 None，调用方按不开弹窗收敛。
pub fn open_bug_diagnosed(
    cache: &mut BugDetailCache,
    reader: &SharedReader,
    bug_id: &str,
    project_key: &str,
    sink: &ReadDiagSink,
) -> Option<Arc<GetBugResponse>> {
    match open_bug(cache, reader, bug_id) {
        Ok(detail) => Some(detail),
        Err(error) => {
            report_degraded(
                sink,
                "bug_detail",
                project_key,
                error.code(),
                &error.to_string(),
            );
            None
        }
    }
}

/// Bug 详情弹窗（ui-usage §1.3）：复用 detail_dialog Wide 800 无 footer，
/// 数据经 ledger_data 的 get_bug 装配；前序 pill 点击同弹窗换 target（缓存命中不重拉）。
fn bug_dialog(page: &WeakEntity<LedgerPage>, window: &mut Window, cx: &mut App) -> Dialog {
    let Some(entity) = page.upgrade() else {
        return Dialog::new(cx);
    };
    let Some(detail) = entity.read(cx).detail.clone() else {
        return Dialog::new(cx);
    };
    let project_key = entity.read(cx).project_key.clone();
    let task_label = source_task_label(&project_key, detail.card.row.source_task_id.as_deref());
    let (task_link, predecessor_link) = ledger_dialog_links(&detail.card.row, page);
    let data = bug_dialog_data(
        &detail.card.row,
        task_label,
        task_link,
        predecessor_link,
        Some(commit_open_link(page)),
    );
    detail_dialog(&data, window, cx)
}

/// 「提交哈希」pill 跳缝：上抛打开提交详情请求并开提交详情弹窗。
fn commit_open_link(page: &WeakEntity<LedgerPage>) -> DetailLinkAction {
    let page = page.clone();
    Rc::new(move |window: &mut Window, cx: &mut App| {
        let _ = page.update(cx, |page, cx| {
            let hash = page
                .detail
                .as_ref()
                .and_then(|detail| detail.card.row.commit_hash.clone());
            if let Some(hash) = hash {
                page.request_commit_detail(&hash, window, cx);
            }
        });
    }) as DetailLinkAction
}

/// 台账页两条弹窗内跳缝：首发任务 → 任务详情（Spec 详情 AC 视图）、
/// 前序 Bug → 同弹窗换 target（缓存命中不重拉）。
fn ledger_dialog_links(
    row: &BugRow,
    page: &WeakEntity<LedgerPage>,
) -> (Option<DetailLinkAction>, Option<DetailLinkAction>) {
    let task_link = row
        .source_task_id
        .clone()
        .filter(|task| !task.is_empty())
        .map(|task| {
            let slug = row.container_slug.clone().unwrap_or_default();
            let page = page.clone();
            Rc::new(move |window: &mut Window, cx: &mut App| {
                window.close_dialog(cx);
                let _ = page.update(cx, |page, cx| {
                    page.dialog = None;
                    cx.emit(NavEvent {
                        target: NavTarget::SpecDetail {
                            slug: slug.clone(),
                            view: SpecView::AcLink,
                        },
                        selection: Some(task.clone()),
                    });
                });
            }) as DetailLinkAction
        });
    let predecessor_link = row
        .recurrence_of
        .clone()
        .filter(|pred| !pred.is_empty())
        .map(|pred| {
            let page = page.clone();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                let _ = page.update(cx, |page, cx| {
                    if let Some(detail) = open_bug_diagnosed(
                        &mut page.detail_cache,
                        &page.reader,
                        &pred,
                        &page.project_key,
                        &page.diag,
                    ) {
                        page.dialog = Some(pred.clone());
                        page.detail = Some(detail);
                        cx.notify();
                    }
                });
            }) as DetailLinkAction
        });
    (task_link, predecessor_link)
}

/// 表体可视高：表头 + 行集，封顶 460（表头固定由 DataTable 内部滚动承担）；
/// 仅空页（筛选无命中）给「无匹配 Bug」最小可视面，非空页高度随行数收敛不留空白。
#[expect(
    clippy::cast_precision_loss,
    reason = "行数是 UI 规模小整数，usize→f32 无精度损失"
)]
#[must_use]
fn table_wrap_height(row_count: usize) -> Pixels {
    if row_count == 0 {
        return px(TABLE_EMPTY_MIN_H);
    }
    let content = px(TABLE_ROW_HEIGHT * (row_count as f32 + 1.));
    content.min(px(TABLE_MAX_H))
}

pub struct LedgerPage {
    project_key: String,
    /// 壳层左树实体（seed 接线）：只渲染，不自建不装配模型。
    rail: Option<WeakEntity<TreeRailState>>,
    /// 读模型经构造注入（studio-read-faces 4.6）：由壳组合根传入 SharedReader。
    reader: SharedReader,
    /// 读失败降级诊断出口（report_degraded 同形），测试注入捕获 sink。
    diag: ReadDiagSink,
    snapshot: Option<LedgerSnapshot>,
    failure: Option<LoadFailure>,
    filter: LedgerFilter,
    page_size: u64,
    search: Entity<InputState>,
    _search_events: Subscription,
    table: Entity<TableState<BugTableDelegate>>,
    _table_events: Subscription,
    /// 行点击的弹窗 target（Bug 详情弹窗由后续卡承接）；None = 无选中弹窗。
    dialog: Option<String>,
    commit_open_request: Option<String>,
    commit_host: CommitDialogHost,
    /// 详情读面缓存（ledger_data open_bug，同 bug 不重拉）。
    detail_cache: BugDetailCache,
    detail: Option<Arc<GetBugResponse>>,
    /// 行点击后待开弹窗标记：render 里开窗（开窗需要 Window）。
    pending_open: bool,
    /// 表体容器实测宽：列宽铺满换算只认上一帧真实布局，不算几何。
    table_slot_width: Rc<Cell<f32>>,
    /// 类型条形图展开态：false = 前 10 行 + 「其余 N 类合计」（可点展开）。
    type_rows_expanded: bool,
    /// 错误类型多选（gpui-kit Combobox multiple）：选项随 stats 重装，选择与 filter 双向同步。
    type_combobox: Entity<ErrorTypeCombobox>,
    _type_combobox_events: Subscription,
    /// 已装进 combobox 的选项签名：变了才重装。
    type_items: Vec<ErrorTypeItem>,
    /// 页大小下拉（Select）：分页条右下簇内，Confirm → set_page_size。
    page_size_select: Entity<PageSizeSelect>,
    _page_size_select_events: Subscription,
}

impl std::fmt::Debug for LedgerPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LedgerPage")
            .field("project_key", &self.project_key)
            .field("loaded", &self.snapshot.is_some())
            .field("filter", &self.filter)
            .finish_non_exhaustive()
    }
}

impl LedgerPage {
    /// 读面装配（architecture §2）：stats + list 同筛逐面装载，失败面出降级诊断。
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let project_key = self.project_key.clone();
        let filter = self.filter.clone();
        let reader = Arc::clone(&self.reader);
        let sink = Arc::clone(&self.diag);
        let stats_input = filter.to_stats_input(&project_key);
        let mut list_input = filter.to_list_input(&project_key);
        list_input.offset = filter.page.saturating_sub(1) * self.page_size;
        list_input.limit = Some(self.page_size);
        let task = cx.background_spawn(async move {
            match load_ledger_snapshot(&reader, &stats_input, &list_input, &project_key, &sink) {
                Ok(snapshot) => (Some(snapshot), None),
                Err(failure) => (None, Some(failure)),
            }
        });
        cx.spawn(async move |this, cx| {
            let (snapshot, failure) = task.await;
            this.update(cx, |page, cx| {
                page.snapshot = snapshot;
                page.failure = failure;
                page.sync_table_rows(cx);
            })
            .ok();
        })
        .detach();
    }

    #[must_use]
    pub fn is_loaded(&self) -> bool {
        self.snapshot.is_some()
    }

    /// 装载后的统计投影：走查按它断言「显示 = 数据」。
    #[must_use]
    pub fn stats(&self) -> Option<&BugStats> {
        self.snapshot.as_ref().map(|snapshot| &snapshot.stats)
    }

    /// 装载后的全表 total（按当前筛选）：卡头「共 N 条」的数据口径。
    #[must_use]
    pub fn total(&self) -> Option<u64> {
        self.snapshot.as_ref().map(|snapshot| snapshot.rows.total)
    }

    /// 当前筛选 state：走查按它断言图表点击与筛选条的双向同步。
    #[must_use]
    pub fn filter(&self) -> &LedgerFilter {
        &self.filter
    }

    /// 类型多选当前选中值（走查断言柱图点击 → combobox 反向同步）。
    #[must_use]
    pub fn selected_error_types(&self, cx: &App) -> Vec<String> {
        self.type_combobox.read(cx).selected_values()
    }

    /// 行点击的弹窗 target：走查按它断言行点击先于弹窗承接。
    #[must_use]
    pub fn dialog(&self) -> Option<&str> {
        self.dialog.as_deref()
    }

    /// 待打开的提交详情哈希（pill 点击上抛；走查以请求已上抛为断点）。
    #[must_use]
    pub fn commit_open_request(&self) -> Option<&str> {
        self.commit_open_request.as_deref()
    }

    /// 提交 pill 点击：上抛「打开提交详情」请求并开提交详情弹窗。
    pub fn request_commit_detail(
        &mut self,
        commit_hash: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_open_request = Some(commit_hash.to_owned());
        let project_key = self.project_key.clone();
        let hash = commit_hash.to_owned();
        let task =
            cx.background_spawn(async move { crate::studio_read::commit_read_deps(&project_key) });
        cx.spawn(async move |page, cx| {
            let deps = task.await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.commit_host.consume(&hash, deps, window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// 提交详情弹窗实体（走查断言 §8 状态机）。
    #[must_use]
    pub fn commit_dialog_entity(&self) -> Option<Entity<CommitDetailDialogState>> {
        self.commit_host.state()
    }

    /// 当前 target 的详情回执：走查按它断言弹窗「显示 = 数据」。
    #[must_use]
    pub fn detail(&self) -> Option<&GetBugResponse> {
        self.detail.as_deref()
    }

    /// 当前页行集（内核回执顺序，页内不重排）：走查按它断言分页窗口与不重排。
    #[must_use]
    pub fn row_ids(&self) -> Vec<String> {
        self.snapshot.as_ref().map_or_else(Vec::new, |snapshot| {
            snapshot
                .rows
                .cards
                .iter()
                .map(|card| card.row.id.clone())
                .collect()
        })
    }

    /// 表头中文列名（DataTable 委托正本）：走查按它断言列语义。
    #[must_use]
    pub fn table_headers(&self, cx: &App) -> Vec<String> {
        self.table.read(cx).headers(cx)
    }

    /// 行集同步进委托：ids 变了才 refresh，避免每帧重建表体。
    fn sync_table_rows(&mut self, cx: &mut Context<Self>) {
        let rows: Vec<BugRow> = self.snapshot.as_ref().map_or_else(Vec::new, |snapshot| {
            snapshot
                .rows
                .cards
                .iter()
                .map(|card| card.row.clone())
                .collect()
        });
        self.table.update(cx, |table, cx| {
            let delegate = table.delegate();
            let changed = delegate.rows.len() != rows.len()
                || delegate
                    .rows
                    .iter()
                    .zip(&rows)
                    .any(|(old, new)| old.id != new.id);
            if changed {
                table.delegate_mut().rows = rows;
                table.refresh(cx);
            }
        });
    }

    /// combobox 与 filter 双向同步：选项随 stats 重装；选择以 filter 为准（柱图点击、
    /// 清空按钮都经 filter）。只在 render 调用——set_items / set_selected_values 需 Window。
    fn sync_type_combobox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self
            .snapshot
            .as_ref()
            .map_or_else(Vec::new, |snapshot| error_type_items(&snapshot.stats));
        if items != self.type_items {
            self.type_items.clone_from(&items);
            self.type_combobox.update(cx, |state, cx| {
                state.set_items(SearchableVec::new(items), window, cx);
            });
        }
        let names: BTreeSet<&str> = self
            .type_items
            .iter()
            .map(|item| item.name.as_str())
            .collect();
        let expected: BTreeSet<String> = self
            .filter
            .error_types
            .iter()
            .filter(|name| names.contains(name.as_str()))
            .cloned()
            .collect();
        let current: BTreeSet<String> = self
            .type_combobox
            .read(cx)
            .selected_values()
            .into_iter()
            .collect();
        if current != expected {
            self.type_combobox.update(cx, |state, cx| {
                state.set_selected_values(&expected.into_iter().collect::<Vec<_>>(), window, cx);
            });
        }
    }

    /// 页大小下拉选中值与 page_size 双向同步（外部 set_page_size 变化回填触发器）。
    fn sync_page_size_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.page_size_select.read(cx).selected_value().copied();
        if current != Some(self.page_size) {
            self.page_size_select.update(cx, |state, cx| {
                state.set_selected_value(&self.page_size, window, cx);
            });
        }
    }

    /// 翻页入口：分页器（后续卡）与走查共用；筛选语义不变、不重置页码。
    pub fn go_to_page(&mut self, page: u64, cx: &mut Context<Self>) {
        self.filter.go_to_page(page);
        self.reload(cx);
    }

    /// 当前页大小：走查按它断言分页窗口宽度。
    #[must_use]
    pub fn page_size(&self) -> u64 {
        self.page_size
    }

    /// 页大小调整（ui-usage §9.1）：只接受选项表内的值；变化回第 1 页并重读。
    pub fn set_page_size(&mut self, size: u64, cx: &mut Context<Self>) {
        if !PAGE_SIZE_OPTIONS.contains(&size) || self.page_size == size {
            return;
        }
        self.page_size = size;
        self.filter.page = 1;
        cx.notify();
        self.reload(cx);
    }

    fn apply_filter(&mut self, cx: &mut Context<Self>, mutate: impl FnOnce(&mut LedgerFilter)) {
        mutate(&mut self.filter);
        self.filter.page = 1;
        cx.notify();
        self.reload(cx);
    }

    fn retry_after_failure(&mut self, cx: &mut Context<Self>) {
        self.failure = None;
        self.reload(cx);
    }

    fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.apply_filter(cx, |filter| *filter = LedgerFilter::default());
    }

    fn status_segment_index(&self) -> usize {
        self.filter
            .status
            .as_deref()
            .and_then(|key| STATUS_KEYS.iter().position(|&candidate| candidate == key))
            .map_or(0, |position| position + 1)
    }

    fn status_selected_index(&self) -> Option<usize> {
        self.filter
            .status
            .as_deref()
            .and_then(|key| STATUS_KEYS.iter().position(|&candidate| candidate == key))
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "bug 计数是 UI 规模小整数，u64→u32 无精度损失"
)]
fn segment(label: &str, color: u32, count: u64) -> DonutSlice {
    DonutSlice {
        label: SharedString::from(label.to_owned()),
        count: count as u32,
        color: dot_color(color),
    }
}

fn status_slices(stats: &BugStats) -> Vec<DonutSlice> {
    let counts: Vec<u64> = status_segments(stats)
        .into_iter()
        .map(|(_, count)| count)
        .collect();
    STATUS_LABELS
        .iter()
        .zip(STATUS_COLORS)
        .zip(counts)
        .map(|((label, color), count)| segment(label, color, count))
        .collect()
}

fn recurrence_slices(stats: &BugStats) -> Vec<DonutSlice> {
    let counts: Vec<u64> = recurrence_segments(stats)
        .into_iter()
        .map(|(_, count)| count)
        .collect();
    RECURRENCE_LABELS
        .iter()
        .zip(RECURRENCE_COLORS)
        .zip(counts)
        .map(|((label, color), count)| segment(label, color, count))
        .collect()
}

/// `.chart-card`（ui-usage §1.1）：padding 11×13、h4 11.5px 600 `--tx-3`、圆角 10。
/// gpui-kit GroupBox 是 `.card` 语义（38px 卡头条 + 12.5px 前景标题），与 chart-card
/// 无卡头、小号标题的形态不同，故按手册数值自绘容器。
fn chart_card(cx: &App, id: &'static str, title: &str, body: AnyElement) -> AnyElement {
    let theme = cx.theme();
    div()
        .id(id)
        .test_support()
        .flex()
        .flex_col()
        .gap(px(8.))
        .rounded(px(10.))
        .border_1()
        .bg(rgb(0xff_ff_ff))
        .py(px(11.))
        .px(px(13.))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.muted_foreground)
                .child(title.to_owned()),
        )
        .child(body)
        .into_any_element()
}

/// 记录所在容器 bounds 的透明画布：条数窗口换算只认上一帧真实布局，不算几何。
fn width_recorder(slot: &Rc<Cell<f32>>) -> impl IntoElement + use<> {
    let slot = Rc::clone(slot);
    canvas(
        move |_, _, _| {},
        move |bounds, (), _, _| slot.set(bounds.size.width.as_f32()),
    )
    .absolute()
    .inset_0()
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "bug 计数是 UI 规模小整数，u64→u32 无精度损失"
)]
impl LedgerPage {
    fn bug_charts_row(&self, snapshot: &LedgerSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let windowed = type_bar_chart(&snapshot.stats);
        let shown = if self.type_rows_expanded {
            let mut all = windowed.shown.clone();
            all.extend(windowed.overflow.iter().cloned());
            all
        } else {
            windowed.shown.clone()
        };
        let rows: Vec<TypeRow> = shown
            .iter()
            .map(|(name, count)| TypeRow {
                name: SharedString::from(name.clone()),
                count: *count as u32,
            })
            .collect();
        let shown_names: Vec<String> = shown.iter().map(|(name, _)| name.clone()).collect();
        let (status, recurrence, type_body) =
            self.chart_entities(snapshot, rows, &windowed.overflow, shown_names, cx);
        Self::charts_row_layout(status, recurrence, type_body, cx)
    }

    fn chart_entities(
        &self,
        snapshot: &LedgerSnapshot,
        rows: Vec<TypeRow>,
        overflow: &[(String, u64)],
        shown_names: Vec<String>,
        cx: &mut Context<Self>,
    ) -> (Entity<DonutChart>, Entity<DonutChart>, AnyElement) {
        let status_selected = self.status_selected_index();
        let recurrence_selected = self.filter.recurrence_only.then_some(0);
        let selected_types: Option<BTreeSet<SharedString>> = (!self.filter.error_types.is_empty())
            .then(|| {
                self.filter
                    .error_types
                    .iter()
                    .cloned()
                    .map(SharedString::from)
                    .collect()
            });
        let on_status_select = cx.listener(|this, index: &usize, _, cx| {
            let key = STATUS_KEYS.get(*index).map(|key| (*key).to_owned());
            this.apply_filter(cx, |filter| {
                filter.status = if filter.status == key { None } else { key };
            });
        });
        let on_recurrence_select = cx.listener(|this, index: &usize, _, cx| {
            if *index != 0 {
                return;
            }
            this.apply_filter(cx, |filter| {
                filter.recurrence_only = !filter.recurrence_only;
            });
        });
        let on_row_click = cx.listener(move |this, index: &usize, _, cx| {
            let Some(name) = shown_names.get(*index).cloned() else {
                return;
            };
            this.apply_filter(cx, |filter| filter.toggle_error_type(&name));
        });
        let status = cx.new(|_| {
            let on_select = move |index: usize, window: &mut Window, cx: &mut App| {
                on_status_select(&index, window, cx);
            };
            DonutChart::new("ledger-donut-status", status_slices(&snapshot.stats))
                .selected(status_selected)
                .on_select(on_select)
        });
        let recurrence = cx.new(|_| {
            let on_select = move |index: usize, window: &mut Window, cx: &mut App| {
                on_recurrence_select(&index, window, cx);
            };
            DonutChart::new(
                "ledger-donut-recurrence",
                recurrence_slices(&snapshot.stats),
            )
            .selected(recurrence_selected)
            .on_select(on_select)
        });
        let types = cx.new(|_| {
            let on_click = move |index: usize, window: &mut Window, cx: &mut App| {
                on_row_click(&index, window, cx);
            };
            TypeRowChart::new("ledger-type-chart", rows)
                .selected(selected_types)
                .on_row_click(on_click)
        });
        let type_body = v_flex()
            .w_full()
            .child(types)
            .when(!self.type_rows_expanded && !overflow.is_empty(), |body| {
                body.child(Self::overflow_row(overflow.len(), cx))
            })
            .into_any_element();
        (status, recurrence, type_body)
    }

    /// 「其余 N 类合计」行（ui-shape §6.2）：可点展开其余类目；总数可核不抽样。
    fn overflow_row(hidden: usize, cx: &mut Context<Self>) -> AnyElement {
        let on_expand = cx.listener(|this, _: &MouseDownEvent, _, cx| {
            this.type_rows_expanded = true;
            cx.notify();
        });
        div()
            .id("ledger-type-chart-overflow")
            .test_support()
            .cursor_pointer()
            .text_size(px(11.5))
            .text_color(cx.theme().muted_foreground)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                on_expand(event, window, cx);
            })
            .child(format!("其余 {hidden} 类合计"))
            .into_any_element()
    }

    fn charts_row_layout(
        status: Entity<DonutChart>,
        recurrence: Entity<DonutChart>,
        type_body: AnyElement,
        cx: &App,
    ) -> AnyElement {
        h_flex()
            .id("ledger-charts")
            .test_support()
            .items_stretch()
            .gap(px(10.))
            .child(
                div()
                    .id("ledger-chart-status")
                    .test_support()
                    .w(px(230.))
                    .flex_shrink_0()
                    .child(chart_card(
                        cx,
                        "chart-status-card",
                        "按状态分布",
                        status.into_any_element(),
                    )),
            )
            .child(
                div()
                    .id("ledger-chart-recurrence")
                    .test_support()
                    .w(px(230.))
                    .flex_shrink_0()
                    .child(chart_card(
                        cx,
                        "chart-recurrence-card",
                        "复发链",
                        recurrence.into_any_element(),
                    )),
            )
            .child(
                div()
                    .id("ledger-chart-types")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .child(chart_card(
                        cx,
                        "chart-types-card",
                        "按错误类型分布",
                        type_body.into_any_element(),
                    )),
            )
            .into_any_element()
    }

    fn bug_table_card(&self, snapshot: &LedgerSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let total = snapshot.rows.total;
        let head = h_flex()
            .id("ledger-card-head")
            .test_support()
            .flex_1()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .id("ledger-card-title")
                    .test_support()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("Bug 列表"),
            )
            .child(head_count(cx, "ledger-total", format!("共 {total} 条")));
        let filter_bar = self.filter_bar(cx);
        let body = self.bug_table_body(snapshot, cx);
        GroupBox::new()
            .outline()
            .title(head)
            .child(filter_bar)
            .child(body)
            .into_any_element()
    }

    /// 表体区：整页空态（进页默认筛选且没有登记过缺陷，带「登记第一笔」入口）、
    /// 筛选无命中空态（非默认筛选 total=0，「清除筛选」一键回全量）或 DataTable
    /// （最大高 460 表头固定）+ 分页条。
    fn bug_table_body(&self, snapshot: &LedgerSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let at_entry_default = self.filter.descriptor() == LedgerFilter::default().descriptor();
        if snapshot.rows.total == 0 && at_entry_default {
            let register = next_step_button("ledger-register-bug", "登记第一笔").on_click(
                move |_, window, cx: &mut App| {
                    window.push_notification(
                        Notification::info(
                            "缺陷由 agent 经 MCP 登记——在对话里让 agent 记第一笔即可",
                        ),
                        cx,
                    );
                },
            );
            return div()
                .id("ledger-table-empty")
                .test_support()
                .flex()
                .h(px(TABLE_EMPTY_STATE_H))
                .items_center()
                .justify_center()
                .child(empty_state(
                    "没有登记过缺陷",
                    None::<&str>,
                    Some(register.into_any_element()),
                ))
                .into_any_element();
        }
        if snapshot.rows.total == 0 {
            let clear = ledger_clear_filter_button(cx.entity().downgrade()).into_any_element();
            return div()
                .id("ledger-filter-empty")
                .test_support()
                .flex()
                .h(px(TABLE_EMPTY_STATE_H))
                .items_center()
                .justify_center()
                .child(widgets::empty_next(
                    cx,
                    "ledger-filter-empty-line",
                    "当前筛选条件下没有匹配项",
                    Some(clear.into_any_element()),
                ))
                .into_any_element();
        }
        let page = usize::try_from(self.filter.page).unwrap_or(usize::MAX);
        let size = usize::try_from(self.page_size).unwrap_or(DEFAULT_PAGE_SIZE);
        let pager_state = PagerState::new(snapshot.rows.total)
            .with_page(page)
            .with_size(size);
        let on_page = cx.listener(|this, page: &usize, _, cx| {
            this.go_to_page(u64::try_from(*page).unwrap_or(u64::MAX), cx);
        });
        let table = div()
            .id("ledger-table-wrap")
            .test_support()
            .relative()
            .w_full()
            .h(table_wrap_height(snapshot.rows.cards.len()))
            .child(DataTable::new(&self.table).small())
            .child(width_recorder(&self.table_slot_width));
        let mut body = v_flex().w_full().min_h_0().child(table);
        // 页大小下拉挂分页条右下簇（ui-shape §6.1）：多页与单页都在场（可调不依赖多页）。
        let size_select = Some(self.page_size_select_element(cx));
        if let Some(footer) =
            pager_bar_with(cx, "ledger-table-pager", &pager_state, size_select, on_page)
        {
            body = body.child(footer);
        }
        body.into_any_element()
    }

    /// 页大小下拉（ui-shape §6.1 分页右下簇）：选项含默认 30；切换回第 1 页。
    fn page_size_select_element(&self, _cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("ledger-page-size")
            .test_support()
            .w(px(PAGE_SIZE_SELECT_WIDTH))
            .child(Select::new(&self.page_size_select).small())
            .into_any_element()
    }

    fn filter_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let recurrence_count = self
            .snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.stats.recurrence.recurrence);
        let on_segment = cx.listener(|this, index: &usize, _, cx| {
            let status = if *index == 0 {
                None
            } else {
                STATUS_KEYS.get(index - 1).map(|key| (*key).to_owned())
            };
            this.apply_filter(cx, |filter| filter.status = status);
        });
        let on_recurrence_toggle = cx.listener(|this, _, _, cx| {
            this.apply_filter(cx, |filter| {
                filter.recurrence_only = !filter.recurrence_only;
            });
        });
        h_flex()
            .id("ledger-filter-bar")
            .test_support()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .py(px(8.))
            .bg(rgb(FILTER_BAR_BACKGROUND))
            .child(segmented(
                "ledger-status-seg",
                &STATUS_SEG_LABELS,
                self.status_segment_index(),
                on_segment,
            ))
            .child(
                div()
                    .id("ledger-type-combobox")
                    .test_support()
                    .w(px(TYPE_COMBOBOX_WIDTH))
                    .child(
                        Combobox::new(&self.type_combobox)
                            .small()
                            .placeholder("全部")
                            .search_placeholder("搜索错误类型…")
                            .cleanable(true),
                    ),
            )
            .child(
                Button::new("ledger-recurrence-btn")
                    .outline()
                    .xsmall()
                    .label(SharedString::from(format!(
                        "仅看复发链 ({recurrence_count})"
                    )))
                    .toggled(self.filter.recurrence_only)
                    .on_click(on_recurrence_toggle),
            )
            .child(
                div()
                    .id("ledger-search-wrap")
                    .test_support()
                    .child(search_input(
                        &self.search,
                        SEARCH_INPUT_WIDTH,
                        "ledger-search-input",
                    )),
            )
            .into_any_element()
    }
}

fn ledger_retry_button(page: WeakEntity<LedgerPage>) -> AnyElement {
    next_step_button("ledger-retry", "重试")
        .on_click(move |_, _, cx| {
            page.update(cx, LedgerPage::retry_after_failure).ok();
        })
        .into_any_element()
}

fn ledger_clear_filter_button(page: WeakEntity<LedgerPage>) -> AnyElement {
    next_step_button("ledger-clear-filter", "清除筛选")
        .on_click(move |_, window, cx| {
            page.update(cx, |page, cx| page.clear_filter(window, cx))
                .ok();
        })
        .into_any_element()
}

impl Render for LedgerPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.pending_open && self.detail.is_some() {
            self.pending_open = false;
            if window.has_active_dialog(cx) {
                window.close_dialog(cx);
            }
            let page = cx.entity().downgrade();
            window.open_dialog(cx, move |_, window, cx| bug_dialog(&page, window, cx));
        }
        self.sync_type_combobox(window, cx);
        self.sync_page_size_select(window, cx);
        let theme = cx.theme().clone();
        let stage = if let Some(snapshot) = self.snapshot.as_ref() {
            let charts = self.bug_charts_row(snapshot, cx);
            let card = self.bug_table_card(snapshot, cx);
            v_flex()
                .id("ledger-main")
                .test_support()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .p(px(CARD_GAP))
                .pt(px(CARD_GAP_TOP))
                .gap(px(12.))
                .child(charts)
                .child(card)
                .into_any_element()
        } else {
            let state: AnyElement = match self.failure.as_ref() {
                Some(failure) => widgets::failure_bar(
                    cx,
                    "ledger-failure",
                    failure.code,
                    ledger_retry_button(cx.entity().downgrade()),
                )
                .into_any_element(),
                None => widgets::loading_skeleton("ledger-skeleton", 6).into_any_element(),
            };
            div()
                .id("ledger-main")
                .test_support()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .p(px(CARD_GAP))
                .child(state)
                .into_any_element()
        };
        let rail_element = self.rail.clone().and_then(|rail| rail.upgrade());
        h_flex()
            .id("ledger-page")
            .test_support()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .items_stretch() // h_flex 交叉轴默认 center 会把矮内容整块垂直居中出顶部空带
            .bg(theme.background)
            .when_some(rail_element, gpui_kit::ParentElement::child)
            .child(stage)
    }
}

impl EventEmitter<NavEvent> for LedgerPage {}
impl EventEmitter<crate::pages::ScopeEvent> for LedgerPage {}

impl EventEmitter<ShellStatus> for LedgerPage {}

/// 类型多选 state：勾选即生效（Change → filter），选项集随后续 sync_type_combobox 装入。
fn new_type_combobox(
    window: &mut Window,
    cx: &mut Context<LedgerPage>,
) -> (Entity<ErrorTypeCombobox>, Subscription) {
    let combobox = cx.new(|cx| {
        ComboboxState::new(SearchableVec::new(Vec::new()), vec![], window, cx)
            .multiple(true)
            .searchable(true)
    });
    let events = cx.subscribe(
        &combobox,
        |page, _, event: &ComboboxEvent<SearchableVec<ErrorTypeItem>>, cx| {
            if let ComboboxEvent::Change(values) = event {
                let types = values.iter().cloned().collect();
                page.apply_filter(cx, |filter| filter.error_types = types);
            }
        },
    );
    (combobox, events)
}

/// 页大小下拉 state：Confirm 即生效（SelectEvent → set_page_size），默认选中 30。
fn new_page_size_select(
    window: &mut Window,
    cx: &mut Context<LedgerPage>,
) -> (Entity<PageSizeSelect>, Subscription) {
    let select = cx.new(|cx| {
        // 初始选中交给 sync_page_size_select 回填（渲染帧以 page_size 为准）。
        SelectState::new(SearchableVec::new(page_size_items()), None, window, cx)
    });
    let events = cx.subscribe(
        &select,
        |page, _, event: &SelectEvent<SearchableVec<PageSizeItem>>, cx| {
            if let SelectEvent::Confirm(Some(size)) = event {
                page.set_page_size(*size, cx);
            }
        },
    );
    (select, events)
}

pub fn build(window: &mut Window, cx: &mut Context<Studio>, seed: &PageSeed) -> Entity<LedgerPage> {
    let project_key = seed.project_key.clone().unwrap_or_default();
    let reader = Arc::clone(&cx.global::<StudioReaderHandle>().0);
    let search =
        cx.new(|cx| InputState::new(window, cx).placeholder("搜索摘要 / 描述 / 错误类型…"));
    cx.new(|cx| {
        let rail = seed.rail.clone();
        let table_slot_width = Rc::new(Cell::new(0.0));
        let table = cx.new(|cx| {
            TableState::new(
                BugTableDelegate {
                    rows: Vec::new(),
                    slot: Rc::clone(&table_slot_width),
                },
                window,
                cx,
            )
        });
        let table_events = cx.subscribe(
            &table,
            |page, _, event: &TableEvent, cx: &mut Context<LedgerPage>| {
                let TableEvent::SelectRow(row_ix) = event else {
                    return;
                };
                let Some(bug_id) = page
                    .table
                    .read(cx)
                    .delegate()
                    .rows
                    .get(*row_ix)
                    .map(|row| row.id.clone())
                else {
                    return;
                };
                page.dialog = Some(bug_id.clone());
                match open_bug_diagnosed(
                    &mut page.detail_cache,
                    &page.reader,
                    &bug_id,
                    &page.project_key,
                    &page.diag,
                ) {
                    Some(detail) => {
                        page.detail = Some(detail);
                        page.pending_open = true;
                    }
                    None => page.dialog = None,
                }
                cx.notify();
            },
        );
        let search_events = cx.subscribe(
            &search,
            |page, _, event: &InputEvent, cx: &mut Context<LedgerPage>| {
                if matches!(event, InputEvent::Change) {
                    let search = page.search.read(cx).value().clone();
                    page.apply_filter(cx, move |filter| filter.search = search.to_string());
                }
            },
        );
        let (type_combobox, type_combobox_events) = new_type_combobox(window, cx);
        let (page_size_select, page_size_select_events) = new_page_size_select(window, cx);
        let mut page = LedgerPage {
            project_key,
            rail,
            reader,
            diag: Arc::clone(stderr_diag_sink()),
            snapshot: None,
            failure: None,
            filter: LedgerFilter::default(),
            page_size: PAGE_SIZE_DEFAULT,
            search,
            _search_events: search_events,
            table,
            _table_events: table_events,
            dialog: None,
            commit_open_request: None,
            commit_host: CommitDialogHost::default(),
            detail_cache: new_detail_cache(),
            detail: None,
            pending_open: false,
            table_slot_width,
            type_rows_expanded: false,
            type_combobox,
            _type_combobox_events: type_combobox_events,
            type_items: Vec::new(),
            page_size_select,
            _page_size_select_events: page_size_select_events,
        };
        page.reload(cx);
        page
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_dispatch::studio_read::BugStats;
    use forge_project::BugStatus;
    use forge_project::service::RecurrenceSplit;

    use super::*;

    fn stats(open: u64, fixed: u64, unresolved: u64, closed: u64) -> BugStats {
        let mut by_status = BTreeMap::new();
        for (status, count) in [
            (BugStatus::Open, open),
            (BugStatus::Fixed, fixed),
            (BugStatus::Unresolved, unresolved),
            (BugStatus::Closed, closed),
        ] {
            if count > 0 {
                by_status.insert(status, count);
            }
        }
        BugStats {
            by_status,
            by_error_type: Vec::new(),
            recurrence: RecurrenceSplit::default(),
        }
    }

    #[test]
    fn status_slices_fix_four_segment_order_and_colors() {
        let slices = status_slices(&stats(2, 1, 0, 3));
        let labels: Vec<&str> = slices.iter().map(|s| s.label.as_ref()).collect();
        assert_eq!(labels, ["待修复", "已修复", "无法复现", "已关闭"]);
        let counts: Vec<u32> = slices.iter().map(|s| s.count).collect();
        assert_eq!(counts, [2, 1, 0, 3]);
        let colors: Vec<_> = slices.iter().map(|s| s.color).collect();
        assert_eq!(
            colors,
            vec![
                dot_color(DOT_RED),
                dot_color(DOT_GREEN),
                dot_color(DOT_AMBER),
                dot_color(DOT_NEUTRAL),
            ]
        );
    }

    #[test]
    fn recurrence_slices_fix_two_segment_order_and_colors() {
        let slices = recurrence_slices(&stats(0, 0, 0, 0));
        let labels: Vec<&str> = slices.iter().map(|s| s.label.as_ref()).collect();
        assert_eq!(labels, ["复发", "首次登记"]);
        assert_eq!(slices[0].color, dot_color(DOT_AMBER));
        assert_eq!(slices[1].color, dot_color(DOT_GREEN));
    }

    #[test]
    fn palette_neighbors_never_repeat() {
        for total in 1..=24 {
            let indices = crate::common::graph::palette_indices(total);
            assert!(
                indices.windows(2).all(|pair| pair[0] != pair[1]),
                "total {total} 相邻柱同色"
            );
        }
    }

    #[test]
    fn error_type_item_title_carries_count_and_value_is_name() {
        let item = ErrorTypeItem {
            name: "clippy".to_owned(),
            count: 3,
        };
        assert_eq!(item.title(), "clippy (3)");
        assert_eq!(item.value(), "clippy");
    }

    #[test]
    fn status_segment_index_maps_keys_to_segment_order() {
        let index_of = |status: Option<&str>| {
            status
                .and_then(|key| STATUS_KEYS.iter().position(|&candidate| candidate == key))
                .map_or(0, |position| position + 1)
        };
        assert_eq!(index_of(None), 0, "全部 = 首段");
        assert_eq!(index_of(Some("open")), 1);
        assert_eq!(index_of(Some("fixed")), 2);
        assert_eq!(index_of(Some("unresolved")), 3);
        assert_eq!(index_of(Some("closed")), 4);
        assert_eq!(index_of(Some("unknown")), 0, "未知状态回落到全部");
    }
}
