//! 概览走查（spec G1 AC1–AC3 / ui-usage §1.2）：KPI 有数据态、页内滚动锚点、
//! KPI 点击跳 Bug 台账（真实入口）、里程碑筛选态下划线、窄屏三列收右栏；
//! 待裁决卡有数据态（阶段 pill / 标题 / 参考文件 chip / 动作组）、文档序列弹窗、
//! 打回流转弹窗（不确认）、核对 AC 进 AC 证据视图、验收通过 toast 与行集收敛。

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use forge_dispatch::DispatchService;
use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::events::{DispatchAppend, EventLog, EventType};
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::service::{BugService, RecordBugInput, SessionContext};
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::milestone::CreateMilestoneInput;
use forge_spec::roadmap::CreateRoadmapInput;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_task::add::{BatchAddTaskItem, BatchAddTasksInput, batch_add_tasks};
use forge_task::add::{AddTaskInput, add_task};
use forge_task::audit::AuditActor;
use forge_task::machines::TaskStatus;
use forge_task::transition::{TransitionInput, transition_human};
use forge_ui::catalog;
use forge_ui::Studio;
use forge_ui::pages::PageId;
use forge_ui::pages::project::overview::{ActiveTab, OverviewPage};
use forge_ui::pages::project::overview_data::{DecisionItem, KernelDecisions, load_decisions};
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, Pixels, Size, Window, px};

use crate::harness::{Anchor, Expect, Scenario, Step, segment, settle_when};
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

/// 裁决行键缓存：夹具落库后经内核行集解析，点击锚按 key 构造。
type KeyCell = std::rc::Rc<std::cell::RefCell<Option<String>>>;

fn key_of(cell: &KeyCell) -> String {
    cell.borrow()
        .clone()
        .expect("裁决行键应已解析")
}

const DEC_SPEC_SLUG: &str = "ov-dec-spec";
const DEC_SPEC_TITLE: &str = "走查裁决规格";
const DEC_BLOCKED_SLUG: &str = "ov-dec";
const DEC_BLOCKED_LOCAL: &str = "ov-dec-blocked";
const DEC_BLOCKED_TITLE: &str = "走查受阻任务";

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

/// 待裁决夹具：追加一份带正文的待验收 spec（chip 文档在场）与一个受阻任务
/// （全部经生产写径，与 overview-kpi 夹具同库叠加）。
fn build_decision_fixture() {
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: DEC_SPEC_SLUG.to_owned(),
                title: DEC_SPEC_TITLE.to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G".to_owned(),
                    brief: None,
                    acs: vec!["走查裁决 AC 一".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: Some("# 走查裁决文档\n\n裁决正文段落。\n".to_owned()),
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建走查裁决 spec");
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
                    slug: DEC_SPEC_SLUG.to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                WallClock.now(),
            )
            .expect("流转走查裁决 spec 至待验收");
    }
    {
        let guard = conn.lock().expect("连接锁");
        let added = batch_add_tasks(
            &guard,
            &WallClock,
            &BatchAddTasksInput {
                project_key: PROJECT_KEY,
                slug: DEC_BLOCKED_SLUG,
                spec_tiers: None,
                tasks: &[BatchAddTaskItem {
                    local_id: DEC_BLOCKED_LOCAL,
                    title: DEC_BLOCKED_TITLE,
                    brief: None,
                    acceptance_criteria_json: Some(r#"["走查受阻任务判据"]"#),
                    priority: None,
                    tiers_json: Some(r#"["internal-api"]"#),
                    scope_json: None,
                    context_json: None,
                    depends_on: &[],
                    before: &[],
                }],
            },
        )
        .expect("建走查受阻任务");
        let task_id = added
            .first()
            .expect("建卡回执缺任务")
            .task_id
            .clone();
        transition_human(
            &guard,
            &WallClock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &task_id,
                to_status: TaskStatus::Blocked,
                reason: "走查受阻：待裁决卡样例",
            },
            AuditActor::Core,
        )
        .expect("流转走查受阻任务");
    }
}

/// 内核行集同源核对：与页面同一聚合读面（KernelDecisions）读待裁决行。
fn kernel_decision_rows() -> Vec<DecisionItem> {
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let dispatch = DispatchService::new(Arc::clone(&conn), Arc::new(WallClock));
    let source = KernelDecisions::new(SpecService::from_shared(Arc::clone(&conn)), dispatch);
    load_decisions(&source, PROJECT_KEY).expect("内核待裁决装配")
}

fn decision_row_key(title: &str) -> String {
    kernel_decision_rows()
        .iter()
        .find(|row| row.title == title)
        .expect("裁决行应在内核行集")
        .key
        .clone()
}

const ACTIVE_SESSION: &str = "claude-code:ov-active-worker";
const ACTIVE_SLUG: &str = "ov-active";
/// 时间线 / 审计分页夹具规模：>10 行保证「每页 10」分页条在场。
const ACTIVE_TIMELINE_TASKS: usize = 12;

/// 进行中夹具：1 个运行工人（claim + worker_started）+ 12 条任务流转
/// （时间线 / 审计 >10 行触发分页），全部经生产写径。返回领取回执
/// （attempt_id / task_id 进点击锚）。
fn build_active_fixture() -> (String, String) {
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: ACTIVE_SLUG.to_owned(),
                title: "进行中走查规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec!["进行中走查判据".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建进行中走查 spec");
    let shared = Arc::clone(&conn);
    let mut guard = shared.lock().expect("夹具连接锁中毒");
    let mut task_ids = Vec::new();
    for ix in 0..ACTIVE_TIMELINE_TASKS {
        let title: &'static str = Box::leak(format!("进行中走查任务 {ix:02}").into_boxed_str());
        let added = add_task(
            &guard,
            &WallClock,
            &AddTaskInput {
                project_key: PROJECT_KEY,
                slug: ACTIVE_SLUG,
                title,
                brief: None,
                acceptance_criteria_json: Some(r#"["进行中走查判据"]"#),
                priority: None,
                tiers_json: None,
                scope_json: None,
                context_json: None,
                depends_on: &[],
                source_task: None,
                block_source: false,
            },
        )
        .expect("建进行中走查任务");
        task_ids.push(added.task_id);
    }
    let claimed = match claim_step(
        &mut guard,
        &WallClock,
        &ClaimStepInput {
            project_key: PROJECT_KEY,
            slug: ACTIVE_SLUG,
            session_id: ACTIVE_SESSION,
        },
    )
    .expect("夹具领取任务")
    {
        ClaimReceipt::Claimed(claimed) => claimed,
        other => panic!("夹具应领到任务，实际 {other:?}"),
    };
    EventLog::new(&guard, &WallClock)
        .append(&DispatchAppend {
            project_key: PROJECT_KEY.to_owned(),
            slug: Some(ACTIVE_SLUG.to_owned()),
            event_type: EventType::AttemptWorkerStarted,
            entity_id: Some(claimed.attempt_id.clone()),
            session_id: Some(ACTIVE_SESSION.to_owned()),
            payload: serde_json::json!({ "worker_id": "w1" }),
        })
        .expect("夹具 worker_started");
    for task_id in &task_ids {
        if *task_id == claimed.task_id {
            continue;
        }
        transition_human(
            &guard,
            &WallClock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id,
                to_status: TaskStatus::InProgress,
                reason: "进行中走查时间线夹具",
            },
            AuditActor::Core,
        )
        .expect("流转进行中走查任务");
    }
    (claimed.attempt_id, claimed.task_id)
}

fn eid(name: &'static str) -> ElementId {
    ElementId::from(name)
}

fn named(name: String) -> ElementId {
    ElementId::Name(name.into())
}

fn by(name: &'static str) -> Anchor {
    Anchor::By(eid(name))
}

fn anchor(name: String) -> Anchor {
    Anchor::By(named(name))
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

fn reload_decisions() -> Step {
    Step::Act {
        describe: "概览页待裁决行按需重读内核",
        action: Box::new(|studio, _, cx| {
            let view = page_of(studio.read(cx), PageId::Overview);
            let page = view
                .downcast::<OverviewPage>()
                .expect("概览页视图类型不符");
            page.update(cx, OverviewPage::reload_decisions);
        }),
    }
}

fn settle_kpi_loaded() -> Step {
    settle_when("KPI 装配收敛且待裁决卡出现（夹具数据已读入）", |_, window, _| {
        window.try_find(eid("kpi-bugs")).is_some()
            && window.try_find(eid("ov-dec-card")).is_some()
    })
}

fn settle_decisions_loaded() -> Step {
    settle_when("待裁决行装配收敛（页面行集非空）", |studio, _, cx| {
        let view = page_of(studio, PageId::Overview);
        let page = view
            .downcast::<OverviewPage>()
            .expect("概览页视图类型不符");
        !page.read(cx).decisions().is_empty()
    })
}

/// 验收后行集收敛：该裁决 key 已从页面行集退场。
fn settle_row_gone(key: KeyCell) -> Step {
    settle_when("验收后行集收敛（该裁决行退场）", move |studio, _, cx| {
        let Some(key) = key.borrow().clone() else {
            return false;
        };
        let view = page_of(studio, PageId::Overview);
        let page = view
            .downcast::<OverviewPage>()
            .expect("概览页视图类型不符");
        !page.read(cx).decisions().iter().any(|row| row.key == key)
    })
}

fn settle_dialog_ready(element: &'static str) -> Step {
    settle_when("弹窗入场就绪", move |_, window, _| {
        window.try_find(eid(element)).is_some()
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

fn expect_rows_match_kernel() -> Expect {
    Box::new(|studio, window, cx| {
        let view = page_of(studio, PageId::Overview);
        let page = view
            .downcast::<OverviewPage>()
            .expect("概览页视图类型不符");
        let rows: Vec<DecisionItem> = page.read(cx).decisions().to_vec();
        let kernel = kernel_decision_rows();
        assert_eq!(
            rows.len(),
            kernel.len(),
            "页面待裁决行数应与内核 pending_decisions 行集同源"
        );
        assert!(
            rows.len() >= 2,
            "夹具应至少产出待验收行与受阻行，实际 {} 行",
            rows.len()
        );
        for row in &kernel {
            let row_el = window
                .try_find(named(format!("ov-dec-row-{}", row.key)))
                .unwrap_or_else(|| panic!("待裁决行 {} 应在场", row.key));
            assert!(
                row_el.bounds().size.width > px(0.) && row_el.bounds().size.height > px(0.),
                "待裁决行 {} 应有布局尺寸，实测 {:?}",
                row.key,
                row_el.bounds()
            );
        }
        let expect_button_visible = |window: &Window, stem: &str, key: &str, describe: &str| {
            let button = window
                .try_find(named(format!("{stem}-{key}")))
                .unwrap_or_else(|| panic!("{describe}（元素 {stem}-{key}）应在场"));
            assert!(
                button.bounds().size.width > px(0.),
                "{describe} 应有布局尺寸，实测 {:?}",
                button.bounds()
            );
        };
        let spec_key = decision_row_key(DEC_SPEC_TITLE);
        expect_button_visible(window, "dec-reject", &spec_key, "待验收行动作「打回」按钮");
        expect_button_visible(window, "dec-accept", &spec_key, "待验收行动作「验收通过」按钮");
        expect_button_visible(
            window,
            "dec-check-ac",
            &spec_key,
            "待验收行动作「核对 AC」按钮"
        );
        let blocked_key = decision_row_key(DEC_BLOCKED_TITLE);
        expect_button_visible(window, "dec-fix", &blocked_key, "受阻行动作「批准派生修复卡」按钮");
        expect_button_visible(window, "dec-interrupt", &blocked_key, "受阻行动作「转中断」按钮");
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

fn kpi_scenario() -> Scenario {
    Scenario {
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
    }
}

/// 待裁决卡走查（spec G1 AC3）：行数与卡头计数 = 夹具待裁决数；chip → 文档序列弹窗；
/// 打回 → 流转弹窗（不确认）；核对 AC → AC 证据视图；验收通过 → toast + 行集收敛。
#[expect(
    clippy::too_many_lines,
    reason = "待裁决卡走查编排：夹具 → 行集同源 → 弹窗 → 导航 → 写径，顺序语义"
)]
/// 走查子进程内构造：all() 装配场景时 FORGE_HOME 已是隔离子进程的临时根，
/// 夹具与行键解析在场景构造期完成（行键进入点击锚，Step::Click 需构造期确定）。
fn decisions_scenario() -> Scenario {
    build_decision_fixture();
    let dec_key: KeyCell = std::rc::Rc::new(std::cell::RefCell::new(Some(decision_row_key(
        DEC_SPEC_TITLE,
    ))));
    let blocked_key: KeyCell = std::rc::Rc::new(std::cell::RefCell::new(Some(
        decision_row_key(DEC_BLOCKED_TITLE),
    )));
    Scenario {
        ignored: false,
        name: "overview-decisions",
        size: OVERVIEW_SIZE,
        steps: vec![
            reload_decisions(),
            settle_decisions_loaded(),
            Step::ExpectState(expect_rows_match_kernel()),
            Step::Snapshot("overview-decisions"),
            {
                let key = key_of(&dec_key);
                click("打开裁决参考文档弹窗", anchor(format!("dec-ref-{key}-0")))
            },
            settle_dialog_ready("doc-body"),
            Step::ExpectState(Box::new(|_, window, _| {
                assert!(
                    window.try_find(eid("doc-body")).is_some(),
                    "文档序列弹窗正文应在场"
                );
                assert!(
                    window.try_find(eid("doc-path")).is_some(),
                    "文档弹窗元信息（路径）应在场"
                );
            })),
            Step::Snapshot("overview-decisions-doc"),
            Step::Act {
                describe: "关闭文档弹窗",
                action: Box::new(|_, window, cx| window.close_dialog(cx)),
            },
            {
                let key = key_of(&dec_key);
                click("打开打回流转弹窗", anchor(format!("dec-reject-{key}")))
            },
            settle_dialog_ready("tr-body"),
            Step::ExpectState(Box::new(|_, window, _| {
                assert!(
                    window.try_find(eid("tr-edge-0")).is_some(),
                    "打回边（待验收 → 进行中，须填说明）应在场"
                );
                assert!(
                    window.try_find(eid("tr-confirm")).is_some(),
                    "流转弹窗确认按钮应在场"
                );
            })),
            Step::Snapshot("overview-decisions-reject"),
            Step::Act {
                describe: "关闭流转弹窗（不确认打回）",
                action: Box::new(|_, window, cx| window.close_dialog(cx)),
            },
            {
                let key = key_of(&dec_key);
                click("核对 AC 进 AC 证据视图", anchor(format!("dec-check-ac-{key}")))
            },
            Step::ExpectState(Box::new(|studio, _, _| {
                assert_eq!(
                    studio.current_page(),
                    PageId::SpecDetail,
                    "核对 AC 应进 Spec 详情"
                );
                assert_eq!(
                    studio.nav_stack().last(),
                    Some(&forge_ui::pages::NavTarget::SpecDetail {
                        slug: DEC_SPEC_SLUG.to_owned(),
                        view: forge_ui::pages::SpecView::Evidence,
                    }),
                    "核对 AC 应携带 AC 证据视图"
                );
            })),
            Step::Act {
                describe: "经壳回跳清栈回概览",
                action: Box::new(|studio, _, cx| {
                    studio.update(cx, |studio, cx| studio.jump_back(0, cx));
                }),
            },
            reload_overview(),
            reload_decisions(),
            settle_decisions_loaded(),
            {
                let key = key_of(&dec_key);
                click("确认验收通过", anchor(format!("dec-accept-{key}")))
            },
            settle_when("验收 toast 出现", |_, window, _| {
                window.try_find(eid("notification")).is_some()
            }),
            settle_row_gone(std::rc::Rc::clone(&dec_key)),
            Step::ExpectState(Box::new(move |studio, window, cx| {
                let view = page_of(studio, PageId::Overview);
                let page = view
                    .downcast::<OverviewPage>()
                    .expect("概览页视图类型不符");
                let rows: Vec<DecisionItem> = page.read(cx).decisions().to_vec();
                assert!(
                    !rows.iter().any(|row| row.title == DEC_SPEC_TITLE),
                    "验收通过后该裁决行应退场，实际 {rows:?}"
                );
                let blocked = key_of(&blocked_key);
                assert!(
                    rows.iter().any(|row| row.key == blocked),
                    "受阻行应在验收后保留"
                );
                assert!(
                    window.try_find(named(format!("ov-dec-row-{blocked}"))).is_some(),
                    "受阻行元素应在场"
                );
            })),
            Step::Snapshot("overview-decisions-accepted"),
        ],
    }
}

fn reload_active() -> Step {
    Step::Act {
        describe: "概览页进行中分段按需重读内核",
        action: Box::new(|studio, _, cx| {
            let view = page_of(studio.read(cx), PageId::Overview);
            let page = view
                .downcast::<OverviewPage>()
                .expect("概览页视图类型不符");
            page.update(cx, OverviewPage::reload_active);
        }),
    }
}

fn active_page<'a>(studio: &'a Studio, _cx: &'a App) -> gpui_kit::Entity<OverviewPage> {
    let view = page_of(studio, PageId::Overview);
    view.downcast::<OverviewPage>()
        .unwrap_or_else(|_| panic!("概览页视图类型不符"))
}

fn settle_worker_row() -> Step {
    settle_when("工人分段装配收敛（工人行在场）", |_, window, _| {
        window
            .try_find(named(format!("ov-worker-row-{ACTIVE_SESSION}")))
            .is_some()
    })
}

fn settle_attempts_loaded() -> Step {
    settle_when("尝试分段装配收敛（行集非空）", |studio, _, cx| {
        !active_page(studio, cx).read(cx).attempts_state().is_empty()
    })
}

fn settle_timeline_page1() -> Step {
    settle_when("时间线第一页装配收敛（每页 10 行）", |studio, _, cx| {
        let page = active_page(studio, cx).read(cx);
        page.timeline_state().len() == 10 && page.timeline_total() >= ACTIVE_TIMELINE_TASKS as u64
    })
}

fn settle_timeline_page2() -> Step {
    settle_when("时间线第二页装配收敛（余行入页）", |studio, _, cx| {
        let page = active_page(studio, cx).read(cx);
        let remaining = usize::try_from(page.timeline_total().saturating_sub(10)).unwrap_or(0);
        page.timeline_state().len() == remaining.min(10)
    })
}

fn settle_audit_loaded() -> Step {
    settle_when("审计分段装配收敛（行集非空）", |studio, _, cx| {
        !active_page(studio, cx).read(cx).audit_state().is_empty()
    })
}

fn assert_pager_page(window: &Window, page: &gpui_kit::Entity<OverviewPage>, expected_page: usize, describe: &str, cx: &App) {
    let state = page.read(cx);
    assert_eq!(state.timeline_page(), expected_page, "{describe}页码");
    let label = window
        .try_find(eid("ov-active-label"))
        .expect("多页数据应渲染「第 i / n 页」分页条");
    assert!(label.bounds().size.width > px(0.), "{describe}分页条应可见");
}


/// 进行中卡走查（spec G1 AC）：四分段默认工人、工人 / 尝试行点击发 SelectWorker、
/// 时间线 / 审计读面有数据态直接渲染（不写「暂无数据」占位）、列表每页 10。
#[expect(
    clippy::too_many_lines,
    reason = "进行中卡走查编排：夹具 → 四分段逐张断言 → 分页翻页，顺序语义"
)]
fn active_scenario() -> Scenario {
    let (attempt_id, task_id) = build_active_fixture();
    Scenario {
        ignored: false,
        name: "overview-active",
        size: OVERVIEW_SIZE,
        steps: vec![
            reload_active(),
            settle_worker_row(),
            Step::ExpectState(Box::new(|studio, window, cx| {
                let page = active_page(studio, cx);
                let state = page.read(cx);
                assert_eq!(state.active_tab(), ActiveTab::Workers, "默认分段应为工人");
                assert_eq!(state.selected_worker(), None, "未点击前不应有选中工人");
                assert!(
                    window.try_find(eid("ov-active-idle")).is_none(),
                    "有工人时不应渲染「空闲」空态"
                );
                // 四分段 TabBar 的在场性由后续 segment 点击锚验证（resolve 缺锚即红）；
                // TabBar 自身 id 只注册为路径前缀（叶子是逐 Tab 的 Integer 键），不可 try_find。
            })),
            Step::Snapshot("overview-active-workers"),
            click(
                "进行中工人行",
                anchor(format!("ov-worker-row-{ACTIVE_SESSION}")),
            ),
            Step::ExpectState(Box::new(|studio, _, cx| {
                assert_eq!(
                    active_page(studio, cx).read(cx).selected_worker(),
                    Some(ACTIVE_SESSION),
                    "工人行点击应发 SelectWorker 并记选中会话"
                );
            })),
            click("分段：尝试", segment("ov-active-seg", 1)),
            settle_attempts_loaded(),
            Step::ExpectState(Box::new(|studio, window, cx| {
                let state = active_page(studio, cx).read(cx);
                assert_eq!(state.active_tab(), ActiveTab::Attempts);
                let rows = state.attempts_state();
                assert!(
                    !rows.is_empty(),
                    "尝试行集应有工人夹具的 attempt"
                );
                let attempt_id = rows[0].attempt_id.clone();
                let row_el = window
                    .try_find(named(format!("ov-attempt-row-{attempt_id}")))
                    .expect("尝试行元素应在场");
                assert!(row_el.bounds().size.width > px(0.), "尝试行应有布局尺寸");
            })),
            Step::Snapshot("overview-active-attempts"),
            click(
                "尝试行（有工人，点击同工人行）",
                anchor(format!("ov-attempt-row-{attempt_id}")),
            ),
            Step::ExpectState(Box::new(move |studio, _, cx| {
                assert_eq!(
                    active_page(studio, cx).read(cx).selected_worker(),
                    Some(ACTIVE_SESSION),
                    "尝试行点击应按任务号对上工人会话并发 SelectWorker（task {task_id}）"
                );
            })),
            click("分段：时间线", segment("ov-active-seg", 2)),
            settle_timeline_page1(),
            Step::ExpectState(Box::new(|studio, window, cx| {
                let state = active_page(studio, cx).read(cx);
                assert_eq!(state.active_tab(), ActiveTab::Timeline);
                assert_eq!(
                    state.timeline_state().len(),
                    10,
                    "时间线第一页应恰 10 行（每页 10）"
                );
                assert!(
                    state.timeline_total() >= ACTIVE_TIMELINE_TASKS as u64,
                    "时间线应含夹具 12 条任务流转，实际 {}",
                    state.timeline_total()
                );
                assert_pager_page(window, &active_page(studio, cx), 1, "时间线第一页", cx);
            })),
            Step::Snapshot("overview-active-timeline"),
            click("分页下一页", by("next")),
            settle_timeline_page2(),
            Step::ExpectState(Box::new(|studio, window, cx| {
                let state = active_page(studio, cx).read(cx);
                let remaining =
                    usize::try_from(state.timeline_total().saturating_sub(10)).unwrap_or(0);
                assert_eq!(
                    state.timeline_state().len(),
                    remaining.min(10),
                    "第二页应收余下行"
                );
                assert_pager_page(window, &active_page(studio, cx), 2, "时间线第二页", cx);
            })),
            Step::Snapshot("overview-active-timeline-page2"),
            click("分段：审计", segment("ov-active-seg", 3)),
            settle_audit_loaded(),
            Step::ExpectState(Box::new(|studio, window, cx| {
                let state = active_page(studio, cx).read(cx);
                assert_eq!(state.active_tab(), ActiveTab::Audit);
                let rows = state.audit_state();
                assert!(!rows.is_empty(), "审计行集应含任务流转夹具行");
                let row_el = window
                    .try_find(named(format!("ov-audit-row-{}", rows[0].id)))
                    .expect("审计行元素应在场");
                assert!(row_el.bounds().size.width > px(0.), "审计行应有布局尺寸");
            })),
            Step::Snapshot("overview-active-audit"),
        ],
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![kpi_scenario(), decisions_scenario(), active_scenario()]
}
