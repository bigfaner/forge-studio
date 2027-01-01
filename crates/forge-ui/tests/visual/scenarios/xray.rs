//! Roadmap 透视页走查（ui-usage §1 / spec 2.1 AC）：左树 Roadmap 行进入（真实
//! 入口）、两栏 224 / 1fr、页头 roadmap Select + 标题 + 状态 pill + 四项计数、四列
//! 网格列头计数、Spec 列列窗口（首帧 20 + 展开更多逐批放量）、caret 折叠下属区、
//! 连线悬浮四态取色、节点摘要弹窗五类（§3）与「进入…」NavTarget 发射。
//! 夹具经生产写径构造于隔离子进程临时库（FORGE_HOME）。

use std::sync::Arc;

use chrono::Utc;
use forge_dispatch::studio_read::{
    AttemptPage, AttemptPageInput, BugIdInput, BugListPage, BugStats, BugStatsInput,
    GetBugResponse, ListBugsInput,
    MilestoneView, MilestoneViewInput, OverviewInput,
    OverviewSummary, ProjectInput, ProjectTree, ProjectTreeInput, ReadError, RoadmapXray,
    RoadmapXrayInput, ShellStatus, ShellStatusInput, SpecCardPage, SpecCardsInput, SpecDetailCard,
    SpecDetailInput, StudioReader, TaskDetailCard, TaskDetailCardInput, WorkerCard, WorkerDetail,
    WorkerDetailInput,
};
use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::milestone::CreateMilestoneInput;
use forge_spec::roadmap::{AcEntryInput, CreateRoadmapInput};
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput};
use forge_task::add::{AddTaskInput, add_task};
use forge_task::audit::AuditActor;
use forge_task::machines::TaskStatus;
use forge_task::submit::{SubmitInput, SubmitResult, submit};
use forge_task::transition::{TransitionInput, transition_human};
use forge_ui::catalog;
use forge_ui::common::widgets::dialog::DIALOG_WIDTH_STACKED;
use forge_ui::pages::project::xray_data::{milestone_card, spec_card};
use forge_ui::pages::{NavTarget, PageId, SpecView};
use forge_ui::studio_read::{SharedReader, StudioReaderHandle, production_reader};
use gpui_kit::test::TestQueryExt as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::InputEvent as _;
use gpui_kit::{ElementId, Keystroke, Pixels, Size, Window, point, px};

use crate::harness::{
    Anchor, Expect, Rgb, Scenario, Step, expect_pixel_any, sample_when, settle_stable,
    settle_when,
};
use crate::scenarios::support::{
    assert_no_uuid, click, expect_surface_width, page_text, select_open, select_row_visible,
};

pub(super) const XRAY_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(1000.),
};

pub(super) const PROJECT_KEY: &str = "";
pub(super) const RM_SLUG: &str = "xr-rm";
pub(super) const RM_B_SLUG: &str = "xr-rm-b";
const MODULE_CRITERION: &str = "透视模块判据";
/// Spec 列夹具规模：> NODE_BATCH(20) 触发列窗口与「展开更多」。
const SPEC_COUNT: usize = 25;
/// 任务夹具容器 = Spec 列首份规格的 slug（Task 列连线以 spec slug 对齐）。
pub(super) const TASK_SPEC_SLUG: &str = "xr-spec-00";
const TASK_COUNT: usize = 3;

pub(super) struct WallClock;
impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

/// 透视夹具：主路线图 2 产品 AC + 模块 AC 里程碑（对齐判据）+ 25 份子 spec +
/// 3 份任务；次路线图（Segmented 切换）；ac_json 为空的降级里程碑。
#[expect(
    clippy::too_many_lines,
    reason = "夹具装配：路线图 / 里程碑 / spec / 任务 / 次路线图同处一函数，顺序语义"
)]
fn build_fixture() {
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
                slug: RM_SLUG.to_owned(),
                title: "透视走查路线图".to_owned(),
                brief: None,
                ac_entries: Some(vec![
                    AcEntryInput {
                        id: Some("R-AC1".to_owned()),
                        criterion: MODULE_CRITERION.to_owned(),
                        address: None,
                    },
                    AcEntryInput {
                        id: Some("R-AC2".to_owned()),
                        criterion: "透视产品判据二".to_owned(),
                        address: None,
                    },
                    // 7 条产品 AC：Roadmap 卡默认只露前 5 条（AC 折叠口径），
                    // 余 2 条由「查看更多」放量。
                    AcEntryInput {
                        id: Some("R-AC3".to_owned()),
                        criterion: "透视产品判据三".to_owned(),
                        address: None,
                    },
                    AcEntryInput {
                        id: Some("R-AC4".to_owned()),
                        criterion: "透视产品判据四".to_owned(),
                        address: None,
                    },
                    AcEntryInput {
                        id: Some("R-AC5".to_owned()),
                        criterion: "透视产品判据五".to_owned(),
                        address: None,
                    },
                    AcEntryInput {
                        id: Some("R-AC6".to_owned()),
                        criterion: "透视产品判据六".to_owned(),
                        address: None,
                    },
                    AcEntryInput {
                        id: Some("R-AC7".to_owned()),
                        criterion: "透视产品判据七".to_owned(),
                        address: None,
                    },
                ]),
            },
            WallClock.now(),
        )
        .expect("建透视走查 roadmap");
    let module_milestone = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: "透视走查里程碑甲".to_owned(),
                brief: Some("透视走查里程碑甲简报：承接透视产品判据一。".to_owned()),
                ac_entries: Some(vec![forge_spec::milestone::AcEntryInput {
                    id: Some("M1-AC1".to_owned()),
                    criterion: MODULE_CRITERION.to_owned(),
                    address: Some("R-AC1".to_owned()),
                }]),
            },
            WallClock.now(),
        )
        .expect("建模块 AC 里程碑");
    let degraded_milestone = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: "透视走查里程碑乙（降级）".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建降级里程碑");
    for seq in 0..SPEC_COUNT {
        let slug = format!("xr-spec-{seq:02}");
        let title: &'static str = Box::leak(format!("透视夹具规格 {seq:02}").into_boxed_str());
        let slug_static: &'static str = Box::leak(slug.into_boxed_str());
        // 最后一份 Spec 挂降级里程碑：降级第二段边（里程碑卡 → Spec 卡）的走查夹具。
        let milestone_id = if seq == SPEC_COUNT - 1 {
            degraded_milestone.id.clone()
        } else {
            module_milestone.id.clone()
        };
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: PROJECT_KEY.to_owned(),
                    slug: slug_static.to_owned(),
                    title: title.to_owned(),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "G".to_owned(),
                        brief: None,
                        acs: vec![MODULE_CRITERION.to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: Some(milestone_id),
                },
                &writer,
                WallClock.now(),
            )
            .expect("建透视夹具 spec");
    }
    for to in [
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
    ] {
        specs
            .transition_spec(
                &forge_spec::specs::TransitionSpecInput {
                    project_key: PROJECT_KEY.to_owned(),
                    slug: TASK_SPEC_SLUG.to_owned(),
                    to,
                    note: None,
                    actor: forge_spec::specs::TransitionActor::PluginTool,
                },
                &writer,
                WallClock.now(),
            )
            .expect("流转透视夹具 spec");
    }
    // 流转到与 spec00 同秩（awaiting_acceptance）：降级 Spec 卡进入首帧列窗口，
    // 与里程碑卡（乙）同屏，第二段降级连线可直接取色探针。
    for to in [
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
    ] {
        specs
            .transition_spec(
                &forge_spec::specs::TransitionSpecInput {
                    project_key: PROJECT_KEY.to_owned(),
                    slug: "xr-spec-24".to_owned(),
                    to,
                    note: None,
                    actor: forge_spec::specs::TransitionActor::PluginTool,
                },
                &writer,
                WallClock.now(),
            )
            .expect("流转降级夹具 spec");
    }
    {
        let mut guard = conn.lock().expect("夹具连接锁中毒");
        let mut built: Vec<(&str, String, String)> = Vec::new();
        for seq in 0..TASK_COUNT {
            let title: &'static str = Box::leak(format!("透视夹具任务 {seq}").into_boxed_str());
            let result = add_task(
                &guard,
                &WallClock,
                &AddTaskInput {
                    project_key: PROJECT_KEY,
                    slug: TASK_SPEC_SLUG,
                    title,
                    brief: None,
                    acceptance_criteria_json: Some(r#"["透视模块判据"]"#),
                    priority: None,
                    tiers_json: None,
                    scope_json: None,
                    context_json: None,
                    depends_on: &[],
                    source_task: None,
                    block_source: false,
                },
            )
            .expect("建透视夹具任务");
            built.push((TASK_SPEC_SLUG, result.task_id, result.local_id));
        }
        // 领取 + 全部结算 success met：spec00 AC 达标 → Spec AC 行 → 任务卡
        // 上游边呈完成绿（xray-hover-task 取色依据）。
        for (slug, task_id, local_id) in &built {
            transition_human(
                &guard,
                &WallClock,
                &TransitionInput {
                    project_key: PROJECT_KEY,
                    task_id,
                    to_status: TaskStatus::InProgress,
                    reason: "透视夹具任务领取",
                },
                AuditActor::Core,
            )
            .expect("领取透视夹具任务失败");
            submit(
                &mut guard,
                &WallClock,
                &SubmitInput {
                    project_key: PROJECT_KEY,
                    slug,
                    local_id,
                    result: SubmitResult::Success,
                    summary: Some("透视夹具任务结算"),
                    blocked: None,
                    ac_results_json: Some(r#"[{"criterion":"透视模块判据","met":true}]"#),
                    commit_hash: None,
                    files: None,
                    file_groups: None,
                    gates: None,
                    evidence: None,
                    evidence_debt: None,
                    checkout_root: None,
                    session_id: None,
                key_decisions: &[],
                 notes: None,
                },
            )
            .expect("结算透视夹具任务失败");
        }
    }
    let roadmap_b = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: RM_B_SLUG.to_owned(),
                title: "透视走查路线图乙".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建次路线图");
    specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap_b.id.clone(),
                title: "透视走查路线图乙里程碑".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建次路线图里程碑");
}

pub(super) fn named(id: &str) -> ElementId {
    ElementId::Name(id.into())
}

pub(super) fn anchor(id: &str) -> Anchor {
    Anchor::By(named(id))
}

/// Spec 列已渲染节点卡数（元素 id 前缀 `xr-node-2`，Spec 列 code=2）。
fn spec_card_count(window: &Window) -> usize {
    window
        .elements()
        .into_iter()
        .filter(|element| {
            element
                .path()
                .last()
                .is_some_and(|id| id.to_string().starts_with("xr-node-2"))
        })
        .count()
}

/// roadmap Select 驱动（support 弹出 / 键盘 / 收敛三段）：展开后按候选序做
/// 相对位移 `down` 定位目标项（不假设候选顺序，不在搜索框键入——走查按键
/// 只接受单键 keystroke），enter 确认，判定收敛由调用方 settle 条件承担。
pub(super) fn select_roadmap_steps(
    slug: &'static str,
    picked_describe: &'static str,
    picked: impl Fn(&forge_ui::Studio, &Window, &gpui_kit::App) -> bool + 'static,
) -> Vec<Step> {
    let mut steps = select_open(
        "xr-roadmap-select",
        "roadmap Select 弹层展开（左树同源候选）",
        |window| select_row_visible(window, 0, 0),
    );
    steps.push(Step::Act {
        describe: "按候选序相对位移 down 定位目标项",
        action: Box::new(move |studio, window, cx| {
            let view = crate::scenarios::support::page_of(studio.read(cx), PageId::RoadmapXray);
            let page = view
                .downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
                .expect("透视页视图类型不符");
            let page = page.read(cx);
            let roadmaps = page.roadmaps();
            let current = roadmaps
                .iter()
                .position(|candidate| candidate.as_str() == page.xray().active_roadmap)
                .expect("当前激活候选在 Select 选项序中");
            let target = roadmaps
                .iter()
                .position(|candidate| candidate.as_str() == slug)
                .unwrap_or_else(|| panic!("Select 候选缺 {slug}"));
            let len = roadmaps.len();
            let delta = (target + len - current) % len;
            for _ in 0..delta {
                window.dispatch_keystroke(Keystroke::parse("down").expect("合法 keystroke"), cx);
            }
        }),
    });
    steps.push(Step::Keystrokes { text: "enter" });
    steps.push(settle_when(picked_describe, picked));
    steps
}

fn settle_canvas_loaded() -> Step {
    settle_when("透视页装配收敛（列头与首张 Spec 卡在场）", |_, window, _| {
        window.try_find(named("xr-col-head-2")).is_some()
            && window.try_find(named("xr-node-2000000")).is_some()
    })
}

fn settle_spec_cards(count: usize, describe: &'static str) -> Step {
    settle_when(describe, move |_, window, _| {
        spec_card_count(window) == count
    })
}

/// 页头四件套 + 四列列头在场且计数值与夹具同源（1 / 2 / 25 / 3）。
fn expect_header_and_columns() -> Expect {
    Box::new(|_, window, _| {
        // Segmented（TabBar）自身 id 只注册为路径前缀，不可 try_find；
        // 其在场性由后续 segment 点击锚验证（与概览页进行中卡同口径）。
        for id in [
            "xr-filter-row",
            "xr-roadmap-select",
            "xr-counts",
            "xr-col-head-0",
            "xr-col-head-1",
            "xr-col-head-2",
            "xr-col-head-3",
            "xr-col-count-0",
            "xr-col-count-1",
            "xr-col-count-2",
            "xr-col-count-3",
        ] {
            let bounds = window.find(named(id)).bounds();
            assert!(
                bounds.size.width > px(0.) && bounds.size.height > px(0.),
                "透视页头与列头 {id} 应在场且有尺寸，实测 {bounds:?}"
            );
        }
        let count = spec_card_count(window);
        assert_eq!(
            count,
            20,
            "首帧 Spec 列渲染节点数应恰为列窗口上限 20"
        );
    })
}

fn expect_expanded_window() -> Expect {
    Box::new(|_, window, _| {
        let count = spec_card_count(window);
        assert!(
            count > 20 && count <= 40,
            "「展开更多」一批放量后渲染节点数应在 (20, 40] 内，实际 {count}"
        );
        assert_eq!(
            count, 25,
            "夹具 Spec 总量 25，一批放量后应渲染全量"
        );
    })
}

fn expect_caret_folded(folded: bool) -> Expect {
    Box::new(move |_, window, _| {
        let row = window.try_find(named("xr-ac-0-1"));
        assert_eq!(
            row.is_some(),
            !folded,
            "Roadmap 卡 caret 折叠态与产品 AC 行在场性应一致（folded={folded}）"
        );
        let caret = window.find(named("xr-caret-0")).bounds();
        assert!(caret.size.width > px(0.), "caret 应在场");
    })
}

pub(super) fn navigate_overview() -> Step {
    Step::Act {
        describe: "壳导航到概览页（左树入口所在页）",
        action: Box::new(|studio, _, cx| {
            studio.update(cx, |studio, cx| {
                studio.navigate(NavTarget::Overview, None);
                cx.notify();
            });
        }),
    }
}

fn xray_grid_scenario() -> Scenario {
    let mut steps: Vec<Step> = vec![
        Step::Act {
            describe: "生产写径构造透视夹具（幂等；全量批内 node_dialog 已先建，直建会双行走查读面按 slug 判歧义）",
            action: Box::new(|_, _, _| ensure_fixture()),
        },
        navigate_overview(),
        reload_overview_tree(),
    ];
    steps.extend(vec![
            settle_when("左树 Roadmap 行收敛（夹具数据已读入左树）", |_, window, _| {
                window.try_find(named("tree-rm-xr-rm")).is_some()
            }),
            click("左树 Roadmap 行（真实入口，不 goto_page）", anchor("tree-rm-xr-rm")),
            Step::Settle {
                describe: "切页到 Roadmap 透视",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::RoadmapXray),
            },
            settle_canvas_loaded(),
            Step::ExpectWidth {
                element: "tree-rail",
                min: px(220.),
                max: px(228.),
            },
            Step::ExpectState(expect_header_and_columns()),
            Step::Snapshot("xray-grid"),
            click("Spec 列「展开更多」（列头常驻，WireCanvas 同款先例）", anchor("xr-more-2")),
            settle_spec_cards(25, "展开更多后 Spec 列放量收敛（全量 25）"),
            Step::ExpectState(expect_expanded_window()),
            Step::Snapshot("xray-grid-expanded"),
            click("Roadmap 卡 caret（折叠产品 AC 区）", anchor("xr-caret-0")),
            Step::ExpectState(expect_caret_folded(true)),
            Step::Snapshot("xray-grid-collapsed"),
            click("Roadmap 卡 caret（重新展开产品 AC 区）", anchor("xr-caret-0")),
            settle_when("产品 AC 行重新入场", |_, window, _| {
                window.try_find(named("xr-ac-0-1")).is_some()
            }),
            Step::ExpectState(expect_caret_folded(false)),
    ]);
    steps.extend(select_roadmap_steps(
        RM_B_SLUG,
        "键盘选中切换到次路线图",
        |studio, _, cx| {
            let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
            view.downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
                .expect("透视页视图类型不符")
                .read(cx)
                .xray()
                .active_roadmap
                == RM_B_SLUG
        },
    ));
    steps.extend(vec![
            settle_when("切换后 Spec 列收敛为空态", |_, window, _| {
                window.try_find(named("xr-empty-2")).is_some()
            }),
            Step::Snapshot("xray-grid-second-roadmap"),
    ]);
    steps.extend(select_roadmap_steps(
        RM_SLUG,
        "键盘选中切回主路线图",
        |studio, _, cx| {
            let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
            view.downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
                .expect("透视页视图类型不符")
                .read(cx)
                .xray()
                .active_roadmap
                == RM_SLUG
        },
    ));
    steps.extend(vec![
            settle_when("切回后 Spec 列重新装配（列窗口复位到 20）", |_, window, _| {
                spec_card_count(window) == 20
            }),
    ]);
    Scenario {
        ignored: false,
        name: "xray-grid",
        size: XRAY_SIZE,
        steps,
    }
}

// ===================== 连线与悬浮走查（spec 2.2 AC，ui-usage §1） =====================

/// 连线取色（theme.rs wire 色值同源）：下游蓝 / 上游完成绿 / 上游未达标琥珀 / 默认灰。
const WIRE_DOWN_BLUE: Rgb = (0x93, 0xc5, 0xfd);
const WIRE_UP_PASS: Rgb = (0x4a, 0xde, 0x80);
const WIRE_UP_WAIT: Rgb = (0xfb, 0xbf, 0x24);
const WIRE_IDLE: Rgb = (0xcb, 0xd5, 0xe1);

/// 夹具幂等：路线图已存在即跳过整批装配（多个场景共享同一次运行的临时库）。
pub(super) fn ensure_fixture() {
    let home = catalog::forge_home();
    // tree-rail-read-failure 清场把 project '' 的夹具行改写成归档键：同 slug 残留
    // 既让本场景树读不到 xr-rm，也会让按 slug 全局取行的透视读面判歧义。先回收。
    crate::project_seed::reclaim_xr_spec_tree(&home);
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let guard = conn.lock().expect("夹具连接锁中毒");
    let exists = guard
        .query_row(
            "SELECT COUNT(*) FROM spec_roadmaps WHERE slug = ?1 AND project_key = ''",
            [RM_SLUG],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or(0);
    drop(guard);
    if exists == 0 {
        build_fixture();
    }
}

/// 指针停靠到窗口角：上一场景遗留的悬浮位置会让本场景一进页就带种子。
pub(super) fn park_pointer() -> Step {
    Step::Act {
        describe: "指针停靠窗口角（清遗留悬浮）",
        action: Box::new(|_, window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: point(px(2.), px(2.)),
                    modifiers: gpui_kit::Modifiers::default(),
                    pressed_button: None,
                }
                .to_platform_input(),
                cx,
            );
        }),
    }
}

/// 壳层左树重读：概览随壳启动挂载，项目选中的装载与夹具种子存在竞态
///（全量批下读先落，xr-rm 不入场，树收敛等待必超时）；种子后显式重读一次。
pub(super) fn reload_overview_tree() -> Step {
    Step::Act {
        describe: "壳层左树重读（种子后重读，避开挂载期读竞态）",
        action: Box::new(|studio, _, cx| {
            studio.update(cx, forge_ui::Studio::reload_tree);
        }),
    }
}

pub(super) fn open_xray(describe: &'static str) -> Vec<Step> {
    vec![
        Step::Act {
            describe,
            action: Box::new(|_, _, _| ensure_fixture()),
        },
        park_pointer(),
        navigate_overview(),
        reload_overview_tree(),
        settle_when("左树 Roadmap 行收敛（夹具数据已读入左树）", |_, window, _| {
            window.try_find(named("tree-rm-xr-rm")).is_some()
        }),
        click("左树 Roadmap 行（真实入口，不 goto_page）", anchor("tree-rm-xr-rm")),
        Step::Settle {
            describe: "切页到 Roadmap 透视",
            until: Box::new(|studio, _, _| studio.current_page() == PageId::RoadmapXray),
        },
        settle_canvas_loaded(),
    ]
}

fn hovered_anchor(studio: &forge_ui::Studio, cx: &gpui_kit::App) -> Option<u64> {
    let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
    let page = view
        .downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
        .expect("透视页视图类型不符");
    page.read(cx).xray().hover_anchor
}

fn settle_hovered(expected: u64, describe: &'static str) -> Step {
    settle_when(describe, move |studio, _, cx| {
        hovered_anchor(studio, cx) == Some(expected)
    })
}

fn frame_checksum(window: &Window) -> u64 {
    let image = window.render_to_image().expect("取证渲染失败");
    let mut checksum = 0u64;
    let mut y = 0u32;
    while y < image.height() {
        let mut x = 0u32;
        while x < image.width() {
            checksum = checksum
                .wrapping_mul(31)
                .wrapping_add(u64::from(u32::from_ne_bytes(image.get_pixel(x, y).0)));
            x += 7;
        }
        y += 7;
    }
    checksum
}

// managed tooltip 500ms 显示延迟且不注册可查询元素：悬停后 ≥700ms 且整帧变化才采样。

thread_local! {
    static TOOLTIP_HOVER_AT: std::cell::Cell<Option<std::time::Instant>> =
        const { std::cell::Cell::new(None) };
    static TOOLTIP_FRAME_BASELINE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn tooltip_window_reached(window: &Window) -> bool {
    let Some(hover_at) = TOOLTIP_HOVER_AT.with(std::cell::Cell::get) else {
        return false;
    };
    hover_at.elapsed() >= std::time::Duration::from_millis(700)
        && TOOLTIP_FRAME_BASELINE.with(std::cell::Cell::get) != frame_checksum(window)
}

fn mark_tooltip_baseline() -> Step {
    Step::ExpectState(Box::new(|_, window, _| {
        TOOLTIP_FRAME_BASELINE.with(|cell| cell.set(frame_checksum(window)));
    }))
}

fn mark_tooltip_hover_at() -> Step {
    Step::ExpectState(Box::new(|_, _, _| {
        TOOLTIP_HOVER_AT.with(|cell| cell.set(Some(std::time::Instant::now())));
    }))
}

fn settle_tooltip_drawn() -> Step {
    sample_when(
        "tooltip 已绘制（悬停后过显示延迟且整帧变化）",
        |window, _| tooltip_window_reached(window),
    )
}

/// 入边左邻邻域取色：越箭头留白取描边，三档 x 相位 × 上下各一像素命中。
fn wire_left_pixel(
    window: &mut Window,
    cx: &mut gpui_kit::App,
    element: impl Into<gpui_kit::SharedString>,
    expected: Rgb,
) {
    let bounds = window.find(ElementId::Name(element.into())).bounds();
    let y = bounds.center().y;
    let candidates: Vec<_> = [3.0f32, 4.0, 5.0]
        .iter()
        .flat_map(|extra| {
            let x = bounds.left() - px(forge_ui::common::wire::ARROW_LENGTH) - px(*extra);
            [point(x, y), point(x, y - px(1.)), point(x, y + px(1.))]
        })
        .collect();
    expect_pixel_any(window, cx, &candidates, expected);
}

/// 取色探针：入边终点的左邻（连线以水平切线进入目标锚）。
fn probe_left_of(element: &'static str, describe: &'static str, expected: Rgb) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            wire_left_pixel(window, cx, element, expected);
        }),
    }
}

/// 取色探针：出边起点的右邻（越过卡片内边距，连线仍近水平），邻域命中同上。
fn probe_right_of(element: &'static str, describe: &'static str, expected: Rgb) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            let bounds = window.find(named(element)).bounds();
            let x = bounds.right() + px(12.);
            let y = bounds.center().y;
            expect_pixel_any(
                window,
                cx,
                &[point(x, y), point(x, y - px(1.)), point(x, y + px(1.))],
                expected,
            );
        }),
    }
}

/// 悬浮产品 AC 行：下游闭包（模块 AC 行 → Spec 卡）呈蓝。
fn xray_hover_product_ac_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        mark_tooltip_baseline(),
        Step::Hover {
            control: "产品 AC 行 1",
            at: anchor("xr-ac-0-1"),
        },
        mark_tooltip_hover_at(),
        settle_hovered(1, "悬浮种子写入产品 AC 行锚（node 1）"),
        probe_left_of(
            "xr-node-2000000",
            "下游连线取色：产品 AC 行 → 模块 AC 行 → Spec 卡呈蓝",
            WIRE_DOWN_BLUE,
        ),
        settle_tooltip_drawn(),
        Step::Snapshot("xray-hover-product-ac"),
    ]);
    Scenario {
        ignored: false,
        name: "xray-hover-product-ac",
        size: XRAY_SIZE,
        steps,
    }
}

/// 悬浮模块 AC 行：上游（产品 AC 行，未达标）呈琥珀、下游（Spec 卡）呈蓝。
fn xray_hover_module_ac_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        mark_tooltip_baseline(),
        Step::Hover {
            control: "模块 AC 行 1",
            at: anchor("xr-ac-1000000-1"),
        },
        mark_tooltip_hover_at(),
        settle_hovered(1_000_001, "悬浮种子写入模块 AC 行锚（node 1000001）"),
        probe_right_of(
            "xr-ac-0-1",
            "上游连线取色：产品 AC 行 → 模块 AC 行按来源未达标染琥珀",
            WIRE_UP_WAIT,
        ),
        probe_left_of(
            "xr-node-2000000",
            "下游连线取色：模块 AC 行 → Spec 卡呈蓝",
            WIRE_DOWN_BLUE,
        ),
        settle_tooltip_drawn(),
        Step::Snapshot("xray-hover-module-ac"),
    ]);
    Scenario {
        ignored: false,
        name: "xray-hover-module-ac",
        size: XRAY_SIZE,
        steps,
    }
}

/// 悬浮任务卡：上游闭包（已结算达标的 Spec AC 行）呈绿。
fn xray_hover_task_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        Step::Hover {
            control: "任务卡 0",
            at: anchor("xr-node-3000000"),
        },
        settle_hovered(3_000_000, "悬浮种子写入任务卡锚（node 3000000）"),
        probe_left_of(
            "xr-node-3000000",
            "上游连线取色：Spec AC 行 → 任务卡按来源达标染绿",
            WIRE_UP_PASS,
        ),
        Step::Snapshot("xray-hover-task"),
    ]);
    Scenario {
        ignored: false,
        name: "xray-hover-task",
        size: XRAY_SIZE,
        steps,
    }
}

/// 降级路径（里程碑无模块 AC）：产品 AC 行 → 里程碑卡 → 其下属 Spec 卡两段
/// 降级边在默认灰下在场。
fn xray_degraded_scenario() -> Scenario {
    const DEGRADED_SPEC_SLUG: &str = "xr-spec-24";

    fn degraded_spec_node(studio: &forge_ui::Studio, cx: &gpui_kit::App) -> u64 {
        let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
        let page = view
            .downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
            .expect("透视页视图类型不符");
        let graph = page
            .read(cx)
            .xray()
            .graph
            .as_ref()
            .expect("透视读面图已装配");
        let spec_index = graph
            .data
            .specs
            .iter()
            .position(|spec| spec.slug == DEGRADED_SPEC_SLUG)
            .expect("降级 Spec 在读模型返回体中");
        spec_card(spec_index)
    }

    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        Step::ExpectState(Box::new(|_, window, _| {
            let bounds = window.find(named("xr-node-1001000")).bounds();
            assert!(
                bounds.size.width > px(0.),
                "降级里程碑卡（乙）应在 Milestone 列在场"
            );
        })),
        probe_left_of(
            "xr-node-1001000",
            "降级连线取色：产品 AC 行 → 里程碑卡（乙）入边默认灰在场",
            WIRE_IDLE,
        ),
        Step::ExpectState(Box::new(|studio, _, cx| {
            let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
            let page = view
                .downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
                .expect("透视页视图类型不符");
            let graph = page
                .read(cx)
                .xray()
                .graph
                .as_ref()
                .expect("透视读面图已装配");
            let to = degraded_spec_node(studio, cx);
            assert!(
                graph
                    .edges
                    .iter()
                    .any(|edge| edge.from == milestone_card(1) && edge.to == to),
                "降级里程碑卡（乙）应有降级边到其下属 Spec 卡（{DEGRADED_SPEC_SLUG}）"
            );
        })),
        Step::Act {
            describe: "降级连线取色：里程碑卡（乙）→ Spec 卡入边默认灰在场",
            action: Box::new(|studio, window, cx| {
                let node = degraded_spec_node(studio.read(cx), cx);
                wire_left_pixel(window, cx, format!("xr-node-{node}"), WIRE_IDLE);
            }),
        },
        Step::Snapshot("xray-degraded"),
    ]);
    Scenario {
        ignored: false,
        name: "xray-degraded",
        size: XRAY_SIZE,
        steps,
    }
}

/// 修订记录卡行数（行 id `history-row-{ix}`）。
fn history_row_count(window: &Window) -> usize {
    window
        .elements()
        .into_iter()
        .filter(|element| {
            element
                .path()
                .last()
                .is_some_and(|id| id.to_string().starts_with("history-row-"))
        })
        .count()
}

/// 修订记录卡位于页头之下且行数与读面 history 条数一致。
fn expect_history_card(
    head_id: &'static str,
    rows_of: impl Fn(&forge_ui::Studio, &gpui_kit::App) -> usize + 'static,
) -> Expect {
    Box::new(move |studio, window, cx| {
        let rows = rows_of(studio, cx);
        assert!(rows > 0, "夹具应带流转史（spec00 四次流转）");
        let head = window.find(named(head_id)).bounds();
        let card = window.find(named("card-修订记录")).bounds();
        assert!(
            card.origin.y > head.origin.y,
            "修订记录卡应在页头之下（页面最下），实测卡 {card:?} 页头 {head:?}"
        );
        assert_eq!(
            history_row_count(window),
            rows,
            "修订记录卡行数应与读面 history 条数一致"
        );
    })
}

/// 修订记录卡走查（区块清单「修订记录」行）：透视页与里程碑页各一张 Snapshot，
/// 夹具 fx_history = xray 夹具既有的流转史（spec00 四次流转）。
fn xray_history_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        Step::ExpectState(expect_history_card("xr-counts", |studio, cx| {
            let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
            view.downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
                .expect("透视页视图类型不符")
                .read(cx)
                .xray()
                .graph
                .as_ref()
                .map_or(0, |graph| graph.data.history.len())
        })),
        Step::Snapshot("xray-history"),
        click("Roadmap 卡 caret（展开里程碑子树）", anchor("tree-caret-rm-xr-rm")),
        settle_when("左树里程碑行入场", |_, window, _| {
            window.try_find(named("tree-ms-xr-rm-1")).is_some()
        }),
        click(
            "左树里程碑行（真实入口进入里程碑视图）",
            anchor("tree-ms-xr-rm-1"),
        ),
        Step::Settle {
            describe: "切页到里程碑视图（同一 PageId，视图按 seed 分流）",
            until: Box::new(|studio, _, cx| {
                let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
                view.downcast::<forge_ui::pages::project::milestone::MilestonePage>()
                    .is_ok_and(|page| page.read(cx).milestone().data.is_some())
            }),
        },
        Step::ExpectState(expect_history_card("ms-title", |studio, cx| {
            let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
            view.downcast::<forge_ui::pages::project::milestone::MilestonePage>()
                .expect("里程碑页视图类型不符")
                .read(cx)
                .milestone()
                .data
                .as_ref()
                .map_or(0, |bundle| bundle.history.len())
        })),
        Step::Snapshot("milestone-history"),
    ]);
    Scenario {
        ignored: false,
        name: "xray-history",
        size: XRAY_SIZE,
        steps,
    }
}

// ===================== 节点摘要弹窗（spec 3.x，ui-usage §3） =====================

/// 前一弹窗关闭动画期间同名 id 会双实例并存：find_all 取最后一个可见匹配
/// （node_dialog 同口径）。
fn find_last(window: &Window, name: &str) -> Option<gpui_kit::Bounds<Pixels>> {
    window
        .elements()
        .into_iter()
        .filter(|element| {
            element
                .path()
                .last()
                .is_some_and(|id| id.to_string() == name)
        })
        .filter(gpui_kit::test::ElementSnapshot::visible)
        .map(|element| element.bounds())
        .next_back()
}

fn count_by_prefix(window: &Window, prefix: &str) -> usize {
    window
        .elements()
        .into_iter()
        .filter(|element| {
            element
                .path()
                .last()
                .is_some_and(|id| id.to_string().starts_with(prefix))
        })
        .filter(gpui_kit::test::ElementSnapshot::visible)
        .count()
}

pub(super) fn settle_dialog(describe: &'static str) -> Step {
    settle_when(describe, |_, window, _| {
        find_last(window, "detail-body").is_some()
    })
}

pub(super) fn settle_dialog_closed(describe: &'static str) -> Step {
    settle_when(describe, |_, window, _| {
        find_last(window, "detail-body").is_none()
    })
}

pub(super) fn click_card_head(describe: &'static str, id: &'static str) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            let bounds = window.find(named(id)).bounds();
            crate::harness::click(
                window,
                &Anchor::At(point(bounds.left() + px(40.), bounds.top() + px(12.))),
                cx,
            );
        }),
    }
}

fn click_first_by_prefix(describe: &'static str, prefix: &'static str) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            let name = window
                .elements()
                .into_iter()
                .filter(|element| {
                    element
                        .path()
                        .last()
                        .is_some_and(|id| id.to_string().starts_with(prefix))
                })
                .filter(gpui_kit::test::ElementSnapshot::visible)
                .filter_map(|element| element.path().last().map(ToString::to_string))
                .next_back()
                .expect("目标元素应在场");
            crate::harness::click(
                window,
                &Anchor::By(ElementId::Name(name.into())),
                cx,
            );
        }),
    }
}

/// stacked 摘要弹窗宽取产品 stacked 档（以弹窗 surface 实测）。
fn expect_stacked_width() -> Step {
    expect_surface_width("stacked 摘要弹窗", DIALOG_WIDTH_STACKED)
}

fn expect_keys(count: usize) -> Expect {
    Box::new(move |_, window, _| {
        for ix in 0..count {
            let key = find_last(window, &format!("detail-key-{ix}"))
                .expect("元信息键列应在场");
            assert!(
                key.size.width > px(0.) && key.size.height > px(0.),
                "元信息键 {ix} 应在场且有尺寸，实测 {key:?}"
            );
        }
    })
}

fn expect_nav_milestone() -> Expect {
    Box::new(|studio, _, _| {
        let top = studio.nav_stack().last().expect("导航栈应非空");
        assert!(
            matches!(top, NavTarget::Milestone { roadmap, .. } if roadmap == RM_SLUG),
            "「进入里程碑」应发 NavTarget::Milestone{{roadmap: {RM_SLUG}}}，栈顶 {top:?}"
        );
    })
}

fn expect_nav_spec(slug: &'static str, view: SpecView, describe: &'static str) -> Expect {
    Box::new(move |studio, _, _| {
        let top = studio.nav_stack().last().expect("导航栈应非空");
        assert_eq!(
            top,
            &NavTarget::SpecDetail {
                slug: slug.to_owned(),
                view,
            },
            "{describe}，栈顶 {top:?}"
        );
    })
}

fn settle_page(page: PageId, describe: &'static str) -> Step {
    Step::Settle {
        describe,
        until: Box::new(move |studio, _, _| studio.current_page() == page),
    }
}

fn navigate_back_to_xray() -> Step {
    Step::Act {
        describe: "导航回透视页（复用壳导航入口）",
        action: Box::new(|studio, _, cx| {
            studio.update(cx, |studio, cx| {
                studio.navigate(
                    NavTarget::Roadmap {
                        slug: RM_SLUG.to_owned(),
                    },
                    None,
                );
                cx.notify();
            });
        }),
    }
}

/// 产品 AC 摘要（§3）：所属路线图 / 承接里程碑，无「进入…」动作。
fn xray_dialog_product_ac_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        click("产品 AC 行 1（→ 摘要弹窗）", anchor("xr-ac-0-1")),
        settle_dialog("产品 AC 摘要弹窗入场"),
        expect_stacked_width(),
        Step::ExpectState(expect_keys(2)),
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                window.try_find(ElementId::from("detail-action-spec")).is_none()
                    && window.try_find(ElementId::from("detail-action-milestone")).is_none(),
                "产品 AC 摘要无「进入…」动作，footer 应为空"
            );
        })),
        Step::Snapshot("xray-dialog-product-ac"),
    ]);
    Scenario {
        ignored: false,
        name: "xray-dialog-product-ac",
        size: XRAY_SIZE,
        steps,
    }
}

/// 模块 AC 摘要（§3）：所属里程碑 / 承接产品 AC / 挂接 Spec，无动作。
fn xray_dialog_module_ac_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        click(
            "模块 AC 行 1（→ 摘要弹窗）",
            anchor("xr-ac-1000000-1"),
        ),
        settle_dialog("模块 AC 摘要弹窗入场"),
        expect_stacked_width(),
        Step::ExpectState(expect_keys(3)),
        Step::Snapshot("xray-dialog-module-ac"),
    ]);
    Scenario {
        ignored: false,
        name: "xray-dialog-module-ac",
        size: XRAY_SIZE,
        steps,
    }
}

/// 里程碑摘要（§3）：标识 / 模块 AC n/m / 承接产品 AC / 挂接 Spec pill →
/// Spec 摘要；动作「进入里程碑」发 NavTarget::Milestone。
fn xray_dialog_milestone_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        click_card_head("里程碑卡头（→ 里程碑摘要弹窗）", "xr-node-1000000"),
        settle_dialog("里程碑摘要弹窗入场"),
        expect_stacked_width(),
        Step::ExpectState(expect_keys(4)),
        Step::ExpectState(Box::new(|_, window, _| {
            // 标题行 = 里程碑名 + 状态胶囊紧随标题（ui-shape §0.1）。
            let title = find_last(window, "detail-title").expect("弹窗标题应在场");
            let status = find_last(window, "detail-status").expect("状态胶囊应在场");
            assert!(
                (status.origin.y - title.origin.y).abs() < px(4.),
                "状态胶囊应与标题同一行：title={title:?} status={status:?}"
            );
            // 正文三区块：模块 AC 列表 / 承接产品 AC / 挂接 Spec 列表。
            let text = full_text(window);
            for block in ["模块 AC", "承接产品 AC"] {
                assert!(text.contains(block), "里程碑摘要应含「{block}」区块");
            }
        })),
        Step::ExpectState(Box::new(|_, window, _| {
            let pill = find_last(window, "xr-dlg-spec-xr-spec-00")
                .expect("挂接 Spec pill 应在场（xr-spec-00 承接对齐）");
            assert!(pill.size.width > px(0.), "挂接 Spec pill 应可见");
        })),
        Step::Snapshot("xray-dialog-milestone"),
        settle_stable("弹窗入场动画收敛（挂接 Spec pill 位置稳定）", "xr-dlg-spec-xr-spec-00"),
        click(
            "挂接 Spec pill（→ Spec 摘要弹窗）",
            anchor("xr-dlg-spec-xr-spec-00"),
        ),
        settle_when("挂接 Spec pill 切到 Spec 摘要弹窗", |_, window, _| {
            find_last(window, "detail-action-spec").is_some()
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                find_last(window, "detail-action-spec").is_some(),
                "切换后的 Spec 摘要应带「进入 Spec」动作"
            );
        })),
        Step::Act {
            describe: "关闭弹窗栈（pill 打开的 Spec 摘要叠在里程碑摘要之上）",
            action: Box::new(|_, window, cx| window.close_all_dialogs(cx)),
        },
        settle_dialog_closed("弹窗全部关闭收敛"),
        click_card_head("里程碑卡头（重开里程碑摘要弹窗）", "xr-node-1000000"),
        settle_dialog("里程碑摘要弹窗再次入场"),
        settle_stable("弹窗再次入场动画收敛（「进入里程碑」位置稳定）", "detail-action-milestone"),
        click("「进入里程碑」动作", anchor("detail-action-milestone")),
        Step::Settle {
            describe: "导航切到里程碑视图（同页分流）",
            until: Box::new(|studio, _, cx| {
                let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
                view.downcast::<forge_ui::pages::project::milestone::MilestonePage>()
                    .is_ok_and(|page| page.read(cx).milestone().data.is_some())
            }),
        },
        Step::ExpectState(expect_nav_milestone()),
    ]);
    Scenario {
        ignored: false,
        name: "xray-dialog-milestone",
        size: XRAY_SIZE,
        steps,
    }
}

/// Spec 摘要（§3）：标题 / 里程碑 / 档位 / AC 达标 / 任务进度；动作「进入 Spec」
/// 发 NavTarget::SpecDetail（AC 链接视图）。
fn xray_dialog_spec_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        click_card_head("Spec 卡头（→ Spec 摘要弹窗）", "xr-node-2000000"),
        settle_dialog("Spec 摘要弹窗入场"),
        expect_stacked_width(),
        Step::ExpectState(expect_keys(5)),
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                find_last(window, "detail-action-spec").is_some(),
                "Spec 摘要应带「进入 Spec」动作"
            );
        })),
        Step::Snapshot("xray-dialog-spec"),
        click("「进入 Spec」动作", anchor("detail-action-spec")),
        settle_page(PageId::SpecDetail, "导航切到 Spec 详情"),
        Step::ExpectState(expect_nav_spec(
            "xr-spec-00",
            SpecView::AcLink,
            "「进入 Spec」应发 NavTarget::SpecDetail",
        )),
    ]);
    Scenario {
        ignored: false,
        name: "xray-dialog-spec",
        size: XRAY_SIZE,
        steps,
    }
}

/// Spec AC 摘要（§3）：所属 Spec / 覆盖任务 pill（→ 任务详情入口，只发
/// SpecDetail 证据视图）；动作「进入 Spec」。
fn xray_dialog_spec_ac_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        click_first_by_prefix("Spec AC 行（→ 摘要弹窗）", "xr-ac-2000000-"),
        settle_dialog("Spec AC 摘要弹窗入场"),
        expect_stacked_width(),
        Step::ExpectState(expect_keys(2)),
        Step::ExpectState(Box::new(|_, window, _| {
            assert_eq!(
                covering_task_pill_count(window),
                3,
                "覆盖任务 pill 应为夹具的 3 个任务"
            );
        })),
        Step::Snapshot("xray-dialog-spec-ac"),
        settle_stable("弹窗入场动画收敛（覆盖任务 pill 位置稳定）", "detail-body"),
        click_first_by_prefix("覆盖任务 pill（→ 任务详情入口）", "xr-dlg-task-"),
        settle_dialog_closed("覆盖任务 pill 关闭弹窗"),
        settle_dialog_closed("覆盖任务 pill 关闭弹窗"),
        settle_page(PageId::SpecDetail, "覆盖任务 pill 导航切到 Spec 详情"),
        Step::ExpectState(expect_nav_spec(
            "xr-spec-00",
            SpecView::Evidence,
            "覆盖任务 pill 应发 NavTarget::SpecDetail（证据视图承载任务详情）",
        )),
        navigate_back_to_xray(),
        settle_canvas_loaded(),
        click_first_by_prefix("Spec AC 行（重开摘要弹窗）", "xr-ac-2000000-"),
        settle_dialog("Spec AC 摘要弹窗再次入场"),
        settle_stable("弹窗再次入场动画收敛（「进入 Spec」位置稳定）", "detail-action-spec"),
        click("「进入 Spec」动作", anchor("detail-action-spec")),
        settle_page(PageId::SpecDetail, "导航切到 Spec 详情"),
        Step::ExpectState(expect_nav_spec(
            "xr-spec-00",
            SpecView::AcLink,
            "Spec AC 摘要「进入 Spec」应发 NavTarget::SpecDetail",
        )),
    ]);
    Scenario {
        ignored: false,
        name: "xray-dialog-spec-ac",
        size: XRAY_SIZE,
        steps,
    }
}

// ===================== 左树读失败走查 =====================

/// 注入缝读数：`project_tree` 调用次数（重试点击后应递增 = 重新拉数据）。
static PROJECT_TREE_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn injected_tree_failure() -> ReadError {
    ReadError::InvalidField {
        on: "ProjectTreeInput",
        detail: "走查注入左树读失败".to_owned(),
    }
}

/// 注入缝：仅 `project_tree` 失败，其余读面代理真实读模型——页面其余读面
/// 保持可用，左树读失败态与重试恢复可在真实入口下走查。
struct TreeFailReader {
    inner: SharedReader,
}

impl StudioReader for TreeFailReader {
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
        PROJECT_TREE_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Err(injected_tree_failure())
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

fn xray_page(
    studio: &forge_ui::Studio,
) -> Option<gpui_kit::Entity<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>> {
    studio
        .page_view(PageId::RoadmapXray)
        .and_then(|view| view.downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>().ok())
}

fn expect_tree_failure_state() -> Expect {
    Box::new(|studio, window, cx| {
        let page = xray_page(studio).expect("透视页视图缺失");
        let state = page.read(cx);
        assert_eq!(
            state.failure_code(),
            Some("ERR_STUDIO_READ_INPUT_INVALID"),
            "左树读失败应进失败态（注入码），而非吞错落空态"
        );
        let load_state = window.find(named("xr-load-state")).bounds();
        assert!(
            load_state.size.width > px(0.),
            "读失败文案「读取失败，请重试」容器应在场，实测 {load_state:?}"
        );
        let retry = window.find(named("xr-retry")).bounds();
        assert!(
            retry.size.width > px(0.) && retry.size.height > px(0.),
            "读失败态应渲染「重试」按钮（xr-retry 在场且有尺寸），实测 {retry:?}"
        );
    })
}

fn expect_still_failed_after_tree_retry() -> Expect {
    Box::new(|studio, window, cx| {
        let page = xray_page(studio).expect("透视页视图缺失");
        let state = page.read(cx);
        assert_eq!(
            state.failure_code(),
            Some("ERR_STUDIO_READ_INPUT_INVALID"),
            "读模型仍失败时重试应回到读失败态（注入码）"
        );
        assert!(
            window.try_find(named("xr-board")).is_none(),
            "读失败时画布应呈失败兜底而非已加载网格（三态互斥）"
        );
    })
}

fn expect_tree_recovered() -> Expect {
    Box::new(|studio, window, cx| {
        let page = xray_page(studio).expect("透视页视图缺失");
        let state = page.read(cx);
        assert!(
            state.failure_code().is_none(),
            "恢复后不应残留读失败态"
        );
        assert!(
            window.try_find(named("xr-retry")).is_none(),
            "已加载态不应再渲染「重试」按钮"
        );
        assert!(
            window.try_find(named("xr-load-state")).is_none(),
            "已加载态不应再渲染兜底文案容器"
        );
        let col_head = window.find(named("xr-col-head-2")).bounds();
        assert!(
            col_head.size.width > px(0.),
            "恢复后画布四列列头应重新入场，实测 {col_head:?}"
        );
    })
}

/// 左树读失败场景：正常装配 → 注入缝换入失败读模型 → 真实入口重进页 →
/// failure 态（失败文案 + 重试按钮）而非「装配中…」空态；点击重试重新拉
/// 数据仍失败回失败态；恢复读模型后经真实入口重进页装载。
fn xray_tree_read_failure_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        Step::Act {
            describe: "注入缝读数清零",
            action: Box::new(|_, _, _| {
                PROJECT_TREE_CALLS.store(0, std::sync::atomic::Ordering::Relaxed);
            }),
        },
        Step::Act {
            describe: "注入左树读失败读模型并经真实入口重进页",
            action: Box::new(|studio, _, cx| {
                let inner = Arc::clone(&cx.global::<StudioReaderHandle>().0);
                cx.set_global(StudioReaderHandle(Arc::new(TreeFailReader { inner })));
                studio.update(cx, |studio, cx| {
                    studio.navigate(
                        NavTarget::Roadmap {
                            slug: RM_SLUG.to_owned(),
                        },
                        None,
                    );
                    cx.notify();
                });
            }),
        },
        settle_when("透视页进入左树读失败态", |studio, _, cx| {
            xray_page(studio).is_some_and(|page| page.read(cx).failure_code().is_some())
        }),
        Step::ExpectState(expect_tree_failure_state()),
        Step::Snapshot("xray-tree-read-failure"),
        click("读失败态「重试」按钮", anchor("xr-retry")),
        settle_when(
            "重试触发重读并回到读失败态（project_tree 调用数递增 + 注入码回归）",
            |studio, _, cx| {
                PROJECT_TREE_CALLS.load(std::sync::atomic::Ordering::Relaxed) >= 2
                    && xray_page(studio).is_some_and(|page| {
                        page.read(cx).failure_code().is_some()
                    })
            },
        ),
        Step::ExpectState(expect_still_failed_after_tree_retry()),
        Step::Act {
            describe: "换回真实读模型",
            action: Box::new(|_, _, cx| {
                cx.set_global(StudioReaderHandle(production_reader(&catalog::forge_home())));
            }),
        },
        navigate_overview(),
        settle_when("左树 Roadmap 行收敛（真实读模型恢复）", |_, window, _| {
            window.try_find(named("tree-rm-xr-rm")).is_some()
        }),
        click("左树 Roadmap 行（真实入口，不 goto_page）", anchor("tree-rm-xr-rm")),
        Step::Settle {
            describe: "切页到 Roadmap 透视",
            until: Box::new(|studio, _, _| studio.current_page() == PageId::RoadmapXray),
        },
        settle_canvas_loaded(),
        Step::ExpectState(expect_tree_recovered()),
        Step::Snapshot("xray-tree-read-failure-recovered"),
    ]);
    Scenario {
        ignored: false,
        name: "xray-tree-read-failure",
        size: XRAY_SIZE,
        steps,
    }
}

// ===================== 卡去 uuid 与 Roadmap / Task 摘要弹窗（spec 3.x，ui-usage §3 / §5） =====================

/// 悬空 AC 引用夹具幂等键：任务标题（同一次运行临时库内已建即跳过）。
const DANGLING_TASK_TITLE: &str = "透视悬空引用任务";
const DANGLING_CRITERION: &str = "悬空判据——透视走查专用";

/// 幂等追加悬空引用任务：验收判据不在任何 Spec AC 文本中，读面 ac_ids
/// 解析失败（AlignedAcFace 两字段均 None）。
fn ensure_dangling_task() {
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let guard = conn.lock().expect("夹具连接锁中毒");
    let exists = guard
        .query_row(
            "SELECT COUNT(*) FROM task_tasks WHERE title = ?1",
            [DANGLING_TASK_TITLE],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or(0);
    if exists == 0 {
        add_task(
            &guard,
            &WallClock,
            &AddTaskInput {
                project_key: PROJECT_KEY,
                slug: TASK_SPEC_SLUG,
                title: DANGLING_TASK_TITLE,
                brief: None,
                acceptance_criteria_json: Some(&format!(r#"["{DANGLING_CRITERION}"]"#)),
                priority: None,
                tiers_json: None,
                scope_json: None,
                context_json: None,
                depends_on: &[],
                source_task: None,
                block_source: false,
            },
        )
        .expect("建悬空引用夹具任务");
    }
}

/// 页面快照全文本：可见文本快照 + 全部可见元素 label（page_text 在画布页稀疏，
/// 以元素 label 补全——tree_rail 同款口径），供 assert_no_uuid 使用。
pub(super) fn full_text(window: &Window) -> String {
    let mut text = page_text(window);
    for element in window.elements() {
        if !gpui_kit::test::ElementSnapshot::visible(&element) {
            continue;
        }
        if let Some(label) = element.label() {
            text.push('\n');
            text.push_str(label);
        }
    }
    text
}

fn expect_no_uuid() -> Step {
    Step::ExpectState(Box::new(|_, window, _| {
        assert_no_uuid(&full_text(window));
    }))
}

/// 行内观察文本（`.test_text` 注册，路径含行 id）：该行是否展示含 `expect` 的文本。
fn row_has_text(window: &Window, row_id: &str, expect: &str) -> bool {
    gpui_kit::base::test_support::texts(window)
        .into_iter()
        .filter(gpui_kit::base::test_support::TextSnapshot::visible)
        .filter(|text| text.path().iter().any(|id| id.to_string().contains(row_id)))
        .any(|text| text.text().contains(expect))
}

/// 卡行标识序号 + AC 文本：Roadmap / Milestone /
/// Spec / Task 四类卡行标识为序号、行文本为 AC 文本；页面快照过 assert_no_uuid。
fn expect_no_raw_status_pills() -> Step {
    Step::ExpectState(Box::new(|_, window, _| {
        for token in [
            "tag-completed",
            "tag-in-progress",
            "tag-blocked",
            "tag-unmet",
            "tag-in_progress",
            "tag-waiting_acceptance",
        ] {
            assert!(
                window.try_find(named(token)).is_none(),
                "卡头不应出现英文内核值状态胶囊 {token}"
            );
        }
        for word in ["tag-待验收", "tag-已完成"] {
            let visible = window
                .find_all(named(word))
                .into_iter()
                .any(|pill| gpui_kit::test::ElementSnapshot::visible(&pill));
            assert!(
                visible,
                "卡头状态胶囊应为词表中文，{word} 至少一枚可见"
            );
        }
    }))
}

fn xray_cards_ordinal_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        Step::ExpectState(Box::new(|_, window, _| {
            let row_labels = [
                ("xr-ac-0-1", MODULE_CRITERION),
                ("xr-ac-0-2", "透视产品判据二"),
                ("xr-ac-1000000-1", MODULE_CRITERION),
                ("xr-ac-2000000-1", MODULE_CRITERION),
                ("xr-ac-3000000-1", MODULE_CRITERION),
            ];
            for (id, expect) in row_labels {
                let bounds = window.find(named(id)).bounds();
                assert!(
                    bounds.size.width > px(0.) && bounds.size.height > px(0.),
                    "序号标识 AC 行 {id} 应在场且有尺寸，实测 {bounds:?}"
                );
                let shown = row_has_text(window, id, expect);
                assert!(
                    shown,
                    "AC 行 {id} 文本应含「{expect}」（行标识为序号，不落 uuid）"
                );
            }
        })),
        expect_no_raw_status_pills(),
        Step::Snapshot("xray-cards-ordinal"),
        expect_no_uuid(),
    ]);
    Scenario {
        ignored: false,
        name: "xray-cards-ordinal",
        size: XRAY_SIZE,
        steps,
    }
}

/// Task 卡悬空 AC 引用：悬空判据不渲染（无 uuid 兜底），
/// 任务卡本体在场；快照过 assert_no_uuid。
fn xray_task_dangling_scenario() -> Scenario {
    // 悬空引用任务在进页前构造：透视读面只在装配时读一次，进页后补数据不刷新。
    let mut steps = vec![Step::Act {
        describe: "幂等追加悬空 AC 引用任务（进页前落库）",
        action: Box::new(|_, _, _| ensure_dangling_task()),
    }];
    steps.extend(open_xray("生产写径构造透视夹具（幂等）"));
    steps.extend(vec![
        settle_when("悬空引用任务卡入场（Task 列第 4 张卡）", |_, window, _| {
            window.try_find(named("xr-node-3000003")).is_some()
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            let text = full_text(window);
            assert!(
                !text.contains(DANGLING_CRITERION),
                "悬空 AC 引用整行不应渲染（快照不得出现悬空判据文本）"
            );
            let bounds = window.find(named("xr-node-3000003")).bounds();
            assert!(
                bounds.size.width > px(0.),
                "悬空引用任务卡本体应在 Task 列在场，实测 {bounds:?}"
            );
        })),
        Step::Snapshot("xray-task-dangling"),
        expect_no_uuid(),
    ]);
    Scenario {
        ignored: false,
        name: "xray-task-dangling",
        size: XRAY_SIZE,
        steps,
    }
}

/// 摘要弹窗元信息值行在场（值文本非观察缝，在场性 + 键行承载字段简要断言）。
fn expect_values(count: usize) -> Expect {
    Box::new(move |_, window, _| {
        for ix in 0..count {
            let value = find_last(window, &format!("detail-value-{ix}"))
                .expect("元信息值列应在场");
            assert!(
                value.size.width > px(0.) && value.size.height > px(0.),
                "元信息值 {ix} 应在场且有尺寸，实测 {value:?}"
            );
        }
    })
}

/// Roadmap 卡摘要弹窗与 Task 卡共用任务详情浮层：Roadmap 点卡弹摘要 dialog
/// 无诱饵主按钮；Task 点卡打开 common::widgets::task_detail 浮层
///（同一对象同一张浮层）；弹窗快照过 assert_no_uuid。
fn xray_dialog_card_summary_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        click_card_head("Roadmap 卡头（→ Roadmap 摘要弹窗）", "xr-node-0"),
        settle_dialog("Roadmap 摘要弹窗入场"),
        Step::ExpectState(expect_keys(3)),
        Step::ExpectState(expect_values(3)),
        Step::ExpectState(Box::new(|studio, window, cx| {
            // 标题行 = roadmap 中文名 + 状态胶囊紧随标题（ui-shape §0.1）。
            let title = find_last(window, "detail-title").expect("弹窗标题应在场");
            let status = find_last(window, "detail-status").expect("状态胶囊应在场");
            assert!(
                (status.origin.y - title.origin.y).abs() < px(4.),
                "状态胶囊应与标题同一行：title={title:?} status={status:?}"
            );
            let roadmap_title = crate::scenarios::support::page_of(studio, PageId::RoadmapXray)
                .downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
                .expect("透视页视图类型不符")
                .read(cx)
                .xray()
                .graph
                .as_ref()
                .expect("透视读面已装配")
                .data
                .roadmap
                .title
                .clone();
            let text = full_text(window);
            assert!(
                text.contains(roadmap_title.as_str()),
                "弹窗标题应含 roadmap 中文名（{roadmap_title}）"
            );
            // 字段集合 ≥ 路线图卡片：进度行 + 产品 AC、里程碑序列区块在场。
            assert!(
                find_last(window, "detail-key-2").is_some()
                    && row_has_text(window, "detail-value-2", "产品 AC"),
                "Roadmap 摘要应带进度行（met/total 产品 AC）"
            );
            for block in ["产品 AC", "里程碑序列"] {
                assert!(
                    text.contains(block),
                    "Roadmap 摘要应含「{block}」区块（字段不比卡片少）"
                );
            }
        })),
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                window.try_find(ElementId::from("detail-action-roadmap")).is_none(),
                "Roadmap 摘要弹窗已砍掉诱饵按钮 detail-action-roadmap，不应在场"
            );
        })),
        Step::Snapshot("xray-dialog-roadmap"),
        expect_no_uuid(),
        Step::Act {
            describe: "关闭 Roadmap 摘要弹窗",
            action: Box::new(|_, window, cx| window.close_all_dialogs(cx)),
        },
        settle_dialog_closed("Roadmap 摘要弹窗关闭收敛"),
        click_card_head("Task 卡头（→ 共用任务详情浮层）", "xr-node-3000000"),
        settle_when("Task 详情浮层入场", |_, window, _| {
            find_last(window, "task-dlg-body").is_some()
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            // 路线图页点 Task 卡打开共用任务详情浮层，
            // 不再落本页自拼 detail 摘要弹窗。
            assert!(
                window.try_find(ElementId::from("task-dlg-body")).is_some(),
                "Task 卡应打开共用任务详情浮层（task-dlg-body 在场）"
            );
            assert!(
                window.try_find(ElementId::from("detail-body")).is_none(),
                "透视页 Task 卡不应再落自拼 detail 摘要弹窗"
            );
        })),
        Step::Snapshot("xray-dialog-task"),
        expect_no_uuid(),
        settle_stable("浮层入场动画收敛", "task-dlg-body"),
    ]);
    Scenario {
        ignored: false,
        name: "xray-dialog-card-summary",
        size: XRAY_SIZE,
        steps,
    }
}

// ===================== 页顶 roadmap Select（ui-usage §7） =====================

/// 列头计数文本观察（xr-col-count-{code} 行内文本，row_has_text 同口径）。
fn col_count_is(window: &Window, code: usize, text: &str) -> bool {
    row_has_text(window, &format!("xr-col-count-{code}"), text)
}

/// 平铺 chip 行退役断言：元素树任何路径不得再出现 xr-roadmap-seg。
fn expect_no_segmented_chips() -> Expect {
    Box::new(|_, window, _| {
        assert!(
            !window
                .elements()
                .into_iter()
                .any(|element| element
                    .path()
                    .iter()
                    .any(|id| id.to_string().contains("xr-roadmap-seg"))),
            "页顶不应再渲染平铺 chip 行（xr-roadmap-seg 已退役）"
        );
    })
}

fn active_roadmap_of(studio: &forge_ui::Studio, cx: &gpui_kit::App) -> String {
    let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
    view.downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
        .expect("透视页视图类型不符")
        .read(cx)
        .xray()
        .active_roadmap
        .clone()
}

/// 页顶 roadmap Select：默认选中第一个并装配读面；Select 切换后
/// 四列列头计数变化（1/2/25/3 → 1/1/0/0）；页顶快照不含平铺 chip 行 id。
fn xray_roadmap_select_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        Step::ExpectState(Box::new(|studio, _, cx| {
            assert_eq!(
                active_roadmap_of(studio, cx),
                RM_SLUG,
                "Select 默认应选中第一个 roadmap"
            );
            let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
            let loaded = view
                .downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
                .expect("透视页视图类型不符")
                .read(cx)
                .xray()
                .graph
                .as_ref()
                .is_some_and(|graph| !graph.data.specs.is_empty());
            assert!(loaded, "默认选中项的读面图应已装配");
        })),
        Step::ExpectState(Box::new(|_, window, _| {
            for (code, text) in [(0usize, "1"), (1, "2"), (2, "25"), (3, "3")] {
                assert!(
                    col_count_is(window, code, text),
                    "默认列头计数 {code} 应为 {text}"
                );
            }
        })),
        Step::Snapshot("xray-roadmap-select-default"),
    ]);
    steps.extend(select_roadmap_steps(
        RM_B_SLUG,
        "键盘选中切换到次路线图",
        |studio, _, cx| active_roadmap_of(studio, cx) == RM_B_SLUG,
    ));
    steps.extend(vec![
        settle_when("切换后 Spec 列收敛为空态", |_, window, _| {
            window.try_find(named("xr-empty-2")).is_some()
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            for (code, text) in [(1usize, "1"), (2, "0"), (3, "0")] {
                assert!(
                    col_count_is(window, code, text),
                    "切换后列头计数 {code} 应为 {text}"
                );
            }
            assert!(
                !col_count_is(window, 2, "25") && spec_card_count(window) == 0,
                "切换后 Spec 列头计数应离开 25 且卡清空"
            );
        })),
        Step::ExpectState(expect_no_segmented_chips()),
        Step::Snapshot("xray-roadmap-select-switched"),
    ]);
    Scenario {
        ignored: false,
        name: "xray-roadmap-select",
        size: XRAY_SIZE,
        steps,
    }
}

// ===================== 筛选行收缩与卡内 AC 折叠 =====================

/// 覆盖任务 pill 入口数：外层可点击容器带 `xr-dlg-task-<id>`，内层 chip 复用同前缀加 `-chip`，不计。
fn covering_task_pill_count(window: &Window) -> usize {
    window
        .elements()
        .into_iter()
        .filter(|element| {
            element.path().last().is_some_and(|id| {
                let id = id.to_string();
                id.starts_with("xr-dlg-task-") && !id.ends_with("-chip")
            })
        })
        .filter(gpui_kit::test::ElementSnapshot::visible)
        .count()
}

/// 可见产品 AC 行数（行 id 前缀 `xr-ac-0-`，Roadmap 卡 code=0）。
fn product_ac_row_count(window: &Window) -> usize {
    count_by_prefix(window, "xr-ac-0-")
}

/// roadmap Select 收缩到内容宽度（4 × Select 宽 < 筛选行宽，选项
/// 为中文标题非 slug）；筛选行右侧不再重复 Roadmap 卡已有的标题与状态胶囊。
fn xray_filter_select_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        Step::ExpectState(Box::new(|_, window, _| {
            let row = window.find(named("xr-filter-row")).bounds();
            let select = window.find(named("xr-roadmap-select")).bounds();
            assert!(
                select.size.width * 4.0 < row.size.width,
                "Select 应收缩到内容宽度（4 × 宽 < 筛选行宽），select={select:?} row={row:?}"
            );
            assert!(
                window.try_find(named("xr-title")).is_none(),
                "筛选行右侧不应重复 Roadmap 卡标题（xr-title 已退役）"
            );
            assert!(
                window.try_find(named("xr-status-pill")).is_none(),
                "筛选行右侧不应重复状态胶囊（xr-status-pill 已退役）"
            );
        })),
        Step::Snapshot("xray-filter-select-closed"),
    ]);
    steps.extend(select_open(
        "xr-roadmap-select",
        "roadmap Select 弹层展开",
        |window| select_row_visible(window, 0, 0),
    ));
    steps.push(Step::ExpectState(Box::new(|_, window, _| {
        let labels: Vec<String> = window
            .elements()
            .into_iter()
            .filter(|element| {
                element
                    .path()
                    .last()
                    .is_some_and(|id| id.to_string().starts_with("list-item-"))
            })
            .filter(gpui_kit::test::ElementSnapshot::visible)
            .filter_map(|element| element.label().map(str::to_owned))
            .collect();
        assert_eq!(
            labels.len(),
            2,
            "Select 下拉应列出两条 roadmap 候选，实测 {labels:?}"
        );
        for label in &labels {
            assert!(
                !label.contains("xr-rm"),
                "Select 选项不得显示 slug，实测 {labels:?}"
            );
        }
        assert!(
            labels
                .iter()
                .any(|label| label.contains("透视走查路线图")),
            "Select 选项应显示中文标题，实测 {labels:?}"
        );
    })));
    steps.push(Step::Snapshot("xray-filter-select-open"));
    Scenario {
        ignored: false,
        name: "xray-filter-select",
        size: XRAY_SIZE,
        steps,
    }
}

/// Roadmap 卡默认可见 AC 行 = 前 5 条，「查看更多」展开后 > 5
/// 条，收起回到 5 条；开关与 Task 列折叠同一共用组件（结构守卫在 ac_cards 单测）。
fn xray_card_ac_collapse_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        Step::ExpectState(Box::new(|_, window, _| {
            assert_eq!(
                product_ac_row_count(window),
                5,
                "Roadmap 卡默认应只渲染前 5 条产品 AC 行"
            );
            assert!(
                window.try_find(named("xr-ac-more-0")).is_some(),
                "「查看更多」开关应在场（夹具 7 条 AC，余 2 条）"
            );
        })),
        Step::Snapshot("xray-card-ac-collapsed"),
        click("Roadmap 卡「查看更多」（展开余下 AC）", anchor("xr-ac-more-0")),
        settle_when("产品 AC 行全量入场（7 条）", |_, window, _| {
            product_ac_row_count(window) == 7
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                product_ac_row_count(window) > 5,
                "「查看更多」后可见 AC 行应 > 5，实测 {}",
                product_ac_row_count(window)
            );
        })),
        Step::Snapshot("xray-card-ac-expanded"),
        click("Roadmap 卡「收起」（回到前 5 条）", anchor("xr-ac-more-0")),
        settle_when("产品 AC 行收回到前 5 条", |_, window, _| {
            product_ac_row_count(window) == 5
        }),
    ]);
    Scenario {
        ignored: false,
        name: "xray-card-ac-collapse",
        size: XRAY_SIZE,
        steps,
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        xray_grid_scenario(),
        xray_roadmap_select_scenario(),
        xray_filter_select_scenario(),
        xray_card_ac_collapse_scenario(),
        xray_hover_product_ac_scenario(),
        xray_hover_module_ac_scenario(),
        xray_hover_task_scenario(),
        xray_degraded_scenario(),
        xray_tree_read_failure_scenario(),
        xray_history_scenario(),
        xray_dialog_product_ac_scenario(),
        xray_dialog_module_ac_scenario(),
        xray_dialog_milestone_scenario(),
        xray_dialog_spec_scenario(),
        xray_dialog_spec_ac_scenario(),
        xray_cards_ordinal_scenario(),
        xray_task_dangling_scenario(),
        xray_dialog_card_summary_scenario(),
    ]
}