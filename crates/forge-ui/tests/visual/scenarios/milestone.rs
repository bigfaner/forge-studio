//! 里程碑视图走查（ui-usage §2 / spec G2 AC）：左树里程碑行进入（真实入口）、
//! 页头卡（标题、备注、MiniBar、n/m AC、状态 pill）、「承接的 Roadmap AC」行
//! 列表、「AC ↔ Spec」两列连线（1.15fr / 0.95fr，列距 56）、「相关 Bug」无
//! Bug 不渲染 / 有则成卡。夹具复用 xray 夹具（模块 AC 里程碑 + 挂链 spec +
//! 已结算任务），Bug 经生产写径补记。

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use forge_dispatch::studio_read::{
    AttemptPage, AttemptPageInput, BugIdInput, BugListPage, BugStats, BugStatsInput,
    GetBugResponse, ListBugsInput,
    MilestoneView, MilestoneViewInput, OverviewInput,
    OverviewSummary, ProjectInput, ProjectTree, ProjectTreeInput, ReadError, RoadmapXray,
    RoadmapXrayInput, ShellStatus, ShellStatusInput, SpecCardPage, SpecCardsInput, SpecDetailCard,
    SpecDetailInput, StudioReader, TaskDetailCard, TaskDetailCardInput, WorkerCard, WorkerDetail,
    WorkerDetailInput,
};
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::service::{BugService, RecordBugInput, SessionContext};
use forge_ui::catalog;
use forge_ui::pages::NavTarget;
use forge_ui::pages::PageId;
use forge_ui::pages::project::milestone::{MilestonePage, MilestoneState};
use forge_ui::studio_read::{SharedReader, StudioReaderHandle, production_reader};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, px};

use crate::harness::{Expect, Scenario, Step, expect_pixel, settle_when};
use crate::scenarios::support::click;
use crate::scenarios::xray::{
    RM_SLUG, XRAY_SIZE, anchor, ensure_fixture, named, navigate_overview, park_pointer,
    reload_overview_tree,
};

const BUG_SUMMARY: &str = "里程碑走查缺陷";
const WIRE_IDLE: crate::harness::Rgb = (0xcb, 0xd5, 0xe1);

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
            message: "走查夹具 runner 不会执行外部命令".to_owned(),
            timed_out: false,
        })
    }
}

fn injected_read_failure(on: &'static str) -> ReadError {
    ReadError::InvalidField {
        on,
        detail: "走查注入里程碑读失败".to_owned(),
    }
}

/// 注入缝读数：`milestone_view` 调用次数（重试点击后应递增 = 重新拉数据）。
static MILESTONE_VIEW_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// 注入缝：仅 `milestone_view` 失败，其余读面代理真实读模型——左树等导航读面
/// 保持可用，页面读失败态与重试恢复可在真实入口下走查。
struct MilestoneFailReader {
    inner: SharedReader,
}

impl StudioReader for MilestoneFailReader {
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
    fn milestone_view(&self, _: &MilestoneViewInput) -> Result<MilestoneView, ReadError> {
        MILESTONE_VIEW_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Err(injected_read_failure("MilestoneViewInput"))
    }
    fn spec_detail_card(&self, input: &SpecDetailInput) -> Result<SpecDetailCard, ReadError> {
        self.inner.spec_detail_card(input)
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
    fn task_detail_card(&self, input: &TaskDetailCardInput) -> Result<TaskDetailCard, ReadError> {
        self.inner.task_detail_card(input)
    }
    fn bug_stats(&self, input: &BugStatsInput) -> Result<BugStats, ReadError> {
        self.inner.bug_stats(input)
    }
    fn bug_list(&self, input: &ListBugsInput) -> Result<BugListPage, ReadError> {
        self.inner.bug_list(input)
    }
    fn bug_detail(&self, input: &BugIdInput) -> Result<GetBugResponse, ReadError> {
        self.inner.bug_detail(input)
    }
}

/// 里程碑页状态读数（页面视图按 seed 分流到 MilestonePage）。
fn milestone_state<'a>(studio: &'a forge_ui::Studio, cx: &'a App) -> &'a MilestoneState {
    let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
    let page = view
        .downcast::<MilestonePage>()
        .expect("里程碑页视图类型不符");
    page.read(cx).milestone()
}

/// 里程碑树行进入页面（左树真实入口：caret 展开 → 里程碑行点击）。
fn open_milestone() -> Vec<Step> {
    vec![
        Step::Act {
            describe: "生产写径构造透视夹具（幂等）",
            action: Box::new(|_, _, _| ensure_fixture()),
        },
        park_pointer(),
        navigate_overview(),
        reload_overview_tree(),
        settle_when("左树 Roadmap 行收敛（夹具数据已读入左树）", |_, window, _| {
            window.try_find(named("tree-rm-xr-rm")).is_some()
        }),
        click("Roadmap 卡 caret（展开里程碑子树）", anchor("tree-caret-rm-xr-rm")),
        settle_when("左树里程碑行入场", |_, window, _| {
            window.try_find(named("tree-ms-xr-rm-1")).is_some()
        }),
        click(
            "左树里程碑行（真实入口，不 goto_page）",
            anchor("tree-ms-xr-rm-1"),
        ),
        settle_when("里程碑视图装配收敛（读面束已装载）", |studio, _, cx| {
            milestone_state(studio, cx).data.is_some()
        }),
    ]
}

/// 页头四件套在场且有尺寸，树宽 224；「相关 Bug」无 Bug 时不渲染；
/// 备注显示与读面 note 数据一致（显示 = 生效态）。
fn expect_header_no_bugs() -> Expect {
    Box::new(|studio, window, cx| {
        for id in [
            "ms-title",
            "ms-bar",
            "ms-ac-count",
            "ms-status-pill",
            "ms-rm-card",
            "ms-link-card",
            "card-修订记录",
        ] {
            let bounds = window.find(named(id)).bounds();
            assert!(
                bounds.size.width > px(0.) && bounds.size.height > px(0.),
                "页头卡元素 {id} 应在场且有尺寸，实测 {bounds:?}"
            );
        }
        // 页头状态胶囊全走词表：英文内核值 pill 不在场。
        for token in [
            "tag-completed",
            "tag-in-progress",
            "tag-blocked",
            "tag-unmet",
            "tag-in_progress",
            "tag-waiting_acceptance",
        ] {
            assert!(
                window.try_find(named(token)).is_none(),
                "里程碑卡头不应出现英文内核值状态胶囊 {token}"
            );
        }
        let note = milestone_state(studio, cx)
            .data
            .as_ref()
            .and_then(|bundle| bundle.head.note.clone());
        assert_eq!(
            window.try_find(named("ms-note")).is_some(),
            note.is_some(),
            "备注行显示应与读面 note 一致（fixture 无备注则不渲染）"
        );
        let rail = window.find(named("tree-rail")).bounds();
        assert!(
            rail.size.width >= px(220.) && rail.size.width <= px(228.),
            "左树宽应 224（224/1fr 两栏），实测 {}",
            rail.size.width
        );
        let bar = window.find(named("ms-bar")).bounds();
        assert!(
            (bar.size.width - px(58.)).abs() < px(1.) && (bar.size.height - px(5.)).abs() < px(1.),
            "MiniBar 应为原型 58×5（含亚像素取整），实测 {bar:?}"
        );
        assert!(
            window.try_find(named("ms-bug-card")).is_none(),
            "下属 Spec 无 Bug 时「相关 Bug」卡不应渲染"
        );
    })
}

fn expect_roadmap_ac_rows() -> Expect {
    Box::new(|_, window, _| {
        let sub = window.find(named("ms-rm-count")).bounds();
        assert!(sub.size.width > px(0.), "卡头 sub（slug · 条数）应在场");
        // 行标识 = 序号（1 起，ui-usage §3.1）：行 id 由序号派生，不再含 AC id。
        let row = window.find(named("ms-rm-row-1")).bounds();
        assert!(
            row.size.width > px(0.) && row.size.height > px(0.),
            "承接的 Roadmap AC 序号行 1 应在场"
        );
        assert!(
            window.try_find(named("ms-rm-row-R-AC1")).is_none(),
            "AC 行标识退役 AC id（R-AC1），只保留序号"
        );
    })
}

/// 「AC ↔ Spec」两列比例 1.15fr / 0.95fr（合计扣列距后按 fr 分配）与列距 56；
/// 卡头下无列头行，节点卡与卡边线保持 px 14 / py 4 内边距。
fn expect_link_grid() -> Expect {
    Box::new(|_, window, _| {
        for gone in ["ms-col-head-1", "ms-col-head-2"] {
            assert!(
                window.try_find(named(gone)).is_none(),
                "{gone}：卡头下不再渲染列头行，条数由卡头 sub 承载"
            );
        }
        let card = window.find(named("ms-link-card")).bounds();
        let sub = window.find(named("ms-link-count")).bounds();
        let left = window.find(named("ms-node-1000000")).bounds();
        let right = window.find(named("ms-node-2000000")).bounds();
        assert!(
            left.origin.x >= card.origin.x + px(14.) - px(1.),
            "节点卡左缘应距卡左缘 ≥ 14：left={left:?} card={card:?}"
        );
        assert!(
            right.origin.x + right.size.width <= card.origin.x + card.size.width - px(14.) + px(1.),
            "右列节点卡右缘应距卡右缘 ≥ 14：right={right:?} card={card:?}"
        );
        assert!(
            left.origin.y >= sub.origin.y + sub.size.height + px(8.),
            "节点卡顶部应在卡头下边线以下（卡头 py 8 + 网格 py 4）：left={left:?} sub={sub:?}"
        );
        let gap = right.origin.x - (left.origin.x + left.size.width);
        assert!(
            (gap - px(56.)).abs() < px(2.),
            "两列列距应 56，实测 {gap:?}"
        );
        let ratio = left.size.width / right.size.width;
        let expected = 1.15 / 0.95;
        assert!(
            (ratio - expected).abs() < expected * 0.05,
            "两列宽比应 1.15/0.95 ≈ {expected:.4}，实测 {ratio:.4}（左 {left:?} 右 {right:?}）"
        );
        let module = window.find(named("ms-module-id-0")).bounds();
        let spec_slug = window.find(named("ms-spec-slug-0")).bounds();
        assert!(module.size.width > px(0.), "模块 AC 标识应在场");
        assert!(spec_slug.size.width > px(0.), "Spec slug 应在场");
    })
}

fn expect_bug_card() -> Expect {
    Box::new(|_, window, _| {
        let card = window.find(named("ms-bug-card")).bounds();
        assert!(
            card.size.width > px(0.) && card.size.height > px(0.),
            "下属 Spec 有 Bug 时「相关 Bug」卡应渲染"
        );
    })
}

/// 相关 Bug 夹具（幂等）：经生产写径记一条 open Bug（挂在挂链 spec 所在项目）。
fn ensure_bug_fixture() {
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let exists = {
        let guard = conn.lock().expect("夹具连接锁中毒");
        guard
            .query_row(
                "SELECT COUNT(*) FROM project_bugs WHERE summary = ?1",
                [BUG_SUMMARY],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0)
    };
    if exists > 0 {
        return;
    }
    let bugs = BugService::from_parts(conn, Arc::new(FailRunner), Arc::new(WallClock));
    bugs.record_bug(
        &RecordBugInput {
            branch: None,
            commit_hash: None,
            project_key: crate::scenarios::xray::PROJECT_KEY.to_owned(),
            summary: BUG_SUMMARY.to_owned(),
            bug_desc: "走查取证用缺陷描述".to_owned(),
            trigger_desc: "走查夹具触发".to_owned(),
            expected: "不出现".to_owned(),
            actual: "出现".to_owned(),
            suspected: None,
            error_type: Some("走查".to_owned()),
            recurrence_of: None,
            source_task_id: None,
            container_slug: Some(crate::scenarios::xray::TASK_SPEC_SLUG.to_owned()),
        },
        &SessionContext::default(),
    )
    .expect("记走查夹具 bug");
}

fn expect_idle_wire() -> Step {
    Step::Act {
        describe: "连线取色：模块 AC 行 → Spec 卡默认灰在场",
        action: Box::new(|_, window, cx| {
            let bounds = window.find(named("ms-node-2000000")).bounds();
            expect_pixel(
                window,
                cx,
                gpui_kit::point(
                    // 越过箭头留白（ARROW_LENGTH = 7）取描边端点，−2 落在留白取白。
                    bounds.left() - px(forge_ui::common::wire::ARROW_LENGTH + 1.),
                    bounds.center().y,
                ),
                WIRE_IDLE,
            );
        }),
    }
}

fn milestone_header_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "milestone-header",
        size: XRAY_SIZE,
        steps: {
            let mut steps = open_milestone();
            steps.push(Step::ExpectState(expect_header_no_bugs()));
            steps.push(Step::Snapshot("milestone-header"));
            steps
        },
    }
}

fn milestone_roadmap_ac_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "milestone-roadmap-ac",
        size: XRAY_SIZE,
        steps: {
            let mut steps = open_milestone();
            // 面包屑 M{seq} · 标题：页面回填标签入壳后，壳面包屑序列 =
            steps.push(settle_when(
                "里程碑页回填面包屑标签收敛（M{seq} · 标题 已入壳）",
                |studio, _, _| {
                    studio
                        .milestone_crumb_labels()
                        .values()
                        .any(|label| label == "M1 · 透视走查里程碑甲")
                },
            ));
            steps.push(Step::ExpectState(Box::new(|studio, _, _| {
                let items = forge_ui::common::crumbs::crumbs(&forge_ui::shell::crumb_nodes(
                    studio.nav_stack(),
                    studio.current_page(),
                    |id: &str| studio.milestone_crumb_labels().get(id).cloned(),
                ));
                let labels: Vec<String> =
                    items.iter().map(|crumb| crumb.label.clone()).collect();
                assert_eq!(
                    labels,
                    vec![
                        "项目".to_owned(),
                        "xr-rm".to_owned(),
                        "M1 · 透视走查里程碑甲".to_owned()
                    ],
                    "里程碑面包屑应为 项目 › Roadmap › M{{seq}} · 标题（树序同源），末级不可点"
                );
                assert!(items[1].clickable, "Roadmap 级面包屑可点回跳");
                assert!(!items[2].clickable, "面包屑末级不可点");
            })));
            steps.push(Step::ExpectState(expect_roadmap_ac_rows()));
            steps.push(Step::ExpectState(crate::scenarios::support::expect_snapshot_no_uuid()));
            steps.push(Step::Snapshot("milestone-roadmap-ac"));
            steps
        },
    }
}

fn milestone_ac_spec_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "milestone-ac-spec",
        size: XRAY_SIZE,
        steps: {
            let mut steps = open_milestone();
            steps.push(Step::ExpectState(expect_link_grid()));
            steps.push(expect_idle_wire());
            steps.push(Step::Snapshot("milestone-ac-spec"));
            steps
        },
    }
}

fn milestone_bugs_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "milestone-bugs",
        size: XRAY_SIZE,
        steps: {
            let mut steps = vec![Step::Act {
                describe: "生产写径补记相关 Bug 夹具（幂等）",
                action: Box::new(|_, _, _| ensure_bug_fixture()),
            }];
            steps.extend(open_milestone());
            steps.push(Step::ExpectState(expect_bug_card()));
            steps.push(Step::Snapshot("milestone-bugs"));
            steps
        },
    }
}

fn expect_failure_state() -> Expect {
    Box::new(|_, window, _| {
        let retry = window.find(named("ms-retry")).bounds();
        assert!(
            retry.size.width > px(0.) && retry.size.height > px(0.),
            "读失败态应渲染「重试」按钮（ms-retry 在场且有尺寸），实测 {retry:?}"
        );
        let failure = window.find(named("ms-failure")).bounds();
        assert!(
            failure.size.width > px(0.) && failure.size.height > px(0.),
            "读失败态文案容器（ms-failure）应在场，实测 {failure:?}"
        );
        assert!(
            window.try_find(named("ms-head-card")).is_none(),
            "读失败态不应渲染已加载页头卡（三态互斥）"
        );
    })
}

fn expect_recovered_state() -> Expect {
    Box::new(|studio, window, cx| {
        let data = milestone_state(studio, cx)
            .data
            .as_ref()
            .expect("重试后读面束应重新装载");
        assert_eq!(
            data.head.title, "透视走查里程碑甲",
            "重试后装载的应为夹具里程碑读面"
        );
        assert!(
            window.try_find(named("ms-retry")).is_none(),
            "已加载态不应再渲染「重试」按钮"
        );
        assert!(
            window.find(named("ms-head-card")).bounds().size.width > px(0.),
            "重试成功后页头卡应重新入场"
        );
    })
}

fn expect_still_failed_after_retry() -> Expect {
    Box::new(|studio, _, cx| {
        let page = milestone_view_page(studio).expect("里程碑页视图缺失");
        let state = page.read(cx);
        assert_eq!(
            state.failure_code(),
            Some("ERR_STUDIO_READ_INPUT_INVALID"),
            "读模型仍失败时重试应回到读失败态（注入码）"
        );
        assert!(
            state.milestone().data.is_none(),
            "读失败时不应呈现已加载内容（三态互斥）"
        );
    })
}

/// 换回真实读模型后经左树真实入口重进里程碑页（页面 reader 装配自全局句柄）。
fn reenter_milestone() -> Vec<Step> {
    vec![
        navigate_overview(),
        settle_when("左树 Roadmap 行收敛（真实读模型恢复）", |_, window, _| {
            window.try_find(named("tree-rm-xr-rm")).is_some()
        }),
        settle_when(
            "左树里程碑行入场（折叠集合跨页保持）",
            |_, window, _| {
                window.try_find(named("tree-ms-xr-rm-1")).is_some()
            },
        ),
        click("左树里程碑行（真实入口）", anchor("tree-ms-xr-rm-1")),
    ]
}

/// 读失败场景：注入缝换入失败读模型 → 真实入口重进页 →
/// failure 态「重试」按钮在场；点击后 `milestone_view` 调用数递增（重新拉数据），
/// 读模型仍失败则回到 failure 态；恢复读模型后经真实入口重进页 → 读面束装载。
fn milestone_read_failure_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "milestone-read-failure",
        size: XRAY_SIZE,
        steps: {
            let mut steps = vec![Step::Act {
                describe: "注入缝读数清零",
                action: Box::new(|_, _, _| {
                    MILESTONE_VIEW_CALLS.store(0, std::sync::atomic::Ordering::Relaxed);
                }),
            }];
            steps.extend(open_milestone());
            steps.push(Step::Act {
                describe: "注入里程碑读失败读模型并经真实入口重进页",
                action: Box::new(|studio, _, cx| {
                    let view = studio
                        .read(cx)
                        .page_view(PageId::RoadmapXray)
                        .expect("里程碑页视图缺失");
                    let page = view
                        .downcast::<MilestonePage>()
                        .expect("里程碑页视图类型不符");
                    let milestone_id = page.read(cx).milestone().milestone_id.clone();
                    let inner = Arc::clone(&cx.global::<StudioReaderHandle>().0);
                    cx.set_global(StudioReaderHandle(Arc::new(MilestoneFailReader { inner })));
                    studio.update(cx, |studio, cx| {
                        studio.navigate(
                            NavTarget::Milestone {
                                roadmap: RM_SLUG.to_owned(),
                                id: milestone_id,
                            },
                            None,
                        );
                        cx.notify();
                    });
                }),
            });
            steps.push(settle_when("里程碑页进入读失败态", |studio, _, cx| {
                milestone_view_page(studio).is_some_and(|page| {
                    page.read(cx).failure_code().is_some()
                })
            }));
            steps.push(Step::ExpectState(expect_failure_state()));
            steps.push(Step::Snapshot("milestone-read-failure"));
            steps.push(click("读失败态「重试」按钮", anchor("ms-retry")));
            steps.push(settle_when(
                "重试触发重读（milestone_view 调用数递增 = 重新拉数据）",
                |_, _, _| MILESTONE_VIEW_CALLS.load(std::sync::atomic::Ordering::Relaxed) >= 2,
            ));
            steps.push(Step::ExpectState(expect_still_failed_after_retry()));
            steps.push(Step::Act {
                describe: "换回真实读模型",
                action: Box::new(|_, _, cx| {
                    cx.set_global(StudioReaderHandle(production_reader(&catalog::forge_home())));
                }),
            });
            steps.extend(reenter_milestone());
            steps.push(settle_when("重进页后读面束重新装载", |studio, _, cx| {
                milestone_view_page(studio).is_some_and(|page| {
                    page.read(cx).milestone().data.is_some()
                })
            }));
            steps.push(Step::ExpectState(expect_recovered_state()));
            steps.push(Step::Snapshot("milestone-read-failure-recovered"));
            steps
        },
    }
}

/// 里程碑页视图（重进页 / 切页中间态可能尚未装配，返回 None 让 settle 继续等）。
fn milestone_view_page(
    studio: &forge_ui::Studio,
) -> Option<gpui_kit::Entity<MilestonePage>> {
    studio
        .page_view(PageId::RoadmapXray)
        .and_then(|view| view.downcast::<MilestonePage>().ok())
}

/// 空数据里程碑（夹具路线图乙：无产品 AC、无模块 AC、无挂接 Spec）经左树真实入口进入。
fn open_empty_milestone() -> Vec<Step> {
    vec![
        Step::Act {
            describe: "生产写径构造透视夹具（幂等）",
            action: Box::new(|_, _, _| ensure_fixture()),
        },
        park_pointer(),
        navigate_overview(),
        settle_when("左树 Roadmap 乙行收敛", |_, window, _| {
            window.try_find(named("tree-rm-xr-rm-b")).is_some()
        }),
        click("Roadmap 乙 caret（展开里程碑子树）", anchor("tree-caret-rm-xr-rm-b")),
        settle_when("左树乙里程碑行入场", |_, window, _| {
            window.try_find(named("tree-ms-xr-rm-b-1")).is_some()
        }),
        click("左树乙里程碑行（真实入口，不 goto_page）", anchor("tree-ms-xr-rm-b-1")),
        settle_when("里程碑视图装配收敛（读面束已装载）", |studio, _, cx| {
            milestone_state(studio, cx).data.is_some()
        }),
    ]
}

/// 空数据三卡空态：三张卡各显示对应空态文案，
/// AC ↔ Spec 空态含说明句全文；不渲染 AC 行与连线节点。
/// 文案经 aria label 断言（缓存视图下文本绘制不重采，product-tree 同范式）。
fn expect_empty_cards() -> Expect {
    Box::new(|_, window, _| {
        let label_of = |id: &'static str| -> String {
            window
                .try_find(named(id))
                .and_then(|element| element.label().map(str::to_owned))
                .unwrap_or_else(|| panic!("空态行 {id} 应在场"))
        };
        assert_eq!(
            label_of("ms-rm-empty"),
            "本里程碑未承接产品 AC",
            "承接的 Roadmap AC 卡空态文案"
        );
        assert_eq!(
            label_of("ms-link-empty"),
            "Goal AC 判据需与模块 AC 判据文本逐字对齐——尚无对齐记录",
            "AC ↔ Spec 卡空态应含说明句全文"
        );
        assert_eq!(
            label_of("ms-module-ac-empty"),
            "本里程碑暂无模块 AC",
            "模块 AC 列空态文案"
        );
        assert!(
            window.try_find(named("ms-rm-row-1")).is_none(),
            "空态不渲染承接 AC 序号行"
        );
        assert!(
            window.try_find(named("ms-node-1000000")).is_none(),
            "空态不渲染模块 AC 连线节点"
        );
    })
}

fn milestone_empty_cards_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "milestone-empty-cards",
        size: XRAY_SIZE,
        steps: {
            let mut steps = open_empty_milestone();
            steps.push(Step::ExpectState(expect_empty_cards()));
            steps.push(Step::Snapshot("milestone-empty-cards"));
            steps
        },
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        milestone_header_scenario(),
        milestone_roadmap_ac_scenario(),
        milestone_ac_spec_scenario(),
        milestone_empty_cards_scenario(),
        milestone_bugs_scenario(),
        milestone_read_failure_scenario(),
    ]
}
