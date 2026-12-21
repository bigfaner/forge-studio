//! 项目切换弹层与切换重置走查：弹层 324（ExpectWidth）、行徽标在场、
//! 点击切换后面包屑回概览、已挂载视图清空（ui-usage §2）。

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::service::{BugService, RecordBugInput, SessionContext};
use forge_mcp::db::open_forge_db;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use gpui_kit::Size;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, px};

use forge_ui::pages::PageId;
use forge_ui::catalog;

use super::support::click;
use crate::harness::{Scenario, Step, id, settle_when};

struct WalkClock;

impl Clock for WalkClock {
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

const PROJ_ALPHA: &str = "walk-proj-alpha";
const PROJ_BETA: &str = "walk-proj-beta";

/// 经内核写径预置两枚项目：alpha 一枚待验收 spec（琥珀 pill，待裁决 +1），
/// beta 一枚开放 bug（红 pill，不入徽标和）。
fn seed_projects() {
    let home = catalog::forge_home();
    let conn = open_forge_db(&home, &WalkClock).expect("走查临时库打开失败");
    {
        let guard = conn.lock().expect("走查连接锁");
        for (key, title) in [(PROJ_ALPHA, "壳走查项目甲"), (PROJ_BETA, "壳走查项目乙")] {
            guard
                .execute(
                    "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                     VALUES (?1, ?1, ?2, '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                    [key, title],
                )
                .expect("预置走查项目行");
        }
    }
    let specs = SpecService::from_shared(Arc::clone(&conn));
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJ_ALPHA.to_owned(),
                slug: "pop-pending".to_owned(),
                title: "弹层走查待评审规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G".to_owned(),
                    brief: None,
                    acs: vec!["弹层走查 AC".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &FsDocWriter {
                project_root: home.join("walkthrough-project"),
            },
            WalkClock.now(),
        )
        .expect("预置走查 spec 失败");
    for to in [
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
    ] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: PROJ_ALPHA.to_owned(),
                    slug: "pop-pending".to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &FsDocWriter {
                    project_root: home.join("walkthrough-project"),
                },
                WalkClock.now(),
            )
            .expect("流转走查 spec 失败");
    }
    let bugs = BugService::from_parts(
        Arc::clone(&conn),
        Arc::new(FailRunner),
        Arc::new(WalkClock),
    );
    bugs.record_bug(
        &RecordBugInput {
            project_key: PROJ_BETA.to_owned(),
            summary: "弹层走查开放缺陷".to_owned(),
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
    .expect("记走查 bug 失败");
}

fn reload_studio() -> Step {
    Step::Act {
        describe: "壳计数与项目清单重读",
        action: Box::new(|studio, _, cx| {
            studio.update(cx, |studio, cx| {
                studio.reload_counts(cx);
                studio.reload_projects(cx);
            });
        }),
    }
}

fn settle_projects_loaded() -> Step {
    settle_when("项目清单收敛（非空）", |studio, _, _| !studio.projects().is_empty())
}

/// 壳计数基准：全量批跑共享同一临时根，先取种子前基准，
/// 断言改判「基准 + 本场景增量」，不依赖批内执行顺序。
fn reload_counts_capture(baseline: &Rc<Cell<u64>>) -> Step {
    let baseline = Rc::clone(baseline);
    Step::Act {
        describe: "壳计数重读并记录种子前基准",
        action: Box::new(move |studio, _, cx| {
            studio.update(cx, |studio, cx| {
                studio.reload_counts(cx);
                baseline.set(studio.counts().pending);
            });
        }),
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let baseline = Rc::new(Cell::new(0u64));
    let pending_of = Rc::clone(&baseline);
    vec![Scenario {
        ignored: false,
        name: "project-switcher",
        size: Size {
            width: px(1600.),
            height: px(820.),
        },
        steps: vec![
            reload_counts_capture(&pending_of),
            Step::Act {
                describe: "预置两枚项目夹具（经内核写径）",
                action: Box::new(|_, _, _| seed_projects()),
            },
            reload_studio(),
            settle_projects_loaded(),
            Step::ExpectState(Box::new(move |studio, _, _| {
                let keys: Vec<&str> =
                    studio.projects().iter().map(|row| row.key.as_str()).collect();
                assert_eq!(
                    keys,
                    vec![PROJ_ALPHA, PROJ_BETA],
                    "登记项目按行给出（键升序）"
                );
                assert_eq!(
                    studio.counts().pending,
                    pending_of.get() + 1,
                    "壳待裁决聚合 = 基准 + alpha 待验收 spec 1（beta 开放 bug 只进行红 pill）"
                );
                assert!(
                    studio.page_view(PageId::Overview).is_some(),
                    "概览页首帧已挂载"
                );
            })),
            click("项目切换入口", id("proj-switch")),
            settle_when("项目弹层打开", |_, window, _| {
                window
                    .try_find(ElementId::from("proj-pop-content"))
                    .is_some_and(|snapshot| snapshot.visible())
            }),
            Step::ExpectWidth {
                element: "proj-pop-content",
                min: px(320.),
                max: px(328.),
            },
            Step::Snapshot("shell-proj-pop"),
            click("切换到项目乙", id("proj-row-walk-proj-beta")),
            settle_when("弹层关闭且项目已切换", |studio, _, _| {
                studio.project_key() == Some(PROJ_BETA)
            }),
            Step::ExpectState(Box::new(|studio, window, _| {
                assert_eq!(
                    studio.project_key(),
                    Some(PROJ_BETA),
                    "点击行切换到项目乙"
                );
                assert!(studio.nav_stack().is_empty(), "切换后导航栈清空");
                assert_eq!(studio.current_page(), PageId::Overview, "重建即回概览");
                assert!(
                    studio.page_view(PageId::Overview).is_some(),
                    "概览视图切换后重建（清空由 shell 单测逐位覆盖）"
                );
                assert!(
                    window.try_find(ElementId::from("proj-pop-content")).is_none(),
                    "点击行后弹层应关闭"
                );
            })),
            Step::Snapshot("shell-proj-switched"),
        ],
    }]
}
