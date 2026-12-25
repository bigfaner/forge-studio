//! 台账分布图与筛选走查（ui-usage §1.1/§1.2）：真实入口（侧栏项目组 → 左树台账行）→
//! 两栏 224 / 1fr 骨架与三张分布图；溢出场景 22 类错误类型喂「另有 n 类未显示」；
//! 图表点击 / 筛选条 / 类型多选三面断言同一份筛选 state（再点取消、任何点击回第 1 页）。

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::filter::ListSort as BugListSort;
use forge_project::{BugStatus, CloseKind};
use forge_project::service::{
    BugOutcome, BugService, ListBugsInput, RecordBugInput, ResolveBugInput, SessionContext,
};
use forge_ui::catalog;
use forge_ui::common::dialogs::DIALOG_HEAD_GAP;
use forge_ui::pages::PageId;
use forge_ui::pages::project::ledger::{CARD_GAP_TOP, LedgerPage, TABLE_ROW_HEIGHT};
use forge_ui::pages::project::ledger_filter::{LedgerFilter, type_bar_chart};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, Bounds, ElementId, InputEvent as _, Modifiers, MouseMoveEvent, Pixels, SharedString, Size, point, px};

use crate::scenarios::wire::fixtures;
use crate::harness::{
    Anchor, Scenario, Step, id, sample_when, segment, settle_stable, settle_when,
};
use crate::scenarios::support::{
    WALKTHROUGH_SIZE, assert_right_of, assert_same_row, click, find_last, page_of, scenario_at,
    text_under,
};

/// 全表交互场景用更高窗口：全量共享夹具库时错误类型累积，分布图区块变高，900 高视口放不下分页簇。
const LEDGER_TABLE_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(1100.),
};

const TABLE_HEADERS: [&str; 7] = [
    "摘要", "状态", "错误类型", "触发方式", "修复方式", "复发", "登记时间",
];

struct WallClock;
impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

struct FailRunner;
impl CommandRunner for FailRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "walkthrough runner never runs".to_owned(),
            timed_out: false,
        })
    }
}

fn eid(name: impl Into<SharedString>) -> ElementId {
    ElementId::from(name.into())
}

fn open_bug_service() -> BugService {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-walk-ledger", "", "台账走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    BugService::from_parts(conn, Arc::new(FailRunner), Arc::new(WallClock))
}

fn record(bugs: &BugService, error_type: &str, recurrence_of: Option<&str>) -> String {
    record_rich(bugs, &format!("台账走查缺陷：{error_type}"), error_type, None, None, recurrence_of)
}

fn record_rich(
    bugs: &BugService,
    summary: &str,
    error_type: &str,
    suspected: Option<&str>,
    source_task_id: Option<&str>,
    recurrence_of: Option<&str>,
) -> String {
    bugs.record_bug(
        &RecordBugInput {
            project_key: String::new(),
            summary: summary.to_owned(),
            bug_desc: "描述".to_owned(),
            trigger_desc: "触发".to_owned(),
            expected: "预期".to_owned(),
            actual: "实际".to_owned(),
            suspected: suspected.map(str::to_owned),
            error_type: Some(error_type.to_owned()),
            recurrence_of: recurrence_of.map(str::to_owned),
            source_task_id: source_task_id.map(str::to_owned),
            container_slug: source_task_id.map(|task| {
                task.split_once('/')
                    .map_or(task, |(slug, _)| slug)
                    .to_owned()
            }),
        },
        &SessionContext::default(),
    )
    .expect("记走查 bug")
    .card
    .row
    .id
}

fn resolve(bugs: &BugService, bug_id: &str, outcome: BugOutcome) {
    let (commit_hash, fix_approach, unresolved_reason, close_kind, close_reason) = match outcome {
        BugOutcome::Fixed => (
            Some("a".repeat(40)),
            Some("夹具修复方案".to_owned()),
            None,
            None,
            None,
        ),
        BugOutcome::Unresolved => (
            None,
            None,
            Some("夹具无法复现".to_owned()),
            None,
            None,
        ),
        BugOutcome::Closed => (
            None,
            None,
            None,
            Some(CloseKind::NotABug),
            Some("夹具误报关闭".to_owned()),
        ),
    };
    bugs.resolve_bug(
        &ResolveBugInput {
            project_key: String::new(),
            bug_id: bug_id.to_owned(),
            outcome,
            commit_hash,
            fix_approach,
            unresolved_reason,
            close_kind,
            close_reason,
            duplicate_of: None,
        },
        &SessionContext::default(),
    )
    .expect("流转走查 bug");
}

/// 全状态覆盖：待修复 4 / 已修复 1 / 无法复现 1 / 已关闭 1，复发链一根一环。
fn build_charts_fixture() {
    let bugs = open_bug_service();
    let _ = record(&bugs, "clippy", None);
    let _ = record(&bugs, "io-error", None);
    let fixed = record(&bugs, "ui-pixel-drift", None);
    resolve(&bugs, &fixed, BugOutcome::Fixed);
    let unresolved = record(&bugs, "timeout", None);
    resolve(&bugs, &unresolved, BugOutcome::Unresolved);
    let closed = record(&bugs, "config-invalid", None);
    resolve(&bugs, &closed, BugOutcome::Closed);
    let root = record(&bugs, "race-condition", None);
    let _ = record(&bugs, "race-condition", Some(&root));
}

/// 22 个互异错误类型全开放（首类记两条：填充取证需计数不同的行），柱图必有溢出文案。
fn build_overflow_fixture() {
    let bugs = open_bug_service();
    for (ix, error_type) in fixtures::FIX_ERROR_TYPES.iter().enumerate() {
        let _ = record(&bugs, error_type, None);
        if ix == 0 {
            let _ = record(&bugs, error_type, None);
        }
    }
}

fn settle_visible(describe: &'static str, target: &'static str) -> Step {
    settle_when(describe, move |_, window, _| {
        window.try_find(eid(target)).is_some()
    })
}

fn ledger_view<'a>(studio: &'a forge_ui::Studio, cx: &'a App) -> &'a LedgerPage {
    page_of(studio, PageId::Ledger)
        .downcast::<LedgerPage>()
        .expect("台账页视图类型不符")
        .read(cx)
}

fn settle_filter(describe: &'static str, check: impl Fn(&LedgerFilter) -> bool + 'static) -> Step {
    settle_when(describe, move |studio, _, cx| {
        check(ledger_view(studio, cx).filter())
    })
}

/// 类型多选项序 = 产品侧同源（计数降序、同名稳定）：combobox 行未注册 test 路径，
/// 走查经键盘游标选项时按此序断言。
fn sorted_error_types(stats: Option<&forge_dispatch::studio_read::BugStats>) -> Vec<String> {
    let mut rows: Vec<(String, u64)> = stats.map_or_else(Vec::new, |stats| {
        stats
            .by_error_type
            .iter()
            .map(|row| (row.error_type.clone(), row.total))
            .collect()
    });
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows.into_iter().map(|(name, _)| name).collect()
}

/// 点击类型多选触发器（gpui-kit Combobox 内部 id 未注册，按容器几何点中心）。
fn click_type_trigger() -> Step {
    Step::Act {
        describe: "点击错误类型多选触发器",
        action: Box::new(|_, window, cx| {
            let at = Anchor::At(window.find(eid("ledger-type-combobox")).bounds().center());
            crate::harness::click(window, &at, cx);
        }),
    }
}

/// 图表命中坐标按产品侧同源公式换算：弧段/柱都不写像素常量，只偏移命中函数接受的相对量。
fn click_chart_point(target: &'static str, dx: f32, dy: f32) -> Step {
    Step::Act {
        describe: "点击图表命中点",
        action: Box::new(move |_, window, cx| {
            let center = window.find(eid(target)).bounds().center();
            let at = Anchor::At(point(center.x + px(dx), center.y + px(dy)));
            crate::harness::click(window, &at, cx);
        }),
    }
}

/// 行下标按产品侧同源口径复算（计数降序、同名稳定 + 前 10 窗口）。
fn type_row_index(error_type: &str, studio: &forge_ui::Studio, cx: &App) -> usize {
    let page = ledger_view(studio, cx);
    let stats = page.stats().expect("台账已装载");
    type_bar_chart(stats)
        .shown
        .iter()
        .position(|(name, _)| name == error_type)
        .unwrap_or_else(|| panic!("行 {error_type} 应在前 10 窗口内"))
}

fn click_type_row(error_type: &'static str) -> Step {
    Step::Act {
        describe: "点击错误类型行",
        action: Box::new(move |studio, window, cx| {
            let index = type_row_index(error_type, studio.read(cx), cx);
            let row = window.find(eid(format!("ledger-type-chart-{index}")));
            let at = Anchor::At(row.bounds().center());
            crate::harness::click(window, &at, cx);
        }),
    }
}

fn hover_type_label(error_type: &'static str) -> Step {
    Step::Act {
        describe: "悬停错误类型行标签",
        action: Box::new(move |studio, window, cx| {
            let index = type_row_index(error_type, studio.read(cx), cx);
            let label = window.find(eid(format!("ledger-type-chart-label-{index}")));
            let position = label.bounds().center();
            window.dispatch_event(
                MouseMoveEvent {
                    position,
                    modifiers: Modifiers::default(),
                    pressed_button: None,
                }
                .to_platform_input(),
                cx,
            );
        }),
    }
}

/// 标签 bounds 两两不相交：横向行布局按行排布，断言几何不相交。
/// 展开至 22 行后图表行整体超出视口（壳滚动），只断言在场与几何，不逐行断言可见。
fn expect_labels_no_overlap(window: &gpui_kit::Window, prefix: &str, count: usize) {
    let mut labels: Vec<(usize, Bounds<Pixels>)> = Vec::new();
    for index in 0..count {
        let label = eid(SharedString::from(format!("{prefix}-label-{index}")));
        let snapshot = window
            .try_find(label)
            .unwrap_or_else(|| panic!("{prefix} 标签第 {index} 行应在场"));
        labels.push((index, snapshot.bounds()));
    }
    for (left, right) in labels.iter().zip(labels.iter().skip(1)) {
        let overlap_x = left.1.right() > right.1.left() && right.1.right() > left.1.left();
        let overlap_y = left.1.bottom() > right.1.top() && right.1.bottom() > left.1.top();
        assert!(
            !(overlap_x && overlap_y),
            "{prefix} 标签 {} 与 {} bounds 相交：{:?} vs {:?}",
            left.0,
            right.0,
            left.1,
            right.1
        );
    }
}

/// 条形填充取证：按 stats 同源口径取计数最大行与最小行（夹具保证计数不同）。
/// 填充色 = 轨道起点内 2 设备像素，轨道色 = 轨道终点前 2 设备像素；占比 = 与填充
/// 色同色（±8/通道）像素占比。断言最小计数行填充与轨道并存且可分辨、计数大的行
/// 占比更大、两行填充同色——比对基准是轨道内真实像素。
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "像素坐标换算取整截断，UI 规模精度足够"
)]
fn bars_fill_evidence() -> Step {
    Step::Act {
        describe: "条形填充像素取证：计数不同两行填充占比非空且不等、填充同色",
        action: Box::new(|studio, window, cx| {
            let stats = ledger_view(studio.read(cx), cx)
                .stats()
                .expect("台账已装载");
            let shown = type_bar_chart(stats).shown;
            let max_count = shown.iter().map(|(_, count)| *count).max().expect("行集非空");
            let min_count = shown.iter().map(|(_, count)| *count).min().expect("行集非空");
            assert!(
                max_count > min_count,
                "夹具应有计数不同的行：max {max_count} min {min_count}"
            );
            let near =
                |a: [u8; 4], b: [u8; 4]| a.iter().zip(b.iter()).all(|(x, y)| x.abs_diff(*y) <= 8);
            let fill_profile = |index: usize| -> (u32, [u8; 4], [u8; 4]) {
                let row = window.find(eid(format!("ledger-type-chart-{index}")));
                assert!(row.visible(), "条形第 {index} 行应可见");
                let bounds = row.bounds();
                let image = window.render_to_image().expect("条形填充取证渲染失败");
                let scale = image.width() as f32 / window.viewport_size().width.as_f32();
                // 扫描线：标签列 140 + gap 8 = 轨道起点；行尾计数列（min_w 28）前收尾。
                let y = (bounds.center().y.as_f32() * scale) as u32;
                let x0 = ((bounds.left().as_f32() + 148.) * scale) as u32;
                let x1 = ((bounds.right().as_f32() - 44.) * scale) as u32;
                let x0 = x0.min(image.width().saturating_sub(3));
                let x1 = x1.min(image.width().saturating_sub(1));
                let fill = image.get_pixel(x0 + 2, y).0;
                let track = image.get_pixel(x1 - 2, y).0;
                let total = (x0 + 2..x1 - 2).count() as u32;
                let filled = (x0 + 2..x1 - 2)
                    .filter(|x| near(image.get_pixel(*x, y).0, fill))
                    .count() as u32;
                (filled * 100 / total, fill, track)
            };
            let max_index = shown
                .iter()
                .position(|(_, count)| *count == max_count)
                .expect("最大计数行应在窗口内");
            let min_index = shown
                .iter()
                .rposition(|(_, count)| *count == min_count)
                .expect("最小计数行应在窗口内");
            let first = fill_profile(max_index);
            let last = fill_profile(min_index);
            assert!(
                last.0 > 0 && last.0 < 100 && last.1 != last.2,
                "最小计数行应填充与轨道底色并存且可分辨（占比 0<r<100）：fill {:?} track {:?} r {}",
                last.1,
                last.2,
                last.0
            );
            assert!(
                first.0 > last.0,
                "计数大的行填充占比应更大：max {first:?} min {last:?}"
            );
            assert_eq!(first.1, last.1, "两行填充应同色（单色）");
        }),
    }
}

thread_local! {
    static TOOLTIP_PROBE: std::cell::RefCell<Option<TooltipProbe>> =
        const { std::cell::RefCell::new(None) };
    static TOOLTIP_VALUE_INDEX: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn baseline_value_index() -> usize {
    TOOLTIP_VALUE_INDEX.get()
}

fn frame_checksum(window: &gpui_kit::Window) -> u64 {
    let image = window.render_to_image().expect("取证渲染失败");
    let mut checksum = 0u64;
    let mut y = 0u32;
    while y < image.height() {
        let mut x = 0u32;
        while x < image.width() {
            checksum = checksum
                .wrapping_mul(31)
                .wrapping_add(u64::from(u32::from_ne_bytes(image.get_pixel(x, y).0)));
            x += 7;
        }
        y += 7;
    }
    checksum
}

// managed tooltip 500ms 显示延迟且不注册可查询元素：悬停后 ≥700ms 且整帧变化才采样。

thread_local! {
    static TOOLTIP_HOVER_AT: std::cell::Cell<Option<std::time::Instant>> =
        const { std::cell::Cell::new(None) };
    static TOOLTIP_FRAME_BASELINE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn tooltip_window_reached(window: &gpui_kit::Window) -> bool {
    let Some(hover_at) = TOOLTIP_HOVER_AT.with(std::cell::Cell::get) else {
        return false;
    };
    hover_at.elapsed() >= std::time::Duration::from_millis(700)
        && TOOLTIP_FRAME_BASELINE.with(std::cell::Cell::get) != frame_checksum(window)
}
/// tooltip 取证基线：整帧校验和（tooltip 出现必改变全帧）+ 数值单元格采样网格（不被覆盖）。
#[derive(Clone)]
struct TooltipProbe {
    frame_checksum: u64,
    value_grid: Vec<[u8; 4]>,
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "像素坐标换算取整截断，UI 规模精度足够"
)]
fn tooltip_probe_capture(
    window: &gpui_kit::Window,
    value_bounds: Bounds<Pixels>,
) -> TooltipProbe {
    let image = window.render_to_image().expect("取证渲染失败");
    let scale = image.width() as f32 / window.viewport_size().width.as_f32();
    let pixel = |x: f32, y: f32| -> [u8; 4] {
        let px = (x * scale) as u32;
        let py = (y * scale) as u32;
        image.get_pixel(px.min(image.width() - 1), py.min(image.height() - 1)).0
    };
    let checksum = frame_checksum(window);
    let grid: Vec<[u8; 4]> = [(0.25, 0.25), (0.5, 0.5), (0.75, 0.75)]
        .into_iter()
        .map(|(fx, fy)| {
            pixel(
                value_bounds.left().as_f32() + value_bounds.size.width.as_f32() * fx,
                value_bounds.top().as_f32() + value_bounds.size.height.as_f32() * fy,
            )
        })
        .collect();
    TooltipProbe {
        frame_checksum: checksum,
        value_grid: grid,
    }
}

/// 选中图例高亮（list_active 底）与未选图例（无底色）的背景差取证。
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "像素坐标换算取整截断，UI 规模精度足够"
)]
fn legend_highlight_evidence() -> Step {
    sample_when("选中图例高亮且其余图例无高亮底", |window, _cx| {
        let (Some(selected), Some(other)) = (
            window.try_find(eid("ledger-donut-status-legend-0")),
            window.try_find(eid("ledger-donut-status-legend-1")),
        ) else {
            return false;
        };
        if !selected.visible() || !other.visible() {
            return false;
        }
        let image = window
            .render_to_image()
            .expect("图例高亮取证渲染失败");
        let scale = image.width() as f32 / window.viewport_size().width.as_f32();
        let sample = |bounds: Bounds<Pixels>| {
            let x = ((bounds.left().as_f32() + 3.0) * scale) as u32;
            let y = (bounds.center().y.as_f32() * scale) as u32;
            let x = x.min(image.width() - 1);
            let y = y.min(image.height() - 1);
            image.get_pixel(x, y).0
        };
        let highlighted = sample(selected.bounds());
        let plain = sample(other.bounds());
        let channel_diff = |index: usize| {
            i32::from(highlighted[index]).abs_diff(i32::from(plain[index]))
        };
        // list_active 底比白底浅（实测 #fbfbfc 级），通道差 ≥3 但远小于同点噪声累积：
        // 用三通道差之和判定高亮底存在。
        channel_diff(0) + channel_diff(1) + channel_diff(2) > 6
    })
}

/// 筛选条夹具（fx_bug_filters）经生产写径构造。
fn build_filters_fixture() -> Step {
    Step::Act {
        describe: "生产写径构造筛选条夹具（四状态 × 多类型 × 复发链）",
        action: Box::new(|_, _, _| {
            let bugs = open_bug_service();
            fixtures::fx_bug_filters(&bugs);
        }),
    }
}

fn go_to_page(page: u64) -> Step {
    Step::Act {
        describe: "翻页注入（go_to_page）",
        action: Box::new(move |studio, _, cx| {
            let entity = page_of(studio.read(cx), PageId::Ledger)
                .downcast::<LedgerPage>()
                .expect("台账页视图类型不符");
            entity.update(cx, |ledger, cx| ledger.go_to_page(page, cx));
        }),
    }
}

fn settle_ledger_loaded() -> Step {
    settle_when("台账读面收敛（快照已装载）", |studio, _, cx| {
        page_of(studio, PageId::Ledger)
            .downcast::<LedgerPage>()
            .expect("台账页视图类型不符")
            .read(cx)
            .is_loaded()
    })
}

/// 项目组侧栏入口（nav-5）：组收敛为单枚菜单项（NamedChild 序 0），非主导航的 "2"。
pub(super) fn project_entry() -> Anchor {
    Anchor::By(ElementId::NamedChild(
        Arc::new(ElementId::from(SharedString::from("nav-5"))),
        "0".into(),
    ))
}

/// 真实入口链：侧栏项目组入口 → 概览 → 左树「Bug 台账」行，全程点击不经 goto_page。
/// 前置夹具步骤由调用方自插；`tail` 控制收敛深度（默认等读面装载）。
pub(super) fn nav_to_ledger() -> Vec<Step> {
    let mut steps = vec![
        click("侧栏项目管理入口", project_entry()),
        settle_when("侧栏切至概览页", |studio, _, _| {
            studio.current_page() == PageId::Overview
        }),
    ];
    steps.push(settle_visible("左树台账行出现", "tree-ledger"));
    steps.push(click("Bug 台账行", id("tree-ledger")));
    steps.push(settle_when("切至台账页", |studio, _, _| {
        studio.current_page() == PageId::Ledger
    }));
    steps.push(settle_ledger_loaded());
    steps.push(settle_visible("分布图行出现", "ledger-chart-status"));
    steps
}

/// 进页默认「待修复」；需要全量行集的场景先点「全部」分段并等读面按全量收敛。
/// 收敛轮询里未达标时触发重读（go_to_page(1)）：末笔夹具提交与读面快照存在短暂滞后。
fn show_all_status(rows_settled: impl Fn(&LedgerPage) -> bool + 'static) -> Vec<Step> {
    vec![
        settle_filter("进页默认筛选 = 待修复", |filter| {
            filter.status.as_deref() == Some("open")
        }),
        click("全部状态分段", segment("ledger-status-seg", 0)),
        reload_page(),
        settle_when("全量读面收敛", move |studio, _, cx| {
            rows_settled(ledger_view(studio, cx))
        }),
    ]
}

/// 全表分页场景的收敛下限：fx_bug_table 夹具 31 条（末笔提交与读面快照有短暂滞后，
/// 收敛判据要求读到全部 31 条再判，避免拿滞后快照当基线）。
const FIXTURE_TABLE_TOTAL: usize = 31;

fn all_rows_settled(page: &LedgerPage) -> bool {
    rows_settled(page, 0)
}

/// 全表分页场景用：读面 total 与内核全量逐条一致且夹具足量后，页窗口才算收敛。
fn table_rows_settled(page: &LedgerPage) -> bool {
    rows_settled(page, FIXTURE_TABLE_TOTAL)
}

fn rows_settled(page: &LedgerPage, min_total: usize) -> bool {
    let Some(expected) = page
        .filter()
        .status
        .is_none()
        .then(expected_active_ids)
    else {
        return false;
    };
    if expected.len() < min_total || page.total() != Some(expected.len() as u64) {
        return false;
    }
    let want = expected_page(
        &expected,
        usize::try_from(page.filter().page).unwrap_or(1),
        page.page_size(),
    );
    page.row_ids() == want
}

fn expect_legends(window: &gpui_kit::Window, prefix: &str, count: usize) {
    for index in 0..count {
        let legend = eid(SharedString::from(format!("{prefix}-legend-{index}")));
        let snapshot = window
            .try_find(legend)
            .unwrap_or_else(|| panic!("{prefix} 图例第 {index} 项应在场（0 值段图例仍列出）"));
        assert!(snapshot.visible(), "{prefix} 图例第 {index} 项应可见");
    }
}

fn charts_scenario() -> Scenario {
    let mut steps = vec![Step::Act {
        describe: "生产写径构造台账分布图夹具",
        action: Box::new(|_, _, _| build_charts_fixture()),
    }];
    steps.extend(nav_to_ledger());
    steps.extend([
        Step::ExpectWidth {
            element: "tree-rail",
            min: px(222.),
            max: px(226.),
        },
        Step::ExpectState(Box::new(|_, window, _| {
            let stage = window.find(eid("ledger-main")).bounds();
            let rail = window.find(eid("tree-rail")).bounds();
            let page = window.find(eid("ledger-page")).bounds();
            let gap = (stage.size.width + rail.size.width - page.size.width).as_f32();
            assert!(
                gap.abs() < 1.0,
                "右栏 1fr 与左栏 224 应铺满台账页：余量 {gap}"
            );
        })),
        Step::ExpectWidth {
            element: "ledger-chart-status",
            min: px(229.),
            max: px(231.),
        },
        Step::ExpectWidth {
            element: "ledger-chart-recurrence",
            min: px(229.),
            max: px(231.),
        },
        Step::ExpectState(Box::new(|_, window, _| {
            expect_legends(window, "ledger-donut-status", 4);
            expect_legends(window, "ledger-donut-recurrence", 2);
        })),
        Step::ExpectState(Box::new(|_, window, _| {
            let page = window.find(eid("ledger-page")).bounds(); // 不留空带：参照固定锚内容区顶
            let stage = window.find(eid("ledger-main")).bounds();
            let card = window.find(eid("chart-status-card")).bounds();
            let gap = card.origin.y - page.origin.y;
            assert!(
                gap <= px(CARD_GAP_TOP),
                "统计卡应贴内容区顶：top 差 {gap:?} 应 ≤ 常规内边距 {CARD_GAP_TOP}（page {page:?} stage {stage:?} card {card:?}）"
            );
            let recurrence = window.find(eid("chart-recurrence-card")).bounds();
            let types = window.find(eid("chart-types-card")).bounds();
            assert!(
                (card.origin.y - recurrence.origin.y).abs() <= px(1.)
                    && (card.origin.y - types.origin.y).abs() <= px(1.),
                "统计卡应保持一行三卡（top 齐平）：tops {card:?} {recurrence:?} {types:?}"
            );
        })),
        Step::Snapshot("ledger-charts"),
    ]);
    scenario_at(WALKTHROUGH_SIZE, "ledger-charts", steps)
}

fn overflow_scenario() -> Scenario {
    let mut steps = vec![Step::Act {
        describe: "生产写径构造 22 类错误类型夹具",
        action: Box::new(|_, _, _| build_overflow_fixture()),
    }];
    steps.extend(nav_to_ledger());
    steps.push(settle_stable("类型条形图按前 10 行收敛", "ledger-type-chart-rows"));
    steps.push(Step::ExpectState(Box::new(|studio, window, cx| {
        let page = page_of(studio, PageId::Ledger)
            .downcast::<LedgerPage>()
            .expect("台账页视图类型不符");
        let stats = page.read(cx).stats().expect("台账已装载");
        let total = stats.by_error_type.len();
        // 全量跑里前序场景向同一 "" 桶追加类目：夹具 22 类作下限，行数按实测 total 同口径。
        assert!(total >= 22, "夹具 22 类应至少在场：{total}");
        // 前 10 行 + 「其余 N 类合计」行在场（方案 B：不倾斜不抽样，总数可核）。
        expect_labels_no_overlap(window, "ledger-type-chart", 10);
        let overflow = window.find("ledger-type-chart-overflow");
        assert!(
            overflow.visible(),
            "「其余 N 类合计」行应在场可见"
        );
        // 溢出文案文本（其余 N 类合计）由 PNG 截图目检取证；类目计数已由 stats 独立复算。
        expect_legends(window, "ledger-donut-status", 4);
        expect_legends(window, "ledger-donut-recurrence", 2);
    })));
    steps.push(bars_fill_evidence());
    steps.push(click("展开其余类目", id("ledger-type-chart-overflow")));
    steps.push(settle_stable("展开后全部类目行渲染", "ledger-type-chart-rows"));
    steps.push(Step::ExpectState(Box::new(move |studio, window, cx| {
        let page = page_of(studio, PageId::Ledger)
            .downcast::<LedgerPage>()
            .expect("台账页视图类型不符");
        let total = page
            .read(cx)
            .stats()
            .expect("台账已装载")
            .by_error_type
            .len();
        expect_labels_no_overlap(window, "ledger-type-chart", total);
        assert!(
            window.try_find(eid("ledger-type-chart-overflow")).is_none(),
            "展开后「其余 N 类合计」行应退场"
        );
    })));
    steps.push(Step::Snapshot("ledger-chart-overflow"));
    scenario_at(WALKTHROUGH_SIZE, "ledger-chart-overflow", steps)
}

/// 全表分页夹具（fx_bug_table）：31 条经生产写径——28 open + 复发链一根一环 + 1 已修复。
fn build_table_fixture() -> Step {
    Step::Act {
        describe: "生产写径构造全表分页夹具（31 条）",
        action: Box::new(|_, _, _| {
            let bugs = open_bug_service();
            fixtures::fx_bug_table(&bugs);
        }),
    }
}

/// 内核 active 全量 id：内核对 limit=None 有 30 条默认页帽（service.rs DEFAULT_BUG_PAGE_LIMIT），
/// 全量清单按 100/页翻尽——分页窗口断言与产品侧同源（sort=active 交内核，场景不重排）。
fn expected_active_ids() -> Vec<String> {
    expected_active_rows()
        .into_iter()
        .map(|row| row.id)
        .collect()
}

/// 内核 active 全量行（翻页取尽，供分页窗口与按摘要定位共用）。
fn expected_active_rows() -> Vec<forge_project::BugRow> {
    let bugs = open_bug_service();
    let mut rows = Vec::new();
    let mut offset = 0u64;
    loop {
        let page = bugs
            .list_bugs(&ListBugsInput {
                project_key: "",
                status: &[],
                search: None,
                error_types: &[],
                recurrence_only: None,
                sort: BugListSort::Active,
                offset,
                limit: Some(100),
            })
            .expect("内核 active 全量清单");
        let got = page.cards.len() as u64;
        rows.extend(page.cards.into_iter().map(|card| card.row));
        if got < 100 {
            break;
        }
        offset += got;
    }
    rows
}

/// 全量批次里更早场景会向库中累计写入 bug：第 k 页窗口取 [k*size, (k+1)*size)，
/// size 用产品侧页大小正本（默认 30）。
fn expected_page(expected: &[String], page: usize, size: u64) -> &[String] {
    let size = usize::try_from(size).unwrap_or(usize::MAX).max(1);
    let start = (page - 1) * size;
    let end = (start + size).min(expected.len());
    &expected[start.min(expected.len())..end]
}

fn settle_table_loaded() -> Step {
    settle_visible("全表表体出现", "ledger-table-wrap")
}

fn settle_pager_visible() -> Step {
    settle_when("分页条出现（total > 每页 30）", |_, window, _| {
        window
            .try_find(eid("ledger-table-pager-bar"))
            .is_some_and(|bar| bar.visible())
    })
}

/// 点击真实分页控件「下一页」；点击前 settle 到按钮在场（负载下分页条已现而 next 未渲染）。
fn click_pager_next() -> Vec<Step> {
    vec![
        settle_when("分页「下一页」按钮在场且可见", |_, window, _| {
            window
                .try_find(eid("next"))
                .is_some_and(|next| next.visible())
        }),
        Step::Act {
            describe: "点击分页「下一页」",
            action: Box::new(|_, window, cx| {
                let next = window.within(eid("ledger-table-pager")).find(eid("next"));
                let at = Anchor::At(next.bounds().center());
                crate::harness::click(window, &at, cx);
            }),
        },
    ]
}

/// 页大小下拉展开收敛：弹层行未注册 test 路径，按触发器正下方、横向重叠的可见 ListItem 行判开。
fn settle_page_size_open() -> Step {
    settle_when("页大小下拉展开（触发器下方弹层行出现）", |_, window, _| {
        let Some(trigger) = window.try_find(eid("ledger-page-size")) else {
            return false;
        };
        let bounds = trigger.bounds();
        let (top, left, right) = (bounds.bottom(), bounds.left(), bounds.right());
        gpui_kit::base::test_support::snapshots(window)
            .into_iter()
            .any(|row| {
                row.visible()
                    && row.role().is_some_and(|role| format!("{role:?}") == "ListItem")
                    && {
                        let row = row.bounds();
                        row.top() >= top - px(8.) && row.top() <= top + px(64.)
                            && row.right() > left
                            && row.left() < right
                    }
            })
    })
}

fn open_page_size_dropdown() -> Vec<Step> {
    vec![
        settle_when("页大小触发器在场且可见", |_, window, _| {
            window
                .try_find(eid("ledger-page-size"))
                .is_some_and(|trigger| trigger.visible())
        }),
        Step::Act {
            describe: "点击页大小触发器",
            action: Box::new(|_, window, cx| {
                let at = Anchor::At(window.find(eid("ledger-page-size")).bounds().center());
                crate::harness::click(window, &at, cx);
            }),
        },
        settle_page_size_open(),
    ]
}

fn click_row(row_ix: usize) -> Step {
    Step::Act {
        describe: "点击全表行",
        action: Box::new(move |_, window, cx| {
            let row = window.find(eid(format!("ledger-bug-row-{row_ix}")));
            let at = Anchor::At(row.bounds().center());
            crate::harness::click(window, &at, cx);
        }),
    }
}

/// 全表第 1 页（ui-shape §6.1）：七列表头、每页默认 30、未闭环在前、行点击开详情、
/// 筛选无命中一键回全量；悬停摘要单元格对 tooltip 全文取证。
#[expect(
    clippy::too_many_lines,
    reason = "表体 + 弹窗 + 筛选三段编排同场景走完，拆分会散落顺序语义"
)]
fn table_p1_scenario() -> Scenario {
    let chart_top_before: &'static std::cell::RefCell<Option<Pixels>> =
        Box::leak(Box::new(std::cell::RefCell::new(None)));
    let mut steps = vec![build_table_fixture()];
    steps.extend(nav_to_ledger());
    steps.extend(show_all_status(table_rows_settled));
    steps.extend([
        settle_table_loaded(),
        settle_pager_visible(),
        Step::ExpectState(Box::new(|studio, _, cx| {
            let page = ledger_view(studio, cx);
            let expected = expected_active_ids();
            assert!(
                expected.len() >= 31,
                "夹具应 ≥31 条保证每页 30 仍分页：{}",
                expected.len()
            );
            let ids = page.row_ids();
            assert_eq!(ids.len(), 30, "每页默认拉取 30 行");
            assert_eq!(ids, expected_page(&expected, 1, 30), "第 1 页 = 内核 active 窗口（未闭环在前）");
            assert_eq!(page.table_headers(cx), TABLE_HEADERS, "表头列集合恰七列（含触发/修复）");
        })),
        Step::ExpectState(Box::new(|_, window, _| {
            let height = window
                .find(eid("ledger-table-wrap"))
                .bounds()
                .size
                .height
                .as_f32();
            assert!(
                height > 329.0 && height <= 461.0,
                "表体高 = 表头 + 行集，封顶 460（每页 30 触顶）：实测 {height}"
            );
        })),
        Step::ExpectState(Box::new(|_, window, _| {
            // 表格铺满卡内容宽：表体与筛选条（同卡兄弟行）左右缘对齐。
            let wrap = window.find(eid("ledger-table-wrap")).bounds();
            let bar = window.find(eid("ledger-filter-bar")).bounds();
            assert!(
                (wrap.left() - bar.left()).abs() <= px(2.)
                    && (wrap.right() - bar.right()).abs() <= px(2.),
                "表体应铺满卡内容宽：wrap {wrap:?} vs filter-bar {bar:?}"
            );
        })),
        Step::ExpectState(Box::new(|studio, window, cx| {
            // 显示词表抽查（台账面）：登记时间列为本地短格式，不含 ISO 原始串标记；
            // 摘要列行首为摘要文本，不含整串 uuid。
            let first_id = ledger_view(studio, cx)
                .row_ids()
                .first()
                .cloned()
                .expect("第 1 页应有行集");
            let time_text = text_under(window, "ledger-bug-cell-0-6");
            assert_eq!(
                time_text.len(),
                16,
                "登记时间应为本地短格式 YYYY-MM-DD HH:MM：{time_text}"
            );
            assert!(
                !time_text.contains('T') && !time_text.contains('Z'),
                "登记时间应为本地短格式，不含 ISO 标记：{time_text}"
            );
            let summary_text = text_under(window, "ledger-bug-cell-0-0");
            assert!(!summary_text.contains(&first_id), "行首应为摘要，不含整串 uuid：{summary_text}");
        })),
        Step::ExpectState(Box::new(|_, window, _| {
            TOOLTIP_FRAME_BASELINE.with(|cell| cell.set(frame_checksum(window)));
        })),
        Step::Act {
            describe: "悬停首行摘要单元格（tooltip 全文取证）",
            action: Box::new(|_, window, cx| {
                let row = window.find(eid("ledger-bug-row-0"));
                let bounds = row.bounds();
                let position = point(bounds.origin.x + px(60.0), bounds.center().y);
                TOOLTIP_HOVER_AT.with(|cell| cell.set(Some(std::time::Instant::now())));
                window.dispatch_event(
                    MouseMoveEvent {
                        position,
                        modifiers: Modifiers::default(),
                        pressed_button: None,
                    }
                    .to_platform_input(),
                    cx,
                );
            }),
        },
        sample_when(
            "tooltip 已绘制（悬停后过显示延迟且整帧变化）",
            |window, _| tooltip_window_reached(window),
        ),
        Step::Snapshot("ledger-table-tooltip"),
        click_row(0),
        settle_when("行点击 → 弹窗 target 置为该行 Bug id", |studio, _, cx| {
            let page = ledger_view(studio, cx);
            page.dialog()
                .is_some_and(|bug_id| Some(bug_id) == expected_active_ids().first().map(String::as_str))
        }),        settle_dialog_open("行点击详情弹窗入场"),
        Step::Keystrokes { text: "escape" },
        settle_dialog_closed("Esc 收起详情弹窗再继续筛选"),
        Step::Snapshot("ledger-table-p1"),
        Step::ExpectState(Box::new(move |_, window, _| {
            let chart = window.find(eid("chart-types-card")).bounds(); // 正常态图表区顶基线
            *chart_top_before.borrow_mut() = Some(chart.origin.y);
        })),
        Step::Act {
            describe: "点击搜索框",
            action: Box::new(|_, window, cx| {
                let at = Anchor::At(window.find(eid("ledger-search-wrap")).bounds().center());
                crate::harness::click(window, &at, cx);
            }),
        },
        Step::Keystrokes { text: "zzznomatch" },
        settle_when("筛选无命中（total = 0）", |studio, _, cx| {
            ledger_view(studio, cx).total() == Some(0)
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            let empty = window
                .try_find(eid("ledger-filter-empty"))
                .expect("筛选无命中应显示「清除筛选」空态面");
            assert!(empty.visible(), "筛选无命中空态面应可见");
            let clear = window
                .try_find(eid("ledger-clear-filter"))
                .expect("筛选无命中应带「清除筛选」入口");
            assert!(
                clear.visible() && clear.bounds().size.width > px(0.),
                "「清除筛选」入口应在场可见"
            );
            assert!(
                window.try_find(eid("ledger-table-wrap")).is_none(),
                "筛选无命中不应渲染空表体"
            );
            let before = chart_top_before
                .borrow()
                .expect("正常态图表区顶基线未记录");
            let chart = window.find(eid("chart-types-card")).bounds();
            let drift = (chart.origin.y - before).abs();
            assert!(drift <= px(1.), "无匹配态图表区不下沉（8bee676c）：漂移 {drift:?}");
        })),
        Step::Snapshot("ledger-table-p1-nomatch"),
        click("清除筛选（一键回全量）", id("ledger-clear-filter")),
        settle_when("清除筛选后行集恢复（非默认筛选退场）", |studio, _, cx| {
            let page = ledger_view(studio, cx);
            page.total().is_some_and(|total| total > 0) && !page.row_ids().is_empty()
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                window.try_find(eid("ledger-filter-empty")).is_none(),
                "清除筛选后空态面应退场"
            );
            let wrap = window
                .try_find(eid("ledger-table-wrap"))
                .expect("清除筛选后表体应在场");
            assert!(
                wrap.bounds().size.width > px(0.),
                "清除筛选后表体应有布局尺寸，实测 {:?}",
                wrap.bounds()
            );
        })),
    ]);
    scenario_at(WALKTHROUGH_SIZE, "ledger-table-p1", steps)
}

/// 全表第 2 页（ui-usage §9 分页窗口）：真实分页控件翻页，两页行集不交且不重排。
fn table_p2_scenario() -> Scenario {
    let mut steps = vec![build_table_fixture()];
    steps.extend(nav_to_ledger());
    steps.extend(show_all_status(table_rows_settled));
    steps.extend([
        settle_table_loaded(),
        settle_pager_visible(),
    ]);
    steps.extend(click_pager_next());
    steps.extend([
        reload_page(),
        page_window_settled("翻到第 2 页且行集 = 内核窗口", |page, expected| {
            page.filter().page == 2 && page.row_ids() == expected_page(expected, 2, page.page_size())
        }),
        Step::ExpectState(Box::new(|studio, _, cx| {
            let page = ledger_view(studio, cx);
            let expected = expected_active_ids();
            let page1: std::collections::BTreeSet<String> =
                expected_page(&expected, 1, page.page_size())
                    .iter()
                    .cloned()
                    .collect();
            let ids = page.row_ids();
            assert!(
                ids.iter().all(|bug_id| !page1.contains(bug_id)),
                "两页行集不交"
            );
            assert_eq!(
                ids,
                expected_page(&expected, 2, page.page_size()),
                "第 2 页 = 内核 active 窗口，页内不重排"
            );
        })),
        Step::Snapshot("ledger-table-p2"),
    ]);
    scenario_at(LEDGER_TABLE_SIZE, "ledger-table-p2", steps)
}

/// 页大小（ui-shape §6.1）：默认每页 30；下拉切换页大小行数随之且回第 1 页；末页表体
/// 高度随行数收敛，不留大面积空白。
fn table_pagesize_scenario() -> Scenario {
    let mut steps = vec![build_table_fixture()];
    steps.extend(nav_to_ledger());
    steps.extend(show_all_status(table_rows_settled));
    steps.extend([
        settle_table_loaded(),
        settle_pager_visible(),
        Step::ExpectState(Box::new(|_, window, _| {
            // 分页右下收拢：页大小下拉与页码紧凑相邻（间距 < 常规 8），簇贴右缘。
            let bar = window.find(eid("ledger-table-pager-bar")).bounds();
            let cluster = window.find(eid("ledger-table-pager-cluster")).bounds();
            let size = window.find(eid("ledger-page-size")).bounds();
            let label = window.find(eid("ledger-table-pager-label")).bounds();
            let gap = label.left() - size.right();
            assert!(
                gap > px(0.) && gap < px(8.),
                "页大小与页码应紧凑相邻（< 常规间距 8）：gap {gap:?}"
            );
            assert!(
                (bar.right() - cluster.right()).abs() <= px(16.),
                "分页簇应贴右下缘：bar {bar:?} cluster {cluster:?}"
            );
        })),
        Step::ExpectState(Box::new(|studio, _, cx| {
            let page = ledger_view(studio, cx);
            let total = page.total().expect("台账已装载");
            assert!(total >= 31, "页大小夹具应 ≥31 条：{total}");
            assert_eq!(page.page_size(), 30, "页大小默认 30");
            assert_eq!(page.row_ids().len(), 30, "首屏行数 == 30");
        })),
    ]);
    steps.extend(open_page_size_dropdown());
    steps.extend([
        Step::Keystrokes { text: "up" },
        Step::Keystrokes { text: "enter" },
        reload_page(),
        page_window_settled("页大小切到 10：行数随之且回第 1 页", |page, expected| {
            page.page_size() == 10
                && page.filter().page == 1
                && page.row_ids() == expected_page(expected, 1, 10)
        }),
        Step::Act {
            describe: "翻到末页",
            action: Box::new(|studio, _, cx| {
                let entity = ledger_entity(studio.read(cx), cx);
                entity.update(cx, |ledger, cx| {
                    let total = ledger.total().expect("台账已装载");
                    let pages = total.div_ceil(10);
                    ledger.go_to_page(pages, cx);
                });
            }),
        },
        reload_page(),
        page_window_settled("末页行集收敛", |page, expected| {
            if page.page_size() != 10 {
                return false;
            }
            let pages = expected.len().div_ceil(10);
            page.filter().page == u64::try_from(pages).unwrap_or(u64::MAX)
                && page.row_ids().len() == expected.len() - (pages - 1) * 10
        }),
        Step::ExpectState(Box::new(|studio, window, cx| {
            let page = ledger_view(studio, cx);
            let rows = page.row_ids().len();
            #[expect(
                clippy::cast_precision_loss,
                reason = "行数是 UI 规模小整数，usize→f32 无精度损失"
            )]
            let rows_f = rows as f32;
            let height = window
                .find(eid("ledger-table-wrap"))
                .bounds()
                .size
                .height
                .as_f32();
            assert!(
                height >= TABLE_ROW_HEIGHT * rows_f,
                "末页表体高应随行数收敛：rows {rows} height {height}"
            );
            assert!(
                height <= TABLE_ROW_HEIGHT * (rows_f + 2.0),
                "末页表体不应留大面积空白：rows {rows} height {height}"
            );
        })),
    ]);
    steps.extend(open_page_size_dropdown());
    steps.extend([
        Step::Keystrokes { text: "down" },
        Step::Keystrokes { text: "down" },
        Step::Keystrokes { text: "enter" },
        reload_page(),
        page_window_settled("页大小切到 50：行数随之且回第 1 页", |page, expected| {
            page.page_size() == 50
                && page.filter().page == 1
                && page.row_ids().len() == expected.len().min(50)
        }),
        Step::Snapshot("ledger-table-pagesize"),
    ]);
    scenario_at(LEDGER_TABLE_SIZE, "ledger-table-pagesize", steps)
}

/// 整页空态（ui-usage §1.2）：空库走查（不种夹具），「没有登记过缺陷」+「登记第一笔」
/// 入口，无分页条、无表体。依赖全新临时 FORGE_HOME，故标 ignored——仅 FORGE_VISUAL_ONLY 点名执行。
fn table_empty_scenario() -> Scenario {
    let mut steps = nav_to_ledger();
    steps.extend([
        settle_when("整页空态收敛（total = 0）", |studio, _, cx| {
            ledger_view(studio, cx).total() == Some(0)
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                window
                    .try_find(eid("ledger-table-empty"))
                    .is_some_and(|empty| empty.visible()),
                "整页空态应在场"
            );
            let register = window
                .try_find(eid("ledger-register-bug"))
                .expect("整页空态应带「登记第一笔」入口");
            assert!(
                register.visible() && register.bounds().size.width > px(0.),
                "「登记第一笔」入口应在场可见"
            );
            assert!(
                window.try_find(eid("ledger-table-wrap")).is_none(),
                "空库不应渲染表体"
            );
            assert!(
                window.try_find(eid("ledger-table-pager-bar")).is_none(),
                "空库不应渲染分页条"
            );
            // 空态图表区不下沉：以内容区顶固定锚为参照。
            let page = window.find(eid("ledger-page")).bounds();
            let chart = window
                .try_find(eid("chart-types-card"))
                .expect("空态也应渲染图表区")
                .bounds();
            let gap = chart.origin.y - page.origin.y;
            assert!(
                gap <= px(CARD_GAP_TOP),
                "空态图表区应贴内容区顶：top 差 {gap:?} 应 ≤ {CARD_GAP_TOP}"
            );
        })),
        Step::Snapshot("ledger-table-empty"),
    ]);
    Scenario {
        name: "ledger-table-empty",
        size: WALKTHROUGH_SIZE,
        steps,
        ignored: true,
    }
}

/// 弹窗夹具：链根（open，带疑似位置与首发任务）+ 复发一环（已修复，带提交哈希与
/// 修复方案），经生产写径构造。
fn build_dialog_fixture() -> Step {
    Step::Act {
        describe: "生产写径构造 Bug 详情弹窗夹具（链根 + 复发一环）",
        action: Box::new(|_, _, _| {
            let bugs = open_bug_service();
            // 幂等：dialog-root 与 dialog-chain 两场景共用本夹具，全量跑时先建者赢，
            // 重复建会使「按摘要解析夹具 id」命中两份行集（走查 014 全量红）。
            if bugs
                .list_bugs(&ListBugsInput {
                    project_key: "",
                    status: &[],
                    search: Some("弹窗链根缺陷"),
                    error_types: &[],
                    recurrence_only: None,
                    sort: BugListSort::Active,
                    offset: 0,
                    limit: None,
                })
                .expect("内核 Bug 清单")
                .cards
                .iter()
                .any(|card| card.row.summary == "弹窗链根缺陷")
            {
                return;
            }
            let root = record_rich(
                &bugs,
                "弹窗链根缺陷",
                "race-condition",
                Some("crates/forge-ui/src/pages/project/ledger.rs"),
                Some("studio-project-ledger/2.5"),
                None,
            );
            let child = record_rich(&bugs, "弹窗复发一环", "race-condition", None, None, Some(&root));
            resolve(&bugs, &child, BugOutcome::Fixed);
        }),
    }
}

/// 夹具 bug id（按唯一摘要查内核 active 全量行）。
fn fixture_bug_id(summary: &str) -> String {
    expected_active_rows()
        .into_iter()
        .find(|row| row.summary == summary)
        .unwrap_or_else(|| panic!("夹具 {summary} 缺失"))
        .id
}

pub(super) fn ledger_entity(studio: &forge_ui::Studio, _cx: &App) -> gpui_kit::Entity<LedgerPage> {
    page_of(studio, PageId::Ledger)
        .downcast::<LedgerPage>()
        .expect("台账页视图类型不符")
}

/// 触发当前页重读：末笔夹具提交与读面快照存在短暂滞后（实测同一 load 内
/// stats 已见全量而 list total 落后一笔），用重读追平后再断言。
fn reload_page() -> Step {
    Step::Act {
        describe: "触发台账重读（追平读面快照）",
        action: Box::new(|studio, _, cx| {
            let entity = ledger_entity(studio.read(cx), cx);
            entity.update(cx, |ledger, cx| {
                let page = ledger.filter().page;
                ledger.go_to_page(page, cx);
            });
        }),
    }
}

/// 页窗口断言前提：读面 total 与内核全量一致（防拿滞后快照当基线）。
fn page_window_settled(
    describe: &'static str,
    want: impl Fn(&LedgerPage, &[String]) -> bool + Copy + 'static,
) -> Step {
    settle_when(describe, move |studio, _, cx| {
        let expected = expected_active_ids();
        let page = ledger_view(studio, cx);
        page.total() == Some(expected.len() as u64) && want(page, &expected)
    })
}

/// 翻到目标 Bug 所在分页并等行出现在当前页窗口（含读面收敛与页码重算）。
fn row_steps(describe: &'static str, summary: &'static str) -> Vec<Step> {
    vec![
        Step::Act {
            describe,
            action: Box::new(move |studio, _, cx| {
                let bug_id = fixture_bug_id(summary);
                let expected = expected_active_ids();
                let ix = expected
                    .iter()
                    .position(|candidate| candidate == &bug_id)
                    .unwrap_or_else(|| panic!("夹具 bug 应在 active 全量序：{bug_id}"));
                let entity = ledger_entity(studio.read(cx), cx);
                entity.update(cx, |ledger, cx| {
                    let page_no = u64::try_from(ix).unwrap_or(0) / ledger.page_size().max(1) + 1;
                    if ledger.filter().page != page_no {
                        ledger.go_to_page(page_no, cx);
                    }
                });
            }),
        },
        reload_page(),
        settle_when("目标行出现在当前页窗口", move |studio, _, cx| {
            let bug_id = fixture_bug_id(summary);
            let expected = expected_active_ids();
            let page = ledger_view(studio, cx);
            page.total() == Some(expected.len() as u64)
                && page.row_ids().iter().any(|candidate| candidate == &bug_id)
        }),
    ]
}

/// 点击当前页里目标 Bug 的行（行下标按页窗口实算）。
fn click_bug_row(summary: &'static str) -> Step {
    Step::Act {
        describe: "点击目标 Bug 行",
        action: Box::new(move |studio, window, cx| {
            let bug_id = fixture_bug_id(summary);
            let ix = ledger_view(studio.read(cx), cx)
                .row_ids()
                .iter()
                .position(|candidate| candidate == &bug_id)
                .unwrap_or_else(|| panic!("目标行应在当前页：{bug_id}"));
            let row = window.find(eid(format!("ledger-bug-row-{ix}")));
            // 摘要列内偏移点击：行中央可能落在带 tooltip 触发器的单元格上，事件被吞。
            let bounds = row.bounds();
            let at = Anchor::At(point(bounds.left() + px(60.0), bounds.center().y));
            crate::harness::click(window, &at, cx);
        }),
    }
}

fn settle_dialog_open(describe: &'static str) -> Step {
    settle_when(describe, |_, window, _| {
        find_last(window, "detail-body").is_some()
    })
}

/// 弹窗 surface bounds（入场过渡期快照 visible 可能为 false，几何在场即可判宽）。
fn dialog_surface(window: &gpui_kit::Window) -> Option<Bounds<Pixels>> {
    window
        .find_all(eid("surface"))
        .into_iter()
        .next_back()
        .map(|surface| surface.bounds())
}

fn settle_dialog_closed(describe: &'static str) -> Step {
    settle_when(describe, |_, window, _| dialog_surface(window).is_none())
}

/// 点击弹窗 ×：先 settle 到 × bounds 连续两帧稳定（入场过渡中读到一半的坐标会点空）。
fn click_dialog_close() -> Vec<Step> {
    let last = std::cell::RefCell::new(None);
    vec![
        settle_when(
            "弹窗 × 入场过渡结束（bounds 稳定）",
            move |_, window, _| {
                let Some(close) = window
                    .find_all(eid("close"))
                    .into_iter()
                    .rfind(gpui_kit::test::ElementSnapshot::visible)
                else {
                    return false;
                };
                let bounds = close.bounds();
                let mut seen = last.borrow_mut();
                let stable = *seen == Some(bounds);
                *seen = Some(bounds);
                stable
            },
        ),
        Step::Act {
            describe: "点击弹窗 ×",
            action: Box::new(|_, window, cx| {
                let close = window.within(eid("surface")).find(eid("close"));
                let at = Anchor::At(close.bounds().center());
                crate::harness::click(window, &at, cx);
            }),
        },
    ]
}

/// Bug 详情弹窗头部判定（ui-usage §5）：头部元素集合恰为 {标题, 状态 chip,
/// 关闭 ×}——chip 与标题同行且在其右方，chip 与 × 的水平间距 ≥ DIALOG_HEAD_GAP。
fn expect_bug_dialog_header() -> Step {
    Step::ExpectState(Box::new(|_: &forge_ui::Studio, window, _: &App| {
        let title = window.find(eid("detail-title"));
        let chip = window.find(eid("detail-status"));
        let close = window
            .find_all(eid("close"))
            .into_iter()
            .rfind(gpui_kit::test::ElementSnapshot::visible)
            .expect("关闭 × 应在场");
        assert!(title.visible(), "头部标题应在场");
        assert!(chip.visible(), "头部状态 chip 应在场");
        assert!(close.visible(), "头部关闭 × 应在场");
        assert!(
            window.try_find(eid("detail-badge")).is_none(),
            "头部不应再有 badge：元素集合恰为 {{标题, 状态 chip, 关闭 ×}}"
        );
        assert_same_row(chip.bounds(), title.bounds(), "状态 chip 与标题");
        assert_right_of(chip.bounds(), title.bounds(), "状态 chip 与标题");
        let gap = close.bounds().origin.x - (chip.bounds().origin.x + chip.bounds().size.width);
        assert!(
            gap >= px(DIALOG_HEAD_GAP),
            "状态 chip 与关闭 × 间距应 ≥ {DIALOG_HEAD_GAP}px，实测 {gap:?}"
        );
    }))
}

fn dialog_bug_id(studio: &forge_ui::Studio, cx: &App) -> String {
    ledger_view(studio, cx)
        .detail()
        .expect("详情已装载")
        .card
        .row
        .id
        .clone()
}

/// 标题领头（uuid 降为次行次要信息），id 复制按钮在场、错误类型留在元信息表。
fn expect_id_and_error_type_split() -> Step {
    Step::ExpectState(Box::new(|studio, window, cx| {
        let bug = ledger_view(studio, cx)
            .detail()
            .expect("详情已装载")
            .card
            .row
            .clone();
        assert_eq!(
            text_under(window, "detail-title"),
            bug.summary,
            "标题应以摘要领头（uuid 不作标题）"
        );
        assert_eq!(
            text_under(window, "detail-headline"),
            format!("Bug {}", forge_ui::common::labels::short_id(&bug.id)),
            "uuid 应降为首行次要信息（短标识）"
        );
        assert_eq!(
            text_under(window, "detail-value-0"),
            "race-condition",
            "错误类型应留在元信息表第 0 行"
        );
        assert!(
            window
                .try_find(eid("detail-copy"))
                .is_some_and(|copy| copy.visible()),
            "id 复制按钮应在场"
        );
    }))
}

/// 点击复制后剪贴板内容 == Bug id；剪贴板不可读走显式降级（notes 注明）。
fn expect_bug_id_copied() -> Step {
    Step::ExpectState(Box::new(|studio, _, cx| {
        let bug_id = dialog_bug_id(studio, cx);
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            let degrade_requested = std::env::var_os("FORGE_VISUAL_CLIPBOARD_DEGRADE").is_some();
            assert!(
                degrade_requested,
                "ledger-dialog-root: 剪贴板不可读，剪贴板断言未执行；确认环境后设 FORGE_VISUAL_CLIPBOARD_DEGRADE=1 显式降级"
            );
            eprintln!(
                "ledger-dialog-root: 剪贴板不可读，FORGE_VISUAL_CLIPBOARD_DEGRADE 生效，回退为复制按钮在场断言"
            );
            return;
        };
        assert_eq!(text, bug_id, "剪贴板内容应等于 Bug id");
    }))
}

/// 疑似位置入正文段（段序在四个必填段之后）。
fn expect_suspected_in_body() -> Step {
    Step::ExpectState(Box::new(|_, window, _| {
        for ix in 0..5 {
            assert!(
                window.find(eid(format!("detail-section-{ix}"))).visible(),
                "正文第 {ix} 段应在场（描述/触发/预期/实际/疑似位置）"
            );
        }
        assert!(
            text_under(window, "detail-section-4").contains("ledger.rs"),
            "疑似位置段应显示夹具路径，实测 {:?}",
            text_under(window, "detail-section-4")
        );
    }))
}

/// 链根详情（ui-usage §1.3）：Wide 800 无 footer、元信息九行中文、链根「无 · 链根」
/// 不可点、首发任务可点、正文段有则显示；id 与错误类型分两处且 id 可复制。
fn dialog_root_scenario() -> Scenario {
    let mut steps = vec![build_dialog_fixture()];
    steps.extend(nav_to_ledger());
    steps.extend(show_all_status(all_rows_settled));
    steps.extend(row_steps("翻到链根所在分页", "弹窗链根缺陷"));
    steps.extend([
        click_bug_row("弹窗链根缺陷"),
        settle_dialog_open("链根详情弹窗入场"),
        expect_bug_dialog_header(),
        expect_id_and_error_type_split(),
        Step::ExpectState(Box::new(|studio, window, cx| {
            let page = ledger_view(studio, cx);
            let detail = page.detail().expect("链根详情已装载");
            let row = &detail.card.row;
            let bug_id = row.id.clone();
            assert_eq!(page.dialog(), Some(bug_id.as_str()), "弹窗 target = 链根");
            assert!(row.recurrence_of.is_none(), "夹具链根应无前序");
            let surface = dialog_surface(window).expect("弹窗 surface 应在场");
            let width = surface.size.width.as_f32();
            assert!(
                (795.0..=805.0).contains(&width),
                "详情弹窗应宽 800：实测 {width}"
            );
            for ix in 0..9 {
                assert!(
                    window.find(eid(format!("detail-key-{ix}"))).visible(),
                    "元信息第 {ix} 行键应在场"
                );
                assert!(
                    window.find(eid(format!("detail-value-{ix}"))).visible(),
                    "元信息第 {ix} 行值应在场"
                );
            }
            assert!(
                window.try_find(eid("detail-key-9")).is_none(),
                "疑似位置出元信息表后元信息恰九行"
            );
            assert!(window.find(eid("detail-headline")).visible(), "摘要标题行应在场");
            assert!(
                window.find(eid("detail-link-1")).visible(),
                "首发任务应为可点链接"
            );
            assert!(
                window.try_find(eid("detail-link-2")).is_none(),
                "链根前序「无 · 链根」不应可点"
            );
            expect_suspected_in_body();
            assert!(
                window.try_find(eid("detail-section-5")).is_none(),
                "链根未修复不应显示修复方案段"
            );
            assert!(
                window.try_find(eid("detail-action")).is_none(),
                "详情弹窗不应有 footer 动作"
            );
        })),
        Step::Snapshot("ledger-dialog-root"),
        click("复制 Bug id", id("detail-copy")),
        expect_bug_id_copied(),
        Step::Keystrokes { text: "escape" },
        settle_dialog_closed("Esc 关闭弹窗（关闭路径仍有效）"),
        click_bug_row("弹窗链根缺陷"),
        settle_dialog_open("链根详情弹窗重开"),
    ]);
    steps.extend(click_dialog_close());
    steps.extend([settle_dialog_closed("× 关闭弹窗（关闭路径仍有效）")]);
    scenario_at(WALKTHROUGH_SIZE, "ledger-dialog-root", steps)
}

/// 复发环详情：前序 Bug pill 可点，点击后同弹窗换 target 到链根（缓存命中不重拉）。
fn dialog_chain_scenario() -> Scenario {
    let mut steps = vec![build_dialog_fixture()];
    steps.extend(nav_to_ledger());
    steps.extend(show_all_status(all_rows_settled));
    steps.extend(row_steps("翻到复发环所在分页", "弹窗复发一环"));
    steps.extend([
        click_bug_row("弹窗复发一环"),
        settle_dialog_open("复发环详情弹窗入场"),
        Step::ExpectState(Box::new(|studio, window, cx| {
            let page = ledger_view(studio, cx);
            let detail = page.detail().expect("复发环详情已装载");
            assert!(
                detail.card.row.recurrence_of.as_deref()
                    == Some(fixture_bug_id("弹窗链根缺陷").as_str()),
                "夹具前序应指向链根"
            );
            assert_eq!(
                detail.card.row.fix_approach.as_deref(),
                Some("夹具修复方案"),
                "夹具已修复应带修复方案"
            );
            assert!(
                window.find(eid("detail-link-2")).visible(),
                "非链根前序 pill 应可点"
            );
            assert!(
                window.find(eid("detail-section-4")).visible(),
                "已修复应显示修复方案段"
            );
        })),
        Step::Snapshot("ledger-dialog-chain"),
        // 弹窗入场动画期间 pill 仍在位移：直接点会落在动画途中坐标上
        // （全量跑实测 settle 不收敛）。先等 pill 位置两帧稳定再点。
        settle_stable("弹窗入场动画收敛（前序 pill 位置稳定）", "detail-link-2"),
        click("前序 Bug pill", id("detail-link-2")),
        settle_when("同弹窗换 target 到链根", |studio, window, cx| {
            let root_id = fixture_bug_id("弹窗链根缺陷");
            let page = ledger_view(studio, cx);
            page.dialog() == Some(root_id.as_str())
                && page
                    .detail()
                    .is_some_and(|detail| detail.card.row.id == root_id)
                && dialog_surface(window).is_some()
        }),
        Step::ExpectState(Box::new(|studio, window, cx| {
            let page = ledger_view(studio, cx);
            let detail = page.detail().expect("链根详情已装载");
            let root_id = fixture_bug_id("弹窗链根缺陷");
            assert_eq!(
                detail.card.row.id, root_id,
                "点击前序 pill 后详情应为链根"
            );
            assert!(
                detail.card.row.recurrence_of.is_none(),
                "换 target 后为链根（无前序）"
            );
            assert!(
                window.try_find(eid("detail-link-2")).is_none(),
                "换 target 后链根前序不可点"
            );
        })),
        Step::Snapshot("ledger-dialog-chain-root"),
        Step::Keystrokes { text: "escape" },
        settle_dialog_closed("场景收尾关闭弹窗"),
    ]);
    scenario_at(WALKTHROUGH_SIZE, "ledger-dialog-chain", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        charts_scenario(),
        overflow_scenario(),
        chart_filtered_scenario(),
        filterbar_scenario(),
        multiselect_scenario(),
        table_p1_scenario(),
        table_p2_scenario(),
        table_pagesize_scenario(),
        dialog_root_scenario(),
        dialog_chain_scenario(),
        table_empty_scenario(),
    ]
}

/// 图表点击筛选（ui-usage §1.1 点击语义）：弧段/图例/柱 → 同一份筛选 state，
/// 再点取消、任何点击回第 1 页、选中项高亮其余压暗、tooltip 带百分比。
fn chart_filtered_scenario() -> Scenario {
    let mut steps = vec![build_filters_fixture()];
    steps.extend(nav_to_ledger());
    steps.extend(show_all_status(all_rows_settled));
    steps.extend([
        go_to_page(2),
        settle_filter("全表翻到第 2 页", |filter| filter.page == 2),
        click_chart_point("ledger-donut-status-pie", 10.0, -26.0),
        settle_filter("点待修复弧段 → 状态筛选生效且回第 1 页", |filter| {
            filter.status.as_deref() == Some("open") && filter.page == 1
        }),
        legend_highlight_evidence(),
        click("待修复图例（再点取消）", id("ledger-donut-status-legend-0")),
        settle_filter("再点图例取消状态筛选", |filter| filter.status.is_none()),
        click("复发图例", id("ledger-donut-recurrence-legend-0")),
        settle_filter("点复发图例 → 复发筛选生效且回第 1 页", |filter| {
            filter.recurrence_only && filter.page == 1
        }),
        click("复发图例（再点取消）", id("ledger-donut-recurrence-legend-0")),
        settle_filter("再点复发图例取消复发筛选", |filter| !filter.recurrence_only),
        click_type_row("clippy"),
        settle_filter("点行 → clippy 加入类型多选且回第 1 页", |filter| {
            filter.error_types == std::collections::BTreeSet::from(["clippy".to_owned()])
                && filter.page == 1
        }),
        Step::ExpectState(Box::new(|studio, _, cx| {
            assert_eq!(
                ledger_view(studio, cx).selected_error_types(cx),
                vec!["clippy".to_owned()],
                "行点击应与类型多选选中值双向同步"
            );
        })),
        Step::ExpectState(Box::new(|studio, window, cx| {
            // tooltip 取证基线：悬停前行（整帧校验和 + 数值单元格采样网格）。
            let index = type_row_index("clippy", studio, cx);
            TOOLTIP_VALUE_INDEX.set(index);
            let value = window
                .find(eid(format!("ledger-type-chart-value-{index}")))
                .bounds();
            TOOLTIP_PROBE.with(|probe| {
                *probe.borrow_mut() = Some(tooltip_probe_capture(window, value));
            });
        })),
        hover_type_label("clippy"),
        sample_when("tooltip 已绘制且数值单元格未被覆盖", |window, _cx| {
            // tooltip 不遮挡数值：tooltip 已绘制（整帧像素变化）
            // 且数值单元格采样网格与悬停前一致。官方 managed tooltip 有显示延迟且不注册
            // 可查询元素，vendor 同以像素判定在场，故在轮询窗口内同时判两件事。
            let Some(baseline) = TOOLTIP_PROBE.with(|probe| probe.borrow().clone()) else {
                return false;
            };
            let Some(value) = window
                .try_find(eid(format!(
                    "ledger-type-chart-value-{}",
                    baseline_value_index()
                )))
                .map(|snapshot| snapshot.bounds())
            else {
                return false;
            };
            let after = tooltip_probe_capture(window, value);
            after.frame_checksum != baseline.frame_checksum
                && after.value_grid == baseline.value_grid
        }),
        Step::Snapshot("ledger-chart-filtered"),
        click_type_row("clippy"),
        settle_filter("再点行 → clippy 移出类型多选", |filter| {
            filter.error_types.is_empty()
        }),
    ]);
    scenario_at(WALKTHROUGH_SIZE, "ledger-chart-filtered", steps)
}

/// 筛选条（ui-usage §1.2）：卡头计数、状态分段顺序、复发链按钮、搜索框 220px。
fn filterbar_scenario() -> Scenario {
    let mut steps = vec![build_filters_fixture()];
    steps.extend(nav_to_ledger());
    steps.extend([
        settle_filter("台账进页默认筛选 = 待修复", |filter| {
            *filter == LedgerFilter::default()
        }),
        sample_when("状态分段顺序收敛（标签与排布）", |window, _cx| {
            let expected = ["全部", "待修复", "已修复", "无法复现", "已关闭"];
            let mut last_x = f32::MIN;
            for (index, label) in expected.iter().enumerate() {
                let tab = window
                    .within(eid("ledger-status-seg"))
                    .find(ElementId::Integer(index as u64));
                if tab.label() != Some(*label) {
                    return false;
                }
                let x = tab.bounds().left().as_f32();
                if x <= last_x {
                    return false;
                }
                last_x = x;
            }
            true
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            let title = window
                .try_find(eid("ledger-card-title"))
                .expect("卡头「Bug 列表」应在场");
            assert!(title.visible(), "卡头标题应可见");
            let count = window
                .try_find(eid("ledger-total"))
                .expect("卡头「共 N 条」应在场");
            assert!(count.visible(), "卡头计数应可见");
            let recurrence = window.find(eid("ledger-recurrence-btn"));
            let label = recurrence.label().unwrap_or_default();
            assert!(
                label.starts_with("仅看复发链 (") && label.ends_with(')'),
                "「仅看复发链 (n)」按钮文案不符：{label:?}"
            );
            assert!(
                window.find(eid("ledger-type-combobox")).visible(),
                "错误类型多选应在场"
            );
        })),
        Step::ExpectWidth {
            element: "ledger-search-wrap",
            min: px(219.),
            max: px(221.),
        },
        click("全部分段", segment("ledger-status-seg", 0)),
        settle_filter("分段切全部", |filter| filter.status.is_none()),
        click("待修复分段", segment("ledger-status-seg", 1)),
        settle_when(
            "分段切待修复且回第 1 页、全表与统计按筛选收敛",
            |studio, _, cx| {
                let page = ledger_view(studio, cx);
                if page.filter().status.as_deref() != Some("open") || page.filter().page != 1 {
                    return false;
                }
                let (Some(stats), Some(total)) = (page.stats(), page.total()) else {
                    return false;
                };
                let open = stats.by_status.get(&BugStatus::Open).copied().unwrap_or(0);
                open > 0 && total == open
            },
        ),
        Step::ExpectState(Box::new(|studio, _, cx| {
            let page = ledger_view(studio, cx);
            let open = page
                .stats()
                .and_then(|stats| stats.by_status.get(&BugStatus::Open).copied())
                .unwrap_or(0);
            let total = page.total().expect("台账已装载");
            assert!(
                open > 0 && total == open,
                "卡头「共 N 条」按当前筛选：total {total} ≠ 待修复 {open}"
            );
        })),
        Step::Snapshot("ledger-filterbar"),
    ]);
    scenario_at(WALKTHROUGH_SIZE, "ledger-filterbar", steps)
}

/// 错误类型多选（gpui-kit Combobox multiple）：combobox 内部行未注册 test 路径，走查按
/// 容器几何开面板、键盘游标选项；断言勾选即生效回第 1 页、已选后仍可加选第二项
/// （选项面不随类型筛选收敛），PNG 截图目检 `name (n)` 行与触发器文案。
fn multiselect_scenario() -> Scenario {
    let mut steps = vec![build_filters_fixture()];
    steps.extend(nav_to_ledger());
    steps.extend([
        click_type_trigger(),
        Step::Keystrokes { text: "down" },
        Step::Keystrokes { text: "enter" },
        settle_when("键盘选中首项即生效且回第 1 页", |studio, _, cx| {
            let page = ledger_view(studio, cx);
            let first = sorted_error_types(page.stats()).first().cloned();
            page.filter().error_types.len() == 1
                && page.filter().error_types.first() == first.as_ref()
                && page.filter().page == 1
        }),
        Step::Snapshot("ledger-multiselect-open"),
        Step::Keystrokes { text: "escape" },
        click_type_trigger(),
        Step::Keystrokes { text: "down" },
        Step::Keystrokes { text: "enter" },
        settle_when("已选后仍可加选第二项", |studio, _, cx| {
            let page = ledger_view(studio, cx);
            // 选中集是 BTreeSet：迭代序恒为字典序，与 count 序的选项序不可比，只对集合相等。
            let expected: std::collections::BTreeSet<String> = sorted_error_types(page.stats())
                .into_iter()
                .take(2)
                .collect();
            page.filter().error_types == expected
        }),
        Step::Snapshot("ledger-multiselect"),
    ]);
    scenario_at(WALKTHROUGH_SIZE, "ledger-multiselect", steps)
}
