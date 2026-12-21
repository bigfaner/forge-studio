//! 左树走查（ui-usage §4 / spec G5）：三区、展开 / 折叠 / 展开更多、
//! 独立 Spec 分区、行点击 NavTarget；夹具经生产写径构造于隔离临时库。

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
use forge_ui::pages::{NavTarget, SpecView};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Pixels, Size, px};

use crate::harness::{Anchor, Expect, Scenario, Step, settle_when};
use crate::scenarios::support::page_of;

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
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    conn.lock()
        .expect("连接锁")
        .execute(
            "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES ('p-walk-tree', '', '左树走查项目', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [],
        )
        .expect("预置项目行");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    let ids = create_objectives(&specs);
    create_specs(&specs, &writer, &ids);
    let bugs = BugService::from_parts(Arc::clone(&conn), Arc::new(FailRunner), Arc::new(WallClock));
    bugs.record_bug(
        &RecordBugInput {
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
        describe: "概览页左树按需重读内核",
        action: Box::new(|studio, _, cx| {
            let view = page_of(studio.read(cx), PageId::Overview);
            let page = view
                .downcast::<OverviewPage>()
                .expect("概览页视图类型不符");
            page.update(cx, OverviewPage::reload_tree);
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
    vec![Scenario {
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
    }]
}
