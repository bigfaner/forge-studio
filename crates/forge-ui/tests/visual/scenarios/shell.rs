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
use gpui_kit::{ElementId, Pixels, Size, Window, point, px};

use crate::harness::{self, Anchor, Scenario, Step, id};
use super::support::{
    WALKTHROUGH_SIZE, click, click_sidebar, expect_nav, reload_studio, settle_projects_loaded,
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
    for key in ["walk-shell", "walk-shell-b"] {
        crate::project_seed::seed_project_row(&home, key, key, "壳走查项目");
    }
    let conn = forge_compose::open_forge_db(&home, &WalkClock).expect("走查临时库打开失败");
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

/// 命令面板入口全壳不残留：按钮不在场，⌘K 提示与「命令面板」文本不在任何
/// 绘制文本内（含底部状态栏右端残留面）。
fn expect_no_palette_in_top_bar() -> Step {
    Step::ExpectState(Box::new(|_, window, _| {
        assert!(
            window
                .try_find(ElementId::from("open-command-palette"))
                .is_none(),
            "标题栏不应再有「命令面板」按钮"
        );
        let all_texts = || {
            gpui_kit::base::test_support::texts(window)
                .into_iter()
                .filter(gpui_kit::base::test_support::TextSnapshot::visible)
                .map(|text| text.text().to_owned())
                .collect::<Vec<_>>()
        };
        for token in ["⌘K", "命令面板"] {
            assert!(
                !all_texts().iter().any(|text| text == token),
                "壳层不应再有「{token}」提示文本（含状态栏残留面）"
            );
        }
    }))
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
const SECOND_SPEC_SLUG: &str = "walk-spec-detail-second";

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
            studio.current_page(),
            |id: &str| studio.milestone_crumb_labels().get(id).cloned(),
        ));
        let actual_labels: Vec<String> =
            items.iter().map(|crumb| crumb.label.clone()).collect();
        let actual_clickables: Vec<bool> =
            items.iter().map(|crumb| crumb.clickable).collect();
        assert_eq!(actual_labels, labels, "面包屑各级应在场");
        assert_eq!(actual_clickables, clickables, "末级不可点，非末级可点");
    }))
}

/// 页面可见文本不含上一页 Spec 路径（期望片段经 Path::join 构造，禁分隔符字面量）。
fn expect_no_prev_spec_path() -> Step {
    let spec_dir = std::path::Path::new(".forge").join("specs").display().to_string();
    Step::ExpectState(Box::new(move |_, window, _| {
        let text = super::support::page_text(window);
        assert!(
            !text.contains(&spec_dir),
            "顶级导航页面包屑/页面文本不应残留上一页 Spec 路径片段 {spec_dir:?}"
        );
        assert!(
            !text.contains(CRUMB_SPEC_SLUG),
            "顶级导航页不应残留上一页 Spec slug {CRUMB_SPEC_SLUG:?}"
        );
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
    vec![
        rail_scenario(),
        statusbar_scenario(),
        crumbs_scenario(),
        crumbs_topnav_scenario(),
        badge_scenario(),
        badge_three_digit_scenario(),
    ]
}

/// 待裁决徽标夹具：单一项目预置 `count` 枚待验收 spec（批内幂等：已存在则跳过）。
fn seed_pending_specs(project_key: &str, title: &str, count: u32) {
    let home = forge_ui::catalog::forge_home();
    crate::project_seed::seed_project_row(&home, project_key, project_key, title);
    let conn = forge_compose::open_forge_db(&home, &WalkClock).expect("走查临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("walkthrough-project"),
    };
    for ix in 0..count {
        let slug = format!("badge-pending-{ix}");
        if specs
            .find_spec(project_key, &slug)
            .expect("查走查 spec 失败")
            .is_some()
        {
            continue;
        }
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: project_key.to_owned(),
                    slug: slug.clone(),
                    title: title.to_owned(),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "G".to_owned(),
                        brief: None,
                        acs: vec![format!("{title} AC")],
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
                        slug: slug.clone(),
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

fn seed_two_digit_badge_fixture() {
    seed_pending_specs("walk-badge", "两位数徽标走查规格", 10);
}

fn seed_three_digit_badge_fixture() {
    seed_pending_specs("walk-badge-3d", "三位数徽标走查规格", 100);
}

/// 徽标锚点绘制圆的右缘：徽标容器是零宽锚点，绘制圆自锚点右缘溢出 4px/位。
fn badge_painted_right(anchor_left: Pixels, digits: f32) -> Pixels {
    anchor_left + px(4. * digits)
}

fn badge_digits(pending: u64) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "位数 ≤3，f32 精度足够")]
    let digits = if pending > 99 {
        3
    } else {
        pending.to_string().len()
    } as f32;
    digits
}

/// 概览菜单行内的徽标快照：`nav-badge` 在 4 个入口同名，按路径含 nav-5 筛选。
fn badge_in_overview_row(window: &Window) -> Option<gpui_kit::base::test_support::ElementSnapshot> {
    window
        .find_all(ElementId::from("nav-badge"))
        .into_iter()
        .find(|badge| badge.path().iter().any(|id| id.to_string().contains("nav-5")))
}

/// 两位/三位数待裁决徽标：展开态 suffix 容器含于菜单行右缘、宽度含位数补位
/// padding；折叠态绘制圆超出钮缘 2px 且仍在 48px 图标栏内、不被裁切。
/// `digits` 为预期绘制位数（三位数经 Badge `max(99)` 绘制 `99+`）。
fn badge_scenario_with(
    name: &'static str,
    seed_describe: &'static str,
    seed: fn(),
    min_pending: u64,
    digits: f32,
) -> Scenario {
    let slot_width = px(4. * digits - 2.);
    Scenario {
        ignored: false,
        name,
        size: WALKTHROUGH_SIZE,
        steps: vec![
            Step::Act {
                describe: seed_describe,
                action: Box::new(move |_, _, _| seed()),
            },
            reload_studio(),
            settle_projects_loaded(),
            settle_badge_aggregate(),
            Step::ExpectState(Box::new(move |studio, window, _| {
                let pending = studio.counts().pending;
                assert!(
                    pending >= min_pending,
                    "该位数形态需 ≥{min_pending} 条待裁决，实际 {pending}"
                );
                // 行 id 是 NamedChild(nav-5, "0") 形态（gpui-kit SidebarMenuItem 注册）。
                let row = window
                    .find(ElementId::from((ElementId::from("nav-5"), "0")))
                    .bounds();
                let badge = badge_in_overview_row(window)
                    .expect("概览行内应有徽标")
                    .bounds();
                let painted_right = badge_painted_right(badge.left(), badge_digits(pending));
                assert!(
                    painted_right <= row.right() + px(0.5),
                    "展开态徽标绘制右缘应含于菜单行右缘（不被裁切）：painted {painted_right:?} row {:?}",
                    row.right()
                );
                assert!(
                    badge.left() >= row.left() - px(0.5),
                    "展开态徽标应起于菜单行内：badge {badge:?} row {row:?}"
                );
            })),
            Step::Snapshot(name),
            Step::ExpectState(Box::new(move |_, window, _| {
                // 宽度 = 位数补位右内边距；裁切布局无补位即回落 0 而红。
                let width = badge_in_overview_row(window)
                    .expect("概览行内应有徽标")
                    .bounds()
                    .size
                    .width;
                assert!(
                    width >= slot_width - px(1.) && width <= slot_width + px(1.),
                    "展开态徽标容器宽应为 {digits} 位数补位 {slot_width:?}（4px/位 × {digits} − 2px），实际 {width:?}"
                );
            })),
            click("侧栏收起", id("toggle-nav")),
            settle_sidebar_width("折叠宽度收敛"),
            Step::ExpectState(Box::new(|studio, window, _| {
                let pending = studio.counts().pending;
                let digits = badge_digits(pending);
                let btn = window.find(ElementId::from("nav-btn-project")).bounds();
                let anchors = window.find_all(ElementId::from("nav-badge-rail"));
                let anchor = anchors
                    .into_iter()
                    // 锚点是零尺寸元素，center.y = origin.y：与钮行顶对齐比较。
                    .find(|badge| (badge.bounds().origin.y - btn.origin.y).abs() <= px(2.))
                    .expect("项目钮同行应有一枚折叠徽标锚点")
                    .bounds();
                let painted_right = badge_painted_right(anchor.left(), digits);
                assert!(
                    (painted_right - (btn.right() + px(2.))).abs() <= px(1.),
                    "折叠态徽标绘制右缘应超出 36px 钮缘 2px：painted {painted_right:?} btn right {:?}",
                    btn.right()
                );
                assert!(
                    painted_right <= px(forge_ui::shell::SIDEBAR_COLLAPSED_WIDTH),
                    "折叠态徽标绘制右缘不得超出 48px 图标栏（不被裁切）：{painted_right:?}"
                );
                assert!(
                    painted_right - px(20.) >= px(0.),
                    "折叠态徽标绘制左缘（三位圆宽 ≤20px）不得出窗：{painted_right:?}"
                );
            })),
            Step::Snapshot(Box::leak(format!("{name}-collapsed").into_boxed_str())),
        ],
    }
}

fn badge_scenario() -> Scenario {
    badge_scenario_with(
        "shell-badge-two-digits",
        "预置 10 条待裁决夹具（经内核写径，批内幂等）",
        seed_two_digit_badge_fixture,
        10,
        2.,
    )
}

/// 三位数徽标场景：≥100 枚待裁决经 Badge `max(99)` 绘制 `99+`，完整露出不被裁切。
fn badge_three_digit_scenario() -> Scenario {
    badge_scenario_with(
        "shell-badge-three-digits",
        "预置 100 条待裁决夹具（经内核写径，批内幂等）",
        seed_three_digit_badge_fixture,
        100,
        3.,
    )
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
            expect_no_palette_in_top_bar(),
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
                // 状态栏把执行中的对象称「任务」，不出现「工人」。
                let workers_text =
                    crate::scenarios::support::text_under(window, "statusbar-workers");
                assert!(
                    workers_text.contains("任务执行中"),
                    "状态栏应显示「N 个任务执行中 · N 槽位」，实际「{workers_text}」"
                );
                assert!(
                    !workers_text.contains("工人"),
                    "状态栏不应出现「工人」，实际「{workers_text}」"
                );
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

#[expect(
    clippy::too_many_lines,
    reason = "面包屑下钻 / 回跳 / 同层替换 / 一级菜单清栈在同一场景串链"
)]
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
            // 同层下钻替换不追加，面包屑恒 ≤ 4 级。
            navigate_shell(
                NavTarget::Milestone {
                    roadmap: CRUMB_ROADMAP_SLUG.to_owned(),
                    id: CRUMB_MILESTONE_ID.to_owned(),
                },
                "回链内下钻到里程碑",
            ),
            settle_page(PageId::RoadmapXray),
            navigate_shell(
                NavTarget::SpecDetail {
                    slug: CRUMB_SPEC_SLUG.to_owned(),
                    view: SpecView::AcLink,
                },
                "回链内下钻到 Spec",
            ),
            settle_page(PageId::SpecDetail),
            navigate_shell(
                NavTarget::SpecDetail {
                    slug: SECOND_SPEC_SLUG.to_owned(),
                    view: SpecView::AcLink,
                },
                "同层再次下钻到另一个 Spec",
            ),
            settle_page(PageId::SpecDetail),
            expect_crumbs(
                &[
                    "概览",
                    CRUMB_ROADMAP_SLUG,
                    CRUMB_MILESTONE_ID,
                    SECOND_SPEC_SLUG,
                ],
                &[true, true, true, false],
            ),
            expect_nav_stack(vec![
                NavTarget::Roadmap {
                    slug: CRUMB_ROADMAP_SLUG.to_owned(),
                },
                NavTarget::Milestone {
                    roadmap: CRUMB_ROADMAP_SLUG.to_owned(),
                    id: CRUMB_MILESTONE_ID.to_owned(),
                },
                NavTarget::SpecDetail {
                    slug: SECOND_SPEC_SLUG.to_owned(),
                    view: SpecView::AcLink,
                },
            ]),
            Step::Snapshot("shell-crumbs-spec-replace"),
            // 一级菜单清栈重进：面包屑不残留 Roadmap 链。
            navigate_shell(NavTarget::Ledger, "导航到一级菜单 Bug 台账"),
            settle_page(PageId::Ledger),
            expect_crumbs(&["概览", "Bug 台账"], &[true, false]),
            expect_nav_stack(vec![NavTarget::Ledger]),
            Step::Snapshot("shell-crumbs-ledger-menu"),
        ],
    }
}

/// 顶级导航切页面包屑：先经导航栈进入 Spec 详情制造上一页
/// Spec 路径，再点真实侧栏入口切 Hooks / MCP——面包屑只显页名，页面文本
/// 不残留上一页 Spec 路径（期望片段经 Path::join 构造）。
fn crumbs_topnav_scenario() -> Scenario {
    let mut steps = Vec::new();
    steps.push(navigate_shell(
        NavTarget::SpecDetail {
            slug: CRUMB_SPEC_SLUG.to_owned(),
            view: SpecView::AcLink,
        },
        "先进入 Spec 详情（制造上一页 Spec 路径）",
    ));
    steps.push(settle_page(PageId::SpecDetail));
    steps.push(expect_crumbs(&["概览", CRUMB_SPEC_SLUG], &[true, false]));
    steps.extend(click_sidebar(PageId::Hooks));
    steps.push(expect_crumbs(&["概览", "Hooks"], &[true, false]));
    steps.push(expect_no_prev_spec_path());
    steps.push(Step::Snapshot("shell-crumbs-topnav-hooks"));
    steps.extend(click_sidebar(PageId::Mcp));
    steps.push(expect_crumbs(&["概览", "MCP"], &[true, false]));
    steps.push(expect_no_prev_spec_path());
    steps.push(Step::Snapshot("shell-crumbs-topnav-mcp"));
    Scenario {
        ignored: false,
        name: "shell-crumbs-topnav",
        size: WALKTHROUGH_SIZE,
        steps,
    }
}
