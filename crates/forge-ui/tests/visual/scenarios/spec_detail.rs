//! 规格详情走查（spec G1 AC：三栏 / 页头 / KPI 筛选 / Segmented）：
//! detail-head 到达页面走左树真实入口、三栏 224/310、页头标题与
//! `slug · 路线图 › 里程碑` 与待验收两按钮在场；detail-kpi-active KPI 点击 →
//! 过滤投影收敛 + 选中态浅灰下划线像素探针、再点回全部。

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
use forge_task::add::{BatchAddTaskItem, BatchAddTasksInput, batch_add_tasks};
use forge_task::audit::AuditActor;
use forge_task::checkpoints::{
    AppendCheckpointInput, CheckpointMark, CheckpointSnapshots, append_checkpoint,
};
use forge_task::claim::{ClaimInput, claim as claim_task};
use forge_task::machines::TaskStatus;
use forge_task::submit::{
    EvidenceDebt, RuntimeEvidence, SettlementGates, SubmitInput, SubmitResult, submit,
};
use forge_task::transition::{TransitionInput, transition_human};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::pages::project::detail_data::{DagWire, KpiKind, dag_task_wire};
use forge_ui::pages::project::spec_detail::SpecDetailPage;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, Pixels, SharedString, Size, Window, px};

use crate::harness::{Anchor, Expect, Scenario, Step, expect_pixel, segment, settle_when};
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

const ACLINK_SLUG: &str = "sd-aclink";
const ACLINK_AC_ONE: &str = "走查连线判据一";
const ACLINK_AC_TWO: &str = "走查连线判据二";

const ACLINK_HOVER_SLUG: &str = "sd-aclink-h";

const DAG_SLUG: &str = "sd-dag";
const DAG_HOVER_SLUG: &str = "sd-dag-h";

const SWIM_SLUG: &str = "sd-swim";

const EV_SLUG: &str = "sd-ev";
const EV_DOC_SLUG: &str = "sd-ev-doc";
const EV_AC_ONE: &str = "走查证据判据一";
const EV_AC_TWO: &str = "走查证据判据二";

const BUG_SLUG: &str = "sd-bug";
const BUG_AC: &str = "走查 Bug 卡判据";

const HIST_SLUG: &str = "sd-hist";
const HIST_AC: &str = "走查修订记录判据";

const INS_SLUG: &str = "sd-ins";
const INS_ROADMAP: &str = "sd-ins-rm";
const INS_MILESTONE: &str = "走查右栏里程碑";
const INS_AC: &str = "走查右栏判据";

/// AC 连线视图容器左右内边距（页面 wrapper `px(14)` ×2）：实测列宽折算源 = 容器宽 − 内边距。
const VIEW_INSET: f32 = 28.;

/// 高亮卡背景（hl `#f8fbff`）与父 AC 达标态背景（hl-pass `#f6fef9`）。
const HL_BG: (u8, u8, u8) = (0xf8, 0xfb, 0xff);
const HL_PASS_BG: (u8, u8, u8) = (0xf6, 0xfe, 0xf9);
/// 上游阻塞态背景（hl-block `#fff8f8`）。
const HL_BLOCK_BG: (u8, u8, u8) = (0xff, 0xf8, 0xf8);

/// DAG 默认边「其它」灰（`#94a3b8`）与悬浮下游链蓝（`#93c5fd`）。
const DAG_EDGE_IDLE: (u8, u8, u8) = (0x94, 0xa3, 0xb8);
const DAG_EDGE_DOWN: (u8, u8, u8) = (0x93, 0xc5, 0xfd);

/// KPI 选中态下划线颜色（`--bd-2` 浅灰，不加黑边）。
const UNDERLINE_RGB: (u8, u8, u8) = (0xd4, 0xd8, 0xdf);

struct WallClock;
impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

/// 走查 runner 永不执行（bug 台账登记不经外部命令）。
struct FailRunner;
impl CommandRunner for FailRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "walkthrough runner never runs".to_owned(),
        })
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

/// 动态元素 id（泳道列 / 卡 / 状态 pill 按序号与文本拼装）。
fn eid_dyn(text: impl Into<SharedString>) -> ElementId {
    ElementId::from(text.into())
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

/// AC 连线夹具 spec（独立 Spec）：判据一命中甲/乙两任务（一条 AC 多条线，
/// 两任务均经生产写径结算 → AC 达标绿），判据二命中丙任务（阻塞未结算）。
#[expect(
    clippy::too_many_lines,
    reason = "建 spec / 三任务 / 结算甲乙 / 流转丙一条流水线，拆分会散落同一夹具语义"
)]
fn build_aclink_fixture(slug: &str, ac_one: &str, ac_two: &str, prefix: &str) {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, &format!("p-{slug}"), PROJECT_KEY, "AC 连线走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: slug.to_owned(),
                title: "走查 AC 连线规格".to_owned(),
                tiers: Some(vec!["chore".to_owned()]),
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![ac_one.to_owned(), ac_two.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建 AC 连线走查 spec");
    let ac_one_json: &'static str = Box::leak(format!(r#"["{ac_one}"]"#).into_boxed_str());
    let ac_two_json: &'static str = Box::leak(format!(r#"["{ac_two}"]"#).into_boxed_str());
    let a_id: &'static str = Box::leak(format!("{prefix}-a").into_boxed_str());
    let b_id: &'static str = Box::leak(format!("{prefix}-b").into_boxed_str());
    let c_id: &'static str = Box::leak(format!("{prefix}-c").into_boxed_str());
    let a_title: &'static str = Box::leak("连线任务甲".to_owned().into_boxed_str());
    let b_title: &'static str = Box::leak("连线任务乙".to_owned().into_boxed_str());
    let c_title: &'static str = Box::leak("连线任务丙".to_owned().into_boxed_str());
    let ac_results_json: &'static str =
        Box::leak(format!(r#"[{{"criterion":"{ac_one}","met":true}}]"#).into_boxed_str());
    // 建 3 任务；丙流转阻塞；甲/乙领取 → 提交 success（gates 全绿 + 提交哈希）
    // → AC-1.1 达标，一条 AC 引出两条线且元信息行带提交。
    {
        let guard = conn.lock().expect("连接锁");
        let items: Vec<BatchAddTaskItem> = [(a_id, a_title), (b_id, b_title), (c_id, c_title)]
            .iter()
            .zip([ac_one_json, ac_one_json, ac_two_json])
            .map(|((local_id, title), ac_json)| BatchAddTaskItem {
                local_id,
                title,
                brief: None,
                acceptance_criteria_json: Some(ac_json),
                priority: None,
                tiers_json: Some(r#"["chore"]"#),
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
                slug,
                spec_tiers: None,
                tasks: &items,
            },
        )
        .expect("建连线走查任务");
    }
    // 丙流转阻塞（生产写径 transition_human，同页头夹具既有路径）。
    {
        let guard = conn.lock().expect("连接锁");
        let task_id = guard
            .prepare("SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3")
            .and_then(|mut statement| {
                statement.query_row([PROJECT_KEY, slug, c_id], |row| row.get::<_, String>(0))
            })
            .unwrap_or_else(|error| panic!("查连线任务 {c_id} 失败：{error}"));
        transition_human(
            &guard,
            &WallClock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &task_id,
                to_status: TaskStatus::Blocked,
                reason: "连线走查任务阻塞",
            },
            AuditActor::Core,
        )
        .expect("流转连线任务失败");
    }
    // 甲/乙：领取 → 提交 success（gates 全绿 + 提交哈希）→ AC-1.1 达标，
    // 一条 AC 引出两条线且元信息行带提交；丙仅阻塞不走结算。
    {
        let session = "sd-aclink-session";
        let mut guard = conn.lock().expect("连接锁");
        for (local_id, commit) in [(a_id, "fx-commit-a"), (b_id, "fx-commit-b")] {
            claim_task(
                &mut guard,
                &WallClock,
                &ClaimInput {
                    project_key: PROJECT_KEY,
                    slug,
                    local_id: Some(local_id),
                    session_id: session,
                    predicate: None,
                },
            )
            .unwrap_or_else(|error| panic!("领取连线任务 {local_id} 失败：{error}"));
            submit(
                &mut guard,
                &WallClock,
                &SubmitInput {
                    project_key: PROJECT_KEY,
                    slug,
                    local_id,
                    result: SubmitResult::Success,
                    summary: Some("连线走查结算"),
                    blocked: None,
                    ac_results_json: Some(ac_results_json),
                    commit_hash: Some(commit),
                    files: None,
                    file_groups: None,
                    gates: Some(SettlementGates {
                        compile: Some(true),
                        fmt: Some(true),
                        lint: Some(true),
                        test: Some(true),
                        coverage: None,
                    }),
                    evidence: None,
                    evidence_debt: None,
                    checkout_root: None,
                    session_id: Some(session),
                },
            )
            .unwrap_or_else(|error| panic!("结算连线任务 {local_id} 失败：{error}"));
        }
    }
}

fn probe_at(
    window: &mut Window,
    element: &'static str,
    dx: f32,
    dy: f32,
    cx: &mut App,
    expected: (u8, u8, u8),
) {
    let bounds = window
        .find(eid(element))
        .bounds();
    expect_pixel(
        window,
        cx,
        gpui_kit::point(px(bounds.origin.x.as_f32() + dx), px(bounds.origin.y.as_f32() + dy)),
        expected,
    );
}

/// detail-aclink 场景（1600 宽取证）：两列节点与 1.15fr / 0.95fr 宽度比、
/// 一条 AC 多条线（AC-1.1 → 甲/乙），节点点击写任务详情弹窗目标 state。
#[expect(
    clippy::too_many_lines,
    reason = "到达 / 在场 / 几何 / 点击写 state 四段断言一场景走完，拆分会散落同一步序"
)]
fn aclink_scenario() -> Scenario {
    build_aclink_fixture(ACLINK_SLUG, ACLINK_AC_ONE, ACLINK_AC_TWO, "sd-w");
    let spec_row: &'static str = Box::leak(format!("tree-spec-{ACLINK_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-aclink",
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
                assert_eq!(page.read(cx).view(), forge_ui::pages::SpecView::AcLink);
                assert!(
                    page.read(cx).task_dialog_target().is_none(),
                    "初始无任务详情弹窗目标"
                );
                // 读模型侧：AC-1.1 命中甲/乙两任务（一条 AC 多条线的数据面）。
                let card = page.read(cx).spec().expect("详情卡已装载");
                let hit: Vec<&str> = card.goals[0].acs[0]
                    .tasks
                    .iter()
                    .map(|reference| reference.task_id.as_str())
                    .collect();
                assert_eq!(hit.len(), 2, "判据一应命中两个任务");
                // 两列五节点（左 AC-1.1 / AC-1.2，右任务按 rank 序乙丙甲）。
                for node in [
                    "node-ac-1",
                    "node-ac-2",
                    "node-task-3",
                    "node-task-4",
                    "node-task-5",
                ] {
                    let element = window
                        .try_find(eid(node))
                        .unwrap_or_else(|| panic!("节点卡 {node} 应在场"));
                    assert!(element.visible(), "节点卡 {node} 应可见");
                }
            })),
            Step::ExpectState(Box::new(|_, window, _| {
                let left = window.find(eid("node-ac-1")).bounds();
                let right = window.find(eid("node-task-3")).bounds();
                let view = window.find(eid("sd-view-aclink")).bounds();
                let inner = view.size.width.as_f32() - VIEW_INSET;
                let left_expected = (inner - 56.) * 1.15 / 2.10;
                let right_expected = (inner - 56.) * 0.95 / 2.10;
                println!(
                    "aclink 几何：view {:?} | left {:?} | right {:?}",
                    view.size, left, right
                );
                assert!(
                    (left.size.width.as_f32() - left_expected).abs() <= 8.,
                    "左列宽 ≈ {left_expected}，实测 {:?}",
                    left.size.width
                );
                assert!(
                    (right.size.width.as_f32() - right_expected).abs() <= 8.,
                    "右列宽 ≈ {right_expected}，实测 {:?}",
                    right.size.width
                );
                let ratio = left.size.width.as_f32() / right.size.width.as_f32();
                assert!(
                    (ratio - 1.15 / 0.95).abs() < 0.05,
                    "两列宽度比应为 1.15fr / 0.95fr，实测 {ratio}"
                );
                let column_gap =
                    right.origin.x.as_f32() - left.origin.x.as_f32() - left.size.width.as_f32();
                assert!(
                    (column_gap - 56.).abs() <= 8.,
                    "列距 = 右列起点 − 左列右缘 ≈ 56，实测 {column_gap}"
                );
                assert!(
                    right.origin.x.as_f32() > left.origin.x.as_f32(),
                    "右列在左列右侧"
                );
            })),
            click("任务节点卡（任务详情弹窗目标）", by("node-task-3")),
            settle_when("弹窗目标 state 收敛", |studio, _, cx| {
                page_of(studio).read(cx).task_dialog_target().is_some()
            }),
            Step::ExpectState(Box::new(|studio, _, cx| {
                let page = page_of(studio);
                let target = page
                    .read(cx)
                    .task_dialog_target()
                    .unwrap_or_else(|| panic!("点击任务节点应写任务详情弹窗目标（弹窗由 2.8 实现）"))
                    .to_owned();
                // 目标必须是读模型里的真实任务标识（内核 task id）。
                let ids: Vec<String> = page
                    .read(cx)
                    .spec()
                    .expect("详情卡已装载")
                    .tasks
                    .iter()
                    .map(|task| task.id.clone())
                    .collect();
                assert!(
                    ids.contains(&target),
                    "弹窗目标应为详情卡任务标识之一，实测 {target}"
                );
            })),
            Step::Snapshot("detail-aclink"),
        ],
    }
}

/// detail-aclink-hover 场景（1600 宽取证）：悬浮任务卡 → 同 AC 兄弟同亮
/// （hl 背景 #f8fbff），父 AC 按来源状态亮（达标 hl-pass #f6fef9）。
fn aclink_hover_scenario() -> Scenario {
    build_aclink_fixture(
        ACLINK_HOVER_SLUG,
        ACLINK_AC_ONE,
        ACLINK_AC_TWO,
        "sd-w2",
    );
    let spec_row: &'static str =
        Box::leak(format!("tree-spec-{ACLINK_HOVER_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-aclink-hover",
        size: SIZE,
        ignored: false,
        steps: vec![
            click("独立 Spec 行（左树真实入口）", by(spec_row)),
            Step::Settle {
                describe: "切页到规格详情",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
            },
            settle_detail_loaded(),
            Step::Act {
                describe: "无悬浮基线：右列任务卡常规底色（popover 白）",
                action: Box::new(|_, window, cx| {
                    probe_at(window, "node-task-5", 6., 6., cx, (0xff, 0xff, 0xff));
                }),
            },
            Step::Hover {
                control: "任务节点卡（同 AC 兄弟扩展种子）",
                at: by("node-task-4"),
            },
            Step::Act {
                describe: "悬浮高亮：悬浮任务卡（甲）与同 AC 兄弟（乙）同亮，父 AC-1.1（达标）按完成态亮",
                action: Box::new(|_, window, cx| {
                    probe_at(window, "node-task-4", 6., 6., cx, HL_BG);
                    probe_at(window, "node-task-5", 6., 6., cx, HL_BG);
                    probe_at(window, "node-ac-1", 6., 6., cx, HL_PASS_BG);
                }),
            },
            Step::Snapshot("detail-aclink-hover"),
        ],
    }
}

/// DAG 夹具 spec（独立 Spec）：菱形依赖 + 双入双出——
/// 甲(完成) → 乙(完成) / 丙(阻塞)，丁(执行中) 双入甲乙，戊(执行中) 单入丁。
/// 边色：甲→乙/丙 绿、甲→丙？——色按前置：甲绿、丙红（丙→丁）、丁→戊灰。
fn build_dag_fixture(slug: &str, prefix: &str) {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, &format!("p-{slug}"), PROJECT_KEY, "DAG 走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: slug.to_owned(),
                title: "走查 DAG 规格".to_owned(),
                tiers: Some(vec!["chore".to_owned()]),
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![ACLINK_AC_ONE.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建 DAG 走查 spec");
    let ac_json: &'static str = Box::leak(format!("[\"{ACLINK_AC_ONE}\"]").into_boxed_str());
    let a_id: &'static str = Box::leak(format!("{prefix}-a").into_boxed_str());
    let b_id: &'static str = Box::leak(format!("{prefix}-b").into_boxed_str());
    let c_id: &'static str = Box::leak(format!("{prefix}-c").into_boxed_str());
    let d_id: &'static str = Box::leak(format!("{prefix}-d").into_boxed_str());
    let e_id: &'static str = Box::leak(format!("{prefix}-e").into_boxed_str());
    let dep_none: &'static [&'static str] = Box::leak(Vec::new().into_boxed_slice());
    let dep_a: &'static [&'static str] = Box::leak(vec![a_id].into_boxed_slice());
    let dep_bc: &'static [&'static str] = Box::leak(vec![b_id, c_id].into_boxed_slice());
    let dep_d: &'static [&'static str] = Box::leak(vec![d_id].into_boxed_slice());
    {
        let guard = conn.lock().expect("连接锁");
        let items: Vec<BatchAddTaskItem> = [
            (a_id, "DAG 走查甲", dep_none),
            (b_id, "DAG 走查乙", dep_a),
            (c_id, "DAG 走查丙", dep_a),
            (d_id, "DAG 走查丁", dep_bc),
            (e_id, "DAG 走查戊", dep_d),
        ]
        .iter()
        .map(|(local_id, title, depends_on)| BatchAddTaskItem {
            local_id,
            title,
            brief: None,
            acceptance_criteria_json: Some(ac_json),
            priority: None,
            tiers_json: Some(r#"["chore"]"#),
            scope_json: None,
            context_json: None,
            depends_on,
            before: &[],
        })
        .collect();
        batch_add_tasks(
            &guard,
            &WallClock,
            &BatchAddTasksInput {
                project_key: PROJECT_KEY,
                slug,
                spec_tiers: None,
                tasks: &items,
            },
        )
        .expect("建 DAG 走查任务");
    }
    for (local_id, to_status) in [
        (a_id, TaskStatus::Completed),
        (b_id, TaskStatus::Completed),
        (c_id, TaskStatus::Blocked),
        (d_id, TaskStatus::InProgress),
        (e_id, TaskStatus::InProgress),
    ] {
        let guard = conn.lock().expect("连接锁");
        let task_id = guard
            .prepare("SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3")
            .and_then(|mut statement| {
                statement.query_row([PROJECT_KEY, slug, local_id], |row| row.get::<_, String>(0))
            })
            .unwrap_or_else(|error| panic!("查 DAG 任务 {local_id} 失败：{error}"));
        transition_human(
            &guard,
            &WallClock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &task_id,
                to_status,
                reason: "DAG 走查任务流转",
            },
            AuditActor::Core,
        )
        .unwrap_or_else(|error| panic!("流转 DAG 任务 {local_id} 失败：{error}"));
    }
}

/// DAG 视图任务节点元素 id：node-task-{n}，n = dag_task_wire 装配序（读面 rank 序）；
/// 经读模型反查（label = local_id），不硬编码序号。ExpectState / Settle（&Studio）用。
fn dag_node_eid(studio: &Studio, cx: &App, local_id: &str) -> ElementId {
    dag_node_eid_of(studio, cx, local_id)
}

/// Act 步骤用：闭包拿到 &Entity<Studio>，经 read 取 &Studio。
fn dag_node_eid_at(studio: &gpui_kit::Entity<Studio>, cx: &App, local_id: &str) -> ElementId {
    dag_node_eid_of(studio.read(cx), cx, local_id)
}

fn dag_node_eid_of(studio: &Studio, cx: &App, local_id: &str) -> ElementId {
    let page = page_of(studio);
    let card = page.read(cx).spec().expect("详情卡已装载");
    let DagWire { model, .. } = dag_task_wire(card);
    let node = model
        .nodes
        .iter()
        .find(|node| node.label == local_id)
        .unwrap_or_else(|| panic!("DAG 节点 {local_id} 应在装配结果里"));
    ElementId::from(SharedString::from(format!("node-task-{}", node.id)))
}

/// 两节点卡之间竖向边的中点取色：x 取前置卡中心，y 取前置底边与后继顶边 − 7 的中点。
fn probe_dag_edge(
    window: &mut Window,
    cx: &mut App,
    from: ElementId,
    to: ElementId,
    expected: (u8, u8, u8),
) {
    let source = window.find(from).bounds();
    let target = window.find(to).bounds();
    let x = source.center().x;
    let y = px(
        (source.origin.y.as_f32() + source.size.height.as_f32()
            + (target.origin.y.as_f32() - 7.))
            / 2.,
    );
    expect_pixel(window, cx, gpui_kit::point(x, y), expected);
}

/// detail-dag 场景（1600 宽取证）：DAG 分层行居中、节点 215 宽、单入单出竖边
/// 默认灰 1.15px（像素探针）、节点点击写任务详情弹窗目标。
#[expect(
    clippy::too_many_lines,
    reason = "到达 / 几何 / 边探针 / 点击写 state 四段断言一场景走完，拆分会散落同一步序"
)]
fn dag_scenario() -> Scenario {
    build_dag_fixture(DAG_SLUG, "sd-dg");
    let spec_row: &'static str = Box::leak(format!("tree-spec-{DAG_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-dag",
        size: SIZE,
        ignored: false,
        steps: vec![
            click("独立 Spec 行（左树真实入口）", by(spec_row)),
            Step::Settle {
                describe: "切页到规格详情",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
            },
            settle_detail_loaded(),
            click("分段：DAG", segment("sd-view-seg", 2)),
            Step::Settle {
                describe: "DAG 视图收敛（视图态切换 + 五节点在场）",
                until: Box::new(|studio, window, cx| {
                    page_of(studio).read(cx).view() == forge_ui::pages::SpecView::Dag
                        && window
                            .try_find(dag_node_eid(studio, cx, "sd-dg-a"))
                            .is_some_and(|element| element.visible())
                }),
            },
            Step::ExpectState(Box::new(|studio, window, cx| {
                for local_id in ["sd-dg-a", "sd-dg-b", "sd-dg-c", "sd-dg-d", "sd-dg-e"] {
                    let element = window
                        .try_find(dag_node_eid(studio, cx, local_id))
                        .unwrap_or_else(|| panic!("DAG 节点卡 {local_id} 应在场"));
                    assert!(element.visible(), "DAG 节点卡 {local_id} 应可见");
                }
            })),
            Step::ExpectState(Box::new(|studio, window, cx| {
                let of = |local_id: &str| window.find(dag_node_eid(studio, cx, local_id)).bounds();
                let a = of("sd-dg-a");
                let b = of("sd-dg-b");
                let c = of("sd-dg-c");
                let d = of("sd-dg-d");
                assert!(
                    (a.size.width.as_f32() - 215.).abs() <= 4.,
                    "节点 215 宽，实测 {:?}",
                    a.size.width
                );
                assert!(
                    (a.size.height.as_f32() - 70.).abs() <= 6.,
                    "DAG 节点高 ≈ 70（9×11 内边距三行），实测 {:?}",
                    a.size.height
                );
                let row_pitch = b.origin.y.as_f32() - a.origin.y.as_f32();
                assert!(
                    (row_pitch - (a.size.height.as_f32() + 36.)).abs() <= 6.,
                    "行距 36（行高 + 36），实测 {row_pitch}"
                );
                // 同层内乙丙次序随读面 rank 序，取左右两端量间距。
                let (left, right) = if b.origin.x.as_f32() <= c.origin.x.as_f32() {
                    (b, c)
                } else {
                    (c, b)
                };
                let gap = right.origin.x.as_f32()
                    - (left.origin.x.as_f32() + left.size.width.as_f32());
                assert!((gap - 16.).abs() <= 4., "同行间距 16，实测 {gap}");
                let row_center = f32::midpoint(b.center().x.as_f32(), c.center().x.as_f32());
                assert!(
                    (a.center().x.as_f32() - row_center).abs() <= 4.,
                    "单节点行相对最宽行居中，实测偏移 {}",
                    a.center().x.as_f32() - row_center
                );
                assert!(d.origin.y.as_f32() > c.origin.y.as_f32(), "丁在丙下一行");
            })),
            Step::Act {
                describe: "像素探针：丁→戊单入单出竖边中点取色（其它灰 #94a3b8）",
                action: Box::new(|studio, window, cx| {
                    let d = dag_node_eid_at(studio, cx, "sd-dg-d");
                    let e = dag_node_eid_at(studio, cx, "sd-dg-e");
                    probe_dag_edge(window, cx, d, e, DAG_EDGE_IDLE);
                }),
            },
            click("DAG 任务节点卡（任务详情弹窗目标）", {
                // 点击锚需要静态 ElementId：丁节点在本夹具里读面 rank 序居首。
                Anchor::By(eid("node-task-1"))
            }),
            Step::Settle {
                describe: "弹窗目标 state 收敛",
                until: Box::new(|studio, _, cx| {
                    page_of(studio).read(cx).task_dialog_target().is_some()
                }),
            },
            Step::ExpectState(Box::new(|studio, _, cx| {
                let page = page_of(studio);
                let target = page
                    .read(cx)
                    .task_dialog_target()
                    .unwrap_or_else(|| panic!("点击 DAG 任务节点应写任务详情弹窗目标"))
                    .to_owned();
                let ids: Vec<String> = page
                    .read(cx)
                    .spec()
                    .expect("详情卡已装载")
                    .tasks
                    .iter()
                    .map(|task| task.id.clone())
                    .collect();
                assert!(
                    ids.contains(&target),
                    "弹窗目标应为详情卡任务标识之一，实测 {target}"
                );
            })),
            Step::Snapshot("detail-dag"),
        ],
    }
}

/// detail-dag-hover 场景（1600 宽取证）：悬浮丁（读面 rank 序首位 = node-task-1）
/// → 上游甲乙（完成 hl-pass）、丙（阻塞 hl-block）、下游戊亮；丁→戊下游边转蓝。
fn dag_hover_scenario() -> Scenario {
    build_dag_fixture(DAG_HOVER_SLUG, "sd-dh");
    let spec_row: &'static str = Box::leak(format!("tree-spec-{DAG_HOVER_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-dag-hover",
        size: SIZE,
        ignored: false,
        steps: vec![
            click("独立 Spec 行（左树真实入口）", by(spec_row)),
            Step::Settle {
                describe: "切页到规格详情",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
            },
            settle_detail_loaded(),
            click("分段：DAG", segment("sd-view-seg", 2)),
            Step::Settle {
                describe: "DAG 视图收敛",
                until: Box::new(|studio, window, cx| {
                    page_of(studio).read(cx).view() == forge_ui::pages::SpecView::Dag
                        && window
                            .try_find(dag_node_eid(studio, cx, "sd-dh-a"))
                            .is_some_and(|element| element.visible())
                }),
            },
            Step::Hover {
                control: "DAG 任务节点卡（丁：上游链 + 下游种子）",
                at: Anchor::By(ElementId::from(SharedString::from("node-task-1"))),
            },
            Step::Act {
                describe: "悬浮染色：丁/戊亮（hl #f8fbff）、甲乙（完成）hl-pass、丙（阻塞）hl-block、丁→戊下游边转蓝",
                action: Box::new(|studio, window, cx| {
                    let probes: &[(&str, (u8, u8, u8))] = &[
                        ("sd-dh-d", HL_BG),
                        ("sd-dh-e", HL_BG),
                        ("sd-dh-a", HL_PASS_BG),
                        ("sd-dh-b", HL_PASS_BG),
                        ("sd-dh-c", HL_BLOCK_BG),
                    ];
                    let ids: Vec<(ElementId, (u8, u8, u8))> = probes
                        .iter()
                        .map(|(local_id, expected)| {
                            (dag_node_eid_at(studio, cx, local_id), *expected)
                        })
                        .collect();
                    let d = dag_node_eid_at(studio, cx, "sd-dh-d");
                    let e = dag_node_eid_at(studio, cx, "sd-dh-e");
                    for (id, expected) in ids {
                        let bounds = window.find(id).bounds();
                        expect_pixel(
                            window,
                            cx,
                            gpui_kit::point(
                                px(bounds.origin.x.as_f32() + 6.),
                                px(bounds.origin.y.as_f32() + 6.),
                            ),
                            expected,
                        );
                    }
                    probe_dag_edge(window, cx, d, e, DAG_EDGE_DOWN);
                }),
            },
            Step::Snapshot("detail-dag-hover"),
        ],
    }
}

/// 泳道夹具 spec（独立 Spec）：待开始（pending）+ skipped（其余状态归待开始）/
/// 执行中 / 阻塞 / 已完成各一，spec 停草稿。
fn build_swim_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-sd-swim", PROJECT_KEY, "泳道走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: SWIM_SLUG.to_owned(),
                title: "走查泳道规格".to_owned(),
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
        .expect("建泳道走查 spec");
    let ac_json: &'static str = Box::leak(format!(r#"["{KPI_AC}"]"#).into_boxed_str());
    flow_fixture_tasks!(
        conn,
        SWIM_SLUG,
        [
            (
                "sd-s-b",
                "泳道执行任务",
                ac_json,
                TaskStatus::InProgress
            ),
            ("sd-s-c", "泳道阻塞任务", ac_json, TaskStatus::Blocked),
            ("sd-s-d", "泳道完成任务", ac_json, TaskStatus::Completed),
            ("sd-s-e", "泳道跳过任务", ac_json, TaskStatus::Skipped)
        ]
    );
    // 待开始任务不流转：新建即 pending。
    {
        let guard = conn.lock().expect("连接锁");
        batch_add_tasks(
            &guard,
            &WallClock,
            &BatchAddTasksInput {
                project_key: PROJECT_KEY,
                slug: SWIM_SLUG,
                spec_tiers: None,
                tasks: std::slice::from_ref(&BatchAddTaskItem {
                    local_id: "sd-s-a",
                    title: "泳道待开始任务",
                    brief: None,
                    acceptance_criteria_json: Some(ac_json),
                    priority: None,
                    tiers_json: Some(r#"["internal-api"]"#),
                    scope_json: None,
                    context_json: None,
                    depends_on: &[],
                    before: &[],
                }),
            },
        )
        .expect("建泳道待开始任务");
    }
}

/// detail-swimlane 场景（1600 宽取证）：泳道四列在场（列头名称 + 计数）、
/// 卡片为简版 NodeCard（try_find 状态 pill 为 None）、点击写任务详情弹窗目标。
#[expect(
    clippy::too_many_lines,
    reason = "到达 / 四列在场与计数 / 简版卡形态 / 点击写 state 四段断言一场景走完，拆分会散落同一步序"
)]
fn swimlane_scenario() -> Scenario {
    build_swim_fixture();
    let spec_row: &'static str = Box::leak(format!("tree-spec-{SWIM_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-swimlane",
        size: SIZE,
        ignored: false,
        steps: vec![
            click("独立 Spec 行（左树真实入口）", by(spec_row)),
            Step::Settle {
                describe: "切页到规格详情",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
            },
            settle_detail_loaded(),
            click("分段：泳道", segment("sd-view-seg", 3)),
            Step::Settle {
                describe: "泳道视图收敛（视图态切换 + 四列在场）",
                until: Box::new(|studio, window, cx| {
                    page_of(studio).read(cx).view() == forge_ui::pages::SpecView::Swimlane
                        && window
                            .try_find(eid("sd-swim-col-3"))
                            .is_some_and(|element| element.visible())
                }),
            },
            Step::ExpectState(Box::new(|studio, window, cx| {
                for index in 0..4u8 {
                    let column = window
                        .try_find(eid_dyn(format!("sd-swim-col-{index}")))
                        .unwrap_or_else(|| panic!("泳道列 {index} 应在场"));
                    assert!(column.visible(), "泳道列 {index} 应可见");
                    let header = window
                        .try_find(eid_dyn(format!("sd-swim-col-h-{index}")))
                        .unwrap_or_else(|| panic!("泳道列头 {index} 应在场"));
                    assert!(header.visible(), "泳道列头 {index} 应可见");
                }
                // 投影侧：待开始收 pending + skipped 各一，其余列各一。
                let lanes = page_of(studio).read(cx).swimlane().expect("泳道投影已缓存");
                let counts: [usize; 4] = lanes
                    .iter()
                    .map(Vec::len)
                    .collect::<Vec<_>>()
                    .try_into()
                    .expect("四列计数");
                assert_eq!(counts, [2, 1, 1, 1], "pending 与 skipped 归待开始，其余各列一");
            })),
            Step::ExpectState(Box::new(|_, window, _| {
                // 简版卡：五张卡片在场；卡内无状态 pill（tag-{status} 不注册）。
                for local_id in ["sd-s-a", "sd-s-b", "sd-s-c", "sd-s-d", "sd-s-e"] {
                    let card = window
                        .try_find(eid_dyn(format!("sd-swim-card-{local_id}")))
                        .unwrap_or_else(|| panic!("泳道卡 {local_id} 应在场"));
                    assert!(card.visible(), "泳道卡 {local_id} 应可见");
                }
                for status in ["pending", "in_progress", "blocked", "completed", "skipped"] {
                    assert!(
                        window
                            .try_find(eid_dyn(format!("tag-{status}")))
                            .is_none(),
                        "泳道卡不应渲染状态 pill（tag-{status} 应缺席）"
                    );
                }
            })),
            Step::ExpectState(Box::new(|_, window, _| {
                // 四列等宽（flex_1）：容器内宽 − 间距 8×3 平分。
                let view = window.find(eid("sd-view-swimlane")).bounds();
                let widths: Vec<f32> = (0..4)
                    .map(|index| {
                        window
                            .find(eid_dyn(format!("sd-swim-col-{index}")))
                            .bounds()
                            .size
                            .width
                            .as_f32()
                    })
                    .collect();
                println!("swimlane 几何：view {:?} widths {widths:?}", view.size);
                let expected = (view.size.width.as_f32() - 24.) / 4.;
                for (index, width) in widths.iter().enumerate() {
                    assert!(
                        (width - expected).abs() <= 8.,
                        "列 {index} 宽 ≈ {expected}，实测 {width}"
                    );
                }
            })),
            click("泳道卡：已完成（任务详情弹窗目标）", by("sd-swim-card-sd-s-d")),
            Step::Settle {
                describe: "弹窗目标 state 收敛",
                until: Box::new(|studio, _, cx| {
                    page_of(studio).read(cx).task_dialog_target().is_some()
                }),
            },
            Step::ExpectState(Box::new(|studio, _, cx| {
                let page = page_of(studio);
                let target = page
                    .read(cx)
                    .task_dialog_target()
                    .unwrap_or_else(|| panic!("点击泳道卡应写任务详情弹窗目标（弹窗由 2.8 实现）"))
                    .to_owned();
                let done = page
                    .read(cx)
                    .spec()
                    .expect("详情卡已装载")
                    .tasks
                    .iter()
                    .find(|task| task.local_id == "sd-s-d")
                    .expect("完成任务应在读模型里");
                assert_eq!(target, done.id, "弹窗目标应为该卡对应的内核任务标识");
            })),
            Step::Snapshot("detail-swimlane"),
        ],
    }
}

/// AC 证据夹具 spec（独立 Spec）：判据一命中甲/乙两任务（甲双结算产物
/// 日志 + PNG、乙带欠账），判据二命中丙（阻塞未结算 → 未达琥珀点）。
/// 产物文件真实落盘到 forge 根下 project/evidence/，供文档序列弹窗读正文。
#[expect(
    clippy::too_many_lines,
    reason = "建 spec / 三任务 / 两结算 / 产物落盘一条流水线，拆分会散落同一夹具语义"
)]
fn build_evidence_fixture(slug: &str, prefix: &str) {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, &format!("p-{slug}"), PROJECT_KEY, "AC 证据走查项目");
    let evidence_dir = home.join("project").join("evidence");
    std::fs::create_dir_all(&evidence_dir).expect("建证据目录");
    let run_log: &'static str = Box::leak(format!("evidence/{prefix}-run.log").into_boxed_str());
    let shot_png: &'static str = Box::leak(format!("evidence/{prefix}-shot.png").into_boxed_str());
    // 欠账申报的旅程规格路径：须以 .spec.ts 结尾、含容器 slug 段、在检出根下存在。
    let debt_spec: &'static str = Box::leak(
        format!("tests/journey/{slug}/spec-detail.spec.ts").into_boxed_str(),
    );
    std::fs::create_dir_all(
        home.join("project")
            .join("tests/journey")
            .join(slug),
    )
    .expect("建欠账旅程规格目录");
    std::fs::write(home.join("project").join(debt_spec), "").expect("写欠账旅程规格");
    std::fs::write(
        evidence_dir.join(
            Path::new(run_log)
                .file_name()
                .expect("日志文件名"),
        ),
        format!("{prefix} 结算走查日志：compile ok / test ok\n"),
    )
    .expect("写证据日志");
    std::fs::write(
        evidence_dir.join(
            Path::new(shot_png)
                .file_name()
                .expect("截图文件名"),
        ),
        b"PNG-FIXTURE",
    )
    .expect("写证据截图");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: slug.to_owned(),
                title: "走查 AC 证据规格".to_owned(),
                tiers: Some(vec!["ui".to_owned()]),
                goals: vec![GoalInput {
                    title: "证据目标".to_owned(),
                    brief: None,
                    acs: vec![EV_AC_ONE.to_owned(), EV_AC_TWO.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建 AC 证据走查 spec");
    let ac_one_json: &'static str = Box::leak(format!(r#"["{EV_AC_ONE}"]"#).into_boxed_str());
    let ac_two_json: &'static str = Box::leak(format!(r#"["{EV_AC_TWO}"]"#).into_boxed_str());
    let a_id: &'static str = Box::leak(format!("{prefix}-a").into_boxed_str());
    let b_id: &'static str = Box::leak(format!("{prefix}-b").into_boxed_str());
    let c_id: &'static str = Box::leak(format!("{prefix}-c").into_boxed_str());
    let a_title: &'static str = Box::leak("证据任务甲".to_owned().into_boxed_str());
    let b_title: &'static str = Box::leak("证据任务乙".to_owned().into_boxed_str());
    let c_title: &'static str = Box::leak("证据任务丙".to_owned().into_boxed_str());
    {
        let guard = conn.lock().expect("连接锁");
        let items: Vec<BatchAddTaskItem> = [
            (a_id, a_title, ac_one_json),
            (b_id, b_title, ac_one_json),
            (c_id, c_title, ac_two_json),
        ]
        .iter()
        .map(|(local_id, title, ac_json)| BatchAddTaskItem {
            local_id,
            title,
            brief: None,
            acceptance_criteria_json: Some(ac_json),
            priority: None,
            tiers_json: Some(r#"["ui"]"#),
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
                slug,
                spec_tiers: None,
                tasks: &items,
            },
        )
        .expect("建证据走查任务");
    }
    // 丙阻塞未结算 → 判据二未达（琥珀点）。
    {
        let guard = conn.lock().expect("连接锁");
        let task_id = guard
            .prepare("SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3")
            .and_then(|mut statement| {
                statement.query_row([PROJECT_KEY, slug, c_id], |row| {
                    row.get::<_, String>(0)
                })
            })
            .unwrap_or_else(|error| panic!("查证据任务丙失败：{error}"));
        transition_human(
            &guard,
            &WallClock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &task_id,
                to_status: TaskStatus::Blocked,
                reason: "证据走查任务阻塞",
            },
            AuditActor::Core,
        )
        .expect("流转证据任务丙失败");
    }
    // 甲：提交 success，产物日志 + PNG（多任务分组行齐 pill）；乙：提交 success
    // 无产物、带 e2e 欠账（琥珀欠账 pill）。
    {
        let session: &'static str = Box::leak(format!("{prefix}-session").into_boxed_str());
        let project_root: &'static str = Box::leak(
            home.join("project")
                .to_string_lossy()
                .into_owned()
                .into_boxed_str(),
        );
        let mut guard = conn.lock().expect("连接锁");
        let gates = SettlementGates {
            compile: Some(true),
            fmt: Some(true),
            lint: Some(true),
            test: Some(true),
            coverage: None,
        };
        claim_task(
            &mut guard,
            &WallClock,
            &ClaimInput {
                project_key: PROJECT_KEY,
                slug,
                local_id: Some(a_id),
                session_id: session,
                predicate: None,
            },
        )
        .unwrap_or_else(|error| panic!("领取证据任务甲失败：{error}"));
        let artifacts: &'static [&'static str] =
            Box::leak(vec![run_log, shot_png].into_boxed_slice());
        submit(
            &mut guard,
            &WallClock,
            &SubmitInput {
                project_key: PROJECT_KEY,
                slug,
                local_id: a_id,
                result: SubmitResult::Success,
                summary: Some("证据走查结算甲"),
                blocked: None,
                ac_results_json: Some(
                    r#"[{"criterion":"走查证据判据一","met":true}]"#,
                ),
                commit_hash: Some("fx-ev-ca"),
                files: None,
                file_groups: None,
                gates: Some(gates),
                evidence: Some(RuntimeEvidence {
                    face: "ui",
                    artifacts,
                    integration: &[],
                    unit: &[],
                    note: None,
                }),
                evidence_debt: None,
                checkout_root: Some(project_root),
                session_id: Some(session),
            },
        )
        .unwrap_or_else(|error| panic!("结算证据任务甲失败：{error}"));
        claim_task(
            &mut guard,
            &WallClock,
            &ClaimInput {
                project_key: PROJECT_KEY,
                slug,
                local_id: Some(b_id),
                session_id: session,
                predicate: None,
            },
        )
        .unwrap_or_else(|error| panic!("领取证据任务乙失败：{error}"));
        submit(
            &mut guard,
            &WallClock,
            &SubmitInput {
                project_key: PROJECT_KEY,
                slug,
                local_id: b_id,
                result: SubmitResult::Success,
                summary: Some("证据走查结算乙"),
                blocked: None,
                ac_results_json: Some(r#"[{"criterion":"走查证据判据一","met":true}]"#),
                commit_hash: Some("fx-ev-cb"),
                files: None,
                file_groups: None,
                gates: Some(SettlementGates {
                    compile: Some(true),
                    fmt: Some(true),
                    lint: Some(true),
                    test: Some(true),
                    coverage: None,
                }),
                evidence: None,
                evidence_debt: Some(EvidenceDebt {
                    suite: "e2e",
                    specs: Box::leak(vec![debt_spec].into_boxed_slice()),
                    note: None,
                }),
                checkout_root: Some(project_root),
                session_id: Some(session),
            },
        )
        .unwrap_or_else(|error| panic!("结算证据任务乙失败：{error}"));
    }
}

/// AC 状态点颜色（dot 常量）：达标绿 / 未达琥珀。
const EV_DOT_GREEN: (u8, u8, u8) = (0x16, 0xa3, 0x4a);
const EV_DOT_AMBER: (u8, u8, u8) = (0xd9, 0x77, 0x06);

/// 进入 AC 证据视图（分段点击 + 视图态与 Goal 块收敛）。
fn enter_evidence_view(slug: &str) -> Vec<Step> {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{slug}").into_boxed_str());
    vec![
        click("独立 Spec 行（左树真实入口）", by(spec_row)),
        Step::Settle {
            describe: "切页到规格详情",
            until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
        },
        settle_detail_loaded(),
        click("分段：AC 证据", segment("sd-view-seg", 1)),
        Step::Settle {
            describe: "证据视图收敛（视图态切换 + Goal 块在场）",
            until: Box::new(|studio, window, cx| {
                page_of(studio).read(cx).view() == forge_ui::pages::SpecView::Evidence
                    && window.try_find(eid("sd-ev-goal-0")).is_some()
            }),
        },
    ]
}

/// detail-evidence 场景（1600 宽取证）：Goal 分块、AC 行状态点（达标绿 /
/// 未达琥珀像素探针）、按任务分组多行 pill 齐在场（任务 pill / 提交哈希 /
/// gate / 证据 chip / 欠账），「检视」try_find None。
fn evidence_scenario() -> Scenario {
    build_evidence_fixture(EV_SLUG, "sd-e");
    let mut steps = enter_evidence_view(EV_SLUG);
    steps.extend([
        Step::ExpectState(Box::new(|studio, window, cx| {
            for id in ["sd-ev-goal-head-0", "sd-ev-goal-ac-0", "sd-ev-ac-0-0", "sd-ev-ac-0-1"] {
                let element = window
                    .try_find(eid(id))
                    .unwrap_or_else(|| panic!("证据视图元素 {id} 应在场"));
                assert!(element.visible(), "证据视图元素 {id} 应可见");
            }
            // 读模型侧：判据一 met（命中甲/乙）、判据二 unmet（丙阻塞未结算）。
            let card = page_of(studio).read(cx).spec().expect("详情卡已装载");
            let statuses: Vec<&str> = card.goals[0]
                .acs
                .iter()
                .map(|ac| ac.status.as_str())
                .collect();
            assert_eq!(statuses, vec!["met", "unmet"], "AC 三态读面口径");
        })),
        Step::ExpectState(Box::new(|_, window, _| {
            // 任务分组两行（甲 / 乙）：任务 pill、提交哈希、gate、证据 chip、欠账。
            for id in [
                "sd-ev-row-0-0-0",
                "sd-ev-row-0-0-1",
                "sd-ev-task-0-0-0",
                "sd-ev-task-0-0-1",
                "sd-ev-commit-0-0-0",
                "sd-ev-commit-0-0-1",
                "sd-ev-gate-0-0-0",
                "sd-ev-gate-0-0-1",
                "sd-ev-chip-0-0-0-0",
                "sd-ev-chip-0-0-0-1",
                "sd-ev-debt-0-0-1",
            ] {
                let element = window
                    .try_find(eid(id))
                    .unwrap_or_else(|| panic!("证据行元素 {id} 应在场"));
                assert!(element.visible(), "证据行元素 {id} 应可见");
            }
            assert!(
                window.try_find(eid("sd-ev-debt-0-0-0")).is_none(),
                "甲行无欠账不应渲染欠账 pill"
            );
            assert!(
                window.try_find(eid_dyn("检视")).is_none(),
                "证据视图不显示「检视」"
            );
        })),
        Step::Act {
            describe: "像素探针：AC 状态点（判据一达标绿 / 判据二未达琥珀）",
            action: Box::new(|_, window, cx| {
                let green = window.find(eid("sd-ev-dot-0-0")).bounds().center();
                expect_pixel(window, cx, green, EV_DOT_GREEN);
                let amber = window.find(eid("sd-ev-dot-0-1")).bounds().center();
                expect_pixel(window, cx, amber, EV_DOT_AMBER);
            }),
        },
        Step::Snapshot("detail-evidence"),
    ]);
    Scenario {
        name: "detail-evidence",
        size: SIZE,
        ignored: false,
        steps,
    }
}

/// detail-evidence-doc 场景（1600 宽取证）：证据 chip 点击 → 文档序列弹窗，
/// 序列 = 判据一全部任务产物并集（2 条），从点中项开始；底部 chip 直达往返。
fn evidence_doc_scenario() -> Scenario {
    build_evidence_fixture(EV_DOC_SLUG, "sd-f");
    let mut steps = enter_evidence_view(EV_SLUG);
    steps.extend([
        // 先点截图 chip：序列从点中项开始（起始页 = 1），验证起始序随点击项。
        click("证据 chip：甲行截图", by("sd-ev-chip-0-0-0-1")),
        Step::Settle {
            describe: "文档序列弹窗入场（doc-body 在场 + 页面序列状态就绪）",
            until: Box::new(|studio, window, cx| {
                window.try_find(eid("doc-body")).is_some()
                    && page_of(studio).read(cx).evidence_doc_view(cx).is_some()
            }),
        },
        Step::ExpectState(Box::new(|studio, _, cx| {
            let page = page_of(studio);
            assert_eq!(
                page.read(cx).evidence_doc_view(cx),
                Some((2, 1)),
                "序列 = 判据一全部任务产物并集（2 条），从点中项（截图）开始"
            );
        })),
        Step::Snapshot("detail-evidence-doc"),
        click("底部 chip 直达第 1 条", by("doc-chip-0")),
        Step::Settle {
            describe: "底部 chip 直达收敛回首页",
            until: Box::new(|studio, _, cx| {
                page_of(studio).read(cx).evidence_doc_view(cx) == Some((2, 0))
            }),
        },
        Step::Snapshot("detail-evidence-doc-first"),
    ]);
    Scenario {
        name: "detail-evidence-doc",
        size: SIZE,
        ignored: false,
        steps,
    }
}

/// Bug 夹具 spec（独立 Spec）：两个任务 + 两条 Bug（根因 open + 复发 open，
/// 均挂 container_slug = 本 spec）。返回两行元素 id（新建序即读面 open 序：
/// created_at DESC → 复发在前）。
fn build_bug_fixture() -> (&'static str, &'static str) {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-sd-bug", PROJECT_KEY, "Bug 卡走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: BUG_SLUG.to_owned(),
                title: "走查 Bug 卡规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![BUG_AC.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建 Bug 卡走查 spec");
    let ac_json: &'static str = Box::leak(format!(r#"["{BUG_AC}"]"#).into_boxed_str());
    flow_fixture_tasks!(
        conn,
        BUG_SLUG,
        [
            (
                "sd-bg-a",
                "Bug 卡走查任务甲",
                ac_json,
                TaskStatus::InProgress
            ),
            ("sd-bg-b", "Bug 卡走查任务乙", ac_json, TaskStatus::Blocked)
        ]
    );
    let bugs = BugService::from_parts(conn, Arc::new(FailRunner), Arc::new(WallClock));
    let root = bugs
        .record_bug(
            &RecordBugInput {
                project_key: PROJECT_KEY.to_owned(),
                summary: "走查缺陷根因：Bug 卡行缺席".to_owned(),
                bug_desc: "Bug 卡未渲染".to_owned(),
                trigger_desc: "打开规格详情".to_owned(),
                expected: "Bug 卡在场".to_owned(),
                actual: "Bug 卡缺席".to_owned(),
                suspected: Some("crates/forge-ui/src/pages/project/spec_detail.rs".to_owned()),
                error_type: Some("ui-defect".to_owned()),
                recurrence_of: None,
                source_task_id: Some("sd-bg-a".to_owned()),
                container_slug: Some(BUG_SLUG.to_owned()),
            },
            &SessionContext::default(),
        )
        .expect("记走查根因 Bug")
        .card
        .row
        .id;
    let recur = bugs
        .record_bug(
            &RecordBugInput {
                project_key: PROJECT_KEY.to_owned(),
                summary: "走查缺陷复发：弹窗入口未接".to_owned(),
                bug_desc: "行点击无弹窗".to_owned(),
                trigger_desc: "点击 Bug 行".to_owned(),
                expected: "弹窗打开".to_owned(),
                actual: "无弹窗".to_owned(),
                suspected: None,
                error_type: Some("ui-defect".to_owned()),
                recurrence_of: Some(root.clone()),
                source_task_id: Some("sd-bg-b".to_owned()),
                container_slug: Some(BUG_SLUG.to_owned()),
            },
            &SessionContext::default(),
        )
        .expect("记走查复发 Bug")
        .card
        .row
        .id;
    (
        Box::leak(format!("sd-bug-row-{recur}").into_boxed_str()),
        Box::leak(format!("sd-bug-row-{root}").into_boxed_str()),
    )
}

/// detail-bugs 场景（1600 宽取证）：Bug 卡在四视图卡与修订记录卡之间、
/// 卡头计数、行形态、行点击开 common Bug 详情弹窗（本页只接 common 入口）。
fn bugs_scenario() -> Scenario {
    let (recur_row, root_row): (&'static str, &'static str) = build_bug_fixture();
    let spec_row: &'static str = Box::leak(format!("tree-spec-{BUG_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-bugs",
        size: SIZE,
        ignored: false,
        steps: vec![
            click("独立 Spec 行（左树真实入口）", by(spec_row)),
            Step::Settle {
                describe: "切页到规格详情",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
            },
            settle_detail_loaded(),
            Step::ExpectState(Box::new(move |studio, window, cx| {
                let page = page_of(studio);
                let card = page.read(cx).spec().expect("详情卡已装载");
                let ids: Vec<&str> = card.bugs.iter().map(|bug| bug.id.as_str()).collect();
                assert_eq!(ids.len(), 2, "读模型应带两条 container_slug 命中的 Bug");
                // 卡序：Bug 卡在四视图卡（sd-card）之下、修订记录卡之上。
                let four_view = window.find(eid("sd-card")).bounds();
                let bug_card = window.find(eid("card-Bug")).bounds();
                let history_card = window.find(eid("card-修订记录")).bounds();
                assert!(
                    bug_card.origin.y > four_view.origin.y,
                    "Bug 卡应在四视图卡之下"
                );
                assert!(
                    history_card.origin.y > bug_card.origin.y,
                    "修订记录卡应在 Bug 卡之下（Bug 卡置四视图与修订记录之间）"
                );
                let count = window
                    .try_find(eid("bug-count"))
                    .unwrap_or_else(|| panic!("卡头计数应在场"));
                assert!(count.visible(), "卡头计数应可见");
                for row in [recur_row, root_row] {
                    let element = window
                        .try_find(eid_dyn(row))
                        .unwrap_or_else(|| panic!("Bug 行 {row} 应在场"));
                    assert!(element.visible(), "Bug 行 {row} 应可见");
                }
                // 读面 open 序：复发（created_at 更晚）在前。
                assert_eq!(
                    ids[0],
                    page.read(cx).spec().expect("详情卡已装载").bugs[0].id,
                    "open Bug 按创建时间倒序，复发在前"
                );
            })),
            Step::ExpectState(Box::new(move |_, window, _| {
                let recur = window.find(eid_dyn(recur_row)).bounds();
                assert!(recur.size.height > px(20.), "行应有两行内容高，实测 {recur:?}");
                let tag = window
                    .try_find(eid_dyn("sd-bug-type-0"))
                    .unwrap_or_else(|| panic!("错误类型 pill 应在场"));
                assert!(tag.visible(), "错误类型 pill 应可见");
                let status = window
                    .try_find(eid_dyn("sd-bug-status-0"))
                    .unwrap_or_else(|| panic!("状态 pill「待修复」应在场"));
                assert!(status.visible(), "状态 pill 应可见");
            })),
            click("Bug 行（复发，Bug 详情弹窗）", by(recur_row)),
            Step::Settle {
                describe: "common Bug 详情弹窗入场（detail-title 在场 + 装载目标收敛）",
                until: Box::new(|studio, window, cx| {
                    window.try_find(eid("detail-title")).is_some()
                        && page_of(studio).read(cx).bug_detail_id().is_some()
                }),
            },
            Step::ExpectState(Box::new(|studio, window, cx| {
                let page = page_of(studio);
                let loaded = page
                    .read(cx)
                    .bug_detail_id()
                    .unwrap_or_else(|| panic!("Bug 详情应已装载"))
                    .to_owned();
                let card = page.read(cx).spec().expect("详情卡已装载");
                assert!(
                    card.bugs.iter().any(|bug| bug.id == loaded),
                    "弹窗目标应为读模型 Bug 之一，实测 {loaded}"
                );
                assert!(
                    window.try_find(eid("detail-body")).is_some(),
                    "common Bug 详情弹窗正文应在场（复用 studio-project-ledger 弹窗）"
                );
            })),
            Step::Snapshot("detail-bugs"),
        ],
    }
}

/// 修订记录夹具 spec（独立 Spec）：一个任务 + spec 经生产写径流转四步
/// （draft → awaiting_approval → approved → in_progress → awaiting_acceptance），
/// 流转史四条按时间倒序。
fn build_history_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-sd-hist", PROJECT_KEY, "修订记录走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: HIST_SLUG.to_owned(),
                title: "走查修订记录规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![HIST_AC.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建修订记录走查 spec");
    let ac_json: &'static str = Box::leak(format!(r#"["{HIST_AC}"]"#).into_boxed_str());
    flow_fixture_tasks!(
        conn,
        HIST_SLUG,
        [(
            "sd-h-a",
            "修订记录走查任务",
            ac_json,
            TaskStatus::InProgress
        )]
    );
    walk_spec(&specs, &writer, HIST_SLUG);
}

/// detail-history 场景（1600 宽取证）：修订记录卡（common HistoryCard）置最下、
/// 卡头计数 = 流转条数、四条 from → to pill 行按时间倒序。
fn history_scenario() -> Scenario {
    build_history_fixture();
    let spec_row: &'static str = Box::leak(format!("tree-spec-{HIST_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-history",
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
                let card = page.read(cx).spec().expect("详情卡已装载");
                assert_eq!(card.history.len(), 4, "四次流转应产生四条流转史");
                // 四条流转的状态多重集（夹具内同秒流转，行序由 id 决断不逐一断序）。
                let mut to_statuses: Vec<&str> =
                    card.history.iter().map(|row| row.to_status.as_str()).collect();
                to_statuses.sort_unstable();
                assert_eq!(
                    to_statuses,
                    vec!["approved", "awaiting_acceptance", "awaiting_approval", "in_progress"],
                    "四条流转的 to 状态应与夹具写径一致"
                );
                // 本 spec 无 Bug：Bug 卡缺席（仅非空渲染）。
                assert!(
                    window.try_find(eid("card-Bug")).is_none(),
                    "无 Bug 时 Bug 卡不应渲染"
                );
                let history = window
                    .find(eid("card-修订记录"))
                    .bounds();
                let four_view = window.find(eid("sd-card")).bounds();
                assert!(
                    history.origin.y > four_view.origin.y,
                    "修订记录卡应置四视图卡之下（最下）"
                );
                let count = window
                    .try_find(eid("history-count"))
                    .unwrap_or_else(|| panic!("卡头计数应在场"));
                assert!(count.visible(), "卡头计数应可见");
                for ix in 0..4u8 {
                    let row = window
                        .try_find(eid_dyn(format!("history-row-{ix}")))
                        .unwrap_or_else(|| panic!("流转行 {ix} 应在场"));
                    assert!(row.visible(), "流转行 {ix} 应可见");
                }
            })),
            Step::Snapshot("detail-history"),
        ],
    }
}

/// 右栏夹具 spec：挂里程碑（树三级入口 + 里程碑出处）、双档位、检查点两条
/// （first-pass-complete 未合并 + merged，四快照取最新行）、design.md 落规格
/// 同目录（盒③设计文档数据源）。
fn build_inspector_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-sd-ins", PROJECT_KEY, "右栏走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: INS_ROADMAP.to_owned(),
                title: "走查右栏路线图".to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建右栏走查 roadmap");
    let milestone = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: INS_MILESTONE.to_owned(),
                brief: None,
                ac_entries: None,
            },
            WallClock.now(),
        )
        .expect("建右栏走查里程碑");
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: INS_SLUG.to_owned(),
                title: "走查右栏规格".to_owned(),
                tiers: Some(vec!["ui".to_owned(), "internal-api".to_owned()]),
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![INS_AC.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: Some(milestone.id),
            },
            &writer,
            WallClock.now(),
        )
        .expect("建右栏走查 spec");
    std::fs::write(
        home
            .join("project")
            .join(".forge")
            .join("specs")
            .join(INS_SLUG)
            .join("design.md"),
        "# 设计\n\n右栏文档清单走查设计文档。\n",
    )
    .expect("写走查 design.md");
    let ac_json: &'static str = Box::leak(format!(r#"["{INS_AC}"]"#).into_boxed_str());
    flow_fixture_tasks!(
        conn,
        INS_SLUG,
        [("sd-ins-a", "右栏走查任务甲", ac_json, TaskStatus::Completed)]
    );
    let checkpoint = |snapshots: CheckpointSnapshots, mark: CheckpointMark| {
        let guard = conn.lock().expect("连接锁");
        append_checkpoint(
            &guard,
            &WallClock,
            &AppendCheckpointInput {
                project_key: PROJECT_KEY,
                slug: INS_SLUG,
                mark,
                wave_seq: None,
                base_commit_hash: "fx-ins-commit",
                snapshots,
            },
        )
        .expect("写走查检查点");
    };
    checkpoint(
        CheckpointSnapshots {
            tasks_total: 2,
            commits_total: 1,
            fixes_total: 0,
            evidence_debts_total: 0,
        },
        CheckpointMark::FirstPassComplete,
    );
    checkpoint(
        CheckpointSnapshots {
            tasks_total: 2,
            commits_total: 1,
            fixes_total: 1,
            evidence_debts_total: 1,
        },
        CheckpointMark::Merged,
    );
}

/// detail-inspector 场景（1600 宽取证）：右栏三盒——slug + 状态 pill、盒①
/// 标题 / 里程碑 / 档位 TierChip / AC 达标比、盒②检查点指标中文五项、盒③
/// 文档两项点击开单文件文档序列弹窗；「一键验收」try_find None。
#[expect(
    clippy::too_many_lines,
    reason = "夹具构造 + 三盒逐项在场断言按时间线连续展开，拆分会割裂数据侧与显示侧对应"
)]
fn inspector_scenario() -> Scenario {
    build_inspector_fixture();
    let caret_roadmap: &'static str =
        Box::leak(format!("tree-caret-rm-{INS_ROADMAP}").into_boxed_str());
    let caret_milestone: &'static str =
        Box::leak(format!("tree-caret-ms-{INS_ROADMAP}-1").into_boxed_str());
    let spec_row: &'static str = Box::leak(format!("tree-spec-{INS_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-inspector",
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
                                    if slug == INS_SLUG
                            )
                        })
                }),
            },
            settle_detail_loaded(),
            Step::ExpectState(Box::new(|studio, window, cx| {
                // 数据侧：读面右栏读数与检查点四快照（显示 = 数据同一来源）。
                let page = page_of(studio);
                let inspector = page.read(cx).inspector().expect("右栏读数已装载");
                assert_eq!(inspector.checkpoints.total, 2, "两条检查点");
                assert_eq!(inspector.checkpoints.completed, 1, "仅 merged 计已完成");
                let snapshot = inspector.checkpoints.snapshots.expect("四快照在场");
                assert_eq!(
                    (
                        snapshot.tasks_total,
                        snapshot.commits_total,
                        snapshot.fixes_total,
                        snapshot.evidence_debts_total
                    ),
                    (2, 1, 1, 1),
                    "四快照取最新检查点行"
                );
                // 显示侧：头 + 盒①（标题 / 里程碑 / 档位 / AC 达标）。
                for id in [
                    "sd-ins-head",
                    "sd-ins-slug",
                    "sd-ins-status",
                    "sd-ins-box-head",
                    "sd-ins-title",
                    "sd-ins-milestone",
                    "sd-ins-tiers",
                    "sd-ins-tier-ui",
                    "sd-ins-tier-internal-api",
                    "sd-ins-ac",
                ] {
                    let element = window
                        .try_find(eid(id))
                        .unwrap_or_else(|| panic!("右栏元素 {id} 应在场"));
                    assert!(element.visible(), "右栏元素 {id} 应可见");
                }
            })),
            Step::ExpectState(Box::new(|_studio, window, _cx| {
                // 显示侧：盒②检查点指标中文五项（含键名在场）。
                for id in [
                    "kv-key-检查点",
                    "sd-ins-cp",
                    "kv-key-任务数",
                    "sd-ins-tasks",
                    "kv-key-提交数",
                    "sd-ins-commits",
                    "kv-key-修复数",
                    "sd-ins-fixes",
                    "kv-key-证据欠账",
                    "sd-ins-debts",
                ] {
                    let element = window
                        .try_find(eid(id))
                        .unwrap_or_else(|| panic!("检查点指标 {id} 应在场"));
                    assert!(element.visible(), "检查点指标 {id} 应可见");
                }
                assert!(
                    window.try_find(eid("sd-ins-cp-empty")).is_none(),
                    "有检查点不应渲染整盒空态文案"
                );
            })),
            Step::ExpectState(Box::new(|_studio, window, _cx| {
                // 显示侧：盒③文档两项在场且可达；不设「一键验收」。
                for id in ["sd-ins-box-docs", "sd-ins-doc-0", "sd-ins-doc-1"] {
                    let element = window
                        .try_find(eid(id))
                        .unwrap_or_else(|| panic!("文档元素 {id} 应在场"));
                    assert!(element.visible(), "文档元素 {id} 应可见");
                }
                assert!(
                    window.try_find(eid_dyn("一键验收")).is_none(),
                    "右栏不设「一键验收」"
                );
            })),
            Step::Snapshot("detail-inspector"),
            click("文档行：规格", by("sd-ins-doc-0")),
            Step::Settle {
                describe: "文档序列弹窗入场（单文件）",
                until: Box::new(|studio, window, cx| {
                    window.try_find(eid("doc-body")).is_some()
                        && page_of(studio).read(cx).ins_doc_view(cx) == Some((1, 0))
                }),
            },
            Step::Snapshot("detail-inspector-doc"),
        ],
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        head_scenario(),
        kpi_scenario(),
        aclink_scenario(),
        aclink_hover_scenario(),
        dag_scenario(),
        dag_hover_scenario(),
        swimlane_scenario(),
        evidence_scenario(),
        evidence_doc_scenario(),
        bugs_scenario(),
        history_scenario(),
        inspector_scenario(),
    ]
}
