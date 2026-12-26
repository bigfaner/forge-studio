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
use forge_ui::pages::project::detail_data::{DagWire, KpiKind, ac_link_wire, dag_task_wire};
use forge_ui::pages::project::spec_detail::SpecDetailPage;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{App, ElementId, Pixels, SharedString, Size, Window, point, px};

use crate::harness::{
    Anchor, Expect, Scenario, Step, click as click_at, expect_pixel, segment, settle_when,
};
use crate::scenarios::support::{
    assert_same_row, click, find_last, fixture_act, text_under,
};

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
const SWIM_EMPTY_SLUG: &str = "sd-swim-empty";

const EXPAND_SLUG: &str = "sd-expand";
const EXPAND_TASKS: usize = 25;

const MEMO_SLUG: &str = "sd-memo";
const STICKY_SLUG: &str = "sd-sticky";
const STICKY_TASKS: usize = 25;

const FOLD_SLUG: &str = "sd-fold";

const EV_SLUG: &str = "sd-ev";
const EV_DOC_SLUG: &str = "sd-ev-doc";
/// 判据一用长文本：在证据视图容器内折成多行，供编号居中（±2px）bounds 断言。
const EV_AC_ONE: &str = "走查证据判据一是证据行编号居中走查用的长判据文本：判据正文折成多行时编号 chip 应与正文块竖直中点对齐、容差两像素，本句重复以凑足折行长度——甲乙丙丁戊己庚辛壬癸子丑寅卯辰巳午未申酉戌亥再来一遍甲乙丙丁戊己庚辛壬癸。";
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
/// AC 连线默认灰（theme::wire::IDLE）。
const WIRE_IDLE_RGB: (u8, u8, u8) = (0xcb, 0xd5, 0xe1);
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
            timed_out: false,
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

/// spec 经生产写径流转至待验收，逐条携带说明（空串 = 无说明边）。
fn walk_spec_noted(specs: &SpecService, writer: &FsDocWriter, slug: &str, notes: [&str; 4]) {
    for (to, note) in [
        (SpecStatus::AwaitingApproval, notes[0]),
        (SpecStatus::Approved, notes[1]),
        (SpecStatus::InProgress, notes[2]),
        (SpecStatus::AwaitingAcceptance, notes[3]),
    ] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: PROJECT_KEY.to_owned(),
                    slug: slug.to_owned(),
                    to,
                    note: (!note.is_empty()).then(|| note.to_owned()),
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

/// 泳道卡元素 id：`sd-swim-card-{local_id}`。
fn swim_card(local_id: &str) -> ElementId {
    eid_dyn(SharedString::from(format!("sd-swim-card-{local_id}")))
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
    let caret_roadmap: &'static str =
        Box::leak(format!("tree-caret-rm-{HEAD_ROADMAP}").into_boxed_str());
    let caret_milestone: &'static str =
        Box::leak(format!("tree-caret-ms-{HEAD_ROADMAP}-1").into_boxed_str());
    let spec_row: &'static str = Box::leak(format!("tree-spec-{HEAD_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-head",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造详情页头夹具", &[], build_head_fixture)];
            steps.extend(expand_standalone_zone(caret_roadmap));
            steps.extend(vec![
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
                // 页首状态胶囊显示词表中文（夹具态 = awaiting_acceptance；
                // 状态胶囊只在页头，右栏不重复）。
                let pill_text = text_under(window, "sd-status");
                assert_eq!(
                    pill_text, "待验收",
                    "状态胶囊应显示词表值「待验收」，实际「{pill_text}」"
                );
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
            ]);
            steps
        },
    }
}

/// detail-kpi-active 场景（1600 宽取证）：KPI 点击 → 过滤投影 + 选中态像素探针。
fn kpi_scenario() -> Scenario {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{KPI_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-kpi-active",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造 KPI 夹具", &[], build_kpi_fixture)];
            steps.extend(expand_standalone_specs(spec_row));
            steps.extend(vec![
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
            Step::ExpectState(Box::new(|studio, _, cx| {
                let page = page_of(studio);
                let (labels, edges) = page.read(cx).wire_probe(cx);
                assert_eq!(
                    labels,
                    vec!["AC-1.1".to_owned(), "sd-k-c".to_owned()],
                    "连线面只列 AC 节点与所选状态任务（仅 blocked 任务丙在场）"
                );
                assert_eq!(edges, 1, "阻塞筛选后剩 AC-1.1 → 丙 一条连线，实际 {edges}");
            })),
            Step::Act {
                describe: "像素探针：AC→阻塞任务连线中点取色（默认灰 #cbd5e1）",
                action: Box::new(|studio, window, cx| {
                    let (from, to) = aclink_edge_of_page(studio.read(cx), cx);
                    probe_aclink_edge(window, cx, from, to, WIRE_IDLE_RGB);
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
            ]);
            steps
        },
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
                key_decisions: &[],
                 notes: None,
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
        point(px(bounds.origin.x.as_f32() + dx), px(bounds.origin.y.as_f32() + dy)),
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
    let spec_row: &'static str = Box::leak(format!("tree-spec-{ACLINK_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-aclink",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造 AC 连线夹具", &[], || {
                build_aclink_fixture(ACLINK_SLUG, ACLINK_AC_ONE, ACLINK_AC_TWO, "sd-w");
            })];
            steps.extend(expand_standalone_specs(spec_row));
            steps.extend(vec![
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
                // 连线卡胶囊文本值（已达标/待达标/已完成/执行中/阻塞）由
                // detail_data 词表单测钉住；wire 卡内 Tag 无元素 id，走查只出图。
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
            ]);
            steps
        },
    }
}

/// detail-aclink-hover 场景（1600 宽取证）：悬浮任务卡 → 同 AC 兄弟同亮
/// （hl 背景 #f8fbff），父 AC 按来源状态亮（达标 hl-pass #f6fef9）。
fn aclink_hover_scenario() -> Scenario {
    let spec_row: &'static str =
        Box::leak(format!("tree-spec-{ACLINK_HOVER_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-aclink-hover",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造 AC 悬浮夹具", &[], || {
                build_aclink_fixture(
                    ACLINK_HOVER_SLUG,
                    ACLINK_AC_ONE,
                    ACLINK_AC_TWO,
                    "sd-w2",
                );
            })];
            steps.extend(expand_standalone_specs(spec_row));
            steps.extend(vec![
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
            ]);
            steps
        },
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
    expect_pixel(window, cx, point(x, y), expected);
}

/// 当前筛选投影的 AC 连线模型（与页面 sync_wire 同一装配入口）→ 首条边两端元素 id。
fn aclink_edge_of_page(studio: &Studio, cx: &App) -> (ElementId, ElementId) {
    let page = page_of(studio);
    let card = page.read(cx).spec().expect("详情卡已装载").clone();
    let tasks = page.read(cx).filtered().to_vec();
    let wire = ac_link_wire(&card, &tasks);
    let edge = wire.model.edges.first().copied().expect("AC 连线应装配");
    (
        eid_dyn(SharedString::from(format!("node-ac-{}", edge.from))),
        eid_dyn(SharedString::from(format!("node-task-{}", edge.to))),
    )
}

/// 二分连线中点取色：贝塞尔 `C 中点` 在 t=.5 恰过两端锚点的几何中点。
fn probe_aclink_edge(
    window: &mut Window,
    cx: &mut App,
    from: ElementId,
    to: ElementId,
    expected: (u8, u8, u8),
) {
    let from_box = window.find(from).bounds();
    let to_box = window.find(to).bounds();
    let mid = point(
        px(f32::midpoint(
            from_box.right().as_f32(),
            to_box.origin.x.as_f32(),
        )),
        px(f32::midpoint(
            from_box.origin.y.as_f32() + from_box.size.height.as_f32() / 2.,
            to_box.origin.y.as_f32() + to_box.size.height.as_f32() / 2.,
        )),
    );
    expect_pixel(window, cx, mid, expected);
}

/// detail-dag 场景（1600 宽取证）：DAG 分层行居中、节点 215 宽、单入单出竖边
/// 默认灰 1.15px（像素探针）、节点点击写任务详情弹窗目标。
#[expect(
    clippy::too_many_lines,
    reason = "到达 / 几何 / 边探针 / 点击写 state 四段断言一场景走完，拆分会散落同一步序"
)]
fn dag_scenario() -> Scenario {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{DAG_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-dag",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造 DAG 夹具", &[], || {
                build_dag_fixture(DAG_SLUG, "sd-dg");
            })];
            steps.extend(expand_standalone_specs(spec_row));
            steps.extend(vec![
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
            ]);
            steps
        },
    }
}

/// detail-dag-hover 场景（1600 宽取证）：悬浮丁（读面 rank 序首位 = node-task-1）
/// → 上游甲乙（完成 hl-pass）、丙（阻塞 hl-block）、下游戊亮；丁→戊下游边转蓝。
fn dag_hover_scenario() -> Scenario {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{DAG_HOVER_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-dag-hover",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造 DAG 悬浮夹具", &[], || {
                build_dag_fixture(DAG_HOVER_SLUG, "sd-dh");
            })];
            steps.extend(expand_standalone_specs(spec_row));
            steps.extend(vec![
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
                            point(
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
            ]);
            steps
        },
    }
}

/// 泳道夹具 spec（独立 Spec）：待开始（pending）+ skipped（其余状态归待开始）/
/// 执行中 / 阻塞 / 已完成各一，spec 停草稿。
fn build_swim_fixture() {    let home = catalog::forge_home();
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

/// 空泳道夹具 spec（独立 Spec）：待开始 / 执行中 / 已完成各一，阻塞列空。
fn build_swim_empty_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-sd-swim2", PROJECT_KEY, "空泳道走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: SWIM_EMPTY_SLUG.to_owned(),
                title: "走查空泳道规格".to_owned(),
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
        .expect("建空泳道走查 spec");
    let ac_json: &'static str = Box::leak(format!(r#"["{KPI_AC}"]"#).into_boxed_str());
    flow_fixture_tasks!(
        conn,
        SWIM_EMPTY_SLUG,
        [
            (
                "sd2-s-b",
                "空泳道执行任务",
                ac_json,
                TaskStatus::InProgress
            ),
            ("sd2-s-d", "空泳道完成任务", ac_json, TaskStatus::Completed)
        ]
    );
    {
        let guard = conn.lock().expect("连接锁");
        batch_add_tasks(
            &guard,
            &WallClock,
            &BatchAddTasksInput {
                project_key: PROJECT_KEY,
                slug: SWIM_EMPTY_SLUG,
                spec_tiers: None,
                tasks: std::slice::from_ref(&BatchAddTaskItem {
                    local_id: "sd2-s-a",
                    title: "空泳道待开始任务",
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
        .expect("建空泳道待开始任务");
    }
}

/// detail-swimlane-empty 场景：无任务的泳道收为一行头部——
/// 空列只渲染列头、高度一行、宽度让位给其它泳道。
fn swimlane_empty_scenario() -> Scenario {
    let spec_row: &'static str =
        Box::leak(format!("tree-spec-{SWIM_EMPTY_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-swimlane-empty",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造空泳道夹具", &[], build_swim_empty_fixture)];
            steps.extend(expand_standalone_specs(spec_row));
            steps.extend(vec![
                click("独立 Spec 行（左树真实入口）", by(spec_row)),
                Step::Settle {
                    describe: "切页到规格详情",
                    until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
                },
                settle_detail_loaded(),
                click("分段：泳道", segment("sd-view-seg", 3)),
                settle_when("泳道视图收敛", |studio, window, cx| {
                    page_of(studio).read(cx).view() == forge_ui::pages::SpecView::Swimlane
                        && window
                            .try_find(eid("sd-swim-col-2"))
                            .is_some_and(|element| element.visible())
                }),
                Step::ExpectState(Box::new(|studio, _, cx| {
                    let lanes = page_of(studio).read(cx).swimlane().expect("泳道投影已缓存");
                    let counts: [usize; 4] = lanes
                        .iter()
                        .map(Vec::len)
                        .collect::<Vec<_>>()
                        .try_into()
                        .expect("四列计数");
                    assert_eq!(counts, [1, 1, 0, 1], "阻塞列应为空泳道夹具");
                })),
                Step::ExpectState(Box::new(|_, window, _| {
                    let full = window.find(eid("sd-swim-col-0")).bounds();
                    let empty = window.find(eid("sd-swim-col-2")).bounds();
                    let header = window.find(eid("sd-swim-col-h-2")).bounds();
                    assert!(
                        empty.size.height <= header.size.height + px(2.),
                        "空泳道高度应 = 头部一行：列 {empty:?} 头 {header:?}"
                    );
                    assert!(
                        empty.size.height < full.size.height,
                        "空泳道应矮于有卡泳道：{empty:?} vs {full:?}"
                    );
                    assert!(
                        empty.size.width < full.size.width,
                        "空泳道宽度应让位给有卡泳道：{empty:?} vs {full:?}"
                    );
                })),
                Step::Snapshot("detail-swimlane-empty"),
            ]);
            steps
        },
    }
}

/// detail-swimlane 场景（1600 宽取证）：泳道四列在场（列头名称 + 计数）、
/// 卡片为简版 NodeCard（try_find 状态 pill 为 None）、点击写任务详情弹窗目标。
#[expect(
    clippy::too_many_lines,
    reason = "到达 / 四列在场与计数 / 简版卡形态 / 点击写 state 四段断言一场景走完，拆分会散落同一步序"
)]
fn swimlane_scenario() -> Scenario {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{SWIM_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-swimlane",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造泳道夹具", &[], build_swim_fixture)];
            steps.extend(expand_standalone_specs(spec_row));
            steps.extend(vec![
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
                // 共用卡：五张卡片在场；卡内状态 pill 取
                // 词表中文（wire_card：首行 local_id + 标题，次行专家 + pill）。
                for local_id in ["sd-s-a", "sd-s-b", "sd-s-c", "sd-s-d", "sd-s-e"] {
                    let card = window
                        .try_find(eid_dyn(format!("sd-swim-card-{local_id}")))
                        .unwrap_or_else(|| panic!("泳道卡 {local_id} 应在场"));
                    assert!(card.visible(), "泳道卡 {local_id} 应可见");
                }
                for word in ["待执行", "执行中", "阻塞", "已完成"] {
                    let tag = window
                        .try_find(ElementId::from(SharedString::from(format!("tag-{word}"))))
                        .unwrap_or_else(|| panic!("泳道卡状态胶囊 tag-{word} 应在场"));
                    assert!(
                        tag.visible() && tag.bounds().size.width > px(0.),
                        "泳道卡状态胶囊 {word} 应可见且有尺寸：bounds={:?}",
                        tag.bounds()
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
            ]);
            steps
        },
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
    // 幂等：detail-evidence 与 detail-evidence-doc 两场景都依赖 EV_SLUG 夹具，
    // 各自 Act 内懒播种时先建者赢，重复建 spec 会 expect 失败（shell 夹具同法）。
    {
        let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
        if SpecService::from_shared(Arc::clone(&conn))
            .find_spec(PROJECT_KEY, slug)
            .expect("查证据走查 spec 失败")
            .is_some()
        {
            return;
        }
    }
    crate::project_seed::seed_project_row(&home, &format!("p-{slug}"), PROJECT_KEY, "AC 证据走查项目");
    let evidence_dir = home.join("project").join("evidence");
    std::fs::create_dir_all(&evidence_dir).expect("建证据目录");
    let run_log: &'static str = Box::leak(format!("evidence/{prefix}-run.log").into_boxed_str());
    let shot_png: &'static str = Box::leak(format!("evidence/{prefix}-shot.png").into_boxed_str());
    // 源码组夹具（折叠断言）：只挂 EV_SLUG 甲任务产物，不影响 doc 场景序列。
    let src_rs: &'static str = Box::leak(format!("src/{prefix}-lib.rs").into_boxed_str());
    // 欠账申报的旅程规格路径：须以 .spec.ts 结尾、含容器 slug 段、在检出根下存在。
    let debt_spec: &'static str = Box::leak(
        format!("tests/journey/{slug}/spec-detail.spec.ts").into_boxed_str(),
    );
    std::fs::create_dir_all(
        home.join("project")
            .join("tests")
            .join("journey")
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
    // 源码组夹具落盘（submit 门校验 evidence artifacts 在盘）。
    std::fs::create_dir_all(home.join("project").join("src")).expect("建 src 目录");
    std::fs::write(
        home.join("project").join(src_rs),
        format!("// {prefix} 源码组夹具\n"),
    )
    .expect("写证据源码");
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
        let ac_results_one_json: String =
            format!(r#"[{{"criterion":"{EV_AC_ONE}","met":true}}]"#);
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
        let artifacts: &'static [&'static str] = if prefix == "sd-e" {
            Box::leak(vec![run_log, shot_png, src_rs].into_boxed_slice())
        } else {
            Box::leak(vec![run_log, shot_png].into_boxed_slice())
        };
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
                ac_results_json: Some(&ac_results_one_json),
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
            key_decisions: &[],
             notes: None,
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
                ac_results_json: Some(&ac_results_one_json),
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
            key_decisions: &[],
             notes: None,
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
    let mut steps = expand_standalone_specs(spec_row);
    steps.extend(vec![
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
    ]);
    steps
}

/// detail-evidence 场景（1600 宽取证）：Goal 分块、AC 行状态点（达标绿 /
/// 未达琥珀像素探针）、按任务分组多行 pill 齐在场（任务 pill / 提交哈希 /
/// gate / 证据 chip / 欠账），「检视」try_find None。
#[expect(
    clippy::too_many_lines,
    reason = "分块断言 / 状态点像素探针 / 分组行齐备 / 源码组折叠往返一场景走完，拆分会散落同一证据面口径"
)]
fn evidence_scenario() -> Scenario {
    let mut steps = vec![fixture_act("生产写径构造 AC 证据夹具", &[], || {
        build_evidence_fixture(EV_SLUG, "sd-e");
    })];
    steps.extend(enter_evidence_view(EV_SLUG));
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
            // 判据一正文确实折成多行（编号居中断言的成立前提）。
            let text = window.find(eid("sd-ev-text-0-0")).bounds();
            println!("证据行正文块：{text:?}");
            assert!(
                text.size.height >= px(30.),
                "判据一正文应折成多行，实测高度 {:?}",
                text.size.height
            );
        })),
        // 编号与状态点与正文首行顶对齐（top 差 < 1 逻辑像素）。
        Step::ExpectState(Box::new(|_, window, _| {
            let dot = window.find(eid("sd-ev-dot-0-0")).bounds();
            let num = window.find(eid("sd-ev-num-0-0")).bounds();
            let text = window.find(eid("sd-ev-text-0-0")).bounds();
            for (name, bounds) in [("编号", num), ("状态点", dot)] {
                assert!(
                    (bounds.origin.y - text.origin.y).abs() < px(1.),
                    "{name}应与正文首行顶对齐（top 差 < 1）：{bounds:?} vs {text:?}"
                );
            }
        })),
        Step::ExpectState(Box::new(|_, window, _| {
            // 任务分组两行（甲 / 乙）：任务 pill、提交哈希、gate、证据 chip、欠账。
            // chip 排序后甲行 chip-0 = 截图（图片组在前）、chip-1 = 日志；
            // 源码组默认折叠 → 只有「源码 1」开关，源码 chip 不在场。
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
            let toggle = window
                .try_find(eid("sd-ev-src-toggle-0-0-0"))
                .unwrap_or_else(|| {
                    let chip2 = window.try_find(eid("sd-ev-chip-0-0-0-2")).map(|e| e.bounds());
                    let chip1 = window.try_find(eid("sd-ev-chip-0-0-0-1")).map(|e| e.bounds());
                    println!("[ev-debug] chip1={chip1:?} chip2={chip2:?} toggle 缺席");
                    panic!("源码组折叠开关应在场")
                });
            assert!(toggle.visible(), "源码组折叠开关应可见");
            assert!(
                window.try_find(eid("sd-ev-chip-0-0-0-2")).is_none(),
                "源码组默认折叠：源码 chip 不应直接在场"
            );
            // ui-usage §8：四类元素标签——甲行（含产物）四类齐备，乙行（无产物）
            // 无「证据」标签；标签文本经快照 aria label 断言。
            let label_of = |id: &str| -> String {
                let id = eid_dyn(id.to_owned());
                window
                    .try_find(id)
                    .and_then(|snapshot| snapshot.label().map(str::to_owned))
                    .unwrap_or_else(|| panic!("证据行标签应在场"))
            };
            assert_eq!(label_of("sd-ev-lbl-task-0-0-0"), "任务");
            assert_eq!(label_of("sd-ev-lbl-commit-0-0-0"), "提交");
            assert_eq!(label_of("sd-ev-lbl-gate-0-0-0"), "门禁");
            assert_eq!(label_of("sd-ev-lbl-ev-0-0-0"), "证据");
            assert_eq!(label_of("sd-ev-lbl-task-0-0-1"), "任务");
            assert_eq!(label_of("sd-ev-lbl-commit-0-0-1"), "提交");
            assert_eq!(label_of("sd-ev-lbl-gate-0-0-1"), "门禁");
            assert!(
                window.try_find(eid("sd-ev-lbl-ev-0-0-1")).is_none(),
                "乙行无产物不应渲染「证据」标签"
            );
            assert!(
                window.try_find(eid("sd-ev-debt-0-0-0")).is_none(),
                "甲行无欠账不应渲染欠账 pill"
            );
            assert!(
                window.try_find(eid_dyn("检视")).is_none(),
                "证据视图不显示「检视」"
            );
        })),
        click("展开源码组", by("sd-ev-src-toggle-0-0-0")),
        Step::ExpectState(Box::new(|_, window, _| {
            let source_chip = window
                .try_find(eid("sd-ev-chip-0-0-0-2"))
                .expect("展开后源码 chip 应在场");
            assert!(source_chip.visible(), "展开后源码 chip 应可见");
        })),
        click("收起源码组（恢复折叠默认态）", by("sd-ev-src-toggle-0-0-0")),
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                window.try_find(eid("sd-ev-chip-0-0-0-2")).is_none(),
                "收起后源码 chip 退场"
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
/// 序列 = 判据一全部任务产物并集（2 条），从点中项开始；左箭头翻回首页。
fn evidence_doc_scenario() -> Scenario {
    let mut steps = vec![fixture_act("生产写径构造证据文档夹具", &[EV_SLUG, EV_DOC_SLUG], || {
        // EV_SLUG 先行懒播种（幂等）：enter_evidence_view 需要其左树行；
        // 单跑本场景时不依赖 detail-evidence 先行的磁盘状态。
        build_evidence_fixture(EV_SLUG, "sd-e");
        build_evidence_fixture(EV_DOC_SLUG, "sd-f");
    })];
    steps.extend(enter_evidence_view(EV_SLUG));
    steps.extend([
        // 先点截图 chip：序列从点中项开始（起始页 = 1），验证起始序随点击项；
        // 排序后 chip-0 = 截图（图片组在前）。
        click("证据 chip：甲行截图", by("sd-ev-chip-0-0-0-0")),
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
                Some((3, 1)),
                "序列 = 判据一全部任务产物并集（3 条：日志+截图+源码），从点中项（截图）开始"
            );
        })),
        Step::Snapshot("detail-evidence-doc"),
        click("左箭头回到第 1 条", by("doc-arrow-prev")),
        Step::Settle {
            describe: "左箭头翻页收敛回首页",
            until: Box::new(|studio, _, cx| {
                page_of(studio).read(cx).evidence_doc_view(cx) == Some((3, 0))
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
#[expect(
    clippy::too_many_lines,
    reason = "夹具懒播种槽 + 到达 / 行形态 / 弹窗三段断言一场景走完，拆分会散落同一步序"
)]
fn bugs_scenario() -> Scenario {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{BUG_SLUG}").into_boxed_str());
    // Bug 行 id 由 record_bug 生成（UUID），只能在 Act 内解析后经泄漏槽传给后续步骤。
    let rows: &'static std::cell::RefCell<(&'static str, &'static str)> =
        Box::leak(Box::new(std::cell::RefCell::new(("sd-bug-row-", "sd-bug-row-"))));
    Scenario {
        name: "detail-bugs",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![Step::Act {
                describe: "生产写径构造 Bug 卡夹具",
                action: Box::new(move |_, _, _| {
                    crate::scenarios::support::archive_shared_spec_tree(
                        &catalog::forge_home(),
                        &[],
                    );
                    *rows.borrow_mut() = build_bug_fixture();
                }),
            }];
            steps.extend(expand_standalone_specs(spec_row));
            steps.extend(vec![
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
                for row in [rows.borrow().0, rows.borrow().1] {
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
                // 显示词表抽查（规格详情面）：Bug 行首为摘要，uuid 只以短标识降级进次行。
                let first_id = ids[0].to_owned();
                let row_text = text_under(window, &format!("sd-bug-row-{first_id}"));
                assert!(
                    !row_text.contains(&first_id),
                    "Bug 行不应整串 uuid 上屏：{row_text}"
                );
                assert!(
                    row_text.contains(&format!(
                        "Bug {}",
                        forge_ui::common::labels::short_id(&first_id)
                    )),
                    "Bug 行次行应以「Bug 短标识」承载 uuid 次要信息：{row_text}"
                );
            })),
            Step::ExpectState(Box::new(move |_, window, _| {
                let recur_row = rows.borrow().0;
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
            Step::Act {
                describe: "Bug 行（复发，Bug 详情弹窗）",
                action: Box::new(move |_, window, cx| {
                    let recur_row = rows.borrow().0;
                    click_at(window, &by(recur_row), cx);
                }),
            },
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
            ]);
            steps
        },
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
    // 四次流转：待评审无说明、已批准带说明、实现中说明为空串、待验收带说明
    // ——两条带 note、两条空，时间倒序后行 0/2 带 note、行 1/3 空。
    walk_spec_noted(
        &specs,
        &writer,
        HIST_SLUG,
        ["", "走查流转说明·已批准", "", "走查流转说明·待验收"],
    );
}

/// detail-history 场景（1600 宽取证）：修订记录卡（common HistoryCard）置最下、
/// 卡头计数 = 流转条数、四条 from → to pill 行按时间倒序。
fn history_scenario() -> Scenario {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{HIST_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-history",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造修订记录夹具", &[], build_history_fixture)];
            steps.extend(expand_standalone_specs(spec_row));
            steps.extend(vec![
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
                // note 展示：数据侧 note 与夹具写径一致（时间倒序），带说明行
                // 渲染 note 行在场可见，空说明行不占位（note 行缺席）。
                let notes: Vec<&str> =
                    card.history.iter().map(|row| row.note.as_str()).collect();
                assert_eq!(
                    notes,
                    vec!["走查流转说明·待验收", "", "走查流转说明·已批准", ""],
                    "流转史 note 数据侧应与夹具写径一致（时间倒序）"
                );
                for ix in [0usize, 2] {
                    let note = window
                        .try_find(eid_dyn(format!("history-note-{ix}")))
                        .unwrap_or_else(|| panic!("带说明行 {ix} 的 note 行应在场"));
                    assert!(
                        note.visible() && note.bounds().size.height > px(0.),
                        "note 行 {ix} 应可见且非空盒"
                    );
                }
                for ix in [1usize, 3] {
                    assert!(
                        window.try_find(eid_dyn(format!("history-note-{ix}"))).is_none(),
                        "空说明行 {ix} 不应渲染 note 行"
                    );
                }
            })),
            Step::Snapshot("detail-history"),
            ]);
            steps
        },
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
/// 文档目录树行点击开单文件文档序列弹窗；「一键验收」try_find None。
#[expect(
    clippy::too_many_lines,
    reason = "夹具构造 + 三盒逐项在场断言按时间线连续展开，拆分会割裂数据侧与显示侧对应"
)]
fn inspector_scenario() -> Scenario {
    let caret_roadmap: &'static str =
        Box::leak(format!("tree-caret-rm-{INS_ROADMAP}").into_boxed_str());
    let caret_milestone: &'static str =
        Box::leak(format!("tree-caret-ms-{INS_ROADMAP}-1").into_boxed_str());
    let spec_row: &'static str = Box::leak(format!("tree-spec-{INS_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-inspector",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造右栏夹具", &[], build_inspector_fixture)];
            steps.extend(expand_standalone_zone(caret_roadmap));
            steps.extend(vec![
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
                // 显示侧：盒①（只放页头没有的信息：档位 / AC 达标）。
                for id in [
                    "sd-ins-box-head",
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
                // 页头已有的信息不入右栏：slug / 状态 / 标题 / 里程碑
                // 四个右栏重复位全部退役，右栏区域内无任何含 slug 的查询元素。
                for id in ["sd-ins-head", "sd-ins-slug", "sd-ins-status", "sd-ins-title", "sd-ins-milestone"]
                {
                    assert!(
                        window.try_find(eid(id)).is_none(),
                        "右栏退役位 {id} 不应再渲染（页头已有）"
                    );
                }
                let inspector_bounds = window
                    .find(eid("sd-inspector"))
                    .bounds();
                let slug_in_inspector = window
                    .elements()
                    .into_iter()
                    .any(|element| {
                        element.visible()
                            && element.bounds().intersects(&inspector_bounds)
                            && element
                                .path()
                                .last()
                                .is_some_and(|id| id.to_string().contains("slug"))
                    });
                assert!(
                    !slug_in_inspector,
                    "右栏区域内不应出现 slug 元素（页头出处行已有 slug）"
                );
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
                // 显示侧：盒③目录树两文件行在场且可达（spec.md / design.md，目录树形态）。
                for id in ["sd-ins-box-docs", "sd-doc-file-spec.md", "sd-doc-file-design.md"] {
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
            click("文档树行：spec.md", by("sd-doc-file-spec.md")),
            Step::Settle {
                describe: "文档序列弹窗入场（单文件）",
                until: Box::new(|studio, window, cx| {
                    window.try_find(eid("doc-body")).is_some()
                        && page_of(studio).read(cx).ins_doc_view(cx) == Some((1, 0))
                }),
            },
            Step::Snapshot("detail-inspector-doc"),
            ]);
            steps
        },
    }
}

// ---------------------------------------------------------------------------
// 右栏盒③目录树（ui-usage §1.1B）：spec-docs-tree 场景——
// 递归全部文件（含非 md）、层级缩进、可折叠、点击开文档弹窗。
// ---------------------------------------------------------------------------

const DOCS_SLUG: &str = "sd-docs-tree";

/// 目录树夹具：规格目录含 md 与非 md、含子目录（design / evidence）。
fn build_docs_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-sd-docs", PROJECT_KEY, "文档目录树走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: DOCS_SLUG.to_owned(),
                title: "走查文档目录树规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec!["文档目录树判据".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建文档目录树走查 spec");
    let spec_dir = home
        .join("project")
        .join(".forge")
        .join("specs")
        .join(DOCS_SLUG);
    std::fs::create_dir_all(spec_dir.join("design")).expect("建 design 子目录");
    std::fs::create_dir_all(spec_dir.join("evidence")).expect("建 evidence 子目录");
    std::fs::write(
        spec_dir.join("design").join("ui-usage.md"),
        "# 目录树设计\n\n目录树走查设计片段。\n",
    )
    .expect("写 design/ui-usage.md");
    std::fs::write(
        spec_dir.join("evidence").join("notes.txt"),
        "非 md 走查文件\n",
    )
    .expect("写 evidence/notes.txt");
}

/// spec-docs-tree 场景（1600 宽取证）：目录树清单与层级（缩进左 x）、折叠往返、
/// 文件行点击开单文件文档弹窗。
#[expect(
    clippy::too_many_lines,
    reason = "清单 / 层级 / 折叠 / 点击开弹窗四段断言一场景走完，拆分会散落同一棵树"
)]
fn docs_tree_scenario() -> Scenario {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{DOCS_SLUG}").into_boxed_str());
    let design_file: &'static str = Box::leak(
        format!(
            "sd-doc-file-{}",
            Path::new("design").join("ui-usage.md").display()
        )
        .into_boxed_str(),
    );
    let notes_file: &'static str = Box::leak(
        format!(
            "sd-doc-file-{}",
            Path::new("evidence").join("notes.txt").display()
        )
        .into_boxed_str(),
    );
    Scenario {
        name: "spec-docs-tree",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造文档目录树夹具", &[], build_docs_fixture)];
            steps.extend(expand_standalone_specs(spec_row));
            steps.extend(vec![
            click("独立 Spec 行（左树真实入口）", by(spec_row)),
            Step::Settle {
                describe: "切页到规格详情并携带 slug 导航目标",
                until: Box::new(|studio, _, _| {
                    studio.current_page() == PageId::SpecDetail
                        && studio.nav_stack().last().is_some_and(|target| {
                            matches!(
                                target,
                                forge_ui::pages::NavTarget::SpecDetail { slug, .. }
                                    if slug == DOCS_SLUG
                            )
                        })
                }),
            },
            settle_detail_loaded(),
            settle_when("右栏目录树装配收敛（根文件行在场）", |_, window, _| {
                window
                    .try_find(eid("sd-doc-file-spec.md"))
                    .is_some_and(|element| element.visible())
            }),
            Step::Scroll {
                control: "规格详情右栏（文档盒滚入视口）",
                at: by("sd-inspector"),
                delta: point(px(0.), px(-600.)),
            },
            settle_when("文档树行滚入视口", move |_, window, _| {
                window
                    .try_find(eid(design_file))
                    .is_some_and(|element| element.visible())
            }),
            Step::Snapshot("spec-docs-tree"),
            Step::ExpectState(Box::new(|studio, _, cx| {
                // 数据侧：树行 = 递归全部文件（含非 md），目录在前、同级按名称序。
                let rows: Vec<(bool, String)> = page_of(studio)
                    .read(cx)
                    .doc_tree()
                    .iter()
                    .map(|row| (row.is_dir, row.name.to_string()))
                    .collect();
                assert_eq!(
                    rows,
                    vec![
                        (true, "design".to_owned()),
                        (false, "ui-usage.md".to_owned()),
                        (true, "evidence".to_owned()),
                        (false, "notes.txt".to_owned()),
                        (false, "spec.md".to_owned()),
                    ],
                    "目录树递归全部文件（含非 md），目录在前"
                );
            })),
            Step::ExpectState(Box::new(move |_, window, _| {
                // 显示侧：文件清单逐行在场（快照 PNG 落清单证据）；
                // 树序 = 纵向自上而下：design → ui-usage.md → evidence → notes.txt → spec.md。
                for id in [
                    "sd-doc-dir-design",
                    design_file,
                    "sd-doc-dir-evidence",
                    notes_file,
                    "sd-doc-file-spec.md",
                ] {
                    let element = window
                        .try_find(eid(id))
                        .unwrap_or_else(|| panic!("目录树行 {id} 应在场"));
                    assert!(element.visible(), "目录树行 {id} 应可见");
                }
                let ys: Vec<f32> = [
                    "sd-doc-dir-design",
                    design_file,
                    "sd-doc-dir-evidence",
                    notes_file,
                    "sd-doc-file-spec.md",
                ]
                .iter()
                .map(|id| window.find(eid(id)).bounds().origin.y.as_f32())
                .collect();
                assert!(
                    ys.windows(2).all(|pair| pair[0] < pair[1]),
                    "目录树行应按树序自上而下排列，实测 y 序 {ys:?}"
                );
                // 缩进取行内名称元素 bounds（行容器 pl 不改自身 bounds 原点）。
                let name_x = |id: &str| {
                    window
                        .find(ElementId::Name(SharedString::from(format!(
                            "sd-doc-name-{id}"
                        ))))
                        .bounds()
                        .origin
                        .x
                        .as_f32()
                };
                let spec_md: &'static str = Box::leak("spec.md".to_owned().into_boxed_str());
                let ui_usage: &'static str =
                    Box::leak(Path::new("design").join("ui-usage.md").display().to_string().into_boxed_str());
                let notes_rel: &'static str = Box::leak(
                    Path::new("evidence").join("notes.txt").display().to_string().into_boxed_str(),
                );
                let design_name: &'static str = Box::leak("design".to_owned().into_boxed_str());
                let evidence_name: &'static str =
                    Box::leak("evidence".to_owned().into_boxed_str());
                let root_x = name_x(spec_md);
                let design_dir_x = name_x(design_name);
                let evidence_dir_x = name_x(evidence_name);
                let design_file_x = name_x(ui_usage);
                let notes_x = name_x(notes_rel);
                // 层级 = rel 组件数 − 1：根层（design / evidence / spec.md）同缩进；
                // 目录内文件（ui-usage.md / notes.txt）深一层，同层左 x 相等。
                for (a, b, what) in [
                    (root_x, design_dir_x, "spec.md 与 design 目录"),
                    (root_x, evidence_dir_x, "spec.md 与 evidence 目录"),
                    (design_file_x, notes_x, "design/ui-usage.md 与 evidence/notes.txt"),
                ] {
                    assert!(
                        (a - b).abs() <= 1.,
                        "{what} 同层左 x 应相等，实测 {a} / {b}"
                    );
                }
                assert!(
                    design_file_x > design_dir_x + 1. && notes_x > evidence_dir_x + 1.,
                    "目录内文件行缩进应深于其目录行"
                );
            })),
            click("目录行：design（折叠）", by("sd-doc-dir-design")),
            Step::Settle {
                describe: "折叠后代文件行消失",
                until: Box::new(move |_, window, _| window.try_find(eid(design_file)).is_none()),
            },
            click("目录行：design（展开）", by("sd-doc-dir-design")),
            Step::Settle {
                describe: "展开后代文件行回到场",
                until: Box::new(move |_, window, _| {
                    window
                        .try_find(eid(design_file))
                        .is_some_and(|element| element.visible())
                }),
            },
            Step::Snapshot("spec-docs-tree-expanded"),
            click("文件行：design/ui-usage.md（开文档弹窗）", by(design_file)),
            Step::Settle {
                describe: "文档序列弹窗入场（单文件）",
                until: Box::new(|studio, window, cx| {
                    window.try_find(eid("doc-body")).is_some()
                        && page_of(studio).read(cx).ins_doc_view(cx) == Some((1, 0))
                }),
            },
            Step::Snapshot("spec-docs-tree-doc"),
            ]);
            steps
        },
    }
}

// ---------------------------------------------------------------------------
// 任务详情弹窗（G4 / 手册 §4）：detail-task-dialog 九段齐全、
// detail-task-dialog-partial 缺段不渲染 + 依赖 pill 同页换弹窗目标。
// ---------------------------------------------------------------------------

const DIALOG_SLUG: &str = "sd-dlg";
const DIALOG_AC: &str = "走查任务弹窗判据";
const PARTIAL_SLUG: &str = "sd-dlg-p";

/// 九段齐全夹具：前置（完成）→ 九段任务（brief/AC/范围/上下文/依赖/结算/证据/
/// 会话/修订记录全有，结算 gates 全绿 + 覆盖率 + 改动文件 + 产物 PNG）→ 后继。
#[expect(
    clippy::too_many_lines,
    reason = "建 spec / 三任务 / 领取结算 / 产物落盘一条流水线，拆分会散落同一夹具语义"
)]
fn build_task_dialog_fixture(slug: &str, prefix: &str) {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, &format!("p-{slug}"), PROJECT_KEY, "任务弹窗走查项目");
    let evidence_png: &'static str = Box::leak(format!("evidence/{prefix}-nine.png").into_boxed_str());
    let png_dir = home.join("project").join("evidence");
    std::fs::create_dir_all(&png_dir).expect("建弹窗证据目录");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([17, 24, 39, 255]))
        .save(png_dir.join(format!("{prefix}-nine.png")))
        .expect("写弹窗证据 PNG 失败");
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
                title: "走查任务弹窗规格".to_owned(),
                tiers: Some(vec!["ui".to_owned()]),
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![DIALOG_AC.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建任务弹窗走查 spec");
    let ac_json: &'static str = Box::leak(format!(r#"["{DIALOG_AC}"]"#).into_boxed_str());
    let pre_id: &'static str = Box::leak(format!("{prefix}-pre").into_boxed_str());
    let nine_id: &'static str = Box::leak(format!("{prefix}-nine").into_boxed_str());
    let post_id: &'static str = Box::leak(format!("{prefix}-post").into_boxed_str());
    let pre_dep: &'static [&'static str] = Box::leak(Vec::new().into_boxed_slice());
    let nine_dep: &'static [&'static str] = Box::leak(vec![pre_id].into_boxed_slice());
    let post_dep: &'static [&'static str] = Box::leak(vec![nine_id].into_boxed_slice());
    {
        let guard = conn.lock().expect("连接锁");
        let items: Vec<BatchAddTaskItem> = [
            (pre_id, "弹窗前置", None, pre_dep),
            (
                nine_id,
                "九段齐全任务",
                Some("九段走查简报 **markdown** 正文"),
                nine_dep,
            ),
            (post_id, "弹窗后继", None, post_dep),
        ]
        .iter()
        .map(|(local_id, title, brief, depends_on)| BatchAddTaskItem {
            local_id,
            title,
            brief: *brief,
            acceptance_criteria_json: Some(ac_json),
            priority: Some("P0"),
            tiers_json: Some(r#"["ui"]"#),
            scope_json: Some(
                r#"{"created":["crates/a.rs"],"modified":["crates/b.rs"],"removed":["crates/c.rs"]}"#,
            ),
            context_json: Some(r#"{"CONVENTIONS":"docs/conventions/coding.md#comments"}"#),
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
        .expect("建任务弹窗走查任务");
    }
    {
        let guard = conn.lock().expect("连接锁");
        let task_id = guard
            .prepare("SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3")
            .and_then(|mut statement| {
                statement.query_row([PROJECT_KEY, slug, pre_id], |row| row.get::<_, String>(0))
            })
            .unwrap_or_else(|error| panic!("查弹窗前置任务失败：{error}"));
        transition_human(
            &guard,
            &WallClock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &task_id,
                to_status: TaskStatus::Completed,
                reason: "弹窗走查前置完成",
            },
            AuditActor::Core,
        )
        .expect("流转弹窗前置失败");
    }
    // 九段任务先流转阻塞（带说明）：修订记录段给出带 note 的行
    // （随后的 claim / submit 记录均无 note），claim 从阻塞恢复进行中。
    {
        let guard = conn.lock().expect("连接锁");
        let task_id = guard
            .prepare("SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3")
            .and_then(|mut statement| {
                statement.query_row([PROJECT_KEY, slug, nine_id], |row| row.get::<_, String>(0))
            })
            .unwrap_or_else(|error| panic!("查九段任务失败：{error}"));
        transition_human(
            &guard,
            &WallClock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &task_id,
                to_status: TaskStatus::Blocked,
                reason: "九段走查流转说明",
            },
            AuditActor::Core,
        )
        .expect("流转九段任务失败");
    }
    // 九段任务：领取（会话挂接）→ success（gates 全绿 + 覆盖率 + 改动文件 +
    // 运行证据真 PNG）→ 结算/证据/会话/修订记录段齐。
    {
        let session: &'static str = Box::leak(format!("{prefix}-session").into_boxed_str());
        let checkout_root: &'static str = Box::leak(
            home.join("project")
                .to_string_lossy()
                .into_owned()
                .into_boxed_str(),
        );
        let artifacts: &'static [&'static str] =
            Box::leak(vec![evidence_png].into_boxed_slice());
        let changed: &'static [&'static str] = Box::leak(
            vec!["crates/a.rs", "crates/b.rs", "crates/c.rs"].into_boxed_slice(),
        );
        let ac_results: &'static str = Box::leak(
            format!(r#"[{{"criterion":"{DIALOG_AC}","met":true}}]"#).into_boxed_str(),
        );
        let mut guard = conn.lock().expect("连接锁");
        claim_task(
            &mut guard,
            &WallClock,
            &ClaimInput {
                project_key: PROJECT_KEY,
                slug,
                local_id: Some(nine_id),
                session_id: session,
                predicate: None,
            },
        )
        .unwrap_or_else(|error| panic!("领取九段任务失败：{error}"));
        submit(
            &mut guard,
            &WallClock,
            &SubmitInput {
                project_key: PROJECT_KEY,
                slug,
                local_id: nine_id,
                result: SubmitResult::Success,
                summary: Some("九段走查结算摘要"),
                blocked: None,
                ac_results_json: Some(ac_results),
                commit_hash: Some("fx-commit-nine"),
                files: Some(changed),
                file_groups: None,
                gates: Some(SettlementGates {
                    compile: Some(true),
                    fmt: Some(true),
                    lint: Some(true),
                    test: Some(true),
                    coverage: Some(0.85),
                }),
                evidence: Some(RuntimeEvidence {
                    face: "ui",
                    artifacts,
                    integration: &[],
                    unit: &[],
                    note: Some("走查真机证据"),
                }),
                evidence_debt: None,
                checkout_root: Some(checkout_root),
                session_id: Some(session),
            key_decisions: &[],
             notes: None,
            },
        )
        .unwrap_or_else(|error| panic!("结算九段任务失败：{error}"));
    }
}

/// 三段夹具（detail-task-dialog-partial）：领卡任务只有 验收标准 / 依赖关系 /
/// 挂接会话 / 修订记录 段，简报 / 范围 / 上下文 / 最近结算 / 运行证据缺段不渲染。
#[expect(
    clippy::too_many_lines,
    reason = "建 spec / 双任务 / 前置流转 / 领取一条流水线，拆分会散落同一夹具语义"
)]
fn build_partial_fixture(slug: &str, prefix: &str) {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, &format!("p-{slug}"), PROJECT_KEY, "缺段弹窗走查项目");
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
                title: "走查缺段弹窗规格".to_owned(),
                tiers: Some(vec!["chore".to_owned()]),
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![DIALOG_AC.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建缺段弹窗走查 spec");
    let ac_json: &'static str = Box::leak(format!(r#"["{DIALOG_AC}"]"#).into_boxed_str());
    let nine_id: &'static str = Box::leak(format!("{prefix}-nine").into_boxed_str());
    let partial_id: &'static str = Box::leak(format!("{prefix}-partial").into_boxed_str());
    let none_dep: &'static [&'static str] = Box::leak(Vec::new().into_boxed_slice());
    let partial_dep: &'static [&'static str] = Box::leak(vec![nine_id].into_boxed_slice());
    {
        let guard = conn.lock().expect("连接锁");
        let items: Vec<BatchAddTaskItem> = [
            (nine_id, "缺段弹窗前置", none_dep),
            (partial_id, "缺段弹窗任务", partial_dep),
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
        .expect("建缺段弹窗走查任务");
    }
    {
        let session: &'static str = Box::leak(format!("{prefix}-p-session").into_boxed_str());
        // 前置先完成（claim 前置校验 dependencies unmet）。
        {
            let guard = conn.lock().expect("连接锁");
            let task_id = guard
                .prepare("SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3")
                .and_then(|mut statement| {
                    statement.query_row([PROJECT_KEY, slug, nine_id], |row| {
                        row.get::<_, String>(0)
                    })
                })
                .unwrap_or_else(|error| panic!("查缺段前置任务失败：{error}"));
            transition_human(
                &guard,
                &WallClock,
                &TransitionInput {
                    project_key: PROJECT_KEY,
                    task_id: &task_id,
                    to_status: TaskStatus::Completed,
                    reason: "缺段走查前置完成",
                },
                AuditActor::Core,
            )
            .expect("流转缺段前置失败");
        }
        let mut guard = conn.lock().expect("连接锁");
        claim_task(
            &mut guard,
            &WallClock,
            &ClaimInput {
                project_key: PROJECT_KEY,
                slug,
                local_id: Some(partial_id),
                session_id: session,
                predicate: None,
            },
        )
        .unwrap_or_else(|error| panic!("领取缺段任务失败：{error}"));
    }
}

const TASK_DLG_SECTION_KEYS: [&str; 9] = [
    "brief",
    "ac",
    "scope",
    "context",
    "deps",
    "settle",
    "evidence",
    "sessions",
    "history",
];

/// 经泳道真实入口点开任务详情弹窗并收敛。
fn open_task_dialog_steps(spec_slug: &'static str, card_local_id: &'static str) -> Vec<Step> {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{spec_slug}").into_boxed_str());
    let swim_card: &'static str = Box::leak(format!("sd-swim-card-{card_local_id}").into_boxed_str());
    let mut steps = expand_standalone_specs(spec_row);
    steps.extend(vec![
        click("独立 Spec 行（左树真实入口）", by(spec_row)),
        Step::Settle {
            describe: "切页到规格详情",
            until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
        },
        settle_detail_loaded(),
        click("分段：泳道", segment("sd-view-seg", 3)),
        Step::Settle {
            describe: "泳道视图收敛",
            until: Box::new(move |studio, window, cx| {
                page_of(studio).read(cx).view() == forge_ui::pages::SpecView::Swimlane
                    && window
                        .try_find(eid_dyn(swim_card))
                        .is_some_and(|element| element.visible())
            }),
        },
        click("泳道卡（任务详情弹窗真实入口）", by(swim_card)),
        Step::Settle {
            describe: "任务详情弹窗入场（宽 800 九段正文）",
            until: Box::new(|_, window, _| {
                window.try_find(eid("task-dlg-body")).is_some()
                    && window.try_find(eid("task-dlg-headline")).is_some()
            }),
        },
        {
            // 布局收敛后量几何（同 node_dialog 弹窗几何断言前置）。
            let last = std::cell::RefCell::new(None);
            Step::Settle {
                describe: "弹窗布局收敛",
                until: Box::new(move |_, window, _| {
                    let bounds = window.try_find(eid("task-dlg-body")).map(|el| el.bounds());
                    let stable = bounds.is_some() && *last.borrow() == bounds;
                    *last.borrow_mut() = bounds;
                    stable
                }),
            }
        },
    ]);
    steps
}

/// detail-task-dialog 场景（1600 宽取证）：宽 800 头部（slug#local_id + 状态 pill +
/// ×）+ 元信息两列十一行 + 九段齐全；状态 pill 点击 → 流转弹窗（本页写缝一条边）。
#[expect(
    clippy::too_many_lines,
    reason = "夹具 / 宽度与头部 / 元信息两列 / 九段 / 流转弹窗五段断言一场景走完"
)]
fn task_dialog_scenario() -> Scenario {
    let mut steps = vec![fixture_act("生产写径构造任务弹窗夹具", &[], || {
        build_task_dialog_fixture(DIALOG_SLUG, "sd-dl");
    })];
    steps.extend(open_task_dialog_steps(DIALOG_SLUG, "sd-dl-nine"));
    steps.extend([
        Step::ExpectState(Box::new(|_, window, _| {
            let surface = find_last(window, "surface")
                .expect("任务详情弹窗 surface 应在场");
            assert!(
                (795.0..=805.0).contains(&surface.size.width.as_f32()),
                "任务详情弹窗宽 800，实测 {:?}",
                surface.size.width
            );
            for id in ["task-dlg-title", "task-dlg-status", "task-dlg-headline"] {
                let element = window
                    .try_find(eid(id))
                    .unwrap_or_else(|| panic!("弹窗头部 {id} 应在场"));
                assert!(element.visible(), "弹窗头部 {id} 应可见");
            }
            // 标题行 = 标题 · 状态胶囊（紧随标题），关闭图标最右——
            // 胶囊右缘 < × 左缘，且胶囊与标题同行。
            let title = window.find(eid("task-dlg-title")).bounds();
            let pill = window.find(eid("task-dlg-status")).bounds();
            let close = window
                .find_all(eid("close"))
                .into_iter()
                .rfind(gpui_kit::test::ElementSnapshot::visible)
                .map(|close| close.bounds())
                .expect("任务详情弹窗关闭 × 应在场");
            assert_same_row(pill, title, "状态胶囊与标题");
            assert!(
                pill.origin.x + pill.size.width < close.origin.x,
                "状态胶囊应紧随标题、远离关闭图标（胶囊右缘 {:?} ≥ × 左缘 {:?}）",
                pill.origin.x + pill.size.width,
                close.origin.x
            );
            // 状态胶囊走词表中文（任务八态词表），标题以任务标题领头非 slug#id。
            let pill_text = text_under(window, "task-dlg-status-pill");
            let task_words = [
                "待执行",
                "执行中",
                "已完成",
                "阻塞",
                "已挂起",
                "已中断",
                "已跳过",
                "已拒绝",
            ];
            assert!(
                task_words.contains(&pill_text.as_str()),
                "任务状态胶囊应为词表中文，实际「{pill_text}」"
            );
            let title_text = text_under(window, "task-dlg-title");
            assert_eq!(title_text, "九段齐全任务", "标题行应以任务标题领头");
            // 创建时间 / 更新时间走时间词表：本地短格式（YYYY-MM-DD HH:MM），无 ISO T/Z。
            for ix in [9u8, 10] {
                let shown = text_under(window, &format!("task-dlg-value-{ix}"));
                assert!(
                    !shown.contains('T') && !shown.contains('Z'),
                    "元信息时间行 {ix} 应为本地短格式，实际「{shown}」"
                );
            }
            // 元信息两列十一行：键 0 与键 1 同行（两列），键 2 换行。
            for ix in 0..11u8 {
                let key = window
                    .try_find(eid_dyn(format!("task-dlg-key-{ix}")))
                    .unwrap_or_else(|| panic!("元信息键 {ix} 应在场"));
                assert!(key.visible(), "元信息键 {ix} 应可见");
            }
            let key0 = window.find(eid("task-dlg-key-0")).bounds();
            let key1 = window.find(eid("task-dlg-key-1")).bounds();
            let key2 = window.find(eid("task-dlg-key-2")).bounds();
            let key3 = window.find(eid("task-dlg-key-3")).bounds();
            let val0 = window.find(eid("task-dlg-value-0")).bounds();
            let val1 = window.find(eid("task-dlg-value-1")).bounds();
            println!(
                "task-dlg 元信息几何：key0 {key0:?} key1 {key1:?} key2 {key2:?} key3 {key3:?} val0 {val0:?} val1 {val1:?}"
            );
            assert_eq!(key0.top(), key1.top(), "元信息应两列（键 0 与键 1 同行）");
            assert!(key2.top() > key0.bottom(), "元信息两列键 2 应换行");
        })),
        Step::ExpectState(Box::new(|studio, window, cx| {
            // 九段齐全：九个段头在场；关键行（质量门 / 第 N 次 / AC 标记 / 运行
            // 证据 / 挂接会话 / 修订记录）在场。
            for key in TASK_DLG_SECTION_KEYS {
                // 段「有则显示」：九段全部在元素树在场；视口内可见性另查首段
                // （弹窗长正文底部段在滚动折叠线以下，visible 只对视口内为真）。
                window
                    .try_find(eid_dyn(format!("task-dlg-sec-h-{key}")))
                    .unwrap_or_else(|| panic!("弹窗段 {key} 应在场"));
            }
            let brief_head = window.find(eid("task-dlg-sec-h-brief")).bounds();
            assert!(brief_head.size.height > px(0.), "首段（任务简报）应可见");
            for id in [
                "task-dlg-ac-0",
                "task-dlg-settle-gates",
                "task-dlg-settle-ac",
                "task-dlg-settle-seq",
                "task-dlg-ev-face",
                "task-dlg-session-0",
                "task-dlg-rec-0",
            ] {
                let element = window
                    .try_find(eid(id))
                    .unwrap_or_else(|| panic!("弹窗关键行 {id} 应在场"));
                assert!(element.bounds().size.height > px(0.), "弹窗关键行 {id} 应在场");
            }
            // 数据侧：结算卡取最新一条（seq 1），gates 全绿 + 覆盖率 0.85。
            let card = page_of(studio)
                .read(cx)
                .task_card()
                .expect("任务详情卡已装载");
            let settlement = card.settlement.as_ref().expect("九段任务有最新结算");
            assert_eq!(settlement.result, "success");
            assert_eq!(settlement.commit_hash.as_deref(), Some("fx-commit-nine"));
            // 修订记录 note：阻塞流转记录带说明（同毫秒记录按 id tiebreak，序不定，
            // 以数据侧定位行号），note 行在场且文本经 test_text 观察缝在场；
            // 无说明记录（add / claim / submit）不渲染 note 行。
            let records = card
                .query
                .records
                .as_deref()
                .expect("九段任务有修订记录");
            let noted: Vec<usize> = records
                .iter()
                .enumerate()
                .filter(|(_, record)| {
                    record.note.as_deref().is_some_and(|note| !note.is_empty())
                })
                .map(|(ix, _)| ix)
                .collect();
            assert_eq!(noted.len(), 1, "仅阻塞流转记录带说明，实测 {noted:?}");
            let note_ix = noted[0];
            assert_eq!(
                records[note_ix].note.as_deref(),
                Some("九段走查流转说明")
            );
            let note_element = window
                .try_find(eid_dyn(format!("task-dlg-rec-note-{note_ix}")))
                .unwrap_or_else(|| panic!("带说明记录 {note_ix} 的 note 行应在场"));
            assert!(
                note_element.bounds().size.height > px(0.),
                "修订记录 note 行应在场且非空盒"
            );
            let note_text = gpui_kit::base::test_support::texts(window)
                .into_iter()
                .find(|text| text.text() == "九段走查流转说明")
                .unwrap_or_else(|| panic!("修订记录 note 文本应在场"));
            assert!(
                note_text.bounds().size.height > px(0.),
                "修订记录 note 文本应在场（弹窗底部段在滚动折叠线以下，不查视口内可见性）"
            );
            for ix in 0..records.len() {
                if ix != note_ix {
                    assert!(
                        window
                            .try_find(eid_dyn(format!("task-dlg-rec-note-{ix}")))
                            .is_none(),
                        "无说明记录 {ix} 不应渲染 note 行"
                    );
                }
            }
            // 依赖 pill（前置 / 后继可点）：两枚 pill 在场且非空盒。
            for id in [
                "task-dlg-dep-pre-sd-dlg-sd-dl-pre",
                "task-dlg-dep-post-sd-dlg-sd-dl-post",
            ] {
                let pill = window
                    .try_find(eid(id))
                    .unwrap_or_else(|| panic!("依赖 pill {id} 应在场"));
                assert!(pill.bounds().size.height > px(0.), "依赖 pill {id} 应非空盒");
            }
        })),
        Step::Snapshot("detail-task-dialog"),
        click("头部状态 pill（→ 任务流转弹窗）", by("task-dlg-status")),
        Step::Settle {
            describe: "任务流转弹窗入场",
            until: Box::new(|_, window, _| window.try_find(eid("tr-body")).is_some()),
        },
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                window.try_find(eid("tr-edge-0")).is_some_and(|el| el.visible()),
                "流转弹窗应显示本页写缝边（人工面转中断）"
            );
            assert!(
                window.try_find(eid("tr-edge-1")).is_none(),
                "本页写缝只有一条边，不应出现第二条"
            );
            let note_block = window
                .try_find(eid("tr-note-block"))
                .expect("流转说明块应在场");
            assert!(note_block.bounds().size.height > px(0.), "流转说明块应非空盒");
        })),
        Step::Snapshot("detail-task-dialog-transition"),
    ]);
    Scenario {
        name: "detail-task-dialog",
        size: SIZE,
        ignored: false,
        steps,
    }
}

/// detail-task-dialog-partial 场景（1600 宽取证）：三段任务 → 简报 / 范围 /
/// 上下文 / 最近结算 / 运行证据缺段不渲染；依赖 pill 点击同页换弹窗目标
/// （不发 NavTarget），换绑后前置任务段随之换绑。
fn task_dialog_partial_scenario() -> Scenario {
    let mut steps = vec![fixture_act("生产写径构造缺段弹窗夹具", &[], || {
        build_partial_fixture(PARTIAL_SLUG, "sd-dp");
    })];
    steps.extend(open_task_dialog_steps(PARTIAL_SLUG, "sd-dp-partial"));
    steps.extend([
        Step::ExpectState(Box::new(|studio, window, cx| {
            let card = page_of(studio)
                .read(cx)
                .task_card()
                .expect("任务详情卡已装载");
            assert_eq!(card.query.task.local_id, "sd-dp-partial", "弹窗目标为领卡任务");
            // 三段在场：验收标准 / 依赖关系 / 挂接会话 + 修订记录（领卡落记录）。
            for key in ["ac", "deps", "sessions", "history"] {
                let head = window
                    .try_find(eid_dyn(format!("task-dlg-sec-h-{key}")))
                    .unwrap_or_else(|| panic!("三段任务的段 {key} 应在场"));
                assert!(head.visible(), "三段任务的段 {key} 应可见");
            }
            // 缺段不渲染：简报 / 范围 / 上下文 / 最近结算 / 运行证据缺席。
            for key in ["brief", "scope", "context", "settle", "evidence"] {
                assert!(
                    window.try_find(eid_dyn(format!("task-dlg-sec-{key}"))).is_none(),
                    "缺段 {key} 不应渲染"
                );
            }
            let dep_pill = window
                .try_find(eid("task-dlg-dep-pre-sd-dlg-p-sd-dp-nine"))
                .expect("前置任务 pill 应在场");
            assert!(dep_pill.bounds().size.height > px(0.), "前置任务 pill 应非空盒");
        })),
        Step::Snapshot("detail-task-dialog-partial"),
        click("前置任务 pill（同页换弹窗目标）", by("task-dlg-dep-pre-sd-dlg-p-sd-dp-nine")),
        Step::Settle {
            describe: "弹窗目标换绑到前置任务",
            until: Box::new(|studio, _, cx| {
                page_of(studio)
                    .read(cx)
                    .task_card()
                    .is_some_and(|card| card.query.task.local_id == "sd-dp-nine")
            }),
        },
        Step::ExpectState(Box::new(|studio, window, _cx| {
            // 同页换弹窗目标：不发 NavTarget，导航栈仍停在规格详情。
            assert!(
                studio
                    .nav_stack()
                    .last()
                    .is_some_and(|target| matches!(
                        target,
                        forge_ui::pages::NavTarget::SpecDetail { slug, .. } if slug == PARTIAL_SLUG
                    )),
                "依赖 pill 换弹窗目标不应发 NavTarget"
            );
            // 换绑后前置任务九段……缺段仍隐藏（前置任务无结算）——简报缺席、
            // 依赖关系与修订记录在场。
            for key in ["deps", "history", "ac"] {
                assert!(
                    window
                        .try_find(eid_dyn(format!("task-dlg-sec-h-{key}")))
                        .is_some_and(|el| el.visible()),
                    "换绑后段 {key} 应在场"
                );
            }
            assert!(
                window.try_find(eid_dyn("task-dlg-sec-brief")).is_none(),
                "前置任务无简报，缺段不渲染"
            );
            assert!(
                window.try_find(eid_dyn("task-dlg-sec-settle")).is_none(),
                "前置任务无结算，缺段不渲染"
            );
        })),
        Step::Snapshot("detail-task-dialog-partial-swapped"),
    ]);
    Scenario {
        name: "detail-task-dialog-partial",
        size: SIZE,
        ignored: false,
        steps,
    }
}

/// 列窗口夹具 spec：{EXPAND_TASKS} 个链式任务全部 completed（> wire::NODE_BATCH），
/// DAG 与泳道「已完成」列都超出默认 20 个的窗口。
fn build_expand_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-sd-expand", PROJECT_KEY, "列窗口走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: EXPAND_SLUG.to_owned(),
                title: "走查列窗口规格".to_owned(),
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
        .expect("建列窗口走查 spec");
    let ac_json: &'static str = Box::leak(format!("[\"{ACLINK_AC_ONE}\"]").into_boxed_str());
    let local_ids: Vec<&'static str> = (1..=EXPAND_TASKS)
        .map(|index| -> &'static str { &*Box::leak(format!("sd-w-{index:02}").into_boxed_str()) })
        .collect();
    let items: Vec<BatchAddTaskItem> = (0..EXPAND_TASKS)
        .map(|index| BatchAddTaskItem {
            local_id: local_ids[index],
            title: Box::leak(format!("列窗口任务 {}", index + 1).into_boxed_str()),
            brief: None,
            acceptance_criteria_json: Some(ac_json),
            priority: None,
            tiers_json: Some(r#"["chore"]"#),
            scope_json: None,
            context_json: None,
            depends_on: if index == 0 {
                &[]
            } else {
                Box::leak(vec![local_ids[index - 1]].into_boxed_slice())
            },
            before: &[],
        })
        .collect();
    {
        let guard = conn.lock().expect("连接锁");
        batch_add_tasks(
            &guard,
            &WallClock,
            &BatchAddTasksInput {
                project_key: PROJECT_KEY,
                slug: EXPAND_SLUG,
                spec_tiers: None,
                tasks: &items,
            },
        )
        .expect("建列窗口走查任务");
    }
    for local_id in &local_ids {
        let guard = conn.lock().expect("连接锁");
        let task_id = guard
            .prepare("SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3")
            .and_then(|mut statement| {
                statement.query_row([PROJECT_KEY, EXPAND_SLUG, local_id], |row| {
                    row.get::<_, String>(0)
                })
            })
            .unwrap_or_else(|error| panic!("查列窗口任务 {local_id} 失败：{error}"));
        transition_human(
            &guard,
            &WallClock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &task_id,
                to_status: TaskStatus::Completed,
                reason: "列窗口走查任务流转",
            },
            AuditActor::Core,
        )
        .unwrap_or_else(|error| panic!("流转列窗口任务 {local_id} 失败：{error}"));
    }
}

/// 独立 Spec 列表默认只列前 5 行（wire::child_window）：夹具名靠后的场景先等
/// 左树装载收敛、再点「展开更多」全展开（按钮缺席 = 未超出窗口，跳过）。
/// 夹具经首个 Act 懒播种，页面挂载时的首次树读面看不到它——先按需重读，
/// `converge` 锚行（本场景夹具行）在场才算装载收敛，再展开窗口。
fn expand_standalone_zone(converge: &'static str) -> Vec<Step> {
    vec![
        Step::Act {
            describe: "壳层左树重读内核（夹具懒播种后重读）",
            action: Box::new(|studio, _, cx| {
                studio.update(cx, Studio::reload_tree);
            }),
        },
        settle_when("左树重读收敛（夹具锚行在场）", move |_, window, _| {
            window.try_find(eid(converge)).is_some()
        }),
        Step::Act {
            describe: "独立 Spec 列表展开更多（夹具超出默认窗口时）",
            action: Box::new(|_, window, cx| {
                if window.try_find(eid("tree-more-standalone")).is_some() {
                    click_at(window, &by("tree-more-standalone"), cx);
                }
            }),
        },
    ]
}

/// 简单入口场景的前置：展开独立 Spec 区 + 目标行收敛。
fn expand_standalone_specs(spec_row: &'static str) -> Vec<Step> {
    let mut steps = expand_standalone_zone(spec_row);
    steps.push(settle_when("展开后目标独立 Spec 行在场", move |_, window, _| {
        window
            .try_find(eid(spec_row))
            .is_some_and(|element| element.visible())
    }));
    steps
}

/// 场景步序前置：左树独立 Spec 区展开 + 目标行收敛，再接场景本体。
fn with_standalone_expand(spec_row: &'static str, tail: Vec<Step>) -> Vec<Step> {
    let mut steps = expand_standalone_specs(spec_row);
    steps.extend(tail);
    steps
}

/// detail-expand-more 场景（1600 宽取证）：DAG 与泳道默认渲染前 20 个节点 +
/// 「展开更多」按钮，点击后逐批放量一批。
#[expect(
    clippy::too_many_lines,
    reason = "DAG 与泳道两相窗口断言一场景走完，拆分会散落同一批放量口径"
)]
fn expand_more_scenario() -> Scenario {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{EXPAND_SLUG}").into_boxed_str());
    let dag_ids: Vec<String> = (1..=EXPAND_TASKS)
        .map(|index| format!("sd-w-{index:02}"))
        .collect();
    Scenario {
        name: "detail-expand-more",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造列窗口夹具", &[], build_expand_fixture)];
            steps.extend(with_standalone_expand(
                spec_row,
                vec![
            click("独立 Spec 行（左树真实入口）", by(spec_row)),
            Step::Settle {
                describe: "切页到规格详情",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
            },
            settle_detail_loaded(),
            click("分段：DAG", segment("sd-view-seg", 2)),
            Step::Settle {
                describe: "DAG 视图收敛且窗口头「展开更多」在场（25 超出 20）",
                until: Box::new(|studio, window, cx| {
                    page_of(studio).read(cx).view() == forge_ui::pages::SpecView::Dag
                        && window
                            .try_find(eid("wire-more"))
                            .is_some_and(|element| element.visible())
                }),
            },
            Step::ExpectState(Box::new(move |studio, window, cx| {
                // 默认窗口：装配序前 20 个节点装配（画布内滚动不要求入视口），后 5 个不渲染。
                for (index, local_id) in dag_ids.iter().enumerate() {
                    let element = window.try_find(dag_node_eid_of(studio, cx, local_id));
                    if index < 20 {
                        assert!(
                            element.is_some(),
                            "窗口内 DAG 节点 {local_id} 应在场"
                        );
                    } else {
                        assert!(
                            element.is_none(),
                            "窗口外 DAG 节点 {local_id} 不应渲染"
                        );
                    }
                }
            })),
            click("展开更多（DAG 列窗口放量一批）", by("wire-more")),
            Step::Settle {
                describe: "放量一批后末位节点收敛",
                until: Box::new(|studio, window, cx| {
                    window
                        .try_find(dag_node_eid_of(studio, cx, "sd-w-25"))
                        .is_some()
                }),
            },
            Step::ExpectState(Box::new(|studio, window, cx| {
                assert!(
                    window.try_find(eid("wire-more")).is_none(),
                    "全量 25 个已显示，「展开更多」不应再渲染"
                );
                for index in 21..=EXPAND_TASKS {
                    let local_id = format!("sd-w-{index:02}");
                    assert!(
                        window.try_find(dag_node_eid_of(studio, cx, &local_id)).is_some(),
                        "放量后节点 {local_id} 应在场"
                    );
                }
            })),
            click("分段：泳道", segment("sd-view-seg", 3)),
            Step::Settle {
                describe: "泳道视图收敛（已完成列 25 张卡超出窗口）",
                until: Box::new(|studio, _, cx| {
                    page_of(studio).read(cx).view() == forge_ui::pages::SpecView::Swimlane
                }),
            },
            // 「展开更多」在泳道列尾部（折叠线以下收不到点击）：先滚到底再点。
            Step::Scroll {
                control: "画布滚到泳道尾部",
                at: Anchor::By(eid("sd-canvas")),
                delta: point(px(0.), px(-2000.)),
            },
            Step::Settle {
                describe: "泳道窗口头「展开更多」滚入视口",
                until: Box::new(|_, window, _| {
                    window
                        .try_find(eid("sd-swim-more"))
                        .is_some_and(|element| element.visible())
                }),
            },
            Step::ExpectState(Box::new(|studio, window, cx| {
                assert_eq!(
                    page_of(studio).read(cx).swim_limit(),
                    20,
                    "泳道列窗口默认上限 = wire::NODE_BATCH"
                );
                for index in 1..=EXPAND_TASKS {
                    let local_id = format!("sd-w-{index:02}");
                    let element = window.try_find(swim_card(&local_id));
                    if index <= 20 {
                        assert!(element.is_some(), "窗口内泳道卡 {local_id} 应在场");
                    } else {
                        assert!(element.is_none(), "窗口外泳道卡 {local_id} 不应渲染");
                    }
                }
            })),
            click("展开更多（泳道列窗口放量一批）", by("sd-swim-more")),
            Step::Settle {
                describe: "泳道放量一批后末位卡收敛",
                until: Box::new(|_studio, window, _cx| {
                    window.try_find(eid_dyn("sd-swim-card-sd-w-25")).is_some()
                }),
            },
            Step::ExpectState(Box::new(|studio, window, cx| {
                assert_eq!(
                    page_of(studio).read(cx).swim_limit(),
                    25,
                    "点一次放量一批且不超过列内总量（expanded_limit）"
                );
                assert!(
                    window.try_find(eid("sd-swim-more")).is_none(),
                    "全量已显示，泳道「展开更多」不应再渲染"
                );
            })),
            Step::Snapshot("detail-expand-more"),
            ]));
            steps
        },
    }
}

/// detail-view-memo 场景（1600 宽取证）：切 KPI → 切视图 → 切回，已算
/// (view, kpi_filter) 组合命中投影缓存不重算（计数不变），投影未变。
fn view_memo_scenario() -> Scenario {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{MEMO_SLUG}").into_boxed_str());
    let baseline: &'static std::cell::Cell<usize> =
        Box::leak(Box::new(std::cell::Cell::new(0)));
    Scenario {
        name: "detail-view-memo",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造视图备忘夹具", &[], || {
                build_dag_fixture(MEMO_SLUG, "sd-mm");
            })];
            steps.extend(with_standalone_expand(
                spec_row,
                vec![
            click("独立 Spec 行（左树真实入口）", by(spec_row)),
            Step::Settle {
                describe: "切页到规格详情",
                until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
            },
            settle_detail_loaded(),
            Step::ExpectState(Box::new(|studio, _, cx| {
                let computes = page_of(studio).read(cx).projection_computes();
                assert!(computes >= 1, "装载后首算一次");
                baseline.set(computes);
            })),
            click("KPI 格：已完成", by("sd-kpi-done")),
            settle_when("筛选收敛到已完成投影", |studio, _, cx| {
                page_of(studio).read(cx).kpi_filter() == Some(KpiKind::Done)
            }),
            Step::ExpectState(Box::new(|studio, _, cx| {
                let page = page_of(studio);
                let page = page.read(cx);
                assert_eq!(
                    page.projection_computes(),
                    baseline.get() + 1,
                    "新组合 (AC 连线, 已完成) 只算一次"
                );
                let filtered: Vec<&str> = page
                    .filtered()
                    .iter()
                    .map(|task| task.local_id.as_str())
                    .collect();
                assert_eq!(filtered, vec!["sd-mm-a", "sd-mm-b"], "已完成投影口径");
            })),
            click("分段：DAG", segment("sd-view-seg", 2)),
            Step::Settle {
                describe: "切到 DAG 视图",
                until: Box::new(|studio, _, cx| {
                    page_of(studio).read(cx).view() == forge_ui::pages::SpecView::Dag
                }),
            },
            Step::ExpectState(Box::new(|studio, _, cx| {
                assert_eq!(
                    page_of(studio).read(cx).projection_computes(),
                    baseline.get() + 2,
                    "新组合 (DAG, 已完成) 只算一次"
                );
            })),
            click("分段：AC 连线", segment("sd-view-seg", 0)),
            Step::Settle {
                describe: "切回 AC 连线（筛选保持已完成）",
                until: Box::new(|studio, _, cx| {
                    let page = page_of(studio).read(cx);
                    page.view() == forge_ui::pages::SpecView::AcLink
                        && page.kpi_filter() == Some(KpiKind::Done)
                }),
            },
            Step::ExpectState(Box::new(|studio, _, cx| {
                let page = page_of(studio);
                let page = page.read(cx);
                assert_eq!(
                    page.projection_computes(),
                    baseline.get() + 2,
                    "切回已算组合 (AC 连线, 已完成) 计算次数 0"
                );
                let filtered: Vec<&str> = page
                    .filtered()
                    .iter()
                    .map(|task| task.local_id.as_str())
                    .collect();
                assert_eq!(
                    filtered,
                    vec!["sd-mm-a", "sd-mm-b"],
                    "切回后投影未变"
                );
            })),
            Step::Snapshot("detail-view-memo"),
            ]));
            steps
        },
    }
}

/// 走查 opener 执行替身：命令永不真跑（结果 Ok 即可触发 toast 回流路径）。
struct ToastOkRunner;
impl CommandRunner for ToastOkRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Ok(RunOutput {
            stdout: String::new(),
            stderr: String::new(),
            code: 0,
        })
    }
}

/// 吸顶夹具 spec（独立 Spec）：25 个链式任务全部 completed（超出泳道窗口 20），
/// 泳道列高超出内容区视口 → sd-canvas 可滚。
fn build_sticky_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-sd-sticky", PROJECT_KEY, "吸顶走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: STICKY_SLUG.to_owned(),
                title: "走查吸顶规格".to_owned(),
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
        .expect("建吸顶走查 spec");
    let ac_json: &'static str = Box::leak(format!(r#"["{ACLINK_AC_ONE}"]"#).into_boxed_str());
    let local_ids: Vec<&'static str> = (1..=STICKY_TASKS)
        .map(|index| -> &'static str { &*Box::leak(format!("sd-t-{index:02}").into_boxed_str()) })
        .collect();
    let items: Vec<BatchAddTaskItem> = (0..STICKY_TASKS)
        .map(|index| BatchAddTaskItem {
            local_id: local_ids[index],
            title: Box::leak(format!("吸顶走查任务 {}", index + 1).into_boxed_str()),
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
    {
        let guard = conn.lock().expect("连接锁");
        batch_add_tasks(
            &guard,
            &WallClock,
            &BatchAddTasksInput {
                project_key: PROJECT_KEY,
                slug: STICKY_SLUG,
                spec_tiers: None,
                tasks: &items,
            },
        )
        .expect("建吸顶走查任务");
    }
    for local_id in &local_ids {
        let guard = conn.lock().expect("连接锁");
        let task_id = guard
            .prepare("SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3")
            .and_then(|mut statement| {
                statement.query_row([PROJECT_KEY, STICKY_SLUG, local_id], |row| {
                    row.get::<_, String>(0)
                })
            })
            .unwrap_or_else(|error| panic!("查吸顶走查任务 {local_id} 失败：{error}"));
        transition_human(
            &guard,
            &WallClock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &task_id,
                to_status: TaskStatus::Completed,
                reason: "吸顶走查任务流转",
            },
            AuditActor::Core,
        )
        .unwrap_or_else(|error| panic!("流转吸顶走查任务 {local_id} 失败：{error}"));
    }
}

/// detail-sticky 场景：滚动内容区后 KPI 行与分段列头仍在视口内
/// 且 bounds 与滚动前相同（常驻顶行不随内容滚动，卡片列随滚动不脱所属状态）。
/// 空态下一步与 toast 回流编排在同一吸顶上下文里，拆分会散落顺序语义。
#[expect(
    clippy::too_many_lines,
    reason = "吸顶 + 空态下一步 + toast 回流同一编排，拆分散落顺序语义"
)]
fn sticky_scenario() -> Scenario {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{STICKY_SLUG}").into_boxed_str());
    let strip_before: &'static std::cell::RefCell<Option<gpui_kit::Bounds<Pixels>>> =
        Box::leak(Box::new(std::cell::RefCell::new(None)));
    let head_before: &'static std::cell::RefCell<Option<gpui_kit::Bounds<Pixels>>> =
        Box::leak(Box::new(std::cell::RefCell::new(None)));
    let swim_heads_before: &'static std::cell::RefCell<Vec<gpui_kit::Bounds<Pixels>>> =
        Box::leak(Box::new(std::cell::RefCell::new(Vec::new())));
    Scenario {
        name: "detail-sticky",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造吸顶夹具", &[], build_sticky_fixture)];
            steps.extend(with_standalone_expand(
                spec_row,
                vec![
                    click("独立 Spec 行（左树真实入口）", by(spec_row)),
                    Step::Settle {
                        describe: "切页到规格详情",
                        until: Box::new(|studio, _, _| {
                            studio.current_page() == PageId::SpecDetail
                        }),
                    },
                    settle_detail_loaded(),
                    click("分段：泳道", segment("sd-view-seg", 3)),
                    Step::Settle {
                        describe: "泳道视图收敛",
                        until: Box::new(|studio, _, cx| {
                            page_of(studio).read(cx).view()
                                == forge_ui::pages::SpecView::Swimlane
                        }),
                    },
                    Step::ExpectState(Box::new(move |_, window, _| {
                        // 滚动前基线：KPI 行与分段列头在场，bounds 记录待比对。
                        for (cell, id) in [(strip_before, "kpi-strip"), (head_before, "sd-card-head")]
                        {
                            let element = window
                                .try_find(eid(id))
                                .unwrap_or_else(|| panic!("吸顶行 {id} 应在场"));
                            assert!(element.visible(), "吸顶行 {id} 应可见");
                            *cell.borrow_mut() = Some(element.bounds());
                        }
                        // 泳道四个状态列头基线（吸顶主体）。
                        let heads = (0..4)
                            .map(|index| {
                                let header = window
                                    .try_find(eid_dyn(format!("sd-swim-col-h-{index}")))
                                    .unwrap_or_else(|| panic!("泳道列头 {index} 应在场"));
                                assert!(header.visible(), "泳道列头 {index} 应可见");
                                header.bounds()
                            })
                            .collect::<Vec<_>>();
                        *swim_heads_before.borrow_mut() = heads;
                    })),
                    Step::Scroll {
                        control: "画布滚到泳道尾部",
                        at: Anchor::By(eid("sd-canvas")),
                        delta: point(px(0.), px(-2000.)),
                    },
                    settle_when("泳道已滚动（尾部「展开更多」滚入视口）", |_, window, _| {
                        window
                            .try_find(eid("sd-swim-more"))
                            .is_some_and(|element| element.visible())
                    }),
                    Step::ExpectState(Box::new(move |_, window, _| {
                        // 吸顶口径：滚动后两行仍在窗口视口内且 bounds 与滚动前相同。
                        let viewport = window.viewport_size();
                        for (cell, id) in [(strip_before, "kpi-strip"), (head_before, "sd-card-head")]
                        {
                            let before = cell
                                .borrow()
                                .unwrap_or_else(|| panic!("滚动前基线 {id} 未记录"));
                            let element = window
                                .try_find(eid(id))
                                .unwrap_or_else(|| panic!("滚动后吸顶行 {id} 应在场"));
                            let bounds = element.bounds();
                            assert!(
                                element.visible(),
                                "滚动后吸顶行 {id} 应仍可见（吸顶）"
                            );
                            assert_eq!(
                                (bounds.origin, bounds.size),
                                (before.origin, before.size),
                                "滚动后吸顶行 {id} bounds 应与滚动前相同"
                            );
                            assert!(
                                bounds.top() >= px(0.)
                                    && bounds.bottom() <= viewport.height
                                    && bounds.left() >= px(0.)
                                    && bounds.right() <= viewport.width,
                                "吸顶行 {id} 应仍在窗口视口内：{bounds:?} viewport {viewport:?}"
                            );
                        }
                        // 泳道状态列头吸顶：滚动后 bounds 与滚动前一致且在视口内。
                        for (index, before) in swim_heads_before.borrow().iter().enumerate() {
                            let header = window
                                .try_find(eid_dyn(format!("sd-swim-col-h-{index}")))
                                .unwrap_or_else(|| panic!("滚动后泳道列头 {index} 应在场"));
                            let bounds = header.bounds();
                            assert!(
                                header.visible(),
                                "滚动后泳道列头 {index} 应可见（吸顶）"
                            );
                            assert_eq!(
                                (bounds.origin, bounds.size),
                                (before.origin, before.size),
                                "滚动后泳道列头 {index} bounds 应与滚动前一致（吸顶）"
                            );
                            assert!(
                                bounds.top() >= px(0.)
                                    && bounds.bottom() <= viewport.height
                                    && bounds.left() >= px(0.)
                                    && bounds.right() <= viewport.width,
                                "滚动后泳道列头 {index} 应在视口内：{bounds:?} viewport {viewport:?}"
                            );
                        }
                    })),
                    Step::Snapshot("detail-sticky"),
                    // 空态下一步：检查点 / 修订记录空态带可点入口，
                    // 点击回流 toast（状态变化取证）。
                    Step::ExpectState(Box::new(|_, window, _| {
                        for (row, button) in [
                            ("sd-ins-cp-empty", "sd-ins-cp-how"),
                            ("history-empty-line", "history-empty-how"),
                        ] {
                            let element = window
                                .try_find(eid(row))
                                .unwrap_or_else(|| panic!("空态行 {row} 应在场"));
                            assert!(element.visible(), "空态行 {row} 应可见");
                            let action = window
                                .try_find(eid(button))
                                .unwrap_or_else(|| panic!("空态 {row} 应带下一步入口 {button}"));
                            assert!(
                                action.visible() && action.bounds().size.width > px(0.),
                                "下一步入口 {button} 应在场可见"
                            );
                        }
                    })),
                    click("检查点空态「实现结算是什么」", by("sd-ins-cp-how")),
                    settle_when("检查点空态下一步 toast 回流", |_, window, _| {
                        !window.find_all(eid("notification")).is_empty()
                    }),
                    Step::Snapshot("detail-cp-empty-next"),
                    click("修订记录空态「记录怎么产生」", by("history-empty-how")),
                    settle_when("修订记录空态下一步 toast 回流", |_, window, _| {
                        !window.find_all(eid("notification")).is_empty()
                    }),
                    Step::Snapshot("detail-history-empty-next"),
                ],
            ));
            steps
        },
    }
}

/// 文档夹具 spec（独立 Spec）：spec.md + design.md，供文档弹窗「打开所属文件夹」。
fn build_fold_fixture() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-sd-fold", PROJECT_KEY, "打开文件夹反馈走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: FOLD_SLUG.to_owned(),
                title: "走查打开文件夹反馈规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec!["打开文件夹反馈判据".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建打开文件夹走查 spec");
    std::fs::write(
        home
            .join("project")
            .join(".forge")
            .join("specs")
            .join(FOLD_SLUG)
            .join("design.md"),
        "# 设计\n\n打开文件夹反馈走查设计文档。\n",
    )
    .expect("写走查 design.md");
}

/// detail-doc-folder-toast 场景：文档弹窗点路径「打开所属文件夹」→
/// 生产 opener（执行走替身）后台回流恰一条 toast。
fn doc_folder_toast_scenario() -> Scenario {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{FOLD_SLUG}").into_boxed_str());
    Scenario {
        name: "detail-doc-folder-toast",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![
                fixture_act("生产写径构造打开文件夹反馈夹具", &[], build_fold_fixture),
                Step::Act {
                    describe: "注入生产 opener（执行缝走替身，toast 路径为真）",
                    action: Box::new(|_, _, cx| {
                        use forge_ui::common::opener::{FolderOpenerHandle, system_folder_opener};
                        cx.set_global(FolderOpenerHandle(system_folder_opener(Arc::new(
                            ToastOkRunner,
                        ))));
                    }),
                },
            ];
            steps.extend(expand_standalone_specs(spec_row));
            steps.extend(vec![
                click("独立 Spec 行（左树真实入口）", by(spec_row)),
                Step::Settle {
                    describe: "切页到规格详情",
                    until: Box::new(|studio, _, _| {
                        studio.current_page() == PageId::SpecDetail
                    }),
                },
                settle_detail_loaded(),
                click("文档树行：spec.md", by("sd-doc-file-spec.md")),
                Step::Settle {
                    describe: "文档序列弹窗入场",
                    until: Box::new(|studio, window, cx| {
                        window.try_find(eid("doc-body")).is_some()
                            && page_of(studio).read(cx).ins_doc_view(cx).is_some()
                    }),
                },
                click("路径值：打开所属文件夹", by("doc-path")),
                settle_when("打开文件夹 toast 回流", |_, window, _| {
                    !window.find_all(eid("notification")).is_empty()
                }),
                // toast 入场动画（自锚点下方滑入）期间 bounds 未达静止位——
                // 先收敛到稳态再断言视口钳制，不在动画帧采样。
                {
                    let last: &'static std::sync::Mutex<Option<(f32, f32)>> =
                        Box::leak(Box::new(std::sync::Mutex::new(None)));
                    settle_when("toast 定位收敛（bounds 与上一帧一致）", move |_, window, _| {
                        let current = window
                            .find_all(eid("notification"))
                            .first()
                            .map(|note| {
                                let b = note.bounds();
                                (
                                    b.origin.y.as_f32(),
                                    b.origin.y.as_f32() + b.size.height.as_f32(),
                                )
                            });
                        let Some(current) = current else {
                            return false;
                        };
                        let mut last = last.lock().expect("toast bounds 互斥锁");
                        let settled = *last == Some(current);
                        *last = Some(current);
                        settled
                    })
                },
                Step::ExpectState(Box::new(|_, window, _| {
                    let notifications = window.find_all(eid("notification"));
                    assert_eq!(
                        notifications.len(),
                        1,
                        "打开所属文件夹应回流恰一条 toast"
                    );
                    let bounds = notifications[0].bounds();
                    let top = bounds.origin.y.as_f32();
                    let bottom = top + bounds.size.height.as_f32();
                    assert!(
                        top >= 0.,
                        "toast bounds.top 应 ≥ 0（不得落在窗口顶边外），实际 {bounds:?}"
                    );
                    assert!(
                        bottom <= window.viewport_size().height.as_f32(),
                        "toast 应完整落在视口内，实际 {bounds:?}"
                    );
                })),
                Step::Snapshot("detail-doc-folder-toast"),
            ]);
            steps
        },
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
        swimlane_empty_scenario(),
        expand_more_scenario(),
        view_memo_scenario(),
        evidence_scenario(),
        evidence_doc_scenario(),
        bugs_scenario(),
        history_scenario(),
        inspector_scenario(),
        docs_tree_scenario(),
        sticky_scenario(),
        doc_folder_toast_scenario(),
        task_dialog_scenario(),
        task_dialog_partial_scenario(),
    ]
}
