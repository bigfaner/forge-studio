//! 概览 KPI 走查（spec G1 AC1/AC2 / ui-usage §1.2 ①）：有数据态、页内滚动锚点、
//! KPI 点击跳 Bug 台账（真实入口）、里程碑筛选态下划线、窄屏三列收右栏。

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::service::{BugService, RecordBugInput, SessionContext};
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::milestone::CreateMilestoneInput;
use forge_spec::roadmap::CreateRoadmapInput;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::pages::project::overview::OverviewPage;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Pixels, Size, px};

use crate::harness::{Anchor, Expect, Scenario, Step, settle_when};
use crate::scenarios::support::{click, page_of};

const OVERVIEW_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(1000.),
};

const NARROW_SIZE: Size<Pixels> = Size {
    width: px(1000.),
    height: px(900.),
};

const PROJECT_KEY: &str = "";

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
        })
    }
}

fn build_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-ov-kpi", "", "概览走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: "ov-rm".to_owned(),
                title: "概览走查路线图".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建概览走查 roadmap");
    let milestone = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: "概览走查里程碑".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建概览走查里程碑");
    let created = specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: "ov-spec".to_owned(),
                title: "概览走查规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G".to_owned(),
                    brief: None,
                    acs: vec!["AC 一".to_owned(), "AC 二".to_owned(), "AC 三".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: Some(milestone.id.clone()),
            },
            &writer,
            WallClock.now(),
        )
        .expect("建概览走查 spec");
    let _ = created;
    for to in [
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
    ] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: PROJECT_KEY.to_owned(),
                    slug: "ov-spec".to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                WallClock.now(),
            )
            .expect("流转夹具 spec 至待验收");
    }
    let bugs = BugService::from_parts(Arc::clone(&conn), Arc::new(FailRunner), Arc::new(WallClock));
    bugs.record_bug(
        &RecordBugInput {
            project_key: PROJECT_KEY.to_owned(),
            summary: "概览走查开放缺陷".to_owned(),
            bug_desc: "描述".to_owned(),
            trigger_desc: "触发".to_owned(),
            expected: "预期".to_owned(),
            actual: "实际".to_owned(),
            suspected: None,
            error_type: Some("test-red".to_owned()),
            recurrence_of: None,
            source_task_id: None,
            container_slug: None,
        },
        &SessionContext::default(),
    )
    .expect("记开放 bug");
}

fn eid(name: &'static str) -> ElementId {
    ElementId::from(name)
}

fn by(name: &'static str) -> Anchor {
    Anchor::By(eid(name))
}

fn reload_overview() -> Step {
    Step::Act {
        describe: "概览页 KPI 按需重读内核",
        action: Box::new(|studio, _, cx| {
            let view = page_of(studio.read(cx), PageId::Overview);
            let page = view
                .downcast::<OverviewPage>()
                .expect("概览页视图类型不符");
            page.update(cx, OverviewPage::reload_overview);
        }),
    }
}

fn settle_kpi_loaded() -> Step {
    settle_when("KPI 装配收敛且待裁决卡出现（夹具数据已读入）", |_, window, _| {
        window.try_find(eid("kpi-bugs")).is_some()
            && window.try_find(eid("ov-dec-card")).is_some()
    })
}

fn expect_kpi_cells_present() -> Expect {
    Box::new(|_, window, _| {
        for id in [
            "kpi-decisions",
            "kpi-specs",
            "kpi-acs",
            "kpi-bugs",
            "kpi-active",
        ] {
            let bounds = window.find(eid(id)).bounds();
            assert!(
                bounds.size.width > px(0.) && bounds.size.height > px(0.),
                "KPI 格 {id} 应在场且有尺寸，实测 {bounds:?}"
            );
        }
    })
}

fn expect_decisions_card_visible() -> Expect {
    Box::new(|_, window, _| {
        let canvas = window.find(eid("overview-canvas")).bounds();
        let card = window.find(eid("ov-dec-card")).bounds();
        assert!(
            card.origin.y >= canvas.origin.y && card.origin.y < canvas.origin.y + canvas.size.height,
            "点击 KPI 格 1 后待裁决卡应滚动入画布视口：card {card:?} canvas {canvas:?}"
        );
    })
}

fn expect_narrow_layout() -> Expect {
    Box::new(|_, window, _| {
        let rail = window.find(eid("tree-rail")).bounds();
        assert!(
            rail.size.width >= px(196.) && rail.size.width <= px(204.),
            "窄屏左树收至 200，实测 {:?}",
            rail.size.width
        );
        assert!(
            window.try_find(eid("ov-inspector")).is_none(),
            "窄屏右栏应隐藏"
        );        let decisions = window.find(eid("kpi-decisions")).bounds();
        let specs = window.find(eid("kpi-specs")).bounds();
        let acs = window.find(eid("kpi-acs")).bounds();
        let bugs = window.find(eid("kpi-bugs")).bounds();
        let active = window.find(eid("kpi-active")).bounds();
        let same_row = |a: gpui_kit::Bounds<Pixels>, b: gpui_kit::Bounds<Pixels>| {
            (a.origin.y - b.origin.y).abs() < px(2.)
        };
        assert!(
            same_row(decisions, specs) && same_row(specs, acs) && same_row(bugs, active),
            "窄屏 KPI 三列：前 3 格一行、后 2 格一行，实测 {decisions:?} {specs:?} {acs:?} {bugs:?} {active:?}"
        );
        assert!(
            acs.origin.y < bugs.origin.y,
            "第三格与第四格应换行"
        );
        assert!(
            decisions.size.width >= px(180.) && decisions.size.width <= px(260.),
            "三列格宽 ≈ (画布-内边距-间距)/3，实测 {:?}",
            decisions.size.width
        );
    })
}

fn expect_wide_layout() -> Expect {
    Box::new(|_, window, _| {
        let decisions = window.find(eid("kpi-decisions")).bounds();
        let acs = window.find(eid("kpi-acs")).bounds();
        let bugs = window.find(eid("kpi-bugs")).bounds();
        assert!(
            (decisions.origin.y - acs.origin.y).abs() < px(2.)
                && (decisions.origin.y - bugs.origin.y).abs() < px(2.),
            "宽屏 KPI 五格一行，实测 {decisions:?} {acs:?} {bugs:?}"
        );
        let inspector_present = window.try_find(eid("ov-inspector")).is_some();
        assert!(inspector_present, "宽屏右栏在场");
        let rail = window.find(eid("tree-rail")).bounds();
        assert!(
            rail.size.width >= px(220.) && rail.size.width <= px(228.),
            "宽屏左树宽 224，实测 {:?}",
            rail.size.width
        );
    })
}

fn set_milestone_filter() -> Step {
    Step::Act {
        describe: "状态注入：设置规格进度里程碑筛选（KPI 格 2 进入筛选态）",
        action: Box::new(|studio, _, cx| {
            let view = page_of(studio.read(cx), PageId::Overview);
            let page = view
                .downcast::<OverviewPage>()
                .expect("概览页视图类型不符");
            page.update(cx, |page, cx| {
                page.set_milestone_filter(Some("ov-ms".to_owned()), cx);
            });
        }),
    }
}

fn settle_underline(shown: bool) -> Step {
    settle_when(
        if shown {
            "KPI 格 2 筛选态下划线出现"
        } else {
            "点击格 2 清筛选后下划线消失"
        },
        move |_, window, _| {
            window.try_find(eid("kpi-specs-underline")).is_some() == shown
        },
    )
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        ignored: false,
        name: "overview-kpi",
        size: OVERVIEW_SIZE,
        steps: vec![
            Step::Act {
                describe: "生产写径构造概览夹具（待验收 spec + 开放 bug + roadmap）",
                action: Box::new(|_, _, _| build_fixture()),
            },
            reload_overview(),
            settle_kpi_loaded(),
            Step::ExpectState(expect_kpi_cells_present()),
            Step::ExpectState(expect_wide_layout()),
            Step::Snapshot("overview-kpi"),
            click("KPI 格 1 待裁决", by("kpi-decisions")),
            Step::ExpectState(expect_decisions_card_visible()),
            Step::Snapshot("overview-kpi-scrolled-decisions"),
            set_milestone_filter(),
            Step::ExpectState(Box::new(|studio, _, cx| {
                let view = page_of(studio, PageId::Overview);
                let page = view
                    .downcast::<OverviewPage>()
                    .expect("概览页视图类型不符");
                let filter = page.read(cx).milestone_filter().map(str::to_owned);
                assert_eq!(
                    filter.as_deref(),
                    Some("ov-ms"),
                    "筛选注入未生效，实际 {filter:?}"
                );
            })),
            Step::Act {
                describe: "强制重绘后检查下划线是否注册",
                action: Box::new(|_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                }),
            },
            settle_underline(true),
            Step::Snapshot("overview-kpi-filter"),
            click("KPI 格 2 待验收规格", by("kpi-specs")),
            settle_underline(false),
            click("KPI 格 4 未闭环 Bug", by("kpi-bugs")),
            Step::ExpectState(Box::new(|studio, _, _| {
                assert_eq!(
                    studio.current_page(),
                    PageId::Ledger,
                    "KPI 格 4 应跳 Bug 台账"
                );
                assert!(
                    studio.nav_stack().last().is_some(),
                    "台账跳转应入导航栈"
                );
            })),
            Step::Act {
                describe: "经壳回跳清栈回概览",
                action: Box::new(|studio, _, cx| {
                    studio.update(cx, |studio, cx| studio.jump_back(0, cx));
                }),
            },
            reload_overview(),
            settle_kpi_loaded(),
            Step::Resize {
                size: NARROW_SIZE,
            },
            settle_when("窄屏布局收敛（左树收窄）", |_, window, _| {
                window
                    .try_find(eid("tree-rail"))
                    .is_some_and(|rail| rail.bounds().size.width < px(210.))
            }),
            Step::ExpectState(expect_narrow_layout()),
            Step::Snapshot("overview-kpi-narrow"),
        ],
    }]
}
