//! 概览走查（spec G1 AC1–AC3 / ui-usage §1.2）：KPI 有数据态、页内滚动锚点、
//! KPI 点击跳 Bug 台账（真实入口）、里程碑筛选态下划线、窄屏三列收右栏；
//! 待裁决卡有数据态（阶段 pill / 标题 / 参考文件 chip / 动作组）、文档序列弹窗、
//! 打回流转弹窗（不确认）、核对 AC 进 AC 证据视图、验收通过 toast 与行集收敛；
//! 启动首屏默认选中第一个项目（ui-usage §7.3）。

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use forge_dispatch::DispatchService;
use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::escalations::{BRANCH_CHECK_KIND, EscalationOpenInput, open_escalation};
use forge_dispatch::events::{DispatchAppend, EventLog, EventType};
use forge_dispatch::studio_read::{
    AttemptPage, AttemptPageInput, BugIdInput, BugListPage, BugStats, BugStatsInput,
    GetBugResponse, MilestoneView, MilestoneViewInput, OverviewInput, OverviewSummary,
    ProjectInput, ProjectTree, ProjectTreeInput, ReadError, RoadmapXray, RoadmapXrayInput,
    ShellStatus, ShellStatusInput, SpecCardPage, SpecCardsInput, SpecDetailCard, SpecDetailInput,
    StudioReader, TaskDetailCard, TaskDetailCardInput, WorkerCard, WorkerDetail, WorkerDetailInput,
};
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::BugStatus;
use forge_project::filter::ListSort;
use forge_project::service::{
    BugOutcome, BugService, ListBugsInput, RecordBugInput, ResolveBugInput, SessionContext,
};
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::milestone::CreateMilestoneInput;
use forge_spec::roadmap::CreateRoadmapInput;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_task::add::{AddTaskInput, add_task};
use forge_task::add::{BatchAddTaskItem, BatchAddTasksInput, batch_add_tasks};
use forge_task::audit::AuditActor;
use forge_task::claim::{ClaimInput, claim};
use forge_task::machines::TaskStatus;
use forge_task::submit::{SubmitInput, SubmitResult, submit};
use forge_task::transition::{TransitionInput, transition_human};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::pages::project::overview::{OverviewEvent, OverviewPage};
use forge_ui::pages::project::overview_data::{
    DecisionItem, KernelDecisions, ProjectBugs, load_bug_top, load_decisions, load_spec_page,
};
use forge_ui::studio_read::{SharedReader, StudioReaderHandle, production_reader};
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestQueryExt as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, Pixels, Size, Window, point, px};

use crate::harness::{
    Anchor, Expect, Scenario, Step, click as raw_click, settle_stable, settle_when,
};
use crate::scenarios::support::{click, page_of, page_text, text_under};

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
    cell.borrow().clone().expect("裁决行键应已解析")
}

const DEC_SPEC_SLUG: &str = "ov-dec-spec";
const DEC_SPEC_TITLE: &str = "走查裁决规格";
const DEC_BLOCKED_SLUG: &str = "ov-dec";
const DEC_BLOCKED_LOCAL: &str = "ov-dec-blocked";
const DEC_BLOCKED_TITLE: &str = "走查受阻任务";
const DEC_ROLLBACK_LOCAL: &str = "ov-dec-rollback";
const DEC_ROLLBACK_TITLE: &str = "走查回滚失败任务";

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

/// 概览 KPI 夹具（批内幂等：ov-spec 已存在则跳过——shell-count-consistency 与
/// overview-kpi 在全量跑里先后叠加同一夹具，不幂等会 DuplicateSlug）。
/// shell-count-consistency 用独立项目键调它，计数真值不被 "" 公共桶累积污染。
fn build_fixture(project_key: &str) {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-ov-kpi", "", "概览走查项目");
    if !project_key.is_empty() {
        crate::project_seed::seed_project_row(
            &home,
            project_key,
            project_key,
            "计数一致性走查项目",
        );
    }
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    if specs
        .find_spec(project_key, "ov-spec")
        .expect("查概览走查 spec 失败")
        .is_some()
    {
        return;
    }
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: project_key.to_owned(),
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
                project_key: project_key.to_owned(),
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
                    project_key: project_key.to_owned(),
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
    record_overview_open_bug(&bugs, project_key);
}

fn record_overview_open_bug(bugs: &BugService, project_key: &str) {
    bugs.record_bug(
        &RecordBugInput {
            branch: None,
            commit_hash: None,
            project_key: project_key.to_owned(),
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

fn seed_decision_spec(specs: &SpecService, writer: &FsDocWriter, project_key: &str) {
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: project_key.to_owned(),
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
            writer,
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
                    project_key: project_key.to_owned(),
                    slug: DEC_SPEC_SLUG.to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                writer,
                WallClock.now(),
            )
            .expect("流转走查裁决 spec 至待验收");
    }
}

fn seed_blocked_decision_task(home: &Path, project_key: &str) {
    let conn = forge_compose::open_forge_db(home, &WallClock).expect("临时库打开失败");
    let guard = conn.lock().expect("连接锁");
    let added = batch_add_tasks(
        &guard,
        &WallClock,
        &BatchAddTasksInput {
            project_key,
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
    let blocked_id = added[0].task_id.clone();
    transition_human(
        &guard,
        &WallClock,
        &TransitionInput {
            project_key,
            task_id: &blocked_id,
            to_status: TaskStatus::Blocked,
            reason: "走查受阻：待裁决卡样例",
        },
        AuditActor::Core,
    )
    .expect("流转走查受阻任务");
    open_escalation(
        &guard,
        &WallClock,
        &EscalationOpenInput {
            project_key,
            slug: DEC_BLOCKED_SLUG,
            kind: "triage_over_limit",
            task_id: &blocked_id,
            local_id: DEC_BLOCKED_LOCAL,
            detail: "走查受阻：处置超限待裁决",
            session_id: None,
        },
    )
    .expect("登记走查受阻待裁决");
}

fn seed_rollback_decision_task(home: &Path, project_key: &str) {
    let conn = forge_compose::open_forge_db(home, &WallClock).expect("临时库打开失败");
    let mut guard = conn.lock().expect("连接锁");
    let added = batch_add_tasks(
        &guard,
        &WallClock,
        &BatchAddTasksInput {
            project_key,
            slug: DEC_BLOCKED_SLUG,
            spec_tiers: None,
            tasks: &[BatchAddTaskItem {
                local_id: DEC_ROLLBACK_LOCAL,
                title: DEC_ROLLBACK_TITLE,
                brief: None,
                acceptance_criteria_json: Some(r#"["走查回滚失败任务判据"]"#),
                priority: None,
                tiers_json: Some(r#"["chore"]"#),
                scope_json: None,
                context_json: None,
                depends_on: &[],
                before: &[],
            }],
        },
    )
    .expect("建走查回滚失败任务");
    let rollback_id = added[0].task_id.clone();
    claim(
        &mut guard,
        &WallClock,
        &ClaimInput {
            project_key,
            slug: DEC_BLOCKED_SLUG,
            local_id: Some(DEC_ROLLBACK_LOCAL),
            session_id: "walkthrough:ov-dec-rollback",
            predicate: None,
        },
    )
    .expect("领取走查回滚失败任务");
    submit(
        &mut guard,
        &WallClock,
        &SubmitInput {
            project_key,
            slug: DEC_BLOCKED_SLUG,
            local_id: DEC_ROLLBACK_LOCAL,
            result: SubmitResult::Success,
            summary: Some("走查已完成待回滚"),
            blocked: None,
            ac_results_json: Some(r#"[{"criterion":"走查回滚失败任务判据","met":true}]"#),
            commit_hash: None,
            files: None,
            file_groups: None,
            gates: None,
            evidence: None,
            evidence_debt: None,
            checkout_root: None,
            session_id: Some("walkthrough:ov-dec-rollback"),
            key_decisions: &[],
            notes: None,
        },
    )
    .expect("结算走查回滚失败任务为已完成");
    open_escalation(
        &guard,
        &WallClock,
        &EscalationOpenInput {
            project_key,
            slug: DEC_BLOCKED_SLUG,
            kind: BRANCH_CHECK_KIND,
            task_id: &rollback_id,
            local_id: DEC_ROLLBACK_LOCAL,
            detail: "走查回滚失败：提交分支校验回滚失败",
            session_id: None,
        },
    )
    .expect("登记走查回滚失败待裁决");
}

fn build_decision_fixture(project_key: &str) {
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    if specs
        .find_spec(project_key, DEC_SPEC_SLUG)
        .expect("查走查裁决 spec 失败")
        .is_some()
    {
        return;
    }
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    seed_decision_spec(&specs, &writer, project_key);
    drop(specs);
    drop(conn);
    seed_blocked_decision_task(&home, project_key);
    seed_rollback_decision_task(&home, project_key);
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

/// 步执行期解析锚的点击：夹具懒播种后行键才存在（KeyCell 在 Act 内填充），
/// 构造期无法确定锚 id 的点击一律走此缝。
fn runtime_click(control: &'static str, at: impl Fn() -> Anchor + 'static) -> Step {
    Step::Act {
        describe: control,
        action: Box::new(move |_, window, cx| raw_click(window, &at(), cx)),
    }
}

fn reload_overview() -> Step {
    Step::Act {
        describe: "概览页 KPI 按需重读内核",
        action: Box::new(|studio, _, cx| {
            let view = page_of(studio.read(cx), PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            page.update(cx, OverviewPage::reload_overview);
        }),
    }
}

fn reload_decisions() -> Step {
    Step::Act {
        describe: "概览页待裁决行按需重读内核",
        action: Box::new(|studio, _, cx| {
            let view = page_of(studio.read(cx), PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            page.update(cx, OverviewPage::reload_decisions);
        }),
    }
}

fn settle_kpi_loaded() -> Step {
    settle_when(
        "KPI 装配收敛且待裁决卡出现（夹具数据已读入）",
        |_, window, _| {
            window.try_find(eid("kpi-bugs")).is_some()
                && window.try_find(eid("ov-dec-card")).is_some()
        },
    )
}

fn settle_decisions_loaded() -> Step {
    settle_when(
        "待裁决行装配收敛（页面行集非空）",
        |studio, _, cx| {
            let view = page_of(studio, PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            !page.read(cx).decisions().is_empty()
        },
    )
}

/// 验收后行集收敛：该裁决 key 已从页面行集退场。
fn settle_row_gone(key: KeyCell) -> Step {
    settle_when(
        "验收后行集收敛（该裁决行退场）",
        move |studio, _, cx| {
            let Some(key) = key.borrow().clone() else {
                return false;
            };
            let view = page_of(studio, PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            !page.read(cx).decisions().iter().any(|row| row.key == key)
        },
    )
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
            card.origin.y >= canvas.origin.y
                && card.origin.y < canvas.origin.y + canvas.size.height,
            "点击 KPI 格 1 后待裁决卡应滚动入画布视口：card {card:?} canvas {canvas:?}"
        );
    })
}

fn expect_rows_match_kernel() -> Expect {
    Box::new(|studio, window, cx| {
        let view = page_of(studio, PageId::Overview);
        let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
        let rows: Vec<DecisionItem> = page.read(cx).decisions().to_vec();
        let kernel = kernel_decision_rows();
        assert_eq!(
            rows.len(),
            kernel.len(),
            "页面待裁决行数应与内核 pending_decisions 行集同源"
        );
        assert!(
            rows.len() >= 3,
            "夹具应至少产出待验收行、受阻异常行与回滚失败行，实际 {} 行",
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
            button
        };
        let spec_key = decision_row_key(DEC_SPEC_TITLE);
        expect_button_visible(window, "dec-reject", &spec_key, "待验收行动作「打回」按钮");
        expect_button_visible(
            window,
            "dec-accept",
            &spec_key,
            "待验收行动作「验收通过」按钮",
        );
        expect_button_visible(
            window,
            "dec-check-ac",
            &spec_key,
            "待验收行动作「核对 AC」按钮",
        );
        let blocked_key = decision_row_key(DEC_BLOCKED_TITLE);
        let blocked_fix = expect_button_visible(
            window,
            "dec-fix",
            &blocked_key,
            "受阻行动作「手动派生修复卡」按钮",
        );
        assert_eq!(
            blocked_fix.label(),
            Some("手动派生修复卡"),
            "受阻异常行主按钮文案应为「手动派生修复卡」"
        );
        let blocked_interrupt = expect_button_visible(
            window,
            "dec-interrupt",
            &blocked_key,
            "受阻行动作「转中断」按钮",
        );
        assert_eq!(
            blocked_interrupt.label(),
            Some("转中断"),
            "受阻异常行次按钮文案应为「转中断」"
        );
        let rollback_key = decision_row_key(DEC_ROLLBACK_TITLE);
        assert!(
            window
                .try_find(named(format!("dec-fix-{rollback_key}")))
                .is_none(),
            "回滚失败行不得渲染派生修复卡按钮"
        );
        let rollback_interrupt = expect_button_visible(
            window,
            "dec-interrupt",
            &rollback_key,
            "回滚失败行动作「转中断」按钮",
        );
        assert_eq!(
            rollback_interrupt.label(),
            Some("转中断"),
            "回滚失败行按钮文案应为「转中断」"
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
        );
        let decisions = window.find(eid("kpi-decisions")).bounds();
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
        assert!(acs.origin.y < bugs.origin.y, "第三格与第四格应换行");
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
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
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
        move |_, window, _| window.try_find(eid("kpi-specs-underline")).is_some() == shown,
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
                action: Box::new(|_, _, _| build_fixture(PROJECT_KEY)),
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
                let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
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
            Step::Scroll {
                control: "概览画布滚回顶部（规格 / Bug 卡有内容后画布更高，须滚回才能点 KPI 格）",
                at: by("overview-canvas"),
                delta: point(px(0.), px(1000.)),
            },
            settle_when(
                "画布滚回顶部（KPI 条重新可见）",
                |_, window, _| window.find(eid("kpi-specs")).bounds().origin.y > px(0.),
            ),
            click("KPI 格 2 待验收规格", by("kpi-specs")),
            settle_underline(false),
            click("KPI 格 4 未闭环 Bug", by("kpi-bugs")),
            Step::ExpectState(Box::new(|studio, _, _| {
                assert_eq!(
                    studio.current_page(),
                    PageId::Ledger,
                    "KPI 格 4 应跳 Bug 台账"
                );
                assert!(studio.nav_stack().last().is_some(), "台账跳转应入导航栈");
            })),
            Step::Act {
                describe: "经壳回跳清栈回概览",
                action: Box::new(|studio, _, cx| {
                    studio.update(cx, |studio, cx| studio.jump_back(0, cx));
                }),
            },
            reload_overview(),
            settle_kpi_loaded(),
            Step::Resize { size: NARROW_SIZE },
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
/// 走查子进程内构造：FORGE_HOME 已是隔离子进程的临时根。夹具经首个 Act
/// 懒播种（装配守卫禁构造期播种），裁决行键随之在 Act 内解析进 KeyCell，
/// 点击锚经 runtime_click 在步执行期取键。
fn decisions_scenario() -> Scenario {
    let dec_key: KeyCell = std::rc::Rc::new(std::cell::RefCell::new(None));
    let blocked_key: KeyCell = std::rc::Rc::new(std::cell::RefCell::new(None));
    let rollback_key: KeyCell = std::rc::Rc::new(std::cell::RefCell::new(None));
    Scenario {
        ignored: false,
        name: "overview-decisions",
        size: OVERVIEW_SIZE,
        steps: vec![
            Step::Act {
                describe: "生产写径构造待裁决夹具",
                action: Box::new({
                    let dec_key = std::rc::Rc::clone(&dec_key);
                    let blocked_key = std::rc::Rc::clone(&blocked_key);
                    let rollback_key = std::rc::Rc::clone(&rollback_key);
                    move |_, _, _| {
                        build_decision_fixture(PROJECT_KEY);
                        dec_key
                            .borrow_mut()
                            .replace(decision_row_key(DEC_SPEC_TITLE));
                        blocked_key
                            .borrow_mut()
                            .replace(decision_row_key(DEC_BLOCKED_TITLE));
                        rollback_key
                            .borrow_mut()
                            .replace(decision_row_key(DEC_ROLLBACK_TITLE));
                    }
                }),
            },
            reload_decisions(),
            settle_decisions_loaded(),
            Step::ExpectState(expect_rows_match_kernel()),
            Step::Snapshot("overview-decisions"),
            runtime_click("打开裁决参考文档弹窗", {
                let dec_key = std::rc::Rc::clone(&dec_key);
                move || anchor(format!("dec-ref-{}-0", key_of(&dec_key)))
            }),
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
                let text = page_text(window);
                assert!(
                    text.contains("走查裁决文档") || text.contains("裁决正文段落"),
                    "裁决项 spec.md 弹窗应显示正文（规格目录根绝对路径解析），快照含 {text:?}"
                );
            })),
            Step::Snapshot("overview-decisions-doc"),
            Step::Act {
                describe: "关闭文档弹窗",
                action: Box::new(|_, window, cx| window.close_dialog(cx)),
            },
            // 弹窗关闭有退场动画：等覆盖层真正注销再点下一个控件，避免点击被残影吞掉。
            settle_when("文档弹窗退场完成", |_, window, _| {
                window.try_find(eid("dialog")).is_none()
            }),
            runtime_click("打开打回流转弹窗", {
                let dec_key = std::rc::Rc::clone(&dec_key);
                move || anchor(format!("dec-reject-{}", key_of(&dec_key)))
            }),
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
            settle_when("流转弹窗退场完成", |_, window, _| {
                window.try_find(eid("dialog")).is_none()
            }),
            runtime_click("核对 AC 进 AC 证据视图", {
                let dec_key = std::rc::Rc::clone(&dec_key);
                move || anchor(format!("dec-check-ac-{}", key_of(&dec_key)))
            }),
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
            runtime_click("确认验收通过", {
                let dec_key = std::rc::Rc::clone(&dec_key);
                move || anchor(format!("dec-accept-{}", key_of(&dec_key)))
            }),
            settle_when("验收 toast 出现", |_, window, _| {
                window.try_find(eid("notification")).is_some()
            }),
            settle_row_gone(std::rc::Rc::clone(&dec_key)),
            Step::ExpectState(Box::new({
                let blocked_key = std::rc::Rc::clone(&blocked_key);
                let rollback_key = std::rc::Rc::clone(&rollback_key);
                move |studio, window, cx| {
                    let view = page_of(studio, PageId::Overview);
                    let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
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
                        window
                            .try_find(named(format!("ov-dec-row-{blocked}")))
                            .is_some(),
                        "受阻行元素应在场"
                    );
                    let rollback = key_of(&rollback_key);
                    assert!(
                        rows.iter().any(|row| row.key == rollback),
                        "回滚失败行应在验收后保留"
                    );
                    assert!(
                        window
                            .try_find(named(format!("ov-dec-row-{rollback}")))
                            .is_some(),
                        "回滚失败行元素应在场"
                    );
                }
            })),
            Step::Snapshot("overview-decisions-accepted"),
            runtime_click("受阻行点击「手动派生修复卡」", {
                let blocked_key = std::rc::Rc::clone(&blocked_key);
                move || anchor(format!("dec-fix-{}", key_of(&blocked_key)))
            }),
            settle_row_gone(std::rc::Rc::clone(&blocked_key)),
            Step::ExpectState(Box::new({
                let blocked_key = std::rc::Rc::clone(&blocked_key);
                let rollback_key = std::rc::Rc::clone(&rollback_key);
                move |studio, window, cx| {
                    let view = page_of(studio, PageId::Overview);
                    let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                    let rows: Vec<DecisionItem> = page.read(cx).decisions().to_vec();
                    let blocked = key_of(&blocked_key);
                    assert!(
                        !rows.iter().any(|row| row.key == blocked),
                        "点击手动派生修复卡后受阻行应退场，实际 {rows:?}"
                    );
                    assert!(
                        window
                            .try_find(named(format!("ov-dec-row-{blocked}")))
                            .is_none(),
                        "点击手动派生修复卡后受阻行元素应移除"
                    );
                    let rollback = key_of(&rollback_key);
                    assert!(
                        rows.iter().any(|row| row.key == rollback),
                        "回滚失败行应在受阻行派生后保留"
                    );
                }
            })),
            Step::Snapshot("overview-decisions-blocked-derived"),
            runtime_click("回滚失败行点击「转中断」", {
                let rollback_key = std::rc::Rc::clone(&rollback_key);
                move || anchor(format!("dec-interrupt-{}", key_of(&rollback_key)))
            }),
            settle_row_gone(std::rc::Rc::clone(&rollback_key)),
            Step::ExpectState(Box::new(move |studio, window, cx| {
                let view = page_of(studio, PageId::Overview);
                let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                let rows: Vec<DecisionItem> = page.read(cx).decisions().to_vec();
                let rollback = key_of(&rollback_key);
                assert!(
                    !rows.iter().any(|row| row.key == rollback),
                    "点击转中断后回滚失败行应退场，实际 {rows:?}"
                );
                assert!(
                    window
                        .try_find(named(format!("ov-dec-row-{rollback}")))
                        .is_none(),
                    "点击转中断后回滚失败行元素应移除"
                );
            })),
            Step::Snapshot("overview-decisions-rollback-interrupted"),
        ],
    }
}

const DIR_ROW_KEYS: [&str; 7] = [
    "workspace.forge",
    "project.docs_dir",
    "project.probes_dir",
    "project.spikes_dir",
    "project.tmp_dir",
    "project.worktrees_dir",
    "spec.dir",
];

const WORKSPACE_CHILD_LABELS: [&str; 6] = [
    "文档 (.forge/docs)",
    "探针脚本 (.forge/probes)",
    "方案验证 (.forge/spikes)",
    "临时区 (.forge/tmp)",
    "Worktree (.forge/worktrees)",
    "规格 (.forge/specs)",
];

const REMOVED_ELEMENT_IDS: [&str; 13] = [
    "ov-active-seg",
    "ov-active-idle",
    "ov-active-bar",
    "ov-active-label",
    "ov-active-to-roadmap",
    "ov-wi",
    "ov-wi-kv",
    "ov-wi-events",
    "ov-wi-close",
    "ov-cfg-experts",
    "ov-cfg-skills",
    "ov-cfg-mcp",
    "ov-cfg-hooks",
];

fn overview_page_of(studio: &Studio) -> gpui_kit::Entity<OverviewPage> {
    page_of(studio, PageId::Overview)
        .downcast::<OverviewPage>()
        .unwrap_or_else(|_| panic!("概览页视图类型不符"))
}

fn reload_config() -> Step {
    Step::Act {
        describe: "概览页右栏产物目录按需重读",
        action: Box::new(|studio, _, cx| {
            overview_page_of(studio.read(cx)).update(cx, OverviewPage::reload_config);
        }),
    }
}

fn settle_dir_panel() -> Step {
    settle_when(
        "产物目录面板装配收敛（工作区 .forge 目录树 + 七个目录行在场）",
        |studio, window, cx| {
            overview_page_of(studio)
                .read(cx)
                .config()
                .is_some_and(|config| config.dirs.len() == 1)
                && DIR_ROW_KEYS
                    .iter()
                    .all(|key| window.try_find(named(format!("cfg-dir-{key}"))).is_some())
        },
    )
}

fn expect_dir_panel() -> Expect {
    Box::new(|studio, window, cx| {
        let page = overview_page_of(studio);
        let config = page.read(cx).config().expect("配置应已装配").clone();
        assert_eq!(
            config.project_root,
            forge_ui::studio_read::decision_doc_root(PROJECT_KEY),
            "概览页头应持有项目根目录"
        );
        assert_eq!(config.dirs[0].key, "workspace.forge");
        assert_eq!(config.dirs[0].label, "项目工作区 (.forge/)");
        assert_eq!(config.dirs[0].dir, config.project_root.join(".forge"));
        let child_labels: Vec<&str> = config.dirs[0]
            .children
            .iter()
            .map(|child| child.label.as_str())
            .collect();
        assert_eq!(
            child_labels, WORKSPACE_CHILD_LABELS,
            ".forge 下应恰六项产物目录"
        );
        for key in DIR_ROW_KEYS {
            let row = window
                .try_find(named(format!("cfg-dir-{key}")))
                .unwrap_or_else(|| panic!("产物目录行 {key} 应在场"));
            assert!(
                row.visible() && row.bounds().size.height > px(0.),
                "产物目录行 {key} 应可见且有布局尺寸，实测 {:?}",
                row.bounds()
            );
            let open_btn = window
                .try_find(named(format!("cfg-dir-open-{key}")))
                .unwrap_or_else(|| panic!("产物目录行 {key} 应带「打开文件夹」按钮"));
            assert!(
                open_btn.visible() && open_btn.bounds().size.height > px(0.),
                "产物目录行 {key} 的「打开文件夹」按钮应可见且有布局尺寸，实测 {:?}",
                open_btn.bounds()
            );
        }
    })
}

fn expect_removed_cards_absent() -> Expect {
    Box::new(|_, window, _| {
        for id in REMOVED_ELEMENT_IDS {
            assert!(
                window.try_find(eid(id)).is_none(),
                "精简后概览页不应再渲染 {id}"
            );
        }
        let worker_rows = window
            .elements()
            .into_iter()
            .filter(|element| {
                element
                    .path()
                    .last()
                    .is_some_and(|id| id.to_string().starts_with("ov-worker-row-"))
            })
            .count();
        assert_eq!(worker_rows, 0, "精简后概览页不应再渲染工人行");
    })
}

fn active_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "overview-active",
        size: OVERVIEW_SIZE,
        steps: vec![
            reload_config(),
            settle_dir_panel(),
            Step::ExpectState(expect_dir_panel()),
            Step::ExpectState(expect_removed_cards_absent()),
            Step::Snapshot("overview-active"),
        ],
    }
}

/// 规格进度夹具规模：12 份未完成 + 1 份已完成 = 13 份，>10 行触发分页且
/// 已完成排末页（读模型未完成在前）。
const SPEC_PROGRESS_UNFINISHED: usize = 12;
const SPEC_RM: &str = "ov-sp-rm";
const SPEC_MILE_SLUG: &str = "ov-sp-mile";
const SPEC_DONE_SLUG: &str = "ov-sp-done";
const SPEC_DONE_TITLE: &str = "规格进度已完成规格";

/// 规格进度夹具：路线图 + 里程碑 + 里程碑内规格 1 份 + 独立规格 11 份（草稿）
/// + 已完成规格 1 份，全部经生产写径。返回里程碑 id（筛选锚）。
fn build_spec_progress_fixture() -> String {
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: SPEC_RM.to_owned(),
                title: "规格进度走查路线图".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建规格进度路线图");
    let milestone = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: "规格进度里程碑".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建规格进度里程碑");
    let create = |slug: String, title: String, milestone_id: Option<String>| {
        let slug_static: &'static str = Box::leak(slug.into_boxed_str());
        let title_static: &'static str = Box::leak(title.into_boxed_str());
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: PROJECT_KEY.to_owned(),
                    slug: slug_static.to_owned(),
                    title: title_static.to_owned(),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "G".to_owned(),
                        brief: None,
                        acs: vec!["规格进度走查 AC 一".to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id,
                },
                &writer,
                WallClock.now(),
            )
            .expect("建规格进度夹具 spec");
    };
    create(
        SPEC_MILE_SLUG.to_owned(),
        "规格进度里程碑规格".to_owned(),
        Some(milestone.id.clone()),
    );
    for ix in 0..SPEC_PROGRESS_UNFINISHED - 1 {
        create(
            format!("ov-sp-{ix:02}"),
            format!("规格进度独立规格 {ix:02}"),
            None,
        );
    }
    create(SPEC_DONE_SLUG.to_owned(), SPEC_DONE_TITLE.to_owned(), None);
    for to in [
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
        SpecStatus::Completed,
    ] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: PROJECT_KEY.to_owned(),
                    slug: SPEC_DONE_SLUG.to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                WallClock.now(),
            )
            .expect("流转已完成规格");
    }
    milestone.id
}

/// 与页面同源的内核规格进度页（production_reader 只读面 + load_spec_page）。
fn kernel_spec_page(project_key: &str, milestone_id: Option<&str>, offset: u64) -> SpecCardPage {
    let home = catalog::forge_home();
    let reader = production_reader(&home);
    load_spec_page(&reader, project_key, milestone_id, offset).expect("内核规格进度装配")
}

fn reload_specs() -> Step {
    Step::Act {
        describe: "概览页规格进度卡按需重读内核",
        action: Box::new(|studio, _, cx| {
            let view = page_of(studio.read(cx), PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            page.update(cx, OverviewPage::reload_specs);
        }),
    }
}

fn reload_bugs() -> Step {
    Step::Act {
        describe: "概览页待修复 Bug 卡按需重读内核",
        action: Box::new(|studio, _, cx| {
            let view = page_of(studio.read(cx), PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            page.update(cx, OverviewPage::reload_bugs);
        }),
    }
}

fn bugs_page_of(studio: &Studio, _cx: &App) -> gpui_kit::Entity<OverviewPage> {
    let view = page_of(studio, PageId::Overview);
    view.downcast::<OverviewPage>()
        .unwrap_or_else(|_| panic!("概览页视图类型不符"))
}

/// 规格进度卡走查（spec G1 AC）：分页（13 份 → 每页 10，已完成排末页）、
/// 里程碑筛选（卡头里程碑名 + 「1 份」）、状态 pill 开流转弹窗（不确认）、
/// 行点击进 Spec 详情（AcLink）。
#[expect(
    clippy::too_many_lines,
    reason = "规格进度卡走查编排：夹具 → 分页 → 筛选 → 流转弹窗 → 行导航，顺序语义"
)]
fn spec_progress_scenario() -> Scenario {
    let milestone_slot: std::rc::Rc<std::cell::RefCell<String>> =
        std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let milestone_seed = std::rc::Rc::clone(&milestone_slot);
    let milestone_filter = std::rc::Rc::clone(&milestone_slot);
    let milestone_assert = std::rc::Rc::clone(&milestone_slot);
    Scenario {
        ignored: false,
        name: "overview-spec-progress",
        size: OVERVIEW_SIZE,
        steps: vec![
            Step::Act {
                describe: "生产写径构造规格进度夹具（13 份规格 + 里程碑）",
                action: Box::new(move |_, _, _| {
                    *milestone_seed.borrow_mut() = build_spec_progress_fixture();
                }),
            },
            reload_specs(),
            settle_when(
                "规格进度第一页装配收敛（每页 10 行，夹具 13 份 + 前序场景规格）",
                |studio, _, cx| {
                    let page = bugs_page_of(studio, cx);
                    let state = page.read(cx);
                    state.spec_cards().len() == 10
                        && state.spec_total() >= 13
                        && state
                            .spec_cards()
                            .iter()
                            .all(|card| card.slug != SPEC_DONE_SLUG)
                },
            ),
            Step::ExpectState(Box::new(|_studio, window, _cx| {
                let page1 = kernel_spec_page(PROJECT_KEY, None, 0);
                assert!(
                    page1.rows.iter().all(|card| card.slug != SPEC_DONE_SLUG),
                    "未完成在前：第一页不应含已完成规格"
                );
                for card in &page1.rows {
                    let row = window
                        .try_find(named(format!("ov-spec-row-{}", card.slug)))
                        .unwrap_or_else(|| panic!("规格行 {} 应在场", card.slug));
                    assert!(
                        row.bounds().size.width > px(0.) && row.bounds().size.height > px(0.),
                        "规格行 {} 应有布局尺寸，实测 {:?}",
                        card.slug,
                        row.bounds()
                    );
                    let bar = window
                        .try_find(named(format!("ov-spec-bar-{}", card.slug)))
                        .expect("迷你进度条应在场");
                    assert!(bar.bounds().size.width > px(0.), "迷你进度条应有布局尺寸");
                }
                let label = window
                    .try_find(eid("ov-spec-label"))
                    .expect("多页数据应渲染规格进度分页条");
                assert!(label.bounds().size.width > px(0.), "分页条应可见");
                let count = window
                    .try_find(eid("ov-spec-count"))
                    .expect("卡头计数应在场");
                assert!(count.bounds().size.width > px(0.), "卡头「N 份」应可见");
            })),
            Step::Snapshot("overview-spec-progress"),
            Step::Act {
                describe: "规格进度跳到末页（分页条按页码跳转，前序场景规格数不定）",
                action: Box::new(|studio, _, cx| {
                    let view = page_of(studio.read(cx), PageId::Overview);
                    let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                    let total = page.read(cx).spec_total();
                    let last = usize::try_from(total.div_ceil(10)).unwrap_or(1).max(1);
                    page.update(cx, |page, cx| page.set_spec_page(last, cx));
                }),
            },
            settle_when(
                "规格进度末页装配收敛（余行入页且含已完成）",
                |studio, _, cx| {
                    let page = bugs_page_of(studio, cx);
                    let state = page.read(cx);
                    !state.spec_cards().is_empty()
                        && state
                            .spec_cards()
                            .iter()
                            .any(|card| card.slug == SPEC_DONE_SLUG)
                },
            ),
            Step::ExpectState(Box::new(|studio, window, cx| {
                let page = bugs_page_of(studio, cx);
                let state = page.read(cx);
                let done = state
                    .spec_cards()
                    .iter()
                    .find(|card| card.slug == SPEC_DONE_SLUG)
                    .expect("已完成规格应在末页");
                assert_eq!(done.status, "completed", "已完成规格状态为 completed");
                let done_index = state
                    .spec_cards()
                    .iter()
                    .position(|card| card.slug == SPEC_DONE_SLUG)
                    .expect("已完成规格应在页内");
                assert!(
                    state.spec_cards()[done_index..]
                        .iter()
                        .all(|card| card.status == "completed"),
                    "未完成在前：已完成规格之后不应再有未完成规格，实测 {:?}",
                    state
                        .spec_cards()
                        .iter()
                        .map(|card| (card.slug.as_str(), card.status.as_str()))
                        .collect::<Vec<_>>()
                );
                let completed = state
                    .spec_cards()
                    .iter()
                    .filter(|card| card.status == "completed")
                    .count();
                let toggle = window
                    .try_find(eid("ov-spec-completed-toggle"))
                    .expect("已完成规格应折成一行计数");
                assert!(toggle.visible() && toggle.bounds().size.width > px(0.));
                assert!(
                    text_under(window, "ov-spec-completed-toggle")
                        .contains(&format!("已完成 {completed} 份")),
                    "计数行应写明已完成份数 {completed}，实测 {:?}",
                    text_under(window, "ov-spec-completed-toggle")
                );
                assert!(
                    window
                        .try_find(named(format!("ov-spec-row-{SPEC_DONE_SLUG}")))
                        .is_none(),
                    "折叠态不应渲染已完成规格行"
                );
            })),
            Step::Snapshot("overview-spec-progress-last"),
            click("展开已完成规格计数行", by("ov-spec-completed-toggle")),
            settle_when("已完成规格行展开入场", |_, window, _| {
                window
                    .try_find(named(format!("ov-spec-row-{SPEC_DONE_SLUG}")))
                    .is_some()
            }),
            Step::ExpectState(Box::new(|_, window, _| {
                let row = window
                    .try_find(named(format!("ov-spec-row-{SPEC_DONE_SLUG}")))
                    .expect("展开后已完成规格行应在场");
                assert!(row.bounds().size.width > px(0.) && row.bounds().size.height > px(0.));
            })),
            Step::Snapshot("overview-spec-progress-completed-expanded"),
            Step::Act {
                describe: "状态注入：设置规格进度里程碑筛选",
                action: Box::new({
                    let milestone_slot = milestone_filter;
                    move |studio, _, cx| {
                        let view = page_of(studio.read(cx), PageId::Overview);
                        let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                        let milestone_id = milestone_slot.borrow().clone();
                        page.update(cx, |page, cx| {
                            page.set_milestone_filter(Some(milestone_id), cx);
                        });
                    }
                }),
            },
            settle_when("里程碑筛选装配收敛（1 份）", |studio, _, cx| {
                let page = bugs_page_of(studio, cx);
                let state = page.read(cx);
                state.spec_total() == 1
                    && state
                        .spec_cards()
                        .first()
                        .is_some_and(|card| card.slug == SPEC_MILE_SLUG)
            }),
            Step::ExpectState(Box::new(move |_studio, window, _cx| {
                let milestone_id = milestone_assert.borrow();
                assert_eq!(
                    kernel_spec_page(PROJECT_KEY, Some(&milestone_id), 0)
                        .rows
                        .len(),
                    1,
                    "内核同源：按里程碑过滤后仅 1 份"
                );
                let name = window
                    .try_find(eid("ov-spec-filter-name"))
                    .expect("卡头里程碑名应在场");
                assert!(name.bounds().size.width > px(0.), "卡头里程碑名应可见");
            })),
            Step::Snapshot("overview-spec-progress-filtered"),
            click(
                "里程碑规格状态 pill",
                anchor(format!("ov-spec-pill-{SPEC_MILE_SLUG}")),
            ),
            settle_when("流转弹窗入场", |_, window, _| {
                window.try_find(eid("tr-body")).is_some()
            }),
            Step::ExpectState(Box::new(|_, window, _| {
                assert!(
                    window.try_find(eid("tr-edge-0")).is_some(),
                    "实现中规格的流转边（推进待验收）应在场"
                );
                assert!(
                    window.try_find(eid("tr-confirm")).is_some(),
                    "流转弹窗确认按钮应在场"
                );
            })),
            Step::Snapshot("overview-spec-progress-transition"),
            Step::Act {
                describe: "关闭流转弹窗（不确认）",
                action: Box::new(|_, window, cx| window.close_dialog(cx)),
            },
            // 弹窗退场动画期间覆盖层仍在场，等注销后再点行。
            settle_when("流转弹窗退场完成", |_, window, _| {
                window.try_find(eid("dialog")).is_none()
            }),
            click(
                "规格行点击进 Spec 详情",
                anchor(format!("ov-spec-row-{SPEC_MILE_SLUG}")),
            ),
            Step::ExpectState(Box::new(|studio, _, _| {
                assert_eq!(
                    studio.current_page(),
                    PageId::SpecDetail,
                    "规格行点击应进 Spec 详情"
                );
                assert_eq!(
                    studio.nav_stack().last(),
                    Some(&forge_ui::pages::NavTarget::SpecDetail {
                        slug: SPEC_MILE_SLUG.to_owned(),
                        view: forge_ui::pages::SpecView::AcLink,
                    }),
                    "规格行点击应携带 AcLink 视图"
                );
            })),
            Step::Act {
                describe: "经壳回跳清栈回概览",
                action: Box::new(|studio, _, cx| {
                    studio.update(cx, |studio, cx| studio.jump_back(0, cx));
                }),
            },
        ],
    }
}

/// Bug 卡夹具：4 份开放 bug（1 份带错误类型，1 份带前序构成复发链），
/// 全部经生产写径。返回内核同源前 3 条 id（点击锚）。
fn build_bug_fixture() -> Vec<String> {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-ov-kpi", "", "概览走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let bugs = BugService::from_parts(Arc::clone(&conn), Arc::new(FailRunner), Arc::new(WallClock));
    let record = |summary: &str, error_type: Option<&str>, recurrence_of: Option<&str>| {
        bugs.record_bug(
            &RecordBugInput {
                branch: None,
                commit_hash: None,
                project_key: PROJECT_KEY.to_owned(),
                summary: summary.to_owned(),
                bug_desc: "描述".to_owned(),
                trigger_desc: "触发".to_owned(),
                expected: "预期".to_owned(),
                actual: "实际".to_owned(),
                suspected: None,
                error_type: error_type.map(str::to_owned),
                recurrence_of: recurrence_of.map(str::to_owned),
                source_task_id: None,
                container_slug: None,
            },
            &SessionContext::default(),
        )
        .expect("记 Bug 卡夹具")
        .card
        .row
        .id
    };
    let first = record("概览Bug卡走查缺陷甲", None, None);
    record("概览Bug卡走查复发缺陷", None, Some(&first));
    record("概览Bug卡走查缺陷丙", None, None);
    // 带错误类型的 bug 最后记（open 首页按 Active 排序取最新，保证入前 3 条）。
    record("概览Bug卡走查缺陷丁", Some("walk-red"), None);
    // 空项目行在窗口挂载前预置：项目弹层清单随壳启动装配，挂载后补种不进清单。
    crate::project_seed::seed_project_row(
        &home,
        "walk-proj-ovb",
        "walk-proj-ovb",
        "Bug 卡走查空项目",
    );
    // 空项目种一条路线图（幂等）：「进行中 / 规格列表」空态下一步以 first_roadmap
    // 为去向，无路线图时按钮不渲染。
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let has_roadmap = specs
        .list_roadmaps("walk-proj-ovb")
        .expect("列空项目 roadmap 失败")
        .iter()
        .any(|roadmap| roadmap.slug == "ovb-rm");
    if !has_roadmap {
        specs
            .create_roadmap(
                &CreateRoadmapInput {
                    project_key: "walk-proj-ovb".to_owned(),
                    slug: "ovb-rm".to_owned(),
                    title: "Bug 卡走查空项目路线图".to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                WallClock.now(),
            )
            .expect("建空项目 roadmap");
    }
    let source = ProjectBugs::new(BugService::from_parts(
        Arc::clone(&conn),
        Arc::new(FailRunner),
        Arc::new(WallClock),
    ));
    let top = load_bug_top(&source, PROJECT_KEY).expect("内核 Bug 首页装配");
    assert!(
        top.total >= 4,
        "夹具应至少产出 4 份开放 bug，实际 {}",
        top.total
    );
    top.rows.iter().map(|row| row.id.clone()).collect()
}

/// 待修复 Bug 卡走查（spec G1 AC）：open 前 3 条 + 「全部 (N) ›」→ Bug 台账；
/// 行点击发 OpenBug（弹窗宿主在 ledger，落地前不导航）；切空项目验「无待修复 Bug」。
#[expect(
    clippy::too_many_lines,
    reason = "Bug 卡走查编排：夹具 → 前 3 条 → 全部跳台账 → 空项目无数据态，顺序语义"
)]
fn bugs_scenario() -> Scenario {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-ov-kpi", "", "概览走查项目");
    crate::project_seed::seed_project_row(
        &home,
        "walk-proj-ovb",
        "walk-proj-ovb",
        "Bug 卡走查空项目",
    );
    let top_ids: std::rc::Rc<std::cell::RefCell<Vec<String>>> =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let ids_seed = std::rc::Rc::clone(&top_ids);
    let ids_assert = std::rc::Rc::clone(&top_ids);
    let ids_click = std::rc::Rc::clone(&top_ids);
    let empty_project = "walk-proj-ovb";
    Scenario {
        ignored: false,
        name: "overview-bugs",
        size: OVERVIEW_SIZE,
        steps: vec![
            Step::Act {
                describe: "生产写径构造 Bug 卡夹具（4 份开放 bug）",
                action: Box::new(move |_, _, _| {
                    *ids_seed.borrow_mut() = build_bug_fixture();
                }),
            },
            reload_bugs(),
            settle_when(
                "Bug 卡装配收敛（前 3 条，全量含夹具 4 份与前序场景 bug）",
                |studio, _, cx| {
                    let page = bugs_page_of(studio, cx);
                    let state = page.read(cx);
                    state.bug_rows().len() == 3 && state.bug_total() >= 4
                },
            ),
            Step::ExpectState(Box::new(move |studio, window, cx| {
                let page = bugs_page_of(studio, cx);
                let top_ids = ids_assert.borrow();
                for id in top_ids.iter() {
                    let row = window
                        .try_find(named(format!("ov-bug-row-{id}")))
                        .unwrap_or_else(|| panic!("Bug 行 {id} 应在场"));
                    assert!(
                        row.bounds().size.width > px(0.) && row.bounds().size.height > px(0.),
                        "Bug 行 {id} 应有布局尺寸，实测 {:?}",
                        row.bounds()
                    );
                }
                assert!(
                    window.try_find(eid("ov-bug-empty")).is_none(),
                    "有数据态不应渲染「无待修复 Bug」"
                );
                let all = window
                    .try_find(eid("ov-bug-all"))
                    .expect("「全部 (N) ›」入口应在场");
                assert!(all.bounds().size.width > px(0.), "全部入口应可见");
                let error_pill = window
                    .try_find(eid("ov-bug-error-type"))
                    .expect("错误类型 pill（walk-red）应在场");
                assert!(error_pill.bounds().size.width > px(0.));
                // 显示词表抽查（概览面）：Bug 行首为摘要，uuid 只以短标识降级进次行。
                let first_id = page.read(cx).bug_rows()[0].id.clone();
                let row_text = text_under(window, &format!("ov-bug-row-{first_id}"));
                assert!(
                    !row_text.contains(&first_id),
                    "Bug 行不应整串 uuid 上屏：{row_text}"
                );
                assert!(
                    row_text.contains(&format!(
                        "Bug {}",
                        forge_ui::common::labels::short_id(&first_id)
                    )),
                    "Bug 行次行应以「Bug 短标识」承载 uuid 次要信息：{row_text}"
                );
                assert!(
                    row_text.contains("待修复"),
                    "Bug 行状态 pill 应走词表中文：{row_text}"
                );
                assert_eq!(page.read(cx).bug_rows().len(), 3, "Bug 卡应只渲染前 3 条");
            })),
            Step::Snapshot("overview-bugs"),
            runtime_click(
                "Bug 行点击（发 OpenBug 开详情弹窗）",
                move || {
                    let id = ids_click.borrow()[0].clone();
                    anchor(format!("ov-bug-row-{id}"))
                },
            ),
            settle_when("Bug 详情弹窗入场", |_, window, _| {
                window.try_find(eid("detail-body")).is_some()
            }),
            Step::ExpectState(Box::new(|studio, _, _| {
                assert_eq!(
                    studio.current_page(),
                    PageId::Overview,
                    "行点击发 OpenBug 只开弹窗，不应跨页"
                );
                assert!(
                    studio.nav_stack().is_empty(),
                    "OpenBug 无跨页目标，不应入导航栈"
                );
            })),
            Step::Act {
                describe: "关闭 Bug 详情弹窗",
                action: Box::new(|_, window, cx| window.close_dialog(cx)),
            },
            settle_when("弹窗退场完成", |_, window, _| {
                window.try_find(eid("dialog")).is_none()
            }),
            click("全部 (4) › 跳 Bug 台账", by("ov-bug-all")),
            Step::ExpectState(Box::new(|studio, _, _| {
                assert_eq!(
                    studio.current_page(),
                    PageId::Ledger,
                    "「全部 (N) ›」应跳 Bug 台账"
                );
            })),
            Step::Act {
                describe: "经壳回跳清栈回概览",
                action: Box::new(|studio, _, cx| {
                    studio.update(cx, |studio, cx| studio.jump_back(0, cx));
                }),
            },
            settle_when("回跳后概览重建完成", |studio, _, cx| {
                studio.current_page() == PageId::Overview
                    && bugs_page_of(studio, cx).read(cx).bug_total() >= 4
            }),
            click("项目切换入口", by("proj-switch")),
            click("项目切换入口", by("proj-switch")),
            click("项目切换入口", by("proj-switch")),
            settle_when("项目弹层打开", |_, window, _| {
                window
                    .try_find(ElementId::from("proj-pop-content"))
                    .is_some_and(|snapshot| snapshot.visible())
            }),
            click("切换到 Bug 卡走查空项目", by("proj-row-walk-proj-ovb")),
            settle_when("项目已切换且概览重建", |studio, _, _| {
                studio.project_key() == Some(empty_project)
            }),
            settle_when(
                "无数据态收敛（无待修复 Bug + 暂无规格）",
                |_, window, _| window.try_find(eid("ov-bug-empty")).is_some(),
            ),
            Step::ExpectState(Box::new(|studio, window, cx| {
                let page = bugs_page_of(studio, cx);
                let state = page.read(cx);
                assert!(
                    state.bug_rows().is_empty() && state.bug_total() == 0,
                    "空项目 Bug 行集应为空，实际 {} 行 / 总数 {}",
                    state.bug_rows().len(),
                    state.bug_total()
                );
                assert!(
                    window.try_find(eid("ov-spec-empty")).is_some(),
                    "空项目规格进度应渲染空态"
                );
                assert!(
                    window.try_find(eid("ov-spec-create")).is_none(),
                    "规格空态已砍掉诱饵按钮 ov-spec-create"
                );
                let bug_empty = window
                    .try_find(eid("ov-bug-empty"))
                    .expect("空态行 ov-bug-empty 应在场");
                assert!(bug_empty.visible(), "空态行 ov-bug-empty 应可见");
                let action = window
                    .try_find(eid("ov-bug-to-ledger"))
                    .expect("空态 ov-bug-empty 应带下一步入口 ov-bug-to-ledger");
                assert!(
                    action.visible() && action.bounds().size.width > px(0.),
                    "下一步入口 ov-bug-to-ledger 应在场可见"
                );
            })),
            click("Bug 空态「去 Bug 台账」", by("ov-bug-to-ledger")),
            Step::ExpectState(Box::new(|studio, _, _| {
                assert_eq!(
                    studio.current_page(),
                    PageId::Ledger,
                    "Bug 空态下一步应跳 Bug 台账"
                );
            })),
            Step::Act {
                describe: "经壳回跳清栈回概览",
                action: Box::new(|studio, _, cx| {
                    studio.update(cx, |studio, cx| studio.jump_back(0, cx));
                }),
            },
            settle_when("回跳后概览重建（空项目）", |studio, _, _| {
                studio.current_page() == PageId::Overview
                    && studio.project_key() == Some("walk-proj-ovb")
            }),
            Step::Snapshot("overview-bugs-empty"),
        ],
    }
}

fn inspector_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "overview-inspector",
        size: OVERVIEW_SIZE,
        steps: vec![
            reload_config(),
            settle_dir_panel(),
            Step::ExpectState(expect_dir_panel()),
            Step::ExpectState(expect_removed_cards_absent()),
            Step::Snapshot("overview-inspector"),
        ],
    }
}

const INSP_SESSION: &str = "claude-code:ov-insp-worker";
const INSP_SLUG: &str = "ov-insp-worker-spec";
const INSP_TASK_TITLE: &str = "右栏工人态走查任务";

/// 工人态夹具：spec + 任务 + 领取 + worker_started（attempt 流事件 ≥1，事件流有行）。
fn build_worker_inspector_fixture() {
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
                slug: INSP_SLUG.to_owned(),
                title: "右栏工人态走查规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G".to_owned(),
                    brief: None,
                    acs: vec!["右栏工人态走查判据".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建工人态走查 spec");
    let shared = Arc::clone(&conn);
    let mut guard = shared.lock().expect("夹具连接锁中毒");
    let title: &'static str = Box::leak(INSP_TASK_TITLE.to_owned().into_boxed_str());
    let added = add_task(
        &guard,
        &WallClock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: INSP_SLUG,
            title,
            brief: None,
            acceptance_criteria_json: Some(r#"["右栏工人态走查判据"]"#),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("建工人态走查任务");
    let claimed = match claim_step(
        &mut guard,
        &WallClock,
        &ClaimStepInput {
            project_key: PROJECT_KEY,
            slug: INSP_SLUG,
            session_id: INSP_SESSION,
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
            slug: Some(INSP_SLUG.to_owned()),
            event_type: EventType::AttemptWorkerStarted,
            entity_id: Some(claimed.attempt_id.clone()),
            session_id: Some(INSP_SESSION.to_owned()),
            payload: serde_json::json!({ "worker_id": "w-insp" }),
        })
        .expect("夹具 worker_started");
    let _ = added;
}

fn worker_inspector_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "overview-worker-inspector",
        size: OVERVIEW_SIZE,
        steps: vec![
            Step::Act {
                describe: "生产写径构造运行工人夹具（spec + 任务 + 领取 + worker_started）",
                action: Box::new(|_, _, _| build_worker_inspector_fixture()),
            },
            reload_config(),
            settle_dir_panel(),
            Step::ExpectState(Box::new(|_, _, _| {
                let detail = production_reader(&catalog::forge_home())
                    .worker_detail(&WorkerDetailInput {
                        session_id: INSP_SESSION.to_owned(),
                    })
                    .expect("worker_detail 读面应可读");
                assert_eq!(detail.status, "running", "夹具工人应处运行态");
            })),
            Step::ExpectState(expect_dir_panel()),
            Step::ExpectState(expect_removed_cards_absent()),
            Step::Snapshot("overview-worker-inspector"),
        ],
    }
}

/// 新建 Worktree 表单：名称为可搜索 combobox（无匹配时提示直接采用输入值），
/// 基线分支为可清空 select；取消关闭弹窗。
fn worktree_form_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "overview-worktree-form",
        size: OVERVIEW_SIZE,
        steps: vec![
            settle_when("项目配置与 Worktree 段装配", |studio, window, cx| {
                page_of(studio, PageId::Overview)
                    .downcast::<OverviewPage>()
                    .is_ok_and(|page| page.read(cx).config().is_some())
                    && window.try_find(eid("ov-cfg-wt-new")).is_some()
            }),
            click("新建 Worktree", by("ov-cfg-wt-new")),
            settle_when("表单弹窗入场（两字段在场）", |_, window, _| {
                window
                    .try_find(eid("wt-create-name"))
                    .is_some_and(|el| el.visible())
                    && window
                        .try_find(eid("wt-create-from"))
                        .is_some_and(|el| el.visible())
            }),
            Step::ExpectState(Box::new(|_, window, _| {
                assert!(
                    window
                        .try_find(eid("wt-create-confirm"))
                        .is_some_and(|el| el.visible()),
                    "确认按钮应在场"
                );
            })),
            Step::Snapshot("overview-worktree-form"),
            Step::Act {
                describe: "点击名称 combobox 打开候选下拉",
                action: Box::new(|_, window, cx| {
                    raw_click(window, &Anchor::At(window.find(eid("wt-create-name")).bounds().center()), cx);
                }),
            },
            Step::Keystrokes {
                text: "f e a t - c u s t o m",
            },
            settle_when("无匹配时显示「直接点创建采用输入值」提示", |_, window, _| {
                window
                    .try_find(eid("wt-create-name-empty"))
                    .is_some_and(|el| el.visible())
            }),
            Step::Snapshot("overview-worktree-form-custom"),
            click("取消（首次点击先收起打开的候选下拉）", by("wt-create-cancel")),
            settle_when("名称候选下拉收起", |_, window, _| {
                window.try_find(eid("wt-create-name-empty")).is_none()
            }),
            Step::Act {
                describe: "弹窗仍在场时再点取消",
                action: Box::new(|_, window, cx| {
                    if let Some(cancel) = window.try_find(eid("wt-create-cancel")) {
                        raw_click(window, &Anchor::At(cancel.bounds().center()), cx);
                    }
                }),
            },
            settle_when("弹窗关闭", |_, window, _| {
                window.try_find(eid("wt-create-confirm")).is_none()
            }),
        ],
    }
}
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        kpi_scenario(),
        decisions_scenario(),
        active_scenario(),
        spec_progress_scenario(),
        bugs_scenario(),
        inspector_scenario(),
        worker_inspector_scenario(),
        bug_dialog_scenario(),
        read_failure_scenario(),
        decision_write_scenario(),
        count_consistency_scenario(),
        first_paint_scenario(),
        worktree_form_scenario(),
    ]
}

/// 计数一致性夹具真值：两个待验收 spec + 裁决夹具受阻任务 → 待裁决 3 行
/// （acceptance 2 + blocked 1）；开放缺陷 1 条；进行中夹具 12 条流转触发
/// 时间线分页。计数真值落独立项目（COUNT_PROJECT_KEY）并在场景内经真实
/// 项目切换入口到达："" 公共桶在全量跑里被前序场景累积，精确等值会假红。
/// 壳徽标是跨项目聚合（全量跑含 shell-badge 等前序夹具），只作下限 + 聚合
/// 不变式；其余计数对独立项目逐面精确。
const CONSISTENCY_PENDING: u64 = 4;
const CONSISTENCY_ACCEPTANCE: u64 = 2;
const CONSISTENCY_OPEN_BUGS: u64 = 1;
const COUNT_PROJECT_KEY: &str = "walk-ov-count";

/// 经真实入口切换项目（项目弹层 → 项目行），弹层关闭即切换完成。
fn switch_project() -> Vec<Step> {
    vec![
        click("项目切换入口", by("proj-switch")),
        settle_when("项目弹层打开", |_, window, _| {
            window.try_find(eid("proj-pop-content")).is_some()
        }),
        click("切换到计数一致性走查项目", by("proj-row-walk-ov-count")),
        settle_when("弹层关闭（项目已切换）", |_, window, _| {
            window.try_find(eid("proj-pop-content")).is_none()
        }),
    ]
}

/// 计数一致性走查：两夹具叠加在独立项目（COUNT_PROJECT_KEY）→ 经真实入口
/// 切换过去 → 全区块收敛端际对照（徽标跨项目聚合只作下限与求和不变式，
/// 其余计数对独立项目精确等于夹具真值）。
fn count_consistency_scenario() -> Scenario {
    // 项目行须在窗口挂载前预置：项目弹层清单随壳启动装配，Act 期补种不进清单。
    crate::project_seed::seed_project_row(
        &catalog::forge_home(),
        COUNT_PROJECT_KEY,
        COUNT_PROJECT_KEY,
        "计数一致性走查项目",
    );
    let mut steps = vec![Step::Act {
        describe: "生产写径叠加计数夹具（独立项目：待验收×2 + 开放 bug）",
        action: Box::new(|_, _, _| {
            build_fixture(COUNT_PROJECT_KEY);
            build_decision_fixture(COUNT_PROJECT_KEY);
        }),
    }];
    steps.extend(switch_project());
    steps.extend([
        reload_overview(),
        reload_decisions(),
        reload_specs(),
        reload_bugs(),
        settle_when(
            "全部区块收敛（KPI 格 + 待裁决 2 行 + 规格行 + Bug 卡 + 徽标同读）",
            |studio, window, cx| {
                let view = page_of(studio, PageId::Overview);
                let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                let state = page.read(cx);
                window.try_find(eid("kpi-bugs")).is_some()
                    && state.decisions().len() == usize::try_from(CONSISTENCY_PENDING).unwrap_or(0)
                    && state.spec_total() > 0
                    && state.bug_total() >= CONSISTENCY_OPEN_BUGS
            },
        ),
        Step::ExpectState(Box::new(|studio, window, cx| {
            let view = page_of(studio, PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            let state = page.read(cx);
            // 壳徽标（shell_status 读面）是跨项目聚合（全量跑含 shell-badge 等
            // 前序夹具），夹具真值作下限；本项目的裁决区块行数仍须精确等于真值。
            assert!(
                studio.counts().pending >= CONSISTENCY_PENDING,
                "壳徽标待裁决应 ≥ 夹具真值 {CONSISTENCY_PENDING}，实际 {}",
                studio.counts().pending
            );
            // 徽标 = 全项目待裁决求和（shell 徽标聚合不变式，与 shell-badge 场景同口径）；
            // 本项目区块行数已由收敛判据精确等于夹具真值。
            let row_sum: u64 = studio.projects().iter().map(|row| row.pending).sum();
            assert_eq!(
                studio.counts().pending,
                row_sum,
                "导航徽标与项目行待裁决求和对同一事实必须同数"
            );
            assert_eq!(
                state
                    .decisions()
                    .iter()
                    .filter(|row| row.phase == "acceptance")
                    .count(),
                usize::try_from(CONSISTENCY_ACCEPTANCE).unwrap_or(0),
                "待验收行数应等于徽标计数中的 acceptance 族"
            );
            // Bug 区块 ↔ painted 计数（「全部 (N) ›」按钮标签）↔ 夹具真值。
            let all_button = window
                .try_find(eid("ov-bug-all"))
                .expect("「全部 (N) ›」入口应在场");
            let all = all_button.label().expect("全部入口应带计数标签");
            let painted = all
                .trim()
                .trim_start_matches("全部 (")
                .trim_end_matches(") ›")
                .trim()
                .parse::<u64>()
                .expect("全部入口标签应携带计数");
            assert_eq!(
                painted,
                state.bug_total(),
                "「全部 (N)」painted 计数与 Bug 区块行数对同一事实必须同数"
            );
            assert_eq!(
                painted, CONSISTENCY_OPEN_BUGS,
                "独立项目内开放 Bug 应恰为夹具真值 {CONSISTENCY_OPEN_BUGS}，实际 {painted}"
            );
            // 规格进度区块 ↔ 内核读面同源（同一 production_reader）。
            assert_eq!(
                state.spec_total(),
                kernel_spec_page(COUNT_PROJECT_KEY, None, 0).total,
                "规格进度区块总数应与内核读面同数"
            );
        })),
        Step::Snapshot("shell-count-consistency"),
    ]);
    Scenario {
        ignored: false,
        name: "shell-count-consistency",
        size: OVERVIEW_SIZE,
        steps,
    }
}

const FPD_BETA: &str = "fpd-beta";

/// 首屏夹具：≥2 个项目。全局 "" 桶项目行由 bugs_scenario 构造期预置
/// （scenarios::all() 全量构造后按 FORGE_VISUAL_ONLY 过滤，构造器必执行），
/// 键序最小、必为清单第一；本夹具再补一枚非空键项目凑 ≥2。首个项目的
/// KPI 数据（1 份待验收 spec + 1 份开放 bug）落在同一 "" 桶（与模块内
/// 其余场景的 PROJECT_KEY 同源），Act 期经生产写径预置。
fn build_first_paint_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-fpd-b", FPD_BETA, "首屏走查项目乙");
}

fn build_first_paint_data() {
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
                slug: "fpd-spec".to_owned(),
                title: "首屏走查规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G".to_owned(),
                    brief: None,
                    acs: vec!["首屏走查判据".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建首屏走查 spec");
    specs
        .transition_spec(
            &TransitionSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: "fpd-spec".to_owned(),
                to: SpecStatus::AwaitingApproval,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            &writer,
            WallClock.now(),
        )
        .expect("流转首屏走查 spec");
    let bugs = BugService::from_parts(conn, Arc::new(FailRunner), Arc::new(WallClock));
    bugs.record_bug(
        &RecordBugInput {
            branch: None,
            commit_hash: None,
            project_key: PROJECT_KEY.to_owned(),
            summary: "首屏走查开放缺陷".to_owned(),
            bug_desc: "描述".to_owned(),
            trigger_desc: "触发".to_owned(),
            expected: "预期".to_owned(),
            actual: "实际".to_owned(),
            suspected: None,
            error_type: None,
            recurrence_of: None,
            source_task_id: None,
            container_slug: None,
        },
        &SessionContext::default(),
    )
    .expect("记首屏走查 bug");
}

/// 在窗口真实绘制文本中找 `stem` 元素路径下的 `expected` 文本快照
/// （同 project_switch.rs 判例：从绘制文本断言项目名在场）。
fn painted_text(
    window: &Window,
    stem: &str,
    expected: &str,
) -> Option<gpui_kit::base::test_support::TextSnapshot> {
    gpui_kit::base::test_support::texts(window)
        .into_iter()
        .find(|text| {
            text.visible()
                && text.text() == expected
                && text.path().iter().any(|id| id.to_string().contains(stem))
        })
}

/// 启动首屏走查（ui-usage §7.3）：无任何点击导航，启动后
/// 默认选中项目清单第一个项目并加载概览——首屏即含项目名与非空 KPI。
/// 全量批内首个项目 = 键序最小行（含全局 "" 桶），断言一律取
/// `projects().first()` 动态对齐，不写死夹具键。
fn first_paint_scenario() -> Scenario {
    build_first_paint_fixture();
    Scenario {
        ignored: false,
        name: "overview-first-paint",
        size: OVERVIEW_SIZE,
        steps: vec![
            Step::Act {
                describe: "生产写径预置首个项目 KPI 数据（spec + bug，Act 期播种）",
                action: Box::new(|_, _, _| build_first_paint_data()),
            },
            reload_overview(),
            settle_when(
                "启动默认选中收敛（选中清单第一个项目且 KPI 数据装配完成）",
                |studio, _, cx| {
                    let Some(first) = studio.projects().first() else {
                        return false;
                    };
                    studio.project_key() == Some(first.key.as_str())
                        && bugs_page_of(studio, cx).read(cx).bug_total() >= 1
                },
            ),
            Step::ExpectState(Box::new(|studio, window, cx| {
                let first = studio.projects().first().expect("项目清单应非空");
                assert!(
                    studio.projects().len() >= 2,
                    "夹具应预置 ≥2 个项目，实际 {}",
                    studio.projects().len()
                );
                assert_eq!(
                    studio.project_key(),
                    Some(first.key.as_str()),
                    "启动应默认选中清单第一个项目 {}",
                    first.key
                );
                assert_eq!(
                    studio.current_page(),
                    PageId::Overview,
                    "默认选中后应停在概览页"
                );
                let title = if first.title.is_empty() {
                    first.key.clone()
                } else {
                    first.title.clone()
                };
                assert!(
                    painted_text(window, "proj-switch-label", &title).is_some(),
                    "首屏项目切换入口应绘制第一个项目名「{title}」"
                );
                let page = bugs_page_of(studio, cx);
                let state = page.read(cx);
                assert!(
                    state.bug_total() >= 1,
                    "首个项目 KPI 应非空（Bug 卡总数 ≥ 夹具 1），实际 {}",
                    state.bug_total()
                );
                assert!(
                    !state.decisions().is_empty() || state.spec_total() >= 1,
                    "首个项目概览数据应非空（待裁决或规格进度）"
                );
                for id in ["kpi-decisions", "kpi-specs", "kpi-bugs"] {
                    let bounds = window.find(eid(id)).bounds();
                    assert!(
                        bounds.size.width > px(0.) && bounds.size.height > px(0.),
                        "KPI 格 {id} 首屏应在场且有尺寸，实测 {bounds:?}"
                    );
                }
            })),
            Step::Snapshot("overview-first-paint"),
        ],
    }
}

/// Bug 详情弹窗走查（wire-1 AC）：概览 OpenBug 事件 → 本 spec G2 弹窗，
/// 元信息十行在场、标题 = 摘要；前序 pill 同弹窗换 target 与台账跳转一致。
///
/// 「待修复 Bug」卡的行集由 studio-project-list-overview/1.4 交付（尚未落地），
/// 行点击最终走的就是 `OverviewPage::handle_event(OpenBug)` 这一条分派缝，
/// 场景经该真实分派缝驱动，不绕过页面状态。
const BUG_ROOT_SUMMARY: &str = "概览弹窗链根缺陷";
const BUG_CHILD_SUMMARY: &str = "概览弹窗复发一环";

fn record_walk_bug(
    bugs: &BugService,
    summary: &str,
    error_type: &str,
    recurrence_of: Option<&str>,
) -> String {
    bugs.record_bug(
        &RecordBugInput {
            branch: None,
            commit_hash: None,
            project_key: PROJECT_KEY.to_owned(),
            summary: summary.to_owned(),
            bug_desc: "描述".to_owned(),
            trigger_desc: "触发".to_owned(),
            expected: "预期".to_owned(),
            actual: "实际".to_owned(),
            suspected: None,
            error_type: Some(error_type.to_owned()),
            recurrence_of: recurrence_of.map(str::to_owned),
            source_task_id: None,
            container_slug: None,
        },
        &SessionContext::default(),
    )
    .expect("记概览弹窗 bug")
    .card
    .row
    .id
}

/// 复发链夹具：链根 + 已修复复发一环（修复方案段在场，前序 pill 可点）。
fn build_bug_dialog_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-ov-bug", "", "概览弹窗走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let bugs = BugService::from_parts(conn, Arc::new(FailRunner), Arc::new(WallClock));
    let root = record_walk_bug(&bugs, BUG_ROOT_SUMMARY, "race-condition", None);
    let child = record_walk_bug(&bugs, BUG_CHILD_SUMMARY, "race-condition", Some(&root));
    bugs.resolve_bug(
        &ResolveBugInput {
            project_key: PROJECT_KEY.to_owned(),
            bug_id: child,
            outcome: BugOutcome::Fixed,
            commit_hash: Some("a".repeat(40)),
            fix_approach: Some("夹具修复方案".to_owned()),
            unresolved_reason: None,
            close_kind: None,
            close_reason: None,
            duplicate_of: None,
        },
        &SessionContext::default(),
    )
    .expect("流转走查 bug");
}

/// 按唯一摘要经内核行集解析夹具 bug id（与页面同源，不假定顺序）。
fn fixture_bug_id(summary: &str) -> String {
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let bugs = BugService::from_parts(conn, Arc::new(FailRunner), Arc::new(WallClock));
    bugs.list_bugs(&ListBugsInput {
        project_key: PROJECT_KEY,
        status: &[BugStatus::Open, BugStatus::Fixed],
        search: Some(summary),
        error_types: &[],
        recurrence_only: None,
        sort: ListSort::Active,
        offset: 0,
        limit: Some(100),
    })
    .expect("查走查 bug")
    .cards
    .into_iter()
    .find(|card| card.row.summary == summary)
    .expect("夹具 bug 应在内核行集")
    .row
    .id
}

fn expect_dialog_matches_row() -> Expect {
    Box::new(|studio, window, cx| {
        let view = page_of(studio, PageId::Overview);
        let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
        let detail = page.read(cx).bug_detail().expect("详情已装载");
        let row = &detail.card.row;
        assert_eq!(
            row.summary, BUG_CHILD_SUMMARY,
            "弹窗装配行应为复发一环（标题 = 摘要的数据侧）"
        );
        let surface = window
            .find_all(eid("surface"))
            .into_iter()
            .next_back()
            .expect("弹窗 surface 应在场")
            .bounds();
        let width = surface.size.width.as_f32();
        assert!(
            (795.0..=805.0).contains(&width),
            "详情弹窗应宽 800：实测 {width}"
        );
        assert!(
            window.find(eid("detail-headline")).visible(),
            "标题行（= 摘要）应在场"
        );
        for ix in 0..9 {
            assert!(
                window.find(named(format!("detail-key-{ix}"))).visible(),
                "元信息第 {ix} 行键应在场"
            );
            assert!(
                window.find(named(format!("detail-value-{ix}"))).visible(),
                "元信息第 {ix} 行值应在场"
            );
        }
        assert!(
            window.find(eid("detail-link-2")).visible(),
            "非链根前序 pill 应可点"
        );
        assert!(
            window.find(eid("detail-section-4")).visible(),
            "已修复应显示修复方案段"
        );
    })
}

fn bug_dialog_scenario() -> Scenario {
    // Bug id 由 record_bug 生成（UUID），在 Act 内解析后经泄漏槽传给后续步骤。
    let ids: &'static std::cell::RefCell<(String, String)> = Box::leak(Box::new(
        std::cell::RefCell::new((String::new(), String::new())),
    ));
    Scenario {
        ignored: false,
        name: "overview-bug-dialog",
        size: OVERVIEW_SIZE,
        steps: vec![
            Step::Act {
                describe: "生产写径构造 Bug 弹窗夹具并注入 OpenBug 事件",
                action: Box::new(move |studio, window, cx| {
                    build_bug_dialog_fixture();
                    let child = fixture_bug_id(BUG_CHILD_SUMMARY);
                    let root = fixture_bug_id(BUG_ROOT_SUMMARY);
                    *ids.borrow_mut() = (child.clone(), root);
                    let view = page_of(studio.read(cx), PageId::Overview);
                    let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                    let event = OverviewEvent::OpenBug { bug_id: child };
                    page.update(cx, |page, cx| page.handle_event(&event, window, cx));
                }),
            },
            settle_when("概览 Bug 详情弹窗入场", |_, window, _| {
                window.try_find(eid("detail-body")).is_some()
            }),
            Step::ExpectState(expect_dialog_matches_row()),
            Step::Snapshot("overview-bug-dialog"),
            // 弹窗入场动画期间 pill 仍在位移，先等位置稳定再点（同 ledger 判例）。
            settle_stable("弹窗入场动画收敛（前序 pill 位置稳定）", "detail-link-2"),
            click("前序 Bug pill", by("detail-link-2")),
            settle_when(
                "概览弹窗 target 收敛到链根",
                move |studio, _, cx| {
                    let root = ids.borrow().1.clone();
                    let view = page_of(studio, PageId::Overview);
                    let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                    page.read(cx)
                        .bug_detail()
                        .is_some_and(|detail| detail.card.row.id == root)
                },
            ),
            Step::Snapshot("overview-bug-dialog-root"),
        ],
    }
}

/// 注入缝（走查进程测试侧组合根）：仅对目标 project_key 的 KPI 与规格进度
/// 读面报错，其余读面代理真实读模型——同进程其他场景与导航读面保持可用。
struct KeyedOverviewFailReader {
    inner: SharedReader,
    fail_key: &'static str,
}

fn injected_overview_failure(on: &'static str) -> ReadError {
    ReadError::InvalidField {
        on,
        detail: "走查注入概览读装配失败".to_owned(),
    }
}

impl StudioReader for KeyedOverviewFailReader {
    fn shell_status(&self, input: &ShellStatusInput) -> Result<ShellStatus, ReadError> {
        self.inner.shell_status(input)
    }
    fn overview_summary(&self, input: &OverviewInput) -> Result<OverviewSummary, ReadError> {
        if input.project_key == self.fail_key {
            return Err(injected_overview_failure("OverviewInput"));
        }
        self.inner.overview_summary(input)
    }
    fn spec_cards(&self, input: &SpecCardsInput) -> Result<SpecCardPage, ReadError> {
        if input.project_key == self.fail_key {
            return Err(injected_overview_failure("SpecCardsInput"));
        }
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
    fn bug_list(
        &self,
        input: &forge_dispatch::studio_read::ListBugsInput,
    ) -> Result<BugListPage, ReadError> {
        self.inner.bug_list(input)
    }
    fn bug_detail(&self, input: &BugIdInput) -> Result<GetBugResponse, ReadError> {
        self.inner.bug_detail(input)
    }
}

/// 重建概览页（真实入口）：`navigate` 落 pending_seed，下次渲染按当时
/// StudioReaderHandle 组合根重建页面读源——注入 / 恢复替身后必须走这一步。
fn rebuild_overview() -> Step {
    Step::Act {
        describe: "壳导航到概览页（页面按当时组合根重建读源）",
        action: Box::new(|studio, _, cx| {
            studio.update(cx, |studio, cx| {
                studio.navigate(forge_ui::pages::NavTarget::Overview, None);
                cx.notify();
            });
        }),
    }
}

fn settle_failure_faces(shown: bool) -> Step {
    settle_when(
        if shown {
            "KPI 与规格进度兜底态收敛（ov-failure 行在场）"
        } else {
            "兜底态退场（恢复读源后重建为数据态）"
        },
        move |_, window, _| {
            let kpi = window.try_find(eid("ov-failure-kpi")).is_some();
            let specs = window.try_find(eid("ov-failure-specs")).is_some();
            (kpi && specs) == shown
        },
    )
}

/// 走查：KPI / 规格进度读装配失败渲染「读取失败，请重试」兜底态，
/// 与空态可区分（ov-spec-empty 不在）；重试按钮在场，读模型仍失败时兜底态保持；
/// 恢复读源经真实入口重建后回数据态。可红方式：恢复 `.ok()` 落空态即红。
fn read_failure_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "overview-read-failure",
        size: OVERVIEW_SIZE,
        steps: vec![
            Step::Act {
                describe: "注入键控失败读源（仅本 project_key 的 KPI / 规格进度报错）",
                action: Box::new(|_, _, cx| {
                    let inner = Arc::clone(&cx.global::<StudioReaderHandle>().0);
                    cx.set_global(StudioReaderHandle(Arc::new(KeyedOverviewFailReader {
                        inner,
                        fail_key: PROJECT_KEY,
                    })));
                }),
            },
            rebuild_overview(),
            settle_failure_faces(true),
            Step::ExpectState(Box::new(|_, window, _| {
                for key in ["kpi", "specs"] {
                    let row = window.find(named(format!("ov-failure-{key}"))).bounds();
                    assert!(
                        row.size.width > px(0.) && row.size.height > px(0.),
                        "读失败兜底行 ov-failure-{key} 应在场且有尺寸，实测 {row:?}"
                    );
                    let retry = window
                        .try_find(named(format!("ov-retry-{key}")))
                        .unwrap_or_else(|| panic!("兜底行 ov-retry-{key} 应带重试按钮"));
                    assert!(retry.bounds().size.width > px(0.), "重试按钮应可见");
                }
                assert!(
                    window.try_find(eid("ov-spec-empty")).is_none(),
                    "读失败不应落「暂无规格」空态：空数据与读失败必须可区分"
                );
                assert!(
                    window.try_find(eid("kpi-bugs")).is_none(),
                    "KPI 读失败不应渲染数据格"
                );
            })),
            Step::Snapshot("overview-read-failure"),
            click("兜底行「重试」按钮", by("ov-retry-kpi")),
            settle_failure_faces(true),
            Step::ExpectState(Box::new(|_, window, _| {
                assert!(
                    window.try_find(eid("ov-failure-kpi")).is_some(),
                    "读模型仍失败时重试应回到兜底态，而非静默落空态"
                );
            })),
            Step::Act {
                describe: "恢复生产读源（测试侧组合根还原）",
                action: Box::new(|_, _, cx| {
                    cx.set_global(StudioReaderHandle(
                        production_reader(&catalog::forge_home()),
                    ));
                }),
            },
            rebuild_overview(),
            settle_failure_faces(false),
            settle_when(
                "KPI 数据格回到场（恢复读源后重装配）",
                |_, window, _| window.try_find(eid("kpi-bugs")).is_some(),
            ),
            Step::ExpectState(Box::new(|_, window, _| {
                for id in [
                    "kpi-decisions",
                    "kpi-specs",
                    "kpi-acs",
                    "kpi-bugs",
                    "kpi-active",
                ] {
                    let bounds = window.find(eid(id)).bounds();
                    assert!(
                        bounds.size.width > px(0.),
                        "恢复后 KPI 格 {id} 应在场且有尺寸，实测 {bounds:?}"
                    );
                }
                assert!(
                    window.try_find(eid("ov-spec-empty")).is_some()
                        || window.elements().into_iter().any(|element| {
                            element
                                .path()
                                .last()
                                .is_some_and(|id| id.to_string().starts_with("ov-spec-row-"))
                        }),
                    "恢复后规格进度应为数据态或空态，而非兜底态"
                );
                assert!(
                    window.try_find(eid("ov-failure-specs")).is_none(),
                    "恢复后不应残留兜底行"
                );
            })),
            Step::Snapshot("overview-read-failure-recovered"),
        ],
    }
}

const WRITE_SPEC_SLUG: &str = "ov-write-spec";
const WRITE_SPEC_TITLE: &str = "写径走查规格";

/// 夹具：一份待验收 spec（真机写径验收通过用），与既有夹具 slug 隔离。
fn build_write_fixture() -> String {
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
                slug: WRITE_SPEC_SLUG.to_owned(),
                title: WRITE_SPEC_TITLE.to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G".to_owned(),
                    brief: None,
                    acs: vec!["写径走查判据".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建写径走查 spec");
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
                    slug: WRITE_SPEC_SLUG.to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                WallClock.now(),
            )
            .expect("流转写径走查 spec 至待验收");
    }
    decision_row_key(WRITE_SPEC_TITLE)
}

/// 走查：真实点击验收通过——① pending 先置（动作按钮禁用 + 转圈标签）
/// 后清；② 结果经 toast 回流（恰一条）；③ 不落报告行（结果走 toast，页面无
/// report 行）。可红方式：写径回 UI 线程或 toast 丢失即红；toast 文本契约由
/// 写径单元断言覆盖（Notification.message 无走查层观察缝）。
fn decision_write_scenario() -> Scenario {
    let key_slot: KeyCell = std::rc::Rc::new(std::cell::RefCell::new(None));
    let key_seed = std::rc::Rc::clone(&key_slot);
    let key_click = std::rc::Rc::clone(&key_slot);
    Scenario {
        ignored: false,
        name: "overview-decision-write",
        size: OVERVIEW_SIZE,
        steps: vec![
            Step::Act {
                describe: "生产写径构造写径走查夹具（待验收 spec）",
                action: Box::new(move |_, _, _| {
                    key_seed.borrow_mut().replace(build_write_fixture());
                }),
            },
            reload_decisions(),
            settle_decisions_loaded(),
            runtime_click("确认验收通过", {
                let key_click = std::rc::Rc::clone(&key_click);
                move || anchor(format!("dec-accept-{}", key_of(&key_click)))
            }),
            Step::ExpectState(Box::new({
                let key_expect = std::rc::Rc::clone(&key_slot);
                move |_, window, _| {
                    let key = key_of(&key_expect);
                    let button = window
                        .try_find(named(format!("dec-accept-{key}")))
                        .expect("验收按钮应在场");
                    assert_eq!(
                        button.disabled(),
                        Some(true),
                        "pending 应在写径入后台前先置：动作按钮转禁用（先置后清之先置）"
                    );
                    assert!(
                        button.label().is_some_and(|label| label.contains('⟳')),
                        "进行中动作应带转圈标签（⟳ 前缀），实测 {:?}",
                        button.label()
                    );
                }
            })),
            settle_when(
                "写径回 UI 线程后 pending 清 + toast 回流（后清）",
                {
                    let key_clear = std::rc::Rc::clone(&key_slot);
                    move |_, window, _| {
                        if window.try_find(eid("notification")).is_none() {
                            return false;
                        }
                        match window.try_find(named(format!("dec-accept-{}", key_of(&key_clear)))) {
                            Some(button) => button.disabled() != Some(true),
                            // 行集收敛后整行退场，按钮随行消失：pending 已清。
                            None => true,
                        }
                    }
                },
            ),
            settle_row_gone(std::rc::Rc::clone(&key_slot)),
            Step::ExpectState(Box::new(move |studio, window, cx| {
                let key = key_of(&key_slot);
                // toast 回流且是本动作的唯一结果面：恰一条 toast。文本断言在走查层
                // 缺观察缝（gpui-kit Notification.message 私有且消息为非观察文本，
                // texts() 只收 .test_text() 注册的观察文本），文本契约由写径单元
                // 断言（decision_job_outcome_carries_toast_not_report_lines）覆盖。
                assert_eq!(
                    window.find_all(eid("notification")).len(),
                    1,
                    "验收通过应回流恰一条 toast"
                );
                let view = page_of(studio, PageId::Overview);
                let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                assert!(
                    !page.read(cx).decisions().iter().any(|row| row.key == key),
                    "验收通过后该裁决行应退场"
                );
                let report_rows = window
                    .elements()
                    .into_iter()
                    .filter(|element| {
                        element.visible()
                            && element
                                .path()
                                .last()
                                .is_some_and(|id| id.to_string().contains("report"))
                    })
                    .count();
                assert_eq!(report_rows, 0, "结果应走 toast，不落报告行");
            })),
            Step::Snapshot("overview-decision-write"),
        ],
    }
}
