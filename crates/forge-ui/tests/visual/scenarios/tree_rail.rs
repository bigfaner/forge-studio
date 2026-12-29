//! 左树走查（ui-usage §4 / spec G5）：三区、展开 / 折叠 / 展开更多、
//! 独立 Spec 分区、行点击 NavTarget；夹具经生产写径构造于隔离临时库。

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::Utc;
use forge_dispatch::studio_read::{
    AttemptPage, AttemptPageInput, BugIdInput, BugListPage, BugStats, BugStatsInput,
    GetBugResponse, ListBugsInput, MilestoneView, MilestoneViewInput, OverviewInput,
    OverviewSummary, ProjectInput, ProjectTree, ProjectTreeInput, ReadError, RoadmapXray,
    RoadmapXrayInput, ShellStatus, ShellStatusInput, SpecCardPage, SpecCardsInput, SpecDetailCard,
    SpecDetailInput, StudioReader, TaskDetailCard, TaskDetailCardInput, WorkerCard, WorkerDetail,
    WorkerDetailInput,
};
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::service::{BugService, RecordBugInput, SessionContext};
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::milestone::CreateMilestoneInput;
use forge_spec::roadmap::CreateRoadmapInput;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_ui::catalog;
use forge_ui::common::wire::TreeRowKey;
use forge_ui::pages::PageId;
use forge_ui::pages::project::milestone::MilestonePage;
use forge_ui::pages::{NavTarget, SpecView};
use forge_ui::studio_read::{SharedReader, StudioReaderHandle, production_reader};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Pixels, Size, px};

use crate::harness::{Anchor, Expect, Scenario, Step, settle_when};
use crate::scenarios::support::{
    assert_no_uuid, expect_same_row, expect_vcenter_aligned, fixture_act, page_text,
};

const TREE_RAIL_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(1000.),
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
            timed_out: false,
        })
    }
}

fn spec_input(slug: &str, milestone: Option<&str>) -> CreateSpecInput {
    CreateSpecInput {
        project_key: PROJECT_KEY.to_owned(),
        slug: slug.to_owned(),
        title: format!("左树夹具 {slug}"),
        tiers: None,
        goals: vec![GoalInput {
            title: "G".to_owned(),
            brief: None,
            acs: vec!["AC 一".to_owned(), "AC 二".to_owned(), "AC 三".to_owned()],
        }],
        doc_rel_path: None,
        doc_content: None,
        milestone_id: milestone.map(str::to_owned),
    }
}

fn transition_spec(specs: &SpecService, writer: &FsDocWriter, slug: &str, to: SpecStatus) {
    let human_only = matches!(to, SpecStatus::Completed | SpecStatus::Discarded);
    specs
        .transition_spec(
            &TransitionSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: slug.to_owned(),
                to,
                note: None,
                actor: if human_only {
                    TransitionActor::Ui
                } else {
                    TransitionActor::PluginTool
                },
            },
            writer,
            WallClock.now(),
        )
        .expect("流转夹具 spec");
}

struct ObjectiveIds {
    first: String,
    second: String,
    beta: String,
}

fn create_objectives(specs: &SpecService) -> ObjectiveIds {
    let rm_a = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: "roadmap-a".to_owned(),
                title: "路线图甲".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建 roadmap-a");
    let rm_b = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: "roadmap-b".to_owned(),
                title: "路线图乙".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建 roadmap-b");
    let first = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: rm_a.id.clone(),
                title: "里程碑甲一".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建里程碑甲一")
        .id;
    let second = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: rm_a.id,
                title: "里程碑甲二".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建里程碑甲二")
        .id;
    let beta = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: rm_b.id,
                title: "里程碑乙一".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建里程碑乙一")
        .id;
    ObjectiveIds {
        first,
        second,
        beta,
    }
}

fn create_specs(specs: &SpecService, writer: &FsDocWriter, ids: &ObjectiveIds) {
    for slug in ["spec-alpha", "spec-beta", "spec-gamma"] {
        specs
            .create_spec(&spec_input(slug, Some(&ids.first)), writer, WallClock.now())
            .expect("建甲一 spec");
    }
    transition_spec(specs, writer, "spec-beta", SpecStatus::AwaitingApproval);
    for to in [
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
        SpecStatus::Completed,
    ] {
        transition_spec(specs, writer, "spec-gamma", to);
    }
    for ix in 0..7 {
        let slug = format!("spec-m2-{ix}");
        specs
            .create_spec(&spec_input(&slug, Some(&ids.second)), writer, WallClock.now())
            .expect("建甲二 spec");
    }
    specs
        .create_spec(&spec_input("spec-b-one", Some(&ids.beta)), writer, WallClock.now())
        .expect("建乙一 spec");
    for ix in 0..7 {
        let slug = format!("spec-standalone-{ix}");
        specs
            .create_spec(&spec_input(&slug, None), writer, WallClock.now())
            .expect("建独立 spec");
    }
}

fn build_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-walk-tree", "", "左树走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    let ids = create_objectives(&specs);
    create_specs(&specs, &writer, &ids);
    let bugs = BugService::from_parts(Arc::clone(&conn), Arc::new(FailRunner), Arc::new(WallClock));
    bugs.record_bug(
        &RecordBugInput {
            branch: None,
            commit_hash: None,
            project_key: PROJECT_KEY.to_owned(),
            summary: "左树走查开放缺陷".to_owned(),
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
    .expect("记开放 bug");
}

fn eid(name: &'static str) -> ElementId {
    ElementId::from(name)
}

fn by(name: &'static str) -> Anchor {
    Anchor::By(eid(name))
}

fn reload_tree() -> Step {
    Step::Act {
        describe: "壳层左树重读内核",
        action: Box::new(|studio, _, cx| {
            studio.update(cx, forge_ui::Studio::reload_tree);
        }),
    }
}

fn expect_nav_last(describe: &'static str, expected: &NavTarget) -> Expect {
    let expected = expected.clone();
    Box::new(move |studio, _, _| {
        assert_eq!(
            studio.nav_stack().last(),
            Some(&expected),
            "{describe}: 导航栈末项不符"
        );
    })
}

fn expect_rail_width() -> Expect {
    Box::new(|_, window, _| {
        let rail = window.find(eid("tree-rail")).bounds();
        assert!(
            rail.size.width >= px(220.) && rail.size.width <= px(228.),
            "左树宽 224，实测 {:?}",
            rail.size.width
        );
    })
}

fn click_caret(step_name: &'static str, target: &'static str) -> Step {
    Step::Click {
        control: step_name,
        at: by(target),
    }
}

fn settle_visible(describe: &'static str, target: &'static str) -> Step {
    settle_when(describe, move |_, window, _| {
        window.try_find(eid(target)).is_some()
    })
}

fn settle_hidden(describe: &'static str, target: &'static str) -> Step {
    settle_when(describe, move |_, window, _| {
        window.try_find(eid(target)).is_none()
    })
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            ignored: false,
            name: "tree-rail",
            size: TREE_RAIL_SIZE,
            steps: vec![
            Step::Act {
                describe: "生产写径构造左树夹具",
                action: Box::new(|_, _, _| build_fixture()),
            },
            reload_tree(),
            settle_visible("左树 roadmap 行出现", "tree-rm-roadmap-a"),
            Step::ExpectState(expect_rail_width()),
            Step::Snapshot("tree-rail"),
            click_caret("roadmap-a 展开箭头", "tree-caret-rm-roadmap-a"),
            settle_visible("里程碑甲一行出现", "tree-ms-roadmap-a-1"),
            click_caret("里程碑甲一展开箭头", "tree-caret-ms-roadmap-a-1"),
            settle_visible("spec-beta 三级行出现", "tree-spec-spec-beta"),
            Step::Snapshot("tree-rail-expanded"),
            click_caret("里程碑甲二展开箭头", "tree-caret-ms-roadmap-a-2"),
            settle_visible("甲二展开更多行出现", "tree-more-ms-roadmap-a-2"),
            click_caret("甲二展开更多", "tree-more-ms-roadmap-a-2"),
            settle_visible("甲二第 7 条 spec 全展开", "tree-spec-spec-m2-6"),
            Step::Snapshot("tree-tree-more"),
            click_caret("独立 Spec 展开更多", "tree-more-standalone"),
            settle_visible("独立 Spec 第 7 条出现", "tree-spec-spec-standalone-6"),
            Step::Snapshot("tree-standalone-more"),
            click_caret("roadmap-a 折叠箭头", "tree-caret-rm-roadmap-a"),
            settle_hidden("roadmap-a 子树收起", "tree-ms-roadmap-a-1"),
            Step::Snapshot("tree-rail-collapsed"),
            click_caret("roadmap-a 再展开箭头", "tree-caret-rm-roadmap-a"),
            settle_visible("甲二全展开状态保持", "tree-spec-spec-m2-6"),
            Step::ExpectState(Box::new(|studio, _, _| {
                assert!(
                    studio.nav_stack().is_empty(),
                    "点击前导航栈应为空，实际 {:?}",
                    studio.nav_stack()
                );
            })),
            click_caret("spec-beta 行", "tree-spec-spec-beta"),
            Step::ExpectState(expect_nav_last(
                "spec 行点击",
                &NavTarget::SpecDetail {
                    slug: "spec-beta".to_owned(),
                    view: SpecView::AcLink,
                },
            )),
            Step::Act {
                describe: "经壳回跳清栈回概览",
                action: Box::new(|studio, _, cx| {
                    studio.update(cx, |studio, cx| studio.jump_back(0, cx));
                }),
            },
            reload_tree(),
            settle_visible("左树重新装配", "tree-ledger"),
            click_caret("Bug 台账行", "tree-ledger"),
            Step::ExpectState(expect_nav_last("台账行点击", &NavTarget::Ledger)),
        ],
        },
        tree_rail_ledger_scenario(),
        tree_rail_milestone_scenario(),
        tree_rail_read_failure_scenario(),
        shell_tree_stability_scenario(),
        rail_inspector_resize_scenario(),
        tree_rail_standalone_shape_scenario(),
    ]
}

/// 独立 Spec 分组形态走查（ui-shape §1）：分组在树流内紧跟最后一个
/// Roadmap 节点（组距 = 常规行距，不贴底），里程碑行右侧无 AC 计数。
fn tree_rail_standalone_shape_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "tree-rail-standalone-shape",
        size: TREE_RAIL_SIZE,
        steps: vec![
            build_tr_fixture(Rc::new(RefCell::new(None))),
            reload_tree(),
            settle_visible("左树走查 Roadmap 行出现", "tree-rm-tr-rm"),
            click_caret("走查 roadmap 展开箭头", "tree-caret-rm-tr-rm"),
            settle_visible("左树走查里程碑行出现", "tree-ms-tr-rm-1"),
            click_caret("走查里程碑展开箭头", "tree-caret-ms-tr-rm-1"),
            settle_visible("挂链 spec 三级行出现", "tree-spec-tr-spec"),
            settle_visible("独立 Spec 组标题出现", "tree-title-standalone"),
            settle_visible("独立 Spec 行出现", "tree-spec-tr-spec-free"),
            Step::ExpectState(Box::new(|_, window, _| {
                let header_snapshot = window.find(eid("tree-title-standalone"));
                let header_label = header_snapshot.label().expect("独立 Spec 组标题标签缺失");
                assert_eq!(header_label, "独立 Spec · 1", "独立 Spec 组标题带计数");
                let header = window.find(eid("tree-title-standalone")).bounds();
                let last_roadmap_node = window.find(eid("tree-spec-tr-spec")).bounds();
                let gap = header.origin.y - (last_roadmap_node.origin.y + last_roadmap_node.size.height);
                assert!(
                    gap > px(0.) && gap < px(24.),
                    "独立 Spec 组应紧跟最后一个 Roadmap 节点（组距 = 常规行距），实测 gap {gap:?}"
                );
                let rail = window.find(eid("tree-rail")).bounds();
                assert!(
                    header.origin.y < rail.origin.y + rail.size.height - px(200.),
                    "独立 Spec 组不贴左树底缘（旧形态贴底），实测 header {header:?} rail {rail:?}"
                );
            })),
            Step::ExpectState(Box::new(|_, window, _| {
                let ms_snapshot = window.find(eid("tree-ms-tr-rm-1"));
                let ms = ms_snapshot.label().expect("里程碑行标签缺失");
                assert!(
                    ms.contains("走查里程碑") && !ms.contains('/'),
                    "里程碑行无 AC 计数（裁决 12），实测 {ms:?}"
                );
            })),
            Step::Snapshot("tree-rail-standalone-shape"),
        ],
    }
}

/// 分栏可拖动走查（裁决 20）：项目树右缘拖宽（最小 200）→
/// 换页宽度保持；规格详情右栏左缘拖宽（最小 260）。
fn rail_inspector_resize_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "rail-inspector-resize",
        size: TREE_RAIL_SIZE,
        steps: vec![
            build_tr_fixture(Rc::new(RefCell::new(None))),
            reload_tree(),
            settle_visible("左树独立 Spec 行出现", "tree-spec-tr-spec-free"),
            Step::Snapshot("rail-inspector-initial"),
            Step::DragBy {
                control: "项目树右缘分隔线",
                at: by("rail-resize-handle"),
                dx: px(100.),
                dy: px(0.),
            },
            Step::ExpectState(Box::new(|_, window, _| {
                let width = window.find(eid("tree-rail")).bounds().size.width;
                assert!(
                    width >= px(318.) && width <= px(330.),
                    "右缘拖 100 后左树宽应 ≈324，实测 {width:?}"
                );
            })),
            Step::Snapshot("rail-dragged"),
            click_caret("Bug 台账行（换页）", "tree-ledger"),
            Step::Settle {
                describe: "切页到 Bug 台账",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::Ledger),
            },
            settle_visible("台账页左树仍在场", "tree-rm-tr-rm"),
            Step::ExpectState(Box::new(|_, window, _| {
                let width = window.find(eid("tree-rail")).bounds().size.width;
                assert!(
                    width >= px(318.) && width <= px(330.),
                    "跨页后左树拖定宽度应保持，实测 {width:?}"
                );
            })),
            Step::Snapshot("rail-cross-page"),
            Step::DragBy {
                control: "项目树右缘分隔线（拖回最小宽）",
                at: by("rail-resize-handle"),
                dx: px(-2000.),
                dy: px(0.),
            },
            Step::ExpectState(Box::new(|_, window, _| {
                let width = window.find(eid("tree-rail")).bounds().size.width;
                assert!(
                    width >= px(198.) && width <= px(204.),
                    "拖到最小宽 RAIL_MIN_WIDTH=200 应被钳制，实测 {width:?}"
                );
            })),
            Step::Snapshot("rail-min-clamped"),
            click_caret("独立 Spec 行（换页到规格详情）", "tree-spec-tr-spec-free"),
            Step::Settle {
                describe: "切页到规格详情",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
            },
            settle_when("规格详情右栏装配收敛", |_, window, _| {
                window.try_find(eid("sd-inspector")).is_some()
            }),
            Step::DragBy {
                control: "右栏左缘分隔线",
                at: by("sd-inspector-resize"),
                dx: px(-80.),
                dy: px(0.),
            },
            Step::ExpectState(Box::new(|_, window, _| {
                let width = window.find(eid("sd-inspector")).bounds().size.width;
                assert!(
                    width >= px(384.) && width <= px(396.),
                    "左缘向左拖 80 后右栏宽应 ≈390，实测 {width:?}"
                );
            })),
            Step::DragBy {
                control: "右栏左缘分隔线（拖回最小宽）",
                at: by("sd-inspector-resize"),
                dx: px(2000.),
                dy: px(0.),
            },
            Step::ExpectState(Box::new(|_, window, _| {
                let width = window.find(eid("sd-inspector")).bounds().size.width;
                assert!(
                    width >= px(258.) && width <= px(262.),
                    "拖到最小宽 INSPECTOR_MIN_WIDTH=260 应被钳制，实测 {width:?}"
                );
            })),
            Step::Snapshot("inspector-min-clamped"),
        ],
    }
}

/// 跨页树根稳定走查：点左树行换页前后 tree-rail 根元素 bounds 一致
///（左树实体由壳层持有，页面重建不重建树）。
type RailBoundsCell = Rc<RefCell<Option<(f32, f32, f32, f32)>>>;

fn shell_tree_stability_scenario() -> Scenario {
    let rail_bounds: RailBoundsCell = Rc::new(RefCell::new(None));
    let capture = Rc::clone(&rail_bounds);
    let verify = Rc::clone(&rail_bounds);
    Scenario {
        ignored: false,
        name: "shell-tree-stability",
        size: TREE_RAIL_SIZE,
        steps: vec![
            build_tr_fixture(Rc::new(RefCell::new(None))),
            reload_tree(),
            settle_visible("左树独立 Spec 行出现", "tree-spec-tr-spec-free"),
            Step::ExpectState(Box::new(move |_, window, _| {
                let b = window.find(eid("tree-rail")).bounds();
                *capture.borrow_mut() = Some((
                    b.origin.x.as_f32(),
                    b.origin.y.as_f32(),
                    b.size.width.as_f32(),
                    b.size.height.as_f32(),
                ));
            })),
            Step::Snapshot("shell-tree-stability-before"),
            click_caret("独立 Spec 行（换页入口）", "tree-spec-tr-spec-free"),
            Step::Settle {
                describe: "切页到规格详情",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
            },
            settle_visible("换页后左树仍在场", "tree-rail"),
            Step::ExpectState(Box::new(move |_, window, _| {
                let before = verify.borrow().expect("换页前 bounds 已采集");
                let b = window.find(eid("tree-rail")).bounds();
                let after = (
                    b.origin.x.as_f32(),
                    b.origin.y.as_f32(),
                    b.size.width.as_f32(),
                    b.size.height.as_f32(),
                );
                assert_eq!(
                    before, after,
                    "树根元素 bounds 跨页应一致（左树不随页面重建）"
                );
            })),
            Step::Snapshot("shell-tree-stability-after"),
        ],
    }
}

// ===================== 台账 / 里程碑左树回填与读失败三态走查 =====================

/// 本组场景共用夹具 slugs（归档 + 重建保证幂等与确定性树序）。
const TR_RM: &str = "tr-rm";

/// 本组共用夹具：1 Roadmap + 1 里程碑 + 挂链 / 独立 Spec 各 1，经生产写径构造；
/// 里程碑 id 经 Rc 回传给断言。
fn build_tr_fixture(record: Rc<RefCell<Option<String>>>) -> Step {
    fixture_act("生产写径构造左树回填夹具", &[], move || {
        let home = catalog::forge_home();
        crate::project_seed::seed_project_row(&home, "p-walk-tree", "", "左树走查项目");
        let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        let writer = FsDocWriter {
            project_root: home.join("project"),
        };
        let rm = specs
            .create_roadmap(
                &CreateRoadmapInput {
                    project_key: PROJECT_KEY.to_owned(),
                    slug: TR_RM.to_owned(),
                    title: "走查路线图".to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                WallClock.now(),
            )
            .expect("建走查 roadmap");
        let ms = specs
            .create_milestone(
                &CreateMilestoneInput {
                    roadmap_id: rm.id,
                    title: "走查里程碑".to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                WallClock.now(),
            )
            .expect("建走查里程碑");
        specs
            .create_spec(&spec_input("tr-spec", Some(&ms.id)), &writer, WallClock.now())
            .expect("建挂链 spec");
        specs
            .create_spec(&spec_input("tr-spec-free", None), &writer, WallClock.now())
            .expect("建独立 spec");
        record.borrow_mut().replace(ms.id);
    })
}

/// 台账页左树回填走查：经概览页真实入口进台账页后，
/// 左树与概览页同构（Roadmap / 里程碑 / 独立 Spec 行 + 计数文本）。
fn tree_rail_ledger_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "tree-rail-ledger",
        size: TREE_RAIL_SIZE,
        steps: vec![
            build_tr_fixture(Rc::new(RefCell::new(None))),
            reload_tree(),
            settle_visible("左树走查 Roadmap 行出现", "tree-rm-tr-rm"),
            click_caret("Bug 台账行（真实入口）", "tree-ledger"),
            Step::Settle {
                describe: "切页到 Bug 台账",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::Ledger),
            },
            settle_visible("台账页左树 Roadmap 行", "tree-rm-tr-rm"),
            click_caret("台账页左树 roadmap 展开箭头", "tree-caret-rm-tr-rm"),
            settle_visible("台账页左树里程碑行", "tree-ms-tr-rm-1"),
            settle_visible("台账页左树独立 Spec 行", "tree-spec-tr-spec-free"),
            Step::ExpectState(Box::new(|_, window, _| {
                let title_snapshot = window.find(eid("tree-title-roadmap"));
                let title = title_snapshot
                    .label()
                    .expect("左树 Roadmap 区标题可访问标签缺失");
                assert_eq!(title, "Roadmap · 1", "Roadmap 区计数文本不符");
                let ms_snapshot = window.find(eid("tree-ms-tr-rm-1"));
                let ms = ms_snapshot
                    .label()
                    .expect("左树里程碑行可访问标签缺失");
                assert!(
                    ms.contains("走查里程碑") && !ms.contains("0/3") && !ms.contains('/'),
                    "里程碑行右侧不显示 AC 计数（裁决 12），实测 {ms:?}"
                );
                let standalone_snapshot = window.find(eid("tree-title-standalone"));
                let standalone = standalone_snapshot
                    .label()
                    .expect("左树独立 Spec 区标题可访问标签缺失");
                assert_eq!(standalone, "独立 Spec · 1", "独立 Spec 区计数文本不符");
            })),
            Step::ExpectState(Box::new(|_, window, _| {
                let rm = window.find(eid("tree-rm-tr-rm")).bounds();
                let ms = window.find(eid("tree-ms-tr-rm-1")).bounds();
                assert!(
                    ms.origin.y > rm.origin.y + rm.size.height,
                    "里程碑行应在 Roadmap 行下方缩进呈现，实测 rm {rm:?} / ms {ms:?}"
                );
            })),
            Step::Snapshot("tree-rail-ledger"),
        ],
    }
}

/// 里程碑页视图经 RoadmapXray 页 id 承载（page seed 按 NavTarget 分流到 MilestonePage）。
fn milestone_page(studio: &forge_ui::Studio) -> Option<gpui_kit::Entity<MilestonePage>> {
    studio
        .page_view(PageId::RoadmapXray)
        .and_then(|view| view.downcast::<MilestonePage>().ok())
}

/// 里程碑页左树回填与当前里程碑行高亮走查：经左树里程碑行真实入口
/// 进页，左树同构且当前里程碑行为选中态（rail_selected 回填 + 行缩进几何）。
fn tree_rail_milestone_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "tree-rail-milestone",
        size: TREE_RAIL_SIZE,
        steps: vec![
            build_tr_fixture(Rc::new(RefCell::new(None))),
            reload_tree(),
            settle_visible("左树走查 Roadmap 行出现", "tree-rm-tr-rm"),
            click_caret("走查 roadmap 展开箭头", "tree-caret-rm-tr-rm"),
            settle_visible("左树走查里程碑行出现", "tree-ms-tr-rm-1"),
            click_caret("左树里程碑行（真实入口）", "tree-ms-tr-rm-1"),
            Step::Settle {
                describe: "切页到里程碑视图",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::RoadmapXray),
            },
            settle_when("里程碑读面装配收敛", |studio, _, cx| {
                milestone_page(studio).is_some_and(|page| {
                    page.read(cx).milestone().data.is_some()
                })
            }),
            settle_visible(
                "里程碑页左树里程碑行出现（折叠集合跨页保持）",
                "tree-ms-tr-rm-1",
            ),
            Step::ExpectState(Box::new(|studio, _, cx| {
                let page = milestone_page(studio).expect("里程碑页视图缺失");
                let page = page.read(cx);
                let selected = page.rail_selected(cx);
                assert!(
                    matches!(&selected, Some(TreeRowKey::Milestone { roadmap, .. }) if roadmap == TR_RM),
                    "当前里程碑行应为选中态（rail_selected 回填），实测 {selected:?}"
                );
                assert_eq!(
                    page.milestone().seq,
                    Some(1),
                    "页头 M{{seq}} 与左树高亮应取同一树序"
                );
            })),
            Step::ExpectState(expect_same_row("tree-ms-tr-rm-1", "tree-caret-ms-tr-rm-1")),
            Step::ExpectState(expect_vcenter_aligned(
                "tree-caret-ms-tr-rm-1",
                "tree-ms-tr-rm-1",
                2.0,
            )),
            Step::Snapshot("tree-rail-milestone"),
            Step::ExpectState(Box::new(|_, window, _| {
                let mut text = page_text(window);
                for id in [
                    "tree-title-roadmap",
                    "tree-title-standalone",
                    "tree-ms-tr-rm-1",
                    "tree-spec-tr-spec",
                    "tree-spec-tr-spec-free",
                ] {
                    if let Some(label) = window
                        .try_find(eid(id))
                        .and_then(|snapshot| snapshot.label().map(str::to_owned))
                    {
                        text.push('\n');
                        text.push_str(&label);
                    }
                }
                assert_no_uuid(&text);
            })),
        ],
    }
}

/// 注入缝读数：`project_tree` 调用次数（重试点击后应递增 = 重新拉数据）。
static TR_TREE_CALLS: AtomicUsize = AtomicUsize::new(0);

fn tr_injected_tree_failure() -> ReadError {
    ReadError::InvalidField {
        on: "ProjectTreeInput",
        detail: "走查注入左树读失败".to_owned(),
    }
}

/// 注入缝：仅 `project_tree` 失败，其余读面代理真实读模型——
/// 台账页其余读面保持可用，左树失败态与重试恢复可走查。
struct TrTreeFailReader {
    inner: SharedReader,
}

impl StudioReader for TrTreeFailReader {
    fn shell_status(&self, input: &ShellStatusInput) -> Result<ShellStatus, ReadError> {
        self.inner.shell_status(input)
    }
    fn overview_summary(&self, input: &OverviewInput) -> Result<OverviewSummary, ReadError> {
        self.inner.overview_summary(input)
    }
    fn spec_cards(&self, input: &SpecCardsInput) -> Result<SpecCardPage, ReadError> {
        self.inner.spec_cards(input)
    }
    fn project_tree(&self, _: &ProjectTreeInput) -> Result<ProjectTree, ReadError> {
        TR_TREE_CALLS.fetch_add(1, Ordering::Relaxed);
        Err(tr_injected_tree_failure())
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
    fn bug_list(&self, input: &ListBugsInput) -> Result<BugListPage, ReadError> {
        self.inner.bug_list(input)
    }
    fn bug_detail(&self, input: &BugIdInput) -> Result<GetBugResponse, ReadError> {
        self.inner.bug_detail(input)
    }
}

/// 读失败态断言：失败容器与 rail-retry 在场且有尺寸；树行与空态文案均不在场。
fn expect_rail_read_failed() -> Expect {
    Box::new(|_, window, _| {
        let failure = window.find(eid("rail-failure")).bounds();
        assert!(
            failure.size.width > px(0.) && failure.size.height > px(0.),
            "读失败态容器应在场且有尺寸，实测 {failure:?}"
        );
        let retry = window.find(eid("rail-retry")).bounds();
        assert!(
            retry.size.width > px(0.) && retry.size.height > px(0.),
            "读失败态应渲染 rail-retry 重试按钮，实测 {retry:?}"
        );
        assert!(
            window.try_find(eid("tree-rm-tr-rm")).is_none(),
            "读失败时左树不应渲染任何树行（与正常态互斥）"
        );
        assert!(
            window.try_find(eid("tree-standalone-empty")).is_none(),
            "读失败态不应呈现「暂无独立 Spec」空态（与空态互斥）"
        );
    })
}

/// 空数据态断言：失败容器与重试按钮退场，空态文案在场，树行不在场。
fn expect_rail_empty_state() -> Expect {
    Box::new(|_, window, _| {
        assert!(
            window.try_find(eid("rail-failure")).is_none(),
            "空数据态不应残留读失败容器（三态互斥）"
        );
        assert!(
            window.try_find(eid("rail-retry")).is_none(),
            "空数据态不应渲染重试按钮"
        );
        assert!(
            window.try_find(eid("tree-rm-tr-rm")).is_none(),
            "空数据态不应渲染树行"
        );
        let empty_snapshot = window.find(eid("tree-standalone-empty"));
        let empty = empty_snapshot
            .label()
            .expect("空态文案可访问标签缺失");
        assert_eq!(empty, "暂无独立 Spec", "空态文案应为「暂无独立 Spec」");
    })
}

/// 左树读失败三态走查：注入失败读模型后触发壳层重读 → 左树呈失败态
/// （红点 + 「读取失败，请重试」+ rail-retry）且无任何树行；重试仍失败回
/// 失败态（注入缝读数递增）；恢复读模型后壳层重读装载树；清空数据后为
/// 空态文案，两快照可分辨。左树由壳层持有，读失败态在概览页可见。
fn tree_rail_read_failure_scenario() -> Scenario {
    let steps = vec![
            build_tr_fixture(Rc::new(RefCell::new(None))),
            reload_tree(),
            settle_visible("左树走查 Roadmap 行出现", "tree-rm-tr-rm"),
            Step::Act {
                describe: "注入左树读失败读模型并清零注入缝读数",
                action: Box::new(|_, _, cx| {
                    TR_TREE_CALLS.store(0, Ordering::Relaxed);
                    let inner = Arc::clone(&cx.global::<StudioReaderHandle>().0);
                    cx.set_global(StudioReaderHandle(Arc::new(TrTreeFailReader { inner })));
                }),
            },
            Step::Act {
                describe: "壳层左树重读（注入失败）",
                action: Box::new(|studio, _, cx| studio.update(cx, forge_ui::Studio::reload_tree)),
            },
            settle_when("左树进入读失败态", |_, window, _| {
                window.try_find(eid("rail-failure")).is_some()
            }),
            Step::ExpectState(expect_rail_read_failed()),
            Step::Snapshot("tree-rail-read-failure"),
            click_caret("读失败态「重试」按钮", "rail-retry"),
            settle_when(
                "重试触发重读并回到读失败态（project_tree 调用数递增）",
                |_, window, _| {
                    TR_TREE_CALLS.load(Ordering::Relaxed) >= 1
                        && window.try_find(eid("rail-failure")).is_some()
                },
            ),
            Step::Act {
                describe: "换回真实读模型并清空共享树数据（空数据夹具）",
                action: Box::new(|_, _, cx| {
                    cx.set_global(StudioReaderHandle(production_reader(&catalog::forge_home())));
                    crate::scenarios::support::archive_shared_spec_tree(
                        &catalog::forge_home(),
                        &[],
                    );
                }),
            },
            Step::Act {
                describe: "壳层左树重读（恢复后装载）",
                action: Box::new(|studio, _, cx| studio.update(cx, forge_ui::Studio::reload_tree)),
            },
            settle_when("左树收敛为空态（失败文案退场）", |_, window, _| {
                window.try_find(eid("tree-standalone-empty")).is_some()
                    && window.try_find(eid("rail-failure")).is_none()
            }),
            Step::ExpectState(expect_rail_empty_state()),
            Step::Snapshot("tree-rail-empty"),
        ];
        Scenario {
            ignored: false,
            name: "tree-rail-read-failure",
            size: TREE_RAIL_SIZE,
            steps,
        }
}
