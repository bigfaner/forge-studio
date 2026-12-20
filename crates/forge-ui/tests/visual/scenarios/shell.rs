//! 应用壳三区走查：顶栏 42、图标栏折叠 48（nav-btn 36×36）、状态栏 24。
//!
//! 走查数据经内核写径在隔离临时库预置（待裁决 = 1），壳计数经 reload_counts 重读。

use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::service::SpecService;
use forge_spec::specs::{
    CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput,
};
use forge_spec::machines::SpecStatus;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Size, px};

use crate::harness::{Scenario, Step, id};
use super::support::{click, expect_nav, settle_sidebar_width};

struct WalkClock;

impl Clock for WalkClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

/// 经内核写径预置一枚待评审 spec（隔离临时 FORGE_HOME，run 内单次）。
fn seed_pending_spec() {
    let home = forge_ui::catalog::forge_home();
    let conn = forge_mcp::db::open_forge_db(&home, &WalkClock).expect("走查临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    conn.lock()
        .expect("走查连接锁")
        .execute(
            "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES ('walk-shell', 'walk-shell', '壳走查项目', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [],
        )
        .expect("预置走查项目行");
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: "walk-shell".to_owned(),
                slug: "shell-pending".to_owned(),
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
            &FsDocWriter {
                project_root: home.join("walkthrough-project"),
            },
            WalkClock.now(),
        )
        .expect("预置走查 spec 失败");
    specs
        .transition_spec(
            &TransitionSpecInput {
                project_key: "walk-shell".to_owned(),
                slug: "shell-pending".to_owned(),
                to: SpecStatus::AwaitingApproval,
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

fn reload_counts() -> Step {
    Step::Act {
        describe: "壳计数重读",
        action: Box::new(|studio, _, cx| {
            studio.update(cx, forge_ui::Studio::reload_counts);
        }),
    }
}

fn settle_counts() -> Step {
    Step::Settle {
        describe: "壳计数收敛（待裁决 1、槽位 4）",
        until: Box::new(|studio, _, _| {
            let counts = studio.counts();
            counts.pending == 1 && counts.slots == 4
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

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "shell-chrome",
        size: Size {
            width: px(1600.),
            height: px(820.),
        },
        steps: vec![
            Step::Act {
                describe: "预置待裁决夹具（经内核写径）",
                action: Box::new(|_studio, _window, _cx| {
                    seed_pending_spec();
                }),
            },
            reload_counts(),
            settle_counts(),
            expect_chrome_heights(),
            Step::ExpectState(Box::new(|studio, _, _| {
                let counts = studio.counts();
                assert_eq!(counts.pending, 1, "待裁决聚合应为 1");
                assert_eq!(counts.workers, 0, "运行态读面未落地，工人数为 0");
            })),
            Step::Snapshot("shell-topbar"),
            Step::ExpectWidth {
                element: "title-bar",
                min: px(1590.),
                max: px(1600.),
            },
            Step::Snapshot("shell-statusbar"),
            Step::ExpectWidth {
                element: "statusbar",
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
    }]
}
