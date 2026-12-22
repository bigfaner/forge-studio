//! Roadmap 透视页走查（ui-usage §1 / spec 2.1 AC）：左树 Roadmap 行进入（真实
//! 入口）、两栏 224 / 1fr、页头 Segmented + 标题 + 状态 pill + 四项计数、四列
//! 网格列头计数、Spec 列列窗口（首帧 20 + 展开更多逐批放量）、caret 折叠下属区。
//! 夹具经生产写径构造于隔离子进程临时库（FORGE_HOME）。

use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::milestone::CreateMilestoneInput;
use forge_spec::roadmap::{AcEntryInput, CreateRoadmapInput};
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput};
use forge_task::add::{AddTaskInput, add_task};
use forge_ui::catalog;
use forge_ui::pages::PageId;
use gpui_kit::test::TestQueryExt as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Pixels, Size, Window, px};

use crate::harness::{Anchor, Expect, Scenario, Step, settle_when};
use crate::scenarios::support::click;

const XRAY_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(1000.),
};

const PROJECT_KEY: &str = "";
const RM_SLUG: &str = "xr-rm";
const RM_B_SLUG: &str = "xr-rm-b";
const MODULE_CRITERION: &str = "透视模块判据";
/// Spec 列夹具规模：> NODE_BATCH(20) 触发列窗口与「展开更多」。
const SPEC_COUNT: usize = 25;
/// 任务夹具容器 = Spec 列首份规格的 slug（Task 列连线以 spec slug 对齐）。
const TASK_SPEC_SLUG: &str = "xr-spec-00";
const TASK_COUNT: usize = 3;

struct WallClock;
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
                brief: None,
                ac_entries: Some(vec![forge_spec::milestone::AcEntryInput {
                    id: Some("M1-AC1".to_owned()),
                    criterion: MODULE_CRITERION.to_owned(),
                    address: Some("R-AC1".to_owned()),
                }]),
            },
            WallClock.now(),
        )
        .expect("建模块 AC 里程碑");
    specs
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
                    milestone_id: Some(module_milestone.id.clone()),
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
    {
        let guard = conn.lock().expect("夹具连接锁中毒");
        for seq in 0..TASK_COUNT {
            let title: &'static str = Box::leak(format!("透视夹具任务 {seq}").into_boxed_str());
            add_task(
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

fn named(id: &str) -> ElementId {
    ElementId::Name(id.into())
}

fn anchor(id: &str) -> Anchor {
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

/// Segmented 中 slug 的 tab 序（页头候选 = 左树序，未完成在前，不假设固定下标）。
fn seg_index_of(studio: &gpui_kit::Entity<forge_ui::Studio>, cx: &gpui_kit::App, slug: &str) -> usize {
    let view = crate::scenarios::support::page_of(studio.read(cx), PageId::RoadmapXray);
    let page = view
        .downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
        .expect("透视页视图类型不符");
    page.read(cx)
        .roadmaps()
        .iter()
        .position(|candidate| candidate == slug)
        .unwrap_or_else(|| panic!("Segmented 候选缺 {slug}"))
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
            "xr-title",
            "xr-status-pill",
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
        let row = window.try_find(named("xr-ac-0-R-AC1"));
        assert_eq!(
            row.is_some(),
            !folded,
            "Roadmap 卡 caret 折叠态与产品 AC 行在场性应一致（folded={folded}）"
        );
        let caret = window.find(named("xr-caret-0")).bounds();
        assert!(caret.size.width > px(0.), "caret 应在场");
    })
}

fn navigate_overview() -> Step {
    Step::Act {
        describe: "壳导航到概览页（左树入口所在页）",
        action: Box::new(|studio, _, cx| {
            studio.update(cx, |studio, cx| {
                studio.navigate(forge_ui::pages::NavTarget::Overview, None);
                cx.notify();
            });
        }),
    }
}

fn xray_grid_scenario() -> Scenario {
    let mut steps: Vec<Step> = vec![
        Step::Act {
            describe: "生产写径构造透视夹具（路线图 / 模块 AC 里程碑 / 25 spec / 任务）",
            action: Box::new(|_, _, _| build_fixture()),
        },
        navigate_overview(),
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
                window.try_find(named("xr-ac-0-R-AC1")).is_some()
            }),
            Step::ExpectState(expect_caret_folded(false)),
            Step::Act {
                describe: "点击 Segmented 切到次路线图（按 slug 解析 tab 序）",
                action: Box::new(|studio, window, cx| {
                    let ix = seg_index_of(studio, cx, RM_B_SLUG);
                    let tab = window
                        .within(named("xr-roadmap-seg"))
                        .find(ElementId::Integer(ix as u64))
                        .bounds();
                    crate::harness::click(window, &Anchor::At(tab.center()), cx);
                }),
            },
            settle_when("切换后 Spec 列收敛为空态", |studio, window, cx| {
                let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
                let page = view
                    .downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
                    .expect("透视页视图类型不符");
                let active = page.read(cx).xray().active_roadmap.clone();
                let empty = window.try_find(named("xr-empty-2")).is_some();
                active == "xr-rm-b" && empty
            }),
            Step::Snapshot("xray-grid-second-roadmap"),
            Step::Act {
                describe: "点击 Segmented 切回主路线图（按 slug 解析 tab 序）",
                action: Box::new(|studio, window, cx| {
                    let ix = seg_index_of(studio, cx, RM_SLUG);
                    let tab = window
                        .within(named("xr-roadmap-seg"))
                        .find(ElementId::Integer(ix as u64))
                        .bounds();
                    crate::harness::click(window, &Anchor::At(tab.center()), cx);
                }),
            },
            settle_when("切回后 Spec 列重新装配（列窗口复位到 20）", |studio, window, cx| {
                let view = crate::scenarios::support::page_of(studio, PageId::RoadmapXray);
                let page = view
                    .downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
                    .expect("透视页视图类型不符");
                let active = page.read(cx).xray().active_roadmap.clone();
                active == "xr-rm" && spec_card_count(window) == 20
            }),
    ]);
    Scenario {
        ignored: false,
        name: "xray-grid",
        size: XRAY_SIZE,
        steps,
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![xray_grid_scenario()]
}
