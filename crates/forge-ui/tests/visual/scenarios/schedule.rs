use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use chrono::Utc;
use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::schedule::{ScheduleCloseKind, ScheduleLog};
use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_task::add::{BatchAddTaskItem, BatchAddTasksInput, batch_add_tasks};
use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::pages::project::overview::OverviewPage;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Pixels, SharedString, Size, px};

use crate::harness::{Anchor, Scenario, Step, click as raw_click, id as by, settle_when};
use crate::scenarios::support::{click, page_of, page_text, text_under};

const WIDE_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(1000.),
};

const NARROW_SIZE: Size<Pixels> = Size {
    width: px(1000.),
    height: px(900.),
};

const SCHEDULE_PROJECT_KEY: &str = "walk-ov-schedule";
const NARROW_PROJECT_KEY: &str = "walk-ov-schedule-narrow";
const SHARED_WORKTREE: &str = "/tmp/wt-auth";
const NARROW_WORKTREE: &str = "/tmp/wt-narrow-shared";

type ChainIdCell = Rc<RefCell<Option<String>>>;

struct WallClock;

impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

fn eid(name: &str) -> ElementId {
    ElementId::from(SharedString::from(name.to_owned()))
}

fn chain_id_of(cell: &ChainIdCell) -> String {
    cell.borrow().clone().expect("队列 ID 应已解析")
}

fn transition_spec_to(
    specs: &SpecService,
    writer: &FsDocWriter,
    project_key: &str,
    slug: &str,
    title: &str,
    target: SpecStatus,
) {
    if specs
        .find_spec(project_key, slug)
        .expect("查询走查 spec 失败")
        .is_some()
    {
        return;
    }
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
                    acs: vec!["走查验收条件".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            writer,
            WallClock.now(),
        )
        .expect("创建走查 spec 失败");

    let path: &[SpecStatus] = match target {
        SpecStatus::Approved => &[SpecStatus::AwaitingApproval, SpecStatus::Approved],
        SpecStatus::InProgress => &[
            SpecStatus::AwaitingApproval,
            SpecStatus::Approved,
            SpecStatus::InProgress,
        ],
        _ => panic!("走查仅支持 Approved / InProgress"),
    };
    for &to in path {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: project_key.to_owned(),
                    slug: slug.to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                writer,
                WallClock.now(),
            )
            .expect("流转走查 spec 失败");
    }
}

fn seed_specs_and_tasks(project_key: &str, items: &[(&str, &str, SpecStatus)]) {
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    for &(slug, title, status) in items {
        transition_spec_to(&specs, &writer, project_key, slug, title, status);
    }
    drop(specs);

    let guard = conn.lock().expect("库锁");
    for &(slug, title, _) in items {
        batch_add_tasks(
            &guard,
            &WallClock,
            &BatchAddTasksInput {
                project_key,
                slug,
                spec_tiers: None,
                tasks: &[BatchAddTaskItem {
                    local_id: "1.1",
                    title: &format!("{title}任务"),
                    brief: None,
                    acceptance_criteria_json: Some(r#"["走查验收条件"]"#),
                    priority: None,
                    tiers_json: Some(r#"["ui"]"#),
                    scope_json: None,
                    context_json: None,
                    depends_on: &[],
                    before: &[],
                }],
            },
        )
        .expect("批量建走查任务失败");
    }
}

fn claim_for_worktree(project_key: &str, slug: &str, session_id: &str, worktree: &str) {
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let mut guard = conn.lock().expect("库锁");
    match claim_step(
        &mut guard,
        &WallClock,
        &ClaimStepInput {
            project_key,
            slug,
            session_id,
            worktree: Some(worktree),
        },
    )
    .expect("走查领取任务失败")
    {
        ClaimReceipt::Claimed(_) => {}
        other => panic!("走查应领到任务，实际 {other:?}"),
    }
}

fn switch_to_project(row_id: &'static str) -> Vec<Step> {
    vec![
        click("项目切换入口", by("proj-switch")),
        settle_when("项目弹层打开", |_, window, _| {
            window.try_find(eid("proj-pop-content")).is_some()
        }),
        click("切换到走查项目", by(row_id)),
        settle_when("弹层关闭（项目已切换）", |_, window, _| {
            window.try_find(eid("proj-pop-content")).is_none()
        }),
    ]
}

fn reload_schedule() -> Step {
    Step::Act {
        describe: "概览页重读执行队列",
        action: Box::new(|studio, _, cx| {
            let view = page_of(studio.read(cx), PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            page.update(cx, OverviewPage::reload_schedule);
        }),
    }
}

fn create_dual_chains_steps(chain1: &ChainIdCell, chain2: &ChainIdCell) -> Vec<Step> {
    let chain1_set = Rc::clone(chain1);
    let chain1_read = Rc::clone(chain1);
    let chain2_set = Rc::clone(chain2);
    vec![
        click("打开创建队列弹窗", by("ov-schedule-create")),
        settle_when("创建队列弹窗与候选列表就绪", |_, window, _| {
            window
                .try_find(eid("ov-schedule-create-dialog"))
                .is_some_and(|el| el.visible())
                && window
                    .try_find(eid("ov-schedule-dialog-check-sched-a"))
                    .is_some_and(|el| el.visible())
        }),
        click("勾选 sched-a", by("ov-schedule-dialog-check-sched-a")),
        click("勾选 sched-b", by("ov-schedule-dialog-check-sched-b")),
        click("确认创建队列 1", by("ov-schedule-create-confirm")),
        settle_when(
            "队列 1 创建并刷新收敛",
            move |studio, window, cx| {
                let view = page_of(studio, PageId::Overview);
                let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                let open = &page.read(cx).schedule().open;
                if window.try_find(eid("ov-schedule-create-dialog")).is_some() || open.len() != 1 {
                    return false;
                }
                *chain1_set.borrow_mut() = Some(open[0].chain_id.clone());
                true
            },
        ),
        click("打开新建队列弹窗", by("ov-schedule-create")),
        settle_when("新建队列弹窗就绪", |_, window, _| {
            window
                .try_find(eid("ov-schedule-create-dialog"))
                .is_some_and(|el| el.visible())
                && window
                    .try_find(eid("ov-schedule-dialog-check-sched-c"))
                    .is_some_and(|el| el.visible())
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                window
                    .try_find(eid("ov-schedule-dialog-check-sched-a"))
                    .is_none(),
                "已入队列 1 的 sched-a 不应出现在新建队列候选中"
            );
            assert!(
                window
                    .try_find(eid("ov-schedule-dialog-check-sched-b"))
                    .is_none(),
                "已入队列 1 的 sched-b 不应出现在新建队列候选中"
            );
        })),
        click("勾选 sched-c", by("ov-schedule-dialog-check-sched-c")),
        click("勾选 sched-d", by("ov-schedule-dialog-check-sched-d")),
        click("确认创建队列 2", by("ov-schedule-create-confirm")),
        settle_when(
            "双并行队列创建并刷新收敛",
            move |studio, window, cx| {
                let view = page_of(studio, PageId::Overview);
                let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                let open = &page.read(cx).schedule().open;
                if window.try_find(eid("ov-schedule-create-dialog")).is_some() || open.len() != 2 {
                    return false;
                }
                let c1 = chain_id_of(&chain1_read);
                if let Some(c2) = open.iter().find(|c| c.chain_id != c1) {
                    *chain2_set.borrow_mut() = Some(c2.chain_id.clone());
                    true
                } else {
                    false
                }
            },
        ),
    ]
}

fn worktree_and_reorder_steps(chain1: &ChainIdCell, chain2: &ChainIdCell) -> Vec<Step> {
    let chain1_wt = Rc::clone(chain1);
    let chain2_wt = Rc::clone(chain2);
    let chain1_reorder = Rc::clone(chain1);
    let chain1_wait = Rc::clone(chain1);
    let chain2_assert = Rc::clone(chain2);
    vec![
        Step::Act {
            describe: "双链各自在同 Worktree 领取任务并重读执行队列",
            action: Box::new(|studio, _, cx| {
                claim_for_worktree(
                    SCHEDULE_PROJECT_KEY,
                    "sched-a",
                    "sess-sched-1",
                    SHARED_WORKTREE,
                );
                claim_for_worktree(
                    SCHEDULE_PROJECT_KEY,
                    "sched-c",
                    "sess-sched-2",
                    SHARED_WORKTREE,
                );
                let view = page_of(studio.read(cx), PageId::Overview);
                let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                page.update(cx, OverviewPage::reload_schedule);
            }),
        },
        settle_when("Worktree 归属与冲突提醒收敛", |studio, _, cx| {
            let view = page_of(studio, PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            let open = &page.read(cx).schedule().open;
            open.len() == 2
                && open
                    .iter()
                    .all(|c| c.worktree.as_deref() == Some(SHARED_WORKTREE) && c.worktree_conflict)
        }),
        Step::ExpectState(Box::new(move |_, window, _| {
            let c1 = chain_id_of(&chain1_wt);
            let c2 = chain_id_of(&chain2_wt);
            for (label, cid) in [("队列 1", c1), ("队列 2", c2)] {
                assert!(
                    window
                        .try_find(eid(&format!("ov-schedule-wt-{cid}")))
                        .is_some_and(|el| el.visible()),
                    "{label} 应显示 Worktree 标签"
                );
                assert!(
                    window
                        .try_find(eid(&format!("ov-schedule-wt-conflict-{cid}")))
                        .is_some_and(|el| el.visible()),
                    "{label} 应显示同 Worktree 并行提醒"
                );
            }
            assert!(
                page_text(window).contains("wt-auth"),
                "应展示 Worktree 目录名 wt-auth"
            );
        })),
        Step::Snapshot("parallel-conflict"),
        Step::Act {
            describe: "点击队列 1 sched-b 上移按钮重排",
            action: Box::new(move |_, window, cx| {
                let c1 = chain_id_of(&chain1_reorder);
                window.click(eid(&format!("ov-schedule-up-{c1}-sched-b")), cx);
            }),
        },
        settle_when(
            "队列 1 重排生效且队列 2 不变",
            move |studio, _, cx| {
                let c1 = chain_id_of(&chain1_wait);
                let view = page_of(studio, PageId::Overview);
                let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                page.read(cx)
                    .schedule()
                    .open
                    .iter()
                    .find(|c| c.chain_id == c1)
                    .is_some_and(|c| {
                        c.nodes
                            .first()
                            .is_some_and(|n| n.slug == "sched-b" && n.is_head)
                    })
            },
        ),
        Step::ExpectState(Box::new(move |studio, _, cx| {
            let c2 = chain_id_of(&chain2_assert);
            let view = page_of(studio, PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            let chain2 = page
                .read(cx)
                .schedule()
                .open
                .iter()
                .find(|c| c.chain_id == c2)
                .expect("队列 2 应仍在活跃列表");
            assert_eq!(chain2.nodes[0].slug, "sched-c");
            assert!(chain2.nodes[0].is_head, "队列 2 当前执行头不应受影响");
        })),
        Step::Snapshot("reordered"),
    ]
}

fn jump_and_return_steps(chain1: &ChainIdCell) -> Vec<Step> {
    let chain1_jump = Rc::clone(chain1);
    let chain1_back = Rc::clone(chain1);
    vec![
        Step::Act {
            describe: "点击队列 1 规格行跳转规格详情",
            action: Box::new(move |_, window, cx| {
                let c1 = chain_id_of(&chain1_jump);
                window.click(eid(&format!("ov-schedule-row-{c1}-sched-b-body")), cx);
            }),
        },
        settle_when("跳转到规格详情页", |studio, _, _| {
            studio.current_page() == PageId::SpecDetail
        }),
        click("左树概览入口返回概览页", by("tree-overview")),
        settle_when("返回概览页", |studio, _, _| {
            studio.current_page() == PageId::Overview
        }),
        settle_when(
            "返回概览页且执行队列就绪",
            move |_, window, _| {
                let c1 = chain_id_of(&chain1_back);
                window
                    .try_find(eid(&format!("ov-schedule-chain-{c1}")))
                    .is_some_and(|el| el.visible())
            },
        ),
    ]
}

fn stop_and_history_steps(chain1: &ChainIdCell, chain2: &ChainIdCell) -> Vec<Step> {
    let chain1_stop = Rc::clone(chain1);
    let chain1_wait = Rc::clone(chain1);
    let chain1_assert = Rc::clone(chain1);
    let chain2_assert = Rc::clone(chain2);
    vec![
        Step::Act {
            describe: "点击队列 1 停止队列按钮",
            action: Box::new(move |_, window, cx| {
                let c1 = chain_id_of(&chain1_stop);
                window.click(eid(&format!("ov-schedule-stop-{c1}")), cx);
            }),
        },
        settle_when("停止队列弹窗入场", |_, window, _| {
            window
                .try_find(eid("ov-schedule-stop-dialog"))
                .is_some_and(|el| el.visible())
                && window
                    .try_find(eid("ov-schedule-stop-reason"))
                    .is_some_and(|el| el.visible())
        }),
        Step::Act {
            describe: "聚焦停止原因输入框",
            action: Box::new(|_, window, cx| {
                raw_click(
                    window,
                    &Anchor::At(
                        window
                            .find(eid("ov-schedule-stop-reason"))
                            .bounds()
                            .center(),
                    ),
                    cx,
                );
            }),
        },
        Step::Keystrokes {
            text: "s t o p - c 1",
        },
        click("确认停止队列 1", by("ov-schedule-stop-confirm")),
        settle_when(
            "队列 1 停止并归入历史",
            move |studio, window, cx| {
                let c1 = chain_id_of(&chain1_wait);
                let view = page_of(studio, PageId::Overview);
                let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
                let sched = page.read(cx).schedule();
                window.try_find(eid("ov-schedule-stop-dialog")).is_none()
                    && sched.open.len() == 1
                    && sched.open.iter().all(|c| c.chain_id != c1)
                    && sched.history.len() == 1
            },
        ),
        Step::ExpectState(Box::new(move |_, window, _| {
            let c1 = chain_id_of(&chain1_assert);
            let c2 = chain_id_of(&chain2_assert);
            assert!(
                window
                    .try_find(eid(&format!("ov-schedule-chain-{c1}")))
                    .is_none(),
                "已停止的队列 1 不应再在活跃区渲染"
            );
            assert!(
                window
                    .try_find(eid(&format!("ov-schedule-chain-{c2}")))
                    .is_some_and(|el| el.visible()),
                "队列 2 应保持活跃展示"
            );
            assert!(
                window
                    .try_find(eid("ov-schedule-history-toggle"))
                    .is_some_and(|el| el.visible()),
                "应展示历史队列折叠开关"
            );
        })),
        click("展开历史队列折叠区", by("ov-schedule-history-toggle")),
        settle_when("历史队列列表展开", |_, window, _| {
            window
                .try_find(eid("ov-schedule-history-list"))
                .is_some_and(|el| el.visible())
                && window
                    .try_find(eid("ov-schedule-history-row-0"))
                    .is_some_and(|el| el.visible())
        }),
        Step::ExpectState(Box::new(|studio, window, cx| {
            let row_text = text_under(window, "ov-schedule-history-row-0");
            assert!(row_text.contains("stop-c1"), "历史行应显示停止原因 stop-c1");
            let view = page_of(studio, PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            let history = &page.read(cx).schedule().history;
            assert_eq!(history.len(), 1);
            assert_eq!(
                history[0].close_kind,
                ScheduleCloseKind::ManualStopped,
                "历史队列应为手动停止"
            );
            assert_eq!(history[0].reason.as_deref(), Some("stop-c1"));
        })),
        Step::Snapshot("one-stopped-with-history"),
    ]
}

fn lifecycle_scenario() -> Scenario {
    crate::project_seed::seed_project_row(
        &catalog::forge_home(),
        SCHEDULE_PROJECT_KEY,
        SCHEDULE_PROJECT_KEY,
        "执行队列走查项目",
    );

    let chain1: ChainIdCell = Rc::new(RefCell::new(None));
    let chain2: ChainIdCell = Rc::new(RefCell::new(None));

    let mut steps = vec![Step::Act {
        describe: "预置执行队列走查规格与任务",
        action: Box::new(|_, _, _| {
            seed_specs_and_tasks(
                SCHEDULE_PROJECT_KEY,
                &[
                    ("sched-a", "基础读面补齐", SpecStatus::InProgress),
                    ("sched-b", "队列可视化管理", SpecStatus::InProgress),
                    ("sched-c", "端到端走查收敛", SpecStatus::Approved),
                    ("sched-d", "工作区设置收敛", SpecStatus::InProgress),
                    ("sched-e", "快捷键增强", SpecStatus::Approved),
                ],
            );
        }),
    }];
    steps.extend(switch_to_project("proj-row-walk-ov-schedule"));
    steps.extend([
        reload_schedule(),
        settle_when("执行队列空态收敛", |studio, window, cx| {
            let view = page_of(studio, PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            page.read(cx).schedule().open.is_empty()
                && window
                    .try_find(eid("ov-schedule-empty"))
                    .is_some_and(|el| el.visible())
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                page_text(window).contains("未设置执行队列"),
                "空态应显示未设置执行队列"
            );
            assert!(
                window
                    .try_find(eid("ov-schedule-create"))
                    .is_some_and(|el| el.visible()),
                "空态应展示创建队列按钮"
            );
        })),
        Step::Snapshot("empty"),
    ]);
    steps.extend(create_dual_chains_steps(&chain1, &chain2));
    steps.extend(worktree_and_reorder_steps(&chain1, &chain2));
    steps.extend(jump_and_return_steps(&chain1));
    steps.extend(stop_and_history_steps(&chain1, &chain2));

    Scenario {
        ignored: false,
        name: "overview_schedule_parallel_lifecycle",
        size: WIDE_SIZE,
        steps,
    }
}

fn narrow_scenario() -> Scenario {
    crate::project_seed::seed_project_row(
        &catalog::forge_home(),
        NARROW_PROJECT_KEY,
        NARROW_PROJECT_KEY,
        "执行队列窄屏走查项目",
    );

    let chain1: ChainIdCell = Rc::new(RefCell::new(None));
    let chain2: ChainIdCell = Rc::new(RefCell::new(None));
    let chain1_set = Rc::clone(&chain1);
    let chain2_set = Rc::clone(&chain2);

    let mut steps = vec![Step::Act {
        describe: "预置窄屏双并行队列与同 Worktree 冲突夹具",
        action: Box::new(move |_, _, _| {
            seed_specs_and_tasks(
                NARROW_PROJECT_KEY,
                &[
                    ("narrow-a", "窄屏规格甲", SpecStatus::InProgress),
                    ("narrow-b", "窄屏规格乙", SpecStatus::Approved),
                    ("narrow-c", "窄屏规格丙", SpecStatus::InProgress),
                    ("narrow-d", "窄屏规格丁", SpecStatus::Approved),
                ],
            );
            let home = catalog::forge_home();
            let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
            let guard = conn.lock().expect("库锁");
            let log = ScheduleLog::new(&guard, &WallClock);
            let c1 = log
                .create_chain(
                    NARROW_PROJECT_KEY,
                    &["narrow-a".to_owned(), "narrow-b".to_owned()],
                )
                .expect("建窄屏队列 1");
            let c2 = log
                .create_chain(
                    NARROW_PROJECT_KEY,
                    &["narrow-c".to_owned(), "narrow-d".to_owned()],
                )
                .expect("建窄屏队列 2");
            drop(guard);
            *chain1_set.borrow_mut() = Some(c1.chain_id);
            *chain2_set.borrow_mut() = Some(c2.chain_id);
            claim_for_worktree(
                NARROW_PROJECT_KEY,
                "narrow-a",
                "sess-narrow-1",
                NARROW_WORKTREE,
            );
            claim_for_worktree(
                NARROW_PROJECT_KEY,
                "narrow-c",
                "sess-narrow-2",
                NARROW_WORKTREE,
            );
        }),
    }];
    steps.extend(switch_to_project("proj-row-walk-ov-schedule-narrow"));
    steps.extend([
        reload_schedule(),
        settle_when("窄屏双并行队列收敛", |studio, window, cx| {
            let view = page_of(studio, PageId::Overview);
            let page = view.downcast::<OverviewPage>().expect("概览页视图类型不符");
            let open = &page.read(cx).schedule().open;
            open.len() == 2
                && open.iter().all(|c| c.worktree_conflict)
                && window
                    .try_find(eid("ov-schedule-card"))
                    .is_some_and(|el| el.visible())
        }),
        Step::ExpectState(Box::new(move |_, window, _| {
            let viewport_w = window.viewport_size().width;
            let card = window.find(eid("ov-schedule-card"));
            assert!(
                card.bounds().right() <= viewport_w,
                "执行队列卡不应在窄屏溢出视口: right={:?}, viewport_w={viewport_w:?}",
                card.bounds().right()
            );
            for cell in [&chain1, &chain2] {
                let cid = chain_id_of(cell);
                let stop_btn = window.find(eid(&format!("ov-schedule-stop-{cid}")));
                assert!(
                    stop_btn.visible() && stop_btn.bounds().right() <= viewport_w,
                    "队列 {cid} 停止按钮应在窄屏视口内完整可见"
                );
            }
        })),
        Step::Snapshot("narrow"),
    ]);

    Scenario {
        ignored: false,
        name: "overview_schedule_narrow",
        size: NARROW_SIZE,
        steps,
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![lifecycle_scenario(), narrow_scenario()]
}
