//! Bug 台账页（ui-usage §1）：两栏 224 / 1fr 骨架 + 三张分布图行 + 全表卡头、筛选条与
//! DataTable 表体。左栏挂壳级 TreeRail（wire.rs 正本）；图表点击接同一份筛选 state
//! （ledger_filter 描述符），任何筛选变化回第 1 页；行点击置 dialog target（详情弹窗
//! 由后续卡承接）。

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use forge_dispatch::studio_read::{BugStats, BugStatsInput, GetBugResponse, ListBugsInput};
use forge_project::{BugCard, BugRow};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable as _,
    FontWeight, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, TestSupportExt as _,
    WeakEntity, Window, div, px,
};

use crate::Studio;
use crate::common::bug_read::{BugDetailCache, new_detail_cache, open_bug};
use crate::common::charts::{DonutChart, DonutSlice, TypeRow, TypeRowChart};
use crate::common::dialogs::{
    CommitDetailDialogState, CommitDialogHost, DetailLinkAction, bug_dialog_data,
};
use crate::common::pager::{DEFAULT_PAGE_SIZE, PagerState, pager_bar_with};
use crate::common::widgets::{self as widgets, next_step_button};
use crate::common::widgets::{empty_state, head_count, search_input, segmented};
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
use crate::theme::{DOT_AMBER, DOT_GREEN, DOT_NEUTRAL, DOT_RED, dot_color, head_surface};

/// 状态环形图四段：固定顺序 待修复 / 已修复 / 无法复现 / 已关闭（ui-usage §1.1）。
const STATUS_LABELS: [&str; 4] = ["待修复", "已修复", "无法复现", "已关闭"];
const STATUS_COLORS: [u32; 4] = [DOT_RED, DOT_GREEN, DOT_AMBER, DOT_NEUTRAL];

/// 复发链环形图两段：复发（琥珀）/ 首次登记（绿）。
const RECURRENCE_LABELS: [&str; 2] = ["复发", "首次登记"];
const RECURRENCE_COLORS: [u32; 2] = [DOT_AMBER, DOT_GREEN];

/// 筛选条状态分段（ui-usage §1.2）：全部 + 内核四状态，序与 `STATUS_KEYS` 对齐。
const STATUS_SEG_LABELS: [&str; 5] = ["全部", "待修复", "已修复", "无法复现", "已关闭"];
const STATUS_KEYS: [&str; 4] = ["open", "fixed", "unresolved", "closed"];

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

const TABLE_EMPTY_STATE_H: f32 = 240.;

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
        &project_key,
        task_label,
        task_link,
        predecessor_link,
        Some(commit_open_link(page)),
    );
    let status_action = (detail.card.row.bug_status == forge_project::BugStatus::Open).then(|| {
        let page_status = page.clone();
        let bug_id = detail.card.row.id.clone();
        let summary = detail.card.row.summary.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            if window.has_active_dialog(cx) {
                window.close_dialog(cx);
            }
            let reopen_page = page_status.clone();
            crate::common::dialog_stack::push_frame(cx, move |window, cx| {
                let reopen_page = reopen_page.clone();
                window.open_dialog(cx, move |_, window, cx| {
                    bug_dialog(&reopen_page, window, cx)
                });
            });
            let _ = page_status.update(cx, |page, cx| {
                page.open_bug_transition_dialog(
                    &bug_id,
                    &summary,
                    forge_project::BugStatus::Open,
                    window,
                    cx,
                );
            });
        }) as Rc<dyn Fn(&mut Window, &mut App) + 'static>
    });
    crate::common::dialogs::detail_dialog_with_status_action(
        &data,
        status_action.as_ref(),
        window,
        cx,
    )
    .on_close(|_, _, cx| crate::common::dialog_stack::clear_if_not_popping(cx))
}

/// 「提交哈希」pill 跳缝：上抛打开提交详情请求并开提交详情弹窗。
fn commit_open_link(page: &WeakEntity<LedgerPage>) -> DetailLinkAction {
    let page = page.clone();
    Rc::new(move |window: &mut Window, cx: &mut App| {
        if window.has_active_dialog(cx) {
            window.close_dialog(cx);
        }
        let reopen_page = page.clone();
        crate::common::dialog_stack::push_frame(cx, move |window, cx| {
            let reopen_page = reopen_page.clone();
            window.open_dialog(cx, move |_, window, cx| {
                bug_dialog(&reopen_page, window, cx)
            });
        });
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

pub struct LedgerPage {
    _escape_filter: crate::shell::EscapeExitGuard,
    project_key: String,
    /// 壳层左树实体（seed 接线）：只渲染，不自建不装配模型。
    rail: Option<WeakEntity<TreeRailState>>,
    /// 读模型经构造注入（studio-read-faces 4.6）：由壳组合根传入 SharedReader。
    reader: SharedReader,
    write: Option<crate::studio_read::SharedDecisionWrite>,
    /// 读失败降级诊断出口（report_degraded 同形），测试注入捕获 sink。
    diag: ReadDiagSink,
    snapshot: Option<LedgerSnapshot>,
    failure: Option<LoadFailure>,
    filter: LedgerFilter,
    page_size: u64,
    search: Entity<InputState>,
    _search_events: Subscription,
    status_chart: Entity<DonutChart>,
    recurrence_chart: Entity<DonutChart>,
    type_chart: Entity<TypeRowChart>,
    dialog: Option<String>,
    commit_open_request: Option<String>,
    commit_host: CommitDialogHost,
    /// 详情读面缓存（ledger_data open_bug，同 bug 不重拉）。
    detail_cache: BugDetailCache,
    detail: Option<Arc<GetBugResponse>>,
    /// 行点击后待开弹窗标记：render 里开窗（开窗需要 Window）。
    pending_open: bool,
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
                if let Some(snapshot) = snapshot.as_ref() {
                    let hashes = snapshot
                        .rows
                        .cards
                        .iter()
                        .filter_map(|card| card.row.commit_hash.clone())
                        .collect::<Vec<_>>();
                    crate::common::commit_cache::CommitMetaCache::prewarm(
                        &page.project_key,
                        hashes,
                        cx,
                    );
                }
                page.snapshot = snapshot;
                page.failure = failure;
                page.sync_charts(cx);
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

    fn open_bug_transition_dialog(
        &self,
        bug_id: &str,
        summary: &str,
        current_status: forge_project::BugStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let write = self.write.clone();
        let project_key = self.project_key.clone();
        let bug_id = bug_id.to_owned();
        let page = cx.entity().downgrade();
        let data = crate::common::dialogs::BugTransitionDialogData {
            summary: SharedString::from(summary.to_owned()),
            current_status,
            on_confirm: Rc::new(move |choice, window, cx| {
                crate::common::dialog_stack::clear_in(cx);
                window.close_dialog(cx);
                let Some(write) = write.as_ref() else {
                    return;
                };
                let write = Arc::clone(write);
                let project_key = project_key.clone();
                let bug_id = bug_id.clone();
                let page = page.clone();
                let outcome = match choice {
                    crate::common::dialogs::BugTransitionChoice::Fixed {
                        commit_hash,
                        fix_approach,
                    } => crate::studio_read::BugTransitionOutcome::Fixed {
                        commit_hash,
                        fix_approach,
                    },
                    crate::common::dialogs::BugTransitionChoice::Unresolved { reason } => {
                        crate::studio_read::BugTransitionOutcome::Unresolved { reason }
                    }
                    crate::common::dialogs::BugTransitionChoice::Closed {
                        kind,
                        reason,
                        duplicate_of,
                    } => crate::studio_read::BugTransitionOutcome::Closed {
                        kind,
                        reason,
                        duplicate_of,
                    },
                };
                let task_bug_id = bug_id.clone();
                let task = cx.background_spawn(async move {
                    write.resolve_bug(&project_key, &task_bug_id, outcome)
                });
                window
                    .spawn(cx, async move |cx| {
                        let result = task.await;
                        let _ = page.update_in(cx, |page: &mut LedgerPage, window, cx| {
                            page.settle_bug_transition(result, &bug_id, window, cx);
                        });
                    })
                    .detach();
            }),
        };
        let state = crate::common::dialogs::BugTransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            crate::common::dialogs::bug_transition_dialog(&state, window, cx)
        });
    }

    fn settle_bug_transition(
        &mut self,
        result: Result<(), crate::studio_read::WriteFailure>,
        bug_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                window.push_notification(
                    gpui_kit::component::notification::Notification::success("已更新 Bug 状态"),
                    cx,
                );
                cx.emit(ShellStatus::Pending);
                self.detail_cache.invalidate(&bug_id.to_owned());
                self.detail = None;
                self.reload(cx);
            }
            Err(failure) => {
                window.push_notification(
                    gpui_kit::component::notification::Notification::error(format!(
                        "Bug 流转失败：{failure}"
                    )),
                    cx,
                );
            }
        }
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

    pub(crate) fn invalidate_bug(&mut self, bug_id: &str, cx: &mut Context<Self>) {
        self.detail_cache.invalidate(&bug_id.to_owned());
        self.reload(cx);
    }

    pub(crate) fn open_bug_target(&mut self, bug_id: &str, cx: &mut Context<Self>) {
        self.dialog = Some(bug_id.to_owned());
        match open_bug_diagnosed(
            &mut self.detail_cache,
            &self.reader,
            bug_id,
            &self.project_key,
            &self.diag,
        ) {
            Some(detail) => {
                self.detail = Some(detail);
                self.pending_open = true;
            }
            None => self.dialog = None,
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn bug_detail(&self) -> Option<&Arc<GetBugResponse>> {
        self.detail.as_ref()
    }

    fn shown_type_rows(&self) -> Vec<(String, u64)> {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Vec::new();
        };
        let windowed = type_bar_chart(&snapshot.stats);
        let mut shown = windowed.shown;
        if self.type_rows_expanded {
            shown.extend(windowed.overflow);
        }
        shown
    }

    fn on_status_chart_select(&mut self, index: usize, cx: &mut Context<Self>) {
        let key = STATUS_KEYS.get(index).map(|key| (*key).to_owned());
        self.apply_filter(cx, |filter| {
            filter.status = if filter.status == key { None } else { key };
        });
    }

    fn on_recurrence_chart_select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index == 0 {
            self.apply_filter(cx, |filter| {
                filter.recurrence_only = !filter.recurrence_only;
            });
        } else if index == 1 && self.filter.recurrence_only {
            self.apply_filter(cx, |filter| {
                filter.recurrence_only = false;
            });
        }
    }

    fn on_type_chart_click(&mut self, index: usize, cx: &mut Context<Self>) {
        let shown = self.shown_type_rows();
        let Some((name, _)) = shown.get(index).cloned() else {
            return;
        };
        self.apply_filter(cx, |filter| filter.toggle_error_type(&name));
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "bug 计数是 UI 规模小整数，u64→u32 无精度损失"
    )]
    fn sync_charts(&self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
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
        let shown = self.shown_type_rows();
        let type_rows: Vec<TypeRow> = shown
            .into_iter()
            .map(|(name, count)| TypeRow {
                name: SharedString::from(name),
                count: count as u32,
            })
            .collect();

        let status_slices = status_slices(&snapshot.stats);
        self.status_chart.update(cx, |chart, cx| {
            chart.set_slices(status_slices);
            chart.set_selected(status_selected);
            cx.notify();
        });

        let recurrence_slices = recurrence_slices(&snapshot.stats);
        self.recurrence_chart.update(cx, |chart, cx| {
            chart.set_slices(recurrence_slices);
            chart.set_selected(recurrence_selected);
            cx.notify();
        });

        self.type_chart.update(cx, |chart, cx| {
            chart.set_rows(type_rows);
            chart.set_selected(selected_types);
            cx.notify();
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

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn search_focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.read(cx).focus_handle(cx)
    }

    fn apply_filter(&mut self, cx: &mut Context<Self>, mutate: impl FnOnce(&mut LedgerFilter)) {
        mutate(&mut self.filter);
        self.filter.page = 1;
        self.sync_charts(cx);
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
        .border_color(theme.border)
        .bg(theme.secondary)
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

impl LedgerPage {
    fn bug_charts_row(&self, snapshot: &LedgerSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let windowed = type_bar_chart(&snapshot.stats);
        let overflow = &windowed.overflow;
        let type_body = v_flex()
            .w_full()
            .child(self.type_chart.clone())
            .when(!overflow.is_empty(), |body| {
                if self.type_rows_expanded {
                    body.child(Self::collapse_row(cx))
                } else {
                    let hidden_total: u64 = overflow.iter().map(|(_, count)| *count).sum();
                    body.child(Self::overflow_row(overflow.len(), hidden_total, cx))
                }
            })
            .into_any_element();
        Self::charts_row_layout(
            self.status_chart.clone(),
            self.recurrence_chart.clone(),
            type_body,
            cx,
        )
    }

    fn overflow_row(hidden: usize, hidden_total: u64, cx: &mut Context<Self>) -> AnyElement {
        let on_expand = cx.listener(|this, _: &MouseDownEvent, _, cx| {
            this.type_rows_expanded = true;
            this.sync_charts(cx);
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
            .child(format!("▸ 展开其余 {hidden} 类（{hidden_total} 条）"))
            .into_any_element()
    }

    fn collapse_row(cx: &mut Context<Self>) -> AnyElement {
        let on_collapse = cx.listener(|this, _: &MouseDownEvent, _, cx| {
            this.type_rows_expanded = false;
            this.sync_charts(cx);
            cx.notify();
        });
        div()
            .id("ledger-type-chart-collapse")
            .test_support()
            .cursor_pointer()
            .text_size(px(11.5))
            .text_color(cx.theme().muted_foreground)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                on_collapse(event, window, cx);
            })
            .child("▾ 收起")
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

    fn bug_table_body(&self, snapshot: &LedgerSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let has_any_bugs = snapshot.stats.by_status.values().sum::<u64>() > 0;
        let unfiltered_empty = self.filter.search.trim().is_empty()
            && !self.filter.recurrence_only
            && self.filter.error_types.is_empty()
            && !has_any_bugs;
        if snapshot.rows.total == 0 && unfiltered_empty {
            return div()
                .id("ledger-table-empty")
                .test_support()
                .flex()
                .h(px(TABLE_EMPTY_STATE_H))
                .items_center()
                .justify_center()
                .child(empty_state("没有登记过缺陷", None::<&str>, None))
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
                    "当前筛选无匹配",
                    Some(clear),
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
        let page_weak = cx.entity().downgrade();
        let cards = &snapshot.rows.cards;
        let list = v_flex()
            .id("ledger-list-wrap")
            .test_support()
            .w_full()
            .children(cards.iter().enumerate().map(|(ix, card)| {
                ledger_bug_row(cx, &page_weak, ix, card, cards, ix + 1 == cards.len())
            }));
        let mut body = v_flex().w_full().min_h_0().child(list);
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
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .py(px(8.))
            .bg(head_surface())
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
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .id("ledger-main")
                        .test_support()
                        .w_full()
                        .p(px(CARD_GAP))
                        .pt(px(CARD_GAP_TOP))
                        .gap(px(12.))
                        .child(charts)
                        .child(card),
                )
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

fn ledger_bug_row(
    cx: &App,
    page: &WeakEntity<LedgerPage>,
    ix: usize,
    card: &BugCard,
    cards: &[BugCard],
    last: bool,
) -> AnyElement {
    let row = &card.row;
    let predecessor = row
        .recurrence_of
        .as_deref()
        .filter(|pred| !pred.is_empty())
        .map(|pred_id| {
            if let Some(known) = cards.iter().find(|item| item.row.id == pred_id) {
                widgets::BugPredecessorView {
                    id: pred_id,
                    status: Some(known.row.bug_status.as_str()),
                    branch: known.row.branch.as_deref(),
                    summary: Some(known.row.summary.as_str()),
                }
            } else {
                widgets::BugPredecessorView {
                    id: pred_id,
                    status: None,
                    branch: None,
                    summary: None,
                }
            }
        });

    let bug_id = row.id.clone();
    let page_click = page.clone();
    let on_click = Box::new(move |_: &mut Window, cx: &mut App| {
        page_click
            .update(cx, |page, cx| {
                page.open_bug_target(&bug_id, cx);
            })
            .ok();
    });

    let on_predecessor_click = row
        .recurrence_of
        .as_deref()
        .filter(|pred| !pred.is_empty())
        .map(|pred_id| {
            let pred_id = pred_id.to_owned();
            let page_pred = page.clone();
            Box::new(move |_: &mut Window, cx: &mut App| {
                page_pred
                    .update(cx, |page, cx| {
                        page.open_bug_target(&pred_id, cx);
                    })
                    .ok();
            }) as Box<dyn Fn(&mut Window, &mut App) + 'static>
        });

    let on_commit_click = row
        .commit_hash
        .as_deref()
        .filter(|h| !h.is_empty())
        .map(|hash| {
            let hash = hash.to_owned();
            let page_commit = page.clone();
            Box::new(move |window: &mut Window, cx: &mut App| {
                page_commit
                    .update(cx, |page, cx| {
                        page.request_commit_detail(&hash, window, cx);
                    })
                    .ok();
            }) as Box<dyn Fn(&mut Window, &mut App) + 'static>
        });

    let on_status_click = ledger_bug_status_click(page, row);

    widgets::bug_row(
        cx,
        widgets::BugRowView {
            row_id: SharedString::from(format!("ledger-bug-row-{ix}")),
            project_key: &row.project_key,
            id: &row.id,
            summary: &row.summary,
            status: row.bug_status.as_str(),
            error_type: row.error_type.as_deref(),
            error_type_id: Some(SharedString::from(format!("ledger-bug-type-{ix}"))),
            status_id: Some(SharedString::from(format!("ledger-bug-status-{}", row.id))),
            branch: row.branch.as_deref(),
            commit_hash: row.commit_hash.as_deref(),
            commit_pill_id: SharedString::from(format!("ledger-bug-commit-{}", row.id)),
            created_at: &row.created_at,
            reporter: &row.reporter,
            predecessor,
            copy_text: Some(widgets::format_bug_row_copy_text(row)),
            last,
            on_click: Some(on_click),
            on_predecessor_click,
            on_commit_click,
            on_status_click,
        },
    )
}

fn ledger_bug_status_click(
    page: &WeakEntity<LedgerPage>,
    row: &BugRow,
) -> Option<widgets::BugRowAction> {
    (row.bug_status == forge_project::BugStatus::Open).then(|| {
        let bug_id = row.id.clone();
        let summary = row.summary.clone();
        let page_status = page.clone();
        Box::new(move |window: &mut Window, cx: &mut App| {
            crate::common::dialog_stack::clear_in(cx);
            page_status
                .update(cx, |page, cx| {
                    page.open_bug_transition_dialog(
                        &bug_id,
                        &summary,
                        forge_project::BugStatus::Open,
                        window,
                        cx,
                    );
                })
                .ok();
        }) as widgets::BugRowAction
    })
}

pub fn build(window: &mut Window, cx: &mut Context<Studio>, seed: &PageSeed) -> Entity<LedgerPage> {
    let project_key = seed.project_key.clone().unwrap_or_default();
    let reader = Arc::clone(&cx.global::<StudioReaderHandle>().0);
    let write: Option<crate::studio_read::SharedDecisionWrite> =
        Some(crate::studio_read::decision_faces(cx) as Arc<dyn crate::studio_read::DecisionWrite>);
    let search =
        cx.new(|cx| InputState::new(window, cx).placeholder("搜索摘要 / 描述 / 错误类型…"));
    let initial_status = seed
        .selection
        .as_deref()
        .filter(|status| STATUS_KEYS.contains(status))
        .map(str::to_owned);
    cx.new(|cx| {
        let rail = seed.rail.clone();
        let page_weak: WeakEntity<LedgerPage> = cx.entity().downgrade();
        let status_chart = cx.new(|_| {
            let page = page_weak.clone();
            DonutChart::new("ledger-donut-status", Vec::new()).on_select(move |index, _, cx| {
                page.update(cx, |this, cx| this.on_status_chart_select(index, cx))
                    .ok();
            })
        });
        let recurrence_chart = cx.new(|_| {
            let page = page_weak.clone();
            DonutChart::new("ledger-donut-recurrence", Vec::new()).on_select(move |index, _, cx| {
                page.update(cx, |this, cx| this.on_recurrence_chart_select(index, cx))
                    .ok();
            })
        });
        let type_chart = cx.new(|_| {
            let page = page_weak.clone();
            TypeRowChart::new("ledger-type-chart", Vec::new()).on_row_click(move |index, _, cx| {
                page.update(cx, |this, cx| this.on_type_chart_click(index, cx))
                    .ok();
            })
        });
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
        let mut filter = LedgerFilter::default();
        if let Some(status) = initial_status {
            filter.status = Some(status);
        }
        let mut page = LedgerPage {
            _escape_filter: crate::shell::EscapeExits::register_filter(
                cx,
                |page: &LedgerPage, _| {
                    page.filter.descriptor() != LedgerFilter::default().descriptor()
                },
                LedgerPage::clear_filter,
            ),
            project_key,
            rail,
            reader,
            write,
            diag: Arc::clone(stderr_diag_sink()),
            snapshot: None,
            failure: None,
            filter,
            page_size: PAGE_SIZE_DEFAULT,
            search,
            _search_events: search_events,
            status_chart,
            recurrence_chart,
            type_chart,
            dialog: None,
            commit_open_request: None,
            commit_host: CommitDialogHost::default(),
            detail_cache: new_detail_cache(),
            detail: None,
            pending_open: false,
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
