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
use forge_task::claim::{ClaimInput, claim as claim_task};
use forge_task::machines::TaskStatus;
use forge_task::submit::{
    SettlementGates, SubmitInput, SubmitResult, submit,
};
use forge_task::transition::{TransitionInput, transition_human};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::pages::project::detail_data::KpiKind;
use forge_ui::pages::project::spec_detail::SpecDetailPage;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, Pixels, Size, Window, px};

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

const ACLINK_SLUG: &str = "sd-aclink";
const ACLINK_AC_ONE: &str = "走查连线判据一";
const ACLINK_AC_TWO: &str = "走查连线判据二";

const ACLINK_HOVER_SLUG: &str = "sd-aclink-h";

/// AC 连线视图容器左右内边距（页面 wrapper `px(14)` ×2）：实测列宽折算源 = 容器宽 − 内边距。
const VIEW_INSET: f32 = 28.;

/// 高亮卡背景（hl `#f8fbff`）与父 AC 达标态背景（hl-pass `#f6fef9`）。
const HL_BG: (u8, u8, u8) = (0xf8, 0xfb, 0xff);
const HL_PASS_BG: (u8, u8, u8) = (0xf6, 0xfe, 0xf9);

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

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        head_scenario(),
        kpi_scenario(),
        aclink_scenario(),
        aclink_hover_scenario(),
    ]
}
