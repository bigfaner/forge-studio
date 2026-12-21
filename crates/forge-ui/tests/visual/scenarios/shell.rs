//! 应用壳三区走查：顶栏 42、图标栏折叠 48（nav-btn 36×36）、状态栏 24。
//! 徽标 / 状态栏走查数据经内核写径在隔离临时库预置（两项目各一枚待验收 spec），
//! 壳计数经读面 reload 重读并按「徽标 = 弹层行求和且非零」不变式断言。

use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::service::SpecService;
use forge_spec::specs::{
    CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput,
};
use forge_spec::machines::SpecStatus;
use forge_ui::pages::{NavTarget, PageId, SpecView};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Size, point, px};

use crate::harness::{self, Anchor, Scenario, Step, id};
use super::support::{
    WALKTHROUGH_SIZE, click, expect_nav, reload_studio, settle_projects_loaded,
    settle_sidebar_width,
};

struct WalkClock;

impl Clock for WalkClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

/// 徽标求和夹具：两项目各一枚待验收 spec（批内幂等：spec 已存在则跳过）。
fn seed_badge_fixture() {
    let home = forge_ui::catalog::forge_home();
    let conn = forge_mcp::db::open_forge_db(&home, &WalkClock).expect("走查临时库打开失败");
    {
        let guard = conn.lock().expect("走查连接锁");
        for key in ["walk-shell", "walk-shell-b"] {
            guard
                .execute(
                    "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                     VALUES (?1, ?1, '壳走查项目', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                    [key],
                )
                .expect("预置走查项目行");
        }
    }
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("walkthrough-project"),
    };
    for (project_key, slug) in [("walk-shell", "shell-pending"), ("walk-shell-b", "shell-pending-b")] {
        if specs
            .find_spec(project_key, slug)
            .expect("查走查 spec 失败")
            .is_some()
        {
            continue;
        }
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: project_key.to_owned(),
                    slug: slug.to_owned(),
                    title: "壳走查待评审规格".to_owned(),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "G".to_owned(),
                        brief: None,
                        acs: vec!["壳走查 AC".to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: None,
                },
                &writer,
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
                        project_key: project_key.to_owned(),
                        slug: slug.to_owned(),
                        to,
                        note: None,
                        actor: TransitionActor::PluginTool,
                    },
                    &writer,
                    WalkClock.now(),
                )
                .expect("流转走查 spec 失败");
        }
    }
}

/// 徽标聚合不变式收敛（条件读真实壳状态，不依赖批内执行顺序）。
fn settle_badge_aggregate() -> Step {
    Step::Settle {
        describe: "壳计数收敛（徽标与弹层行待裁决同源同值且非零）",
        until: Box::new(|studio, _, _| {
            let counts = studio.counts();
            let row_sum: u64 = studio.projects().iter().map(|row| row.pending).sum();
            counts.pending > 0 && counts.pending == row_sum
        }),
    }
}

fn expect_chrome_heights() -> Step {
    Step::Act {
        describe: "顶栏高 42（渲染取整 ±1）、状态栏高 24",
        action: Box::new(|_, window, _| {
            let top = window
                .find(ElementId::from("title-bar"))
                .bounds();
            assert!(
                top.size.height >= px(41.) && top.size.height <= px(43.),
                "顶栏高应为 42（TitleBar .h(42)，渲染取整 ±1 容差），实际 {top:?}"
            );
            let status = window
                .find(ElementId::from("statusbar"))
                .bounds();
            assert_eq!(status.size.height, px(24.), "状态栏高应为 24，实际 {status:?}");
        }),
    }
}

fn expect_nav_btn_size() -> Step {
    Step::Act {
        describe: "折叠图标钮 36×36",
        action: Box::new(|_, window, _| {
            let btn = window
                .find(ElementId::from("nav-btn-project"))
                .bounds();
            assert_eq!(btn.size.width, px(36.), "nav-btn 宽应为 36，实际 {btn:?}");
            assert_eq!(btn.size.height, px(36.), "nav-btn 高应为 36，实际 {btn:?}");
        }),
    }
}

/// 面包屑走查用长 slug：等宽 12px 下超出 180 / 220px 上限，触发省略。
const CRUMB_ROADMAP_SLUG: &str = "walk-roadmap-with-long-slug";
const CRUMB_MILESTONE_ID: &str = "m1";
const CRUMB_SPEC_SLUG: &str = "walk-spec-detail-with-a-long-slug-name";

fn navigate_shell(target: NavTarget, describe: &'static str) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |studio, _, cx| {
            studio.update(cx, |studio, cx| {
                studio.navigate(target.clone(), None);
                cx.notify();
            });
        }),
    }
}

fn settle_page(page: PageId) -> Step {
    Step::Settle {
        describe: "页面切换收敛",
        until: Box::new(move |studio, _, _| studio.current_page() == page),
    }
}

fn expect_nav_stack(expected: Vec<NavTarget>) -> Step {
    Step::ExpectState(Box::new(move |studio, _, _| {
        assert_eq!(studio.nav_stack(), expected.as_slice());
    }))
}

/// 顶栏（面包屑所在行，高 42）内实际绘制的文本快照。
/// 面包屑序列断言：经壳的真实 nav_stack 派生（crumb_nodes + crumbs 纯函数），
/// 逐级核对在场文案与可点性（末级不可点）。
fn expect_crumbs(labels: &[&str], clickables: &[bool]) -> Step {
    let labels: Vec<String> = labels.iter().map(|label| (*label).to_owned()).collect();
    let clickables: Vec<bool> = clickables.to_vec();
    Step::ExpectState(Box::new(move |studio, _, _| {
        let items = forge_ui::common::crumbs::crumbs(&forge_ui::shell::crumb_nodes(
            studio.nav_stack(),
        ));
        let actual_labels: Vec<String> =
            items.iter().map(|crumb| crumb.label.clone()).collect();
        let actual_clickables: Vec<bool> =
            items.iter().map(|crumb| crumb.clickable).collect();
        assert_eq!(actual_labels, labels, "面包屑各级应在场");
        assert_eq!(actual_clickables, clickables, "末级不可点，非末级可点");
    }))
}

/// 点击面包屑条内横向偏移处（相对条左缘）。
/// 位置推导：条内项目自左向右排布，项间隔 = 6px + 14px 分隔箭头 + 6px——
/// 「概览」≈25px 后 Roadmap 级起于 ≈51px 且长 slug 恒被 180px 封顶（末级起于 ≈290px），
/// 100px 落在 Roadmap 级文本内、350px 落在末级文本内。
fn click_crumbs_at(offset: f32, describe: &'static str) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            let bounds = window.find(ElementId::from("crumbs")).bounds();
            let at = point(bounds.left() + px(offset), bounds.center().y);
            harness::click(window, &Anchor::At(at), cx);
        }),
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![rail_scenario(), statusbar_scenario(), crumbs_scenario()]
}

/// 图标栏行（区块清单行 1）：徽标计数 = 夹具两项目待裁决求和（聚合读面），
/// 与项目切换弹层行同源同值；折叠态 48（nav-btn 36×36）。
fn rail_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "shell-rail",
        size: WALKTHROUGH_SIZE,
        steps: vec![
            Step::Act {
                describe: "预置两项目待裁决夹具（经内核写径）",
                action: Box::new(|_, _, _| seed_badge_fixture()),
            },
            reload_studio(),
            settle_projects_loaded(),
            settle_badge_aggregate(),
            Step::ExpectState(Box::new(|studio, _, _| {
                let counts = studio.counts();
                assert!(
                    counts.pending > 0,
                    "徽标应处非零待裁决态（琥珀），实际 {}",
                    counts.pending
                );
                let row_sum: u64 = studio.projects().iter().map(|row| row.pending).sum();
                assert_eq!(
                    counts.pending, row_sum,
                    "徽标计数 = 夹具两项目待裁决求和（聚合读面，§2.1 集合不变式）"
                );
                assert_eq!(counts.workers, 0, "夹具无派发，运行中为 0");
                assert_eq!(counts.slots, 4);
            })),
            expect_chrome_heights(),
            Step::Snapshot("shell-topbar"),
            Step::ExpectWidth {
                element: "title-bar",
                min: px(1590.),
                max: px(1600.),
            },
            click("侧栏收起", id("toggle-nav")),
            settle_sidebar_width("折叠宽度收敛"),
            Step::ExpectState(expect_nav(true)),
            Step::ExpectWidth {
                element: "nav-btn-project",
                min: px(36.),
                max: px(36.),
            },
            expect_nav_btn_size(),
            Step::Snapshot("shell-rail-collapsed"),
            click("侧栏展开", id("toggle-nav")),
            settle_sidebar_width("展开宽度收敛"),
            Step::ExpectState(expect_nav(false)),
            Step::Snapshot("shell-rail-expanded"),
        ],
    }
}

/// 状态栏行（区块清单行 2）：「待裁决 N」与徽标同一份求和，非零琥珀底在场。
fn statusbar_scenario() -> Scenario {
    Scenario {
        ignored: false,
        name: "shell-statusbar",
        size: WALKTHROUGH_SIZE,
        steps: vec![
            Step::Act {
                describe: "预置两项目待裁决夹具（经内核写径）",
                action: Box::new(|_, _, _| seed_badge_fixture()),
            },
            reload_studio(),
            settle_projects_loaded(),
            settle_badge_aggregate(),
            Step::ExpectState(Box::new(|studio, window, _| {
                let counts = studio.counts();
                assert!(
                    counts.pending > 0,
                    "状态栏应处非零待裁决态（琥珀底），实际 {}",
                    counts.pending
                );
                let row_sum: u64 = studio.projects().iter().map(|row| row.pending).sum();
                assert_eq!(
                    counts.pending, row_sum,
                    "状态栏「待裁决 N」与徽标同源同值（同一份求和）"
                );
                let status = window.find(ElementId::from("statusbar")).bounds();
                assert_eq!(status.size.height, px(24.), "状态栏高应为 24，实际 {status:?}");
            })),
            Step::Snapshot("shell-statusbar"),
            Step::ExpectWidth {
                element: "statusbar",
                min: px(1590.),
                max: px(1600.),
            },
        ],
    }
}

fn crumbs_scenario() -> Scenario {
    let deep_stack = || {
        vec![
            NavTarget::Roadmap {
                slug: CRUMB_ROADMAP_SLUG.to_owned(),
            },
            NavTarget::Milestone {
                roadmap: CRUMB_ROADMAP_SLUG.to_owned(),
                id: CRUMB_MILESTONE_ID.to_owned(),
            },
            NavTarget::SpecDetail {
                slug: CRUMB_SPEC_SLUG.to_owned(),
                view: SpecView::AcLink,
            },
        ]
    };
    Scenario {
        ignored: false,
        name: "shell-crumbs",
        size: Size {
            width: px(1600.),
            height: px(820.),
        },
        steps: vec![
            navigate_shell(
                NavTarget::Roadmap {
                    slug: CRUMB_ROADMAP_SLUG.to_owned(),
                },
                "导航到 Roadmap 透视",
            ),
            settle_page(PageId::RoadmapXray),
            expect_crumbs(&["概览", CRUMB_ROADMAP_SLUG], &[true, false]),
            Step::Snapshot("shell-crumbs-roadmap"),
            navigate_shell(
                NavTarget::Milestone {
                    roadmap: CRUMB_ROADMAP_SLUG.to_owned(),
                    id: CRUMB_MILESTONE_ID.to_owned(),
                },
                "导航到里程碑",
            ),
            settle_page(PageId::RoadmapXray),
            expect_crumbs(
                &["概览", CRUMB_ROADMAP_SLUG, CRUMB_MILESTONE_ID],
                &[true, true, false],
            ),
            Step::Snapshot("shell-crumbs-milestone"),
            navigate_shell(
                NavTarget::SpecDetail {
                    slug: CRUMB_SPEC_SLUG.to_owned(),
                    view: SpecView::AcLink,
                },
                "导航到 Spec 详情",
            ),
            settle_page(PageId::SpecDetail),
            expect_crumbs(
                &[
                    "概览",
                    CRUMB_ROADMAP_SLUG,
                    CRUMB_MILESTONE_ID,
                    CRUMB_SPEC_SLUG,
                ],
                &[true, true, true, false],
            ),
            expect_nav_stack(deep_stack()),
            Step::Snapshot("shell-crumbs-spec"),
            click_crumbs_at(350., "点击末级面包屑（末级不可点，导航栈不变）"),
            expect_nav_stack(deep_stack()),
            click_crumbs_at(100., "点击 Roadmap 级回跳（pop 到该级）"),
            settle_page(PageId::RoadmapXray),
            expect_nav_stack(vec![NavTarget::Roadmap {
                slug: CRUMB_ROADMAP_SLUG.to_owned(),
            }]),
            expect_crumbs(&["概览", CRUMB_ROADMAP_SLUG], &[true, false]),
            Step::Snapshot("shell-crumbs-jumped-back"),
        ],
    }
}
