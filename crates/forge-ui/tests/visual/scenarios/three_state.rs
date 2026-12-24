//! 三态走查（ui-shape §0.5）：注入缝换入慢读 / 失败读模型 →
//! 真实入口进台账页 → 装载中断言骨架在场且空态文本不在场；读失败断言
//! 错误条与重试按钮在场，恢复读模型后点重试回到数据态。

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use forge_dispatch::studio_read::{
    AttemptPage, AttemptPageInput, BugIdInput, BugListPage, BugStats, BugStatsInput,
    GetBugResponse, ListBugsInput, MilestoneView, MilestoneViewInput, OverviewInput,
    OverviewSummary, ProjectInput, ProjectTree, ProjectTreeInput, ReadError, RoadmapXray,
    RoadmapXrayInput, ShellStatus, ShellStatusInput, SpecCardPage, SpecCardsInput, SpecDetailCard,
    SpecDetailInput, StudioReader, TaskDetailCard, TaskDetailCardInput, WorkerCard, WorkerDetail,
    WorkerDetailInput,
};
use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::pages::project::ledger::LedgerPage;
use forge_ui::studio_read::{SharedReader, StudioReaderHandle};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, SharedString};

use crate::harness::{Scenario, Step, settle_when};
use crate::scenarios::ledger::project_entry;
use crate::scenarios::support::{WALKTHROUGH_SIZE, click, page_of, scenario_at};

fn eid(name: impl Into<SharedString>) -> ElementId {
    ElementId::from(name.into())
}

/// bug 读面注入模式：0 = 直通，1 = typed 失败，2 = 慢读（睡眠后直通）。
static BUG_READ_MODE: AtomicU8 = AtomicU8::new(0);

const BUG_READ_SLOW_MS: u64 = 1200;

fn injected_failure(on: &'static str) -> ReadError {
    ReadError::InvalidField {
        on,
        detail: "走查注入 bug 读面失败".to_owned(),
    }
}

/// 注入缝：只拦 `bug_stats` / `bug_list`（按 `BUG_READ_MODE`），其余读面代理
/// 真实读模型——左树与导航读面保持可用，页面三态可在真实入口下走查。
struct BugGateReader {
    inner: SharedReader,
}

impl BugGateReader {
    fn gate<T>(
        on: &'static str,
        read: impl FnOnce() -> Result<T, ReadError>,
    ) -> Result<T, ReadError> {
        match BUG_READ_MODE.load(Ordering::Relaxed) {
            1 => Err(injected_failure(on)),
            2 => {
                std::thread::sleep(std::time::Duration::from_millis(BUG_READ_SLOW_MS));
                read()
            }
            _ => read(),
        }
    }
}

impl StudioReader for BugGateReader {
    fn shell_status(&self, input: &ShellStatusInput) -> Result<ShellStatus, ReadError> {
        self.inner.shell_status(input)
    }
    fn overview_summary(&self, input: &OverviewInput) -> Result<OverviewSummary, ReadError> {
        self.inner.overview_summary(input)
    }
    fn spec_cards(&self, input: &SpecCardsInput) -> Result<SpecCardPage, ReadError> {
        self.inner.spec_cards(input)
    }
    fn project_tree(&self, input: &ProjectTreeInput) -> Result<ProjectTree, ReadError> {
        self.inner.project_tree(input)
    }
    fn roadmap_xray(&self, input: &RoadmapXrayInput) -> Result<RoadmapXray, ReadError> {
        self.inner.roadmap_xray(input)
    }
    fn milestone_view(&self, input: &MilestoneViewInput) -> Result<MilestoneView, ReadError> {
        self.inner.milestone_view(input)
    }
    fn spec_detail_card(&self, input: &SpecDetailInput) -> Result<SpecDetailCard, ReadError> {
        self.inner.spec_detail_card(input)
    }
    fn task_detail_card(&self, input: &TaskDetailCardInput) -> Result<TaskDetailCard, ReadError> {
        self.inner.task_detail_card(input)
    }
    fn active_workers(&self, input: &ProjectInput) -> Result<Vec<WorkerCard>, ReadError> {
        self.inner.active_workers(input)
    }
    fn worker_detail(&self, input: &WorkerDetailInput) -> Result<WorkerDetail, ReadError> {
        self.inner.worker_detail(input)
    }
    fn list_attempts(&self, input: &AttemptPageInput) -> Result<AttemptPage, ReadError> {
        self.inner.list_attempts(input)
    }
    fn bug_stats(&self, input: &BugStatsInput) -> Result<BugStats, ReadError> {
        Self::gate("BugStatsInput", || self.inner.bug_stats(input))
    }
    fn bug_list(&self, input: &ListBugsInput) -> Result<BugListPage, ReadError> {
        Self::gate("ListBugsInput", || self.inner.bug_list(input))
    }
    fn bug_detail(&self, input: &BugIdInput) -> Result<GetBugResponse, ReadError> {
        self.inner.bug_detail(input)
    }
}

fn set_bug_gate(mode: u8) -> Step {
    Step::Act {
        describe: "注入缝换入 bug 读面门控读模型（慢读 / 失败）",
        action: Box::new(move |_, _, cx| {
            let inner = Arc::clone(&cx.global::<StudioReaderHandle>().0);
            cx.set_global(StudioReaderHandle(Arc::new(BugGateReader { inner })));
            BUG_READ_MODE.store(mode, Ordering::Relaxed);
        }),
    }
}

fn restore_production_reader() -> Step {
    Step::Act {
        describe: "恢复生产读模型并把注入缝切回直通",
        action: Box::new(|_, _, cx| {
            BUG_READ_MODE.store(0, Ordering::Relaxed);
            cx.set_global(StudioReaderHandle(production_reader()));
        }),
    }
}

fn production_reader() -> SharedReader {
    forge_ui::studio_read::production_reader(&catalog::forge_home())
}

/// 真实入口链（不含装载收敛）：末步停在台账页已挂载、读面仍在途的状态，
/// 供骨架 / 失败态断言在装载窗口内取样。
fn nav_to_ledger_unsettled() -> Vec<Step> {
    vec![
        click("侧栏项目管理入口", project_entry()),
        settle_when("侧栏切至概览页", |studio, _, _| {
            studio.current_page() == PageId::Overview
        }),
        settle_when("左树台账行出现", |_, window, _| {
            window.try_find(eid("tree-ledger")).is_some()
        }),
        click("Bug 台账行", crate::harness::id("tree-ledger")),
        settle_when("切至台账页", |studio, _, _| {
            studio.current_page() == PageId::Ledger
        }),
    ]
}

fn ledger_page_of<'a>(
    studio: &'a forge_ui::Studio,
    cx: &'a App,
) -> &'a LedgerPage {
    page_of(studio, PageId::Ledger)
        .downcast::<LedgerPage>()
        .expect("台账页视图类型不符")
        .read(cx)
}

/// 装载中显示骨架、不显示空态。
fn ledger_slow_scenario() -> Scenario {
    let mut steps = vec![set_bug_gate(2)];
    steps.extend(nav_to_ledger_unsettled());
    steps.extend([
        settle_when("装载中骨架在场且空态文本不在场", |_, window, _| {
            let skeleton_visible = window
                .try_find(eid("ledger-skeleton"))
                .is_some_and(|el| el.visible());
            let empty_text_absent = !gpui_kit::base::test_support::texts(window)
                .into_iter()
                .filter(gpui_kit::base::test_support::TextSnapshot::visible)
                .any(|text| text.text().contains("没有登记过缺陷"));
            skeleton_visible && empty_text_absent
        }),
        // 装载窗口内直呼落图：骨架页整帧处于布局过渡（图表退场/骨架入场），
        // settle_render 2s 内不收敛，Step::Snapshot 会超时判红——取证用未验证帧。
        Step::Act {
            describe: "装载中骨架直呼落图（未验证帧取证）",
            action: Box::new(|_, window, cx| {
                crate::harness::snapshot(
                    window,
                    cx,
                    &crate::harness::output_dir().join("three-state-ledger-slow"),
                    "three-state-ledger-slow",
                    "three-state-ledger-skeleton",
                );
            }),
        },
        settle_when("慢读完成（读面已装载）", |studio, _, cx| {
            ledger_page_of(studio, cx).is_loaded()
        }),
        restore_production_reader(),
        Step::Snapshot("three-state-ledger-slow"),
    ]);
    scenario_at(WALKTHROUGH_SIZE, "three-state-ledger-slow", steps)
}

/// 读失败显示错误条与重试；恢复读模型后点重试回数据态。
fn ledger_read_failure_scenario() -> Scenario {
    let mut steps = vec![set_bug_gate(1)];
    steps.extend(nav_to_ledger_unsettled());
    steps.extend([
        settle_when("读失败态收敛（错误条在场）", |_, window, _| {
            window
                .try_find(eid("ledger-failure"))
                .is_some_and(|el| el.visible())
        }),
        Step::ExpectState(Box::new(|_studio, window, _| {
            let failure = window
                .try_find(eid("ledger-failure"))
                .expect("读失败错误条应在场");
            assert!(
                failure.bounds().size.width > gpui_kit::px(0.),
                "错误条应有布局尺寸，实测 {:?}",
                failure.bounds()
            );
            let retry = window
                .try_find(eid("ledger-retry"))
                .expect("读失败应带重试按钮");
            assert!(
                retry.visible() && retry.bounds().size.width > gpui_kit::px(0.),
                "重试按钮应在场可见"
            );
            assert!(
                window.try_find(eid("ledger-skeleton")).is_none(),
                "读失败态不应渲染骨架（三态互斥）"
            );
            let empty_text_absent = !gpui_kit::base::test_support::texts(window)
                .into_iter()
                .filter(gpui_kit::base::test_support::TextSnapshot::visible)
                .any(|text| text.text().contains("没有登记过缺陷"));
            assert!(empty_text_absent, "读失败不应落空态文案");
        })),
        // 错误条在场窗口内直呼落图：末帧 Snapshot 落在重试恢复后，捕不到错误条。
        Step::Act {
            describe: "读失败错误条直呼落图（未验证帧取证）",
            action: Box::new(|_, window, cx| {
                crate::harness::snapshot(
                    window,
                    cx,
                    &crate::harness::output_dir().join("three-state-ledger-read-failure"),
                    "three-state-ledger-read-failure",
                    "three-state-ledger-failure",
                );
            }),
        },
        restore_production_reader(),
        click("读失败「重试」按钮", crate::harness::id("ledger-retry")),
        settle_when("重试后读面恢复（已装载）", |studio, _, cx| {
            ledger_page_of(studio, cx).is_loaded()
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                window.try_find(eid("ledger-failure")).is_none(),
                "恢复后不应残留错误条"
            );
            let data_or_empty = window.try_find(eid("ledger-table-wrap")).is_some()
                || window.try_find(eid("ledger-table-empty")).is_some();
            assert!(
                data_or_empty,
                "恢复后应回表体或整页空态（空库），而非错误条"
            );
        })),
        Step::Snapshot("three-state-ledger-read-failure"),
    ]);
    scenario_at(WALKTHROUGH_SIZE, "three-state-ledger-read-failure", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![ledger_slow_scenario(), ledger_read_failure_scenario()]
}
