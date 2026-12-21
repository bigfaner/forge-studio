//! 规格详情走查（spec G1 AC：三栏 / 页头 / KPI 筛选 / Segmented）：
//! detail-head 到达页面走左树真实入口、三栏 224/310、页头标题与
//! `slug · 路线图 › 里程碑` 与待验收两按钮在场；detail-kpi-active KPI 点击 →
//! 过滤投影收敛 + 选中态浅灰下划线像素探针、再点回全部。

use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::milestone::CreateMilestoneInput;
use forge_spec::roadmap::CreateRoadmapInput;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_task::add::{BatchAddTaskItem, BatchAddTasksInput, batch_add_tasks};
use forge_task::audit::AuditActor;
use forge_task::machines::TaskStatus;
use forge_task::transition::{TransitionInput, transition_human};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::pages::project::detail_data::KpiKind;
use forge_ui::pages::project::spec_detail::SpecDetailPage;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Pixels, Size, Window, px};

use crate::harness::{Anchor, Expect, Scenario, Step, expect_pixel, settle_when};
use crate::scenarios::support::click;

const SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(900.),
};

const PROJECT_KEY: &str = "";

const HEAD_SLUG: &str = "sd-head";
const HEAD_ROADMAP: &str = "sd-head-rm";
const HEAD_MILESTONE: &str = "走查详情里程碑";
const HEAD_TASK: &str = "sd-head-task";
const HEAD_TASK_TITLE: &str = "走查详情页头任务";
const HEAD_AC: &str = "走查详情页头判据";

const KPI_SLUG: &str = "sd-kpi";
const KPI_AC: &str = "走查详情 KPI 判据";

/// KPI 选中态下划线颜色（`--bd-2` 浅灰，不加黑边）。
const UNDERLINE_RGB: (u8, u8, u8) = (0xd4, 0xd8, 0xdf);

struct WallClock;
impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

/// 经生产写径建任务并流转到目标状态。宏而非函数：连接句柄类型
/// （forge_db::SharedConn）不在本 crate 依赖面内，宏展开处类型推断可得。
macro_rules! flow_fixture_tasks {
    ($conn:expr, $slug:expr, [ $(($lid:expr, $title:expr, $ac:expr, $to:expr)),+ $(,)? ]) => {{
        {
            let guard = $conn.lock().expect("连接锁");
            let items: Vec<BatchAddTaskItem> = [ $(($lid, $title)),+ ]
                .iter()
                .zip([$($ac),+])
                .map(|((local_id, title), ac_json)| BatchAddTaskItem {
                    local_id: (*local_id),
                    title: (*title),
                    brief: None,
                    acceptance_criteria_json: Some(ac_json),
                    priority: None,
                    tiers_json: Some(r#"["internal-api"]"#),
                    scope_json: None,
                    context_json: None,
                    depends_on: &[],
                    before: &[],
                })
                .collect();
            batch_add_tasks(
                &guard,
                &WallClock,
                &BatchAddTasksInput {
                    project_key: PROJECT_KEY,
                    slug: $slug,
                    spec_tiers: None,
                    tasks: &items,
                },
            )
            .expect("建走查夹具任务");
        }
        for (local_id, to_status) in [ $(($lid, $to)),+ ] {
            let guard = $conn.lock().expect("连接锁");
            let task_id = guard
                .prepare("SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3")
                .and_then(|mut statement| {
                    statement.query_row([PROJECT_KEY, $slug, local_id], |row| {
                        row.get::<_, String>(0)
                    })
                })
                .unwrap_or_else(|error| panic!("查走查任务 {local_id} 失败：{error}"));
            transition_human(
                &guard,
                &WallClock,
                &TransitionInput {
                    project_key: PROJECT_KEY,
                    task_id: &task_id,
                    to_status,
                    reason: "走查夹具任务流转",
                },
                AuditActor::Core,
            )
            .unwrap_or_else(|error| panic!("流转走查任务 {local_id} 失败：{error}"));
        }
    }};
}

/// 待验收夹具 spec：roadmap → milestone → spec（挂里程碑）→ 任务流转 → spec
/// 流转至 awaiting_acceptance（页头两按钮出现）。
fn build_head_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-sd-head", PROJECT_KEY, "规格详情走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: HEAD_ROADMAP.to_owned(),
                title: "走查详情路线图".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建详情走查 roadmap");
    let milestone = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: "走查详情里程碑".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建详情走查里程碑");
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: HEAD_SLUG.to_owned(),
                title: "走查详情规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![HEAD_AC.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: Some(milestone.id.clone()),
            },
            &writer,
            WallClock.now(),
        )
        .expect("建详情走查 spec");
    let head_ac_json: &'static str =
        Box::leak(format!(r#"["{HEAD_AC}"]"#).into_boxed_str());
    flow_fixture_tasks!(
        conn,
        HEAD_SLUG,
        [(
            HEAD_TASK,
            HEAD_TASK_TITLE,
            head_ac_json,
            TaskStatus::Completed
        )]
    );
    walk_spec(&specs, &writer, HEAD_SLUG);
}

/// KPI 筛选夹具 spec（独立 Spec）：完成 / 执行中 / 阻塞各一，spec 停草稿
/// （页头无按钮，KPI 与过滤投影是本场景主体）。
fn build_kpi_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-sd-kpi", PROJECT_KEY, "KPI 走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: KPI_SLUG.to_owned(),
                title: "走查 KPI 规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![KPI_AC.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建 KPI 走查 spec");
    let ac_json: &'static str = Box::leak(format!(r#"["{KPI_AC}"]"#).into_boxed_str());
    flow_fixture_tasks!(
        conn,
        KPI_SLUG,
        [
            ("sd-k-a", "走查 KPI 完成任务", ac_json, TaskStatus::Completed),
            ("sd-k-b", "走查 KPI 执行任务", ac_json, TaskStatus::InProgress),
            ("sd-k-c", "走查 KPI 阻塞任务", ac_json, TaskStatus::Blocked)
        ]
    );
}

/// spec 经生产写径流转至待验收（页头两按钮出现）。
fn walk_spec(specs: &SpecService, writer: &FsDocWriter, slug: &str) {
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
                    slug: slug.to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                writer,
                WallClock.now(),
            )
            .expect("流转夹具 spec 至待验收");
    }
}

fn eid(name: &'static str) -> ElementId {
    ElementId::from(name)
}

fn by(name: &'static str) -> Anchor {
    Anchor::By(eid(name))
}

fn page_of(studio: &Studio) -> gpui_kit::Entity<SpecDetailPage> {
    let view = studio
        .page_view(PageId::SpecDetail)
        .unwrap_or_else(|| panic!("规格详情页尚未创建"));
    view.downcast::<SpecDetailPage>()
        .unwrap_or_else(|_| panic!("规格详情页视图类型不符"))
}

/// 页面详情卡装配收敛（读面已读入且 KPI 与卡头标题在场）。
fn settle_detail_loaded() -> Step {
    settle_when("详情卡装配收敛（KPI 与卡头标题在场）", |_, window, _| {
        window.try_find(eid("sd-kpi-total")).is_some()
            && window.try_find(eid("sd-card-title")).is_some()
    })
}

fn underline_visible(window: &Window) -> bool {
    window
        .try_find(eid("sd-kpi-blocked-underline"))
        .is_some_and(|element| element.visible())
}

fn expect_three_columns() -> Expect {
    Box::new(|_, window, _| {
        let rail = window.find(eid("tree-rail")).bounds();
        assert!(
            (rail.size.width.as_f32() - 224.).abs() <= 4.,
            "左树宽 224，实测 {:?}",
            rail.size.width
        );
        let inspector = window.find(eid("sd-inspector")).bounds();
        assert!(
            (inspector.size.width.as_f32() - 310.).abs() <= 4.,
            "右栏宽 310，实测 {:?}",
            inspector.size.width
        );
        assert!(
            inspector.origin.x > rail.origin.x + rail.size.width,
            "右栏在中画布右侧：inspector {inspector:?} rail {rail:?}"
        );
    })
}

/// detail-head 场景（1600 宽取证）：夹具构造期落库，到达页面走左树真实入口。
fn head_scenario() -> Scenario {
    build_head_fixture();
    let caret_roadmap: &'static str =
        Box::leak(format!("tree-caret-rm-{HEAD_ROADMAP}").into_boxed_str());
    let caret_milestone: &'static str =
        Box::leak(format!("tree-caret-ms-{HEAD_ROADMAP}-1").into_boxed_str());
    let spec_row: &'static str = Box::leak(format!("tree-spec-{HEAD_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-head",
        size: SIZE,
        ignored: false,
        steps: vec![
            click("路线图展开箭头", by(caret_roadmap)),
            settle_when("里程碑行出现", move |_, window, _| {
                window.try_find(eid(caret_milestone)).is_some()
            }),
            click("里程碑展开箭头", by(caret_milestone)),
            settle_when("spec 三级行出现", move |_, window, _| {
                window.try_find(eid(spec_row)).is_some()
            }),
            click("spec 三级行（左树真实入口）", by(spec_row)),
            Step::Settle {
                describe: "切页到规格详情并携带 slug 导航目标",
                until: Box::new(|studio, _, _| {
                    studio.current_page() == PageId::SpecDetail
                        && studio.nav_stack().last().is_some_and(|target| {
                            matches!(
                                target,
                                forge_ui::pages::NavTarget::SpecDetail { slug, .. }
                                    if slug == HEAD_SLUG
                            )
                        })
                }),
            },
            settle_detail_loaded(),
            Step::ExpectState(expect_three_columns()),
            Step::ExpectState(Box::new(move |studio, window, cx| {
                let title = window.try_find(eid("sd-title")).expect("页头标题应在场");
                assert!(title.visible(), "页头标题应可见");
                let origin_el = window
                    .try_find(eid("sd-origin"))
                    .unwrap_or_else(|| panic!("页头出处行应在场"));
                assert!(origin_el.visible(), "页头出处行应可见");
                // 出处行的数据侧：读面 head 携带路线图与里程碑（渲染同一来源）。
                let page = page_of(studio);
                let head = &page.read(cx).spec().expect("详情卡已装载").head;
                assert_eq!(
                    (head.slug.as_str(), head.roadmap_slug.as_deref(), head.milestone_title.as_deref()),
                    (HEAD_SLUG, Some(HEAD_ROADMAP), Some(HEAD_MILESTONE)),
                    "出处行数据侧应为 slug · 路线图 › 里程碑"
                );
                for button in ["sd-reject", "sd-accept"] {
                    let element = window
                        .try_find(eid(button))
                        .unwrap_or_else(|| panic!("待验收按钮 {button} 应在场"));
                    assert!(element.visible(), "待验收按钮 {button} 应可见");
                }
            })),
            Step::ExpectState(Box::new(|studio, window, cx| {
                assert_eq!(
                    page_of(studio).read(cx).view(),
                    forge_ui::pages::SpecView::AcLink,
                    "默认视图应为 AC 连线（seed 注入初值口径）"
                );
                let card_title = window
                    .try_find(eid("sd-card-title"))
                    .expect("卡头标题应在场");
                assert!(card_title.visible(), "卡头标题应可见");
                assert!(
                    window.try_find(eid("sd-view-aclink")).is_some(),
                    "默认视图容器应为 AC 连线"
                );
            })),
            Step::Snapshot("detail-head"),
        ],
    }
}

/// detail-kpi-active 场景（1600 宽取证）：KPI 点击 → 过滤投影 + 选中态像素探针。
fn kpi_scenario() -> Scenario {
    build_kpi_fixture();
    let spec_row: &'static str = Box::leak(format!("tree-spec-{KPI_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-kpi-active",
        size: SIZE,
        ignored: false,
        steps: vec![
            click("独立 Spec 行（左树真实入口）", by(spec_row)),
            Step::Settle {
                describe: "切页到规格详情",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
            },
            settle_detail_loaded(),
            Step::ExpectState(Box::new(|studio, window, cx| {
                let page = page_of(studio);
                assert_eq!(page.read(cx).kpi_filter(), None, "默认无筛选");
                assert_eq!(page.read(cx).filtered().len(), 3, "默认投影 = 全部任务");
                assert!(!underline_visible(window), "未选中不应有下划线");
            })),
            click("KPI 格：阻塞", by("sd-kpi-blocked")),
            settle_when("筛选收敛到阻塞投影", |studio, _, cx| {
                page_of(studio).read(cx).kpi_filter() == Some(KpiKind::Blocked)
            }),
            Step::ExpectState(Box::new(|studio, _, cx| {
                let page = page_of(studio);
                let filtered: Vec<String> = page
                    .read(cx)
                    .filtered()
                    .iter()
                    .map(|task| task.local_id.clone())
                    .collect();
                assert_eq!(
                    filtered,
                    vec!["sd-k-c".to_owned()],
                    "阻塞筛选应只投影阻塞任务（同一缓存，不重读库）"
                );
            })),
            Step::Act {
                describe: "像素探针：选中态下划线取色（浅灰 #d4d8df）",
                action: Box::new(|_, window, cx| {
                    let bounds = window
                        .find(eid("sd-kpi-blocked-underline"))
                        .bounds();
                    assert!(
                        bounds.size.height <= px(3.),
                        "下划线应为 1px 浅灰线，实测 {bounds:?}"
                    );
                    expect_pixel(window, cx, bounds.center(), UNDERLINE_RGB);
                }),
            },
            Step::Snapshot("detail-kpi-active"),
            click("KPI 格：阻塞（再点回全部）", by("sd-kpi-blocked")),
            settle_when("再点回全部（筛选清空）", |studio, _, cx| {
                page_of(studio).read(cx).kpi_filter().is_none()
            }),
            Step::ExpectState(Box::new(|studio, window, cx| {
                let page = page_of(studio);
                assert_eq!(page.read(cx).filtered().len(), 3, "回全部投影");
                assert!(!underline_visible(window), "清筛选后下划线应消失");
            })),
            Step::Snapshot("detail-kpi-active-cleared"),
        ],
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![head_scenario(), kpi_scenario()]
}
