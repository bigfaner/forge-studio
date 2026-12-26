//! 项目切换弹层与切换重置走查：弹层 324（ExpectWidth）、行三 pill 计数
//! （list_projects 附带计数：琥珀待裁决 / 红 Bug / 灰运行中，仅非零渲染）、
//! 点击切换后面包屑回概览、已挂载视图清空（ui-usage §2.2）。

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::service::{BugService, RecordBugInput, SessionContext};
use forge_compose::open_forge_db;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use gpui_kit::base::test_support::TextSnapshot;use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, px};

use forge_ui::pages::{PageId, ViewScope};
use forge_ui::catalog;

use super::support::{
    WALKTHROUGH_SIZE, click, click_scope_segment, click_sidebar, expect_crumbs,
    reload_counts_capture, reload_studio, select_project_steps, settle_counts_baseline,
};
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
            timed_out: false,
        })
    }
}

/// 预置项目主工作区行：workdir 读面（project_workspaces.member_role='main'）据此给出。
/// 项目登记无测试侧 service 写径，与 tests/support/project_seed.rs 同走 open_forge_db 直插。
fn seed_project_workspace(forge_root: &Path, project_id: &str, ws_path: &str) {
    struct SeedClock;

    impl Clock for SeedClock {
        fn now(&self) -> chrono::DateTime<Utc> {
            Utc::now()
        }
    }

    let workspace_id = format!("{project_id}-ws-main");
    open_forge_db(forge_root, &SeedClock)
        .expect("种子开库")
        .lock()
        .expect("连接锁")
        .execute(
            "INSERT OR IGNORE INTO project_workspaces (project_id, workspace_id, ws_path, member_role, bound_at, created_at)
             VALUES (?1, ?2, ?3, 'main', '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [project_id, workspace_id.as_str(), ws_path],
        )
        .expect("预置项目工作区行");
}

const PROJ_ALPHA: &str = "walk-proj-alpha";
const PROJ_BETA: &str = "walk-proj-beta";

/// alpha 的主工作区路径（弹层次行断言锚）：一律带临时根——UNC 等慢根会让
/// 项目级能力扫描超 2s settle 上限。
fn alpha_workdir() -> PathBuf {
    catalog::forge_home().join("walkthrough-proj-alpha")
}

/// 经内核写径预置两枚项目：alpha 一枚待验收 spec（琥珀 pill，待裁决 +1），
/// beta 一枚开放 bug（红 pill，不入徽标和）。
fn seed_projects() {
    let home = catalog::forge_home();
    for (key, title) in [(PROJ_ALPHA, "壳走查项目甲"), (PROJ_BETA, "壳走查项目乙")] {
        crate::project_seed::seed_project_row(&home, key, key, title);
    }
    seed_project_workspace(&home, PROJ_ALPHA, &alpha_workdir().to_string_lossy());
    let conn = open_forge_db(&home, &WalkClock).expect("走查临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    // 批内幂等：已预置过即整组跳过（避免 DuplicateSlug 与重复 bug）。

    if specs
        .find_spec(PROJ_ALPHA, "pop-pending")
        .expect("查走查 spec 失败")
        .is_some()
    {
        return;
    }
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

/// 项目清单收敛：重读为异步装配，「非空」会被批内前序场景的旧清单满足——
/// 按本场景夹具两行在场收敛（条件读真实读面状态）。
fn settle_fixture_projects() -> Step {
    settle_when("项目清单收敛（含 alpha 与 beta）", |studio, _, _| {
        let keys: Vec<&str> = studio
            .projects()
            .iter()
            .map(|row| row.key.as_str())
            .collect();
        keys.contains(&PROJ_ALPHA) && keys.contains(&PROJ_BETA)
    })
}

/// 在窗口真实绘制文本中找 `row_id` 行内的 `expected` 文本快照。
fn painted_text(window: &gpui_kit::Window, row_id: &str, expected: &str) -> Option<TextSnapshot> {
    gpui_kit::base::test_support::texts(window).into_iter().find(|text| {
        text.visible()
            && text.text() == expected
            && text
                .path()
                .iter()
                .any(|id| id.to_string().contains(row_id))
    })
}

/// 弹层行两行显示：首行 = 项目名称、次行 = 工作目录路径（读窗口真实绘制文本）。
fn expect_pop_row_two_lines() -> Step {
    let expected_path = alpha_workdir().to_string_lossy().into_owned();
    Step::ExpectState(Box::new(move |studio, window, _| {
        let alpha = studio
            .projects()
            .iter()
            .find(|row| row.key == PROJ_ALPHA)
            .expect("alpha 行");
        let name = if alpha.title.is_empty() {
            alpha.key.clone()
        } else {
            alpha.title.clone()
        };
        let name_text = painted_text(window, &format!("proj-row-{PROJ_ALPHA}"), &name)
            .expect("弹层首行应绘制项目名称");
        let path_text = painted_text(window, &format!("proj-path-{PROJ_ALPHA}"), &expected_path)
            .expect("弹层次行应绘制工作目录路径");
        assert!(
            path_text.bounds().top() > name_text.bounds().top(),
            "工作目录路径应显示在项目名称下方（首行名称、次行路径）"
        );
        let pop = window.find(ElementId::from("proj-pop-content"));
        crate::harness::assert_bounds_within_viewport(
            "proj-pop-content",
            pop.bounds(),
            window.viewport_size(),
        );
    }))
}

/// 空 workdir 夹具项目键：只登记项目行、不绑主工作区。
const PROJ_EMPTY_WS: &str = "walk-proj-empty-ws";

/// 壳装载场景夹具：alpha 独立 spec（流转到待验收 → 概览待裁决卡入场），
/// beta 独立 draft spec（切项目后新数据入场锚）。
const STARTUP_ALPHA_SPEC: &str = "startup-alpha-spec";
const STARTUP_BETA_SPEC: &str = "startup-beta-spec";
const STARTUP_ALPHA_TITLE: &str = "壳装载规格甲";

/// 壳装载夹具：两项目各一枚独立 spec，alpha 流转到待验收。
fn seed_startup_fixtures() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-startup-a", PROJ_ALPHA, "壳装载项目甲");
    crate::project_seed::seed_project_row(&home, "p-startup-b", PROJ_BETA, "壳装载项目乙");
    let conn = open_forge_db(&home, &WalkClock).expect("走查临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("walkthrough-project"),
    };
    let create = |project_key: &str, slug: &str, title: &str| {
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: project_key.to_owned(),
                    slug: slug.to_owned(),
                    title: title.to_owned(),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "G".to_owned(),
                        brief: None,
                        acs: vec!["壳装载走查 AC".to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: None,
                },
                &writer,
                WalkClock.now(),
            )
            .expect("预置壳装载 spec 失败");
    };
    create(PROJ_ALPHA, STARTUP_ALPHA_SPEC, STARTUP_ALPHA_TITLE);
    create(PROJ_BETA, STARTUP_BETA_SPEC, "壳装载草稿规格乙");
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
                    slug: STARTUP_ALPHA_SPEC.to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                WalkClock.now(),
            )
            .expect("流转壳装载 spec 失败");
    }
}

/// shell-startup-load 场景：项目选中即装载当前页——真实点击切到甲后，
/// 概览待裁决卡（非空态）与左树甲 spec 行随即入场；再切到乙后乙数据入场、
/// 甲待裁决行退场（读失败/空态与装载完成可分）。
fn startup_load_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "shell-startup-load",
        size: WALKTHROUGH_SIZE,
        steps: vec![
            Step::Act {
                describe: "预置壳装载夹具（甲待验收 spec / 乙 draft spec）",
                action: Box::new(|_, _, _| seed_startup_fixtures()),
            },
            reload_studio(),
            settle_fixture_projects(),
            click("项目切换入口", id("proj-switch")),
            settle_when("项目弹层打开", |_, window, _| {
                window
                    .try_find(ElementId::from("proj-pop-content"))
                    .is_some_and(|snapshot| snapshot.visible())
            }),
            click("切换到项目甲", id("proj-row-walk-proj-alpha")),
            settle_when("已切到项目甲", |studio, _, _| {
                studio.project_key() == Some(PROJ_ALPHA)
            }),
            settle_when(
                "选中即装载：左树甲独立 Spec 行入场",
                move |_, window, _| {
                    window
                        .try_find(ElementId::from(format!("tree-spec-{STARTUP_ALPHA_SPEC}")))
                        .is_some_and(|snapshot| snapshot.visible())
                },
            ),
            settle_when(
                "概览重建装载（KPI 格入场）",
                move |_, window, _| window.try_find(ElementId::from("kpi-bugs")).is_some(),
            ),
            settle_when(
                "概览待裁决卡入场（行集或失败兜底二选一）",
                move |_, window, _| {
                    window
                        .try_find(ElementId::from("ov-dec-card"))
                        .is_some_and(|snapshot| snapshot.visible())
                },
            ),
            Step::ExpectState(Box::new(|_, window, _| {
                assert!(
                    window.try_find(ElementId::from("ov-failure-decisions")).is_none(),
                    "待裁决读不应落失败兜底"
                );
            })),
            Step::Snapshot("shell-startup-load-alpha"),
            click("项目切换入口", id("proj-switch")),
            settle_when("项目弹层再次打开", |_, window, _| {
                window
                    .try_find(ElementId::from("proj-pop-content"))
                    .is_some_and(|snapshot| snapshot.visible())
            }),
            click("切换到项目乙", id("proj-row-walk-proj-beta")),
            settle_when("已切到项目乙", |studio, _, _| {
                studio.project_key() == Some(PROJ_BETA)
            }),
            settle_when(
                "切项目即装载：左树乙独立 Spec 行入场",
                move |_, window, _| {
                    window
                        .try_find(ElementId::from(format!("tree-spec-{STARTUP_BETA_SPEC}")))
                        .is_some_and(|snapshot| snapshot.visible())
                },
            ),
            settle_when("甲待裁决卡退场（页面数据随切换重装）", |_, window, _| {
                window.try_find(ElementId::from("ov-dec-card")).is_none()
            }),
            Step::Snapshot("shell-startup-load-beta"),
        ],
    }
}

/// 空 workdir 夹具：弹层行路径读面为空串——验证弹层不崩且路径行渲染占位。
fn seed_empty_workdir_project() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-empty-ws", PROJ_EMPTY_WS, "空工作目录项目");
}

/// shell-proj-pop-empty-workdir 场景：workdir 为空的夹具下弹层打开不崩、
/// 空路径行渲染占位「—」，点击行照常切换（显示 = 行为一致）。
fn empty_workdir_scenario() -> Scenario {
    let row_id: &'static str = Box::leak(format!("proj-row-{PROJ_EMPTY_WS}").into_boxed_str());
    Scenario {
        ignored: false,
        name: "shell-proj-pop-empty-workdir",
        size: WALKTHROUGH_SIZE,
        steps: vec![
            reload_counts_capture(&Rc::new(Cell::new(0u64))),
            Step::Act {
                describe: "预置无主工作区项目夹具",
                action: Box::new(|_, _, _| seed_empty_workdir_project()),
            },
            reload_studio(),
            settle_when("项目清单收敛（含空 workdir 项目）", |studio, _, _| {
                studio
                    .projects()
                    .iter()
                    .any(|row| row.key == PROJ_EMPTY_WS)
            }),
            click("项目切换入口", id("proj-switch")),
            settle_when("项目弹层打开", |_, window, _| {
                window
                    .try_find(ElementId::from("proj-pop-content"))
                    .is_some_and(|snapshot| snapshot.visible())
            }),
            Step::ExpectState(Box::new(|studio, window, _| {
                assert!(
                    studio
                        .projects()
                        .iter()
                        .any(|row| row.key == PROJ_EMPTY_WS && row.path.is_empty()),
                    "空 workdir 项目行读面路径应为空串"
                );
                assert!(
                    painted_text(window, &format!("proj-path-{PROJ_EMPTY_WS}"), "—").is_some(),
                    "空 workdir 路径行应渲染占位「—」而非崩溃"
                );
                let zero = studio
                    .projects()
                    .iter()
                    .find(|row| row.key == PROJ_EMPTY_WS)
                    .expect("空 workdir 项目行");
                assert_eq!(
                    (zero.pending, zero.bugs),
                    (0, 0),
                    "夹具项目应为零待裁决、零 Bug（8932865f 前置）"
                );
                assert!(
                    painted_text(window, "proj-pop-content", "清空").is_none(),
                    "零待裁决、零 Bug 的弹层行不应显示任何摘要（8932865f）"
                );
                let pop = window.find(ElementId::from("proj-pop-content"));
                crate::harness::assert_bounds_within_viewport(
                    "proj-pop-content",
                    pop.bounds(),
                    window.viewport_size(),
                );
            })),
            Step::Snapshot("shell-proj-pop-empty-workdir"),
            click("切换到空 workdir 项目", id(row_id)),
            settle_when("弹层关闭且项目已切换（不崩）", |studio, window, _| {
                studio.project_key() == Some(PROJ_EMPTY_WS)
                    && window.try_find(ElementId::from("proj-pop-content")).is_none()
            }),
            Step::Snapshot("shell-proj-empty-workdir-switched"),
        ],
    }
}

/// 停在项目级口径切项目：查看口径回「生效」（capability-scope Goal 1）；
/// 面包屑：主导航页（技能页）只含页名，切项目回概览后首项为「概览」（Goal 11）。
fn switch_resets_scope_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "shell-proj-switch-resets-scope",
        size: WALKTHROUGH_SIZE,
        steps: vec![
            reload_counts_capture(&Rc::new(Cell::new(0u64))),
            Step::Act {
                describe: "预置两枚项目夹具（经内核写径）",
                action: Box::new(|_, _, _| seed_projects()),
            },
            reload_studio(),
            settle_fixture_projects(),
        ]
        .into_iter()
        .chain(select_project_steps(
            "proj-row-walk-proj-alpha",
            PROJ_ALPHA,
        ))
        .chain(click_sidebar(PageId::Skills))
        .chain(vec![
            click_scope_segment("口径切到项目级", 2),
            settle_when("壳口径切到项目级", |studio, _, _| {
                studio.view_scope() == ViewScope::Project
            }),
            expect_crumbs(&["技能"], &[false]),
            Step::Snapshot("shell-proj-scope-project"),
        ])
        .chain(select_project_steps(
            "proj-row-walk-proj-beta",
            PROJ_BETA,
        ))
        .chain(vec![
            Step::ExpectState(Box::new(|studio, window, _| {
                assert_eq!(
                    studio.view_scope(),
                    ViewScope::Effective,
                    "停在项目级切项目后查看口径应回「生效」"
                );
                assert_eq!(studio.current_page(), PageId::Overview, "切项目回概览");
                assert!(studio.nav_stack().is_empty(), "切项目后导航栈清空");
                assert!(
                    window.try_find(ElementId::from("proj-pop-content")).is_none(),
                    "切项目后弹层应关闭"
                );
            })),
            expect_crumbs(&["概览"], &[false]),
            Step::Snapshot("shell-proj-scope-reset"),
        ])
        .collect(),
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let baseline = Rc::new(Cell::new(0u64));
    let pending_of = Rc::clone(&baseline);
    vec![Scenario {
        ignored: false,
        name: "shell-proj-pop",
        size: WALKTHROUGH_SIZE,
        steps: vec![
            reload_counts_capture(&baseline),
            settle_counts_baseline(&baseline),
            Step::Act {
                describe: "预置两枚项目夹具（经内核写径）",
                action: Box::new(|_, _, _| seed_projects()),
            },
            reload_studio(),
            settle_fixture_projects(),
            Step::ExpectState(Box::new(move |studio, _, _| {
                let keys: Vec<&str> =
                    studio.projects().iter().map(|row| row.key.as_str()).collect();
                assert!(
                    keys.windows(2).all(|pair| pair[0] < pair[1]),
                    "登记项目行按键升序给出：{keys:?}"
                );
                assert!(
                    keys.contains(&PROJ_ALPHA) && keys.contains(&PROJ_BETA),
                    "夹具两项目行在场（批内共享临时根时还含前序场景项目，不依赖批序）：{keys:?}"
                );
                let alpha = studio
                    .projects()
                    .iter()
                    .find(|row| row.key == PROJ_ALPHA)
                    .expect("alpha 行");
                assert_eq!(
                    (alpha.pending, alpha.bugs, alpha.running),
                    (1, 0, 0),
                    "alpha 行三 pill：1 待裁决琥珀；Bug 与运行中 0 不渲染"
                );
                let beta = studio
                    .projects()
                    .iter()
                    .find(|row| row.key == PROJ_BETA)
                    .expect("beta 行");
                assert_eq!(
                    (beta.pending, beta.bugs, beta.running),
                    (0, 1, 0),
                    "beta 行三 pill：1 Bug 红 pill；待裁决与运行中 0 不渲染"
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
            expect_pop_row_two_lines(),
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
    }, startup_load_scenario(), empty_workdir_scenario(), switch_resets_scope_scenario()]
}
