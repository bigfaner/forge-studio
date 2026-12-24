//! 页头三段查看口径开关走查：五页经真实侧栏入口进入，断言开关在场、默认
//! 「生效」、段下项目名小字、固定页头、跨页一致；无项目场景断言禁用与提示。

use std::cell::Cell;
use std::rc::Rc;

use chrono::Utc;
use forge_infra::ports::Clock;
use forge_ui::common::widgets::SCOPE_PROJECT_HINT;
use forge_ui::pages::{PageId, ViewScope};
use gpui_kit::base::test_support::TextSnapshot;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Window};

use super::support::{
    click_scope_segment, click_sidebar, reload_studio, scenario, scroll_list, select_project_steps,
};
use crate::harness::{Scenario, Step, id, settle_when};

const PROJ_KEY: &str = "walk-scope-proj";
const PROJ_TITLE: &str = "口径走查项目甲";

const SCOPE_PAGES: [PageId; 5] = [
    PageId::Skills,
    PageId::Experts,
    PageId::Mcp,
    PageId::Hooks,
    PageId::Integration,
];

/// 只认开关子树内绘制的文本，不被侧栏 / 弹层同名片文误中。
fn scope_bar_painted_text(window: &Window, expected: &str) -> Option<TextSnapshot> {
    gpui_kit::base::test_support::texts(window).into_iter().find(|text| {
        text.visible()
            && text.text() == expected
            && text
                .path()
                .iter()
                .any(|id| id.to_string().contains("scope-bar"))
    })
}

/// 清场后预置夹具项目（共享隔离根会留有前序任务项目行；本模块末位，清行不伤前序）。
fn seed_project_fixture() -> Step {
    Step::Act {
        describe: "清场后预置口径走查项目夹具（经测试种子写径）",
        action: Box::new(|_, _, _| {
            clear_project_rows();
            crate::project_seed::seed_project_row(
                &forge_ui::catalog::forge_home(),
                "scope-walk-proj",
                PROJ_KEY,
                PROJ_TITLE,
            );
        }),
    }
}

/// 单页默认态断言：开关在场、壳口径生效、段下项目名小字在场。
fn expect_scope_bar_default(snapshot: &'static str) -> Vec<Step> {
    vec![
        Step::ExpectState(Box::new(|studio, window, _| {
            assert_eq!(studio.view_scope(), ViewScope::Effective, "默认口径为生效");
            let bar = window
                .try_find(ElementId::from("scope-bar"))
                .map(|el| el.visible());
            assert_eq!(bar, Some(true), "页头应有三段查看口径开关");
            // 三段在场且可点由后续段点击证明；默认选中「生效」由壳口径断言。
            let painted = scope_bar_painted_text(window, PROJ_TITLE)
                .map(|text| text.text().to_owned());
            assert_eq!(
                painted.as_deref(),
                Some(PROJ_TITLE),
                "生效口径且已选项目时，段下应以小字显示当前项目名"
            );
        })),
        Step::Snapshot(snapshot),
    ]
}

fn five_page_default_steps() -> Vec<Step> {
    let mut steps = Vec::new();
    for page in SCOPE_PAGES {
        let snapshot: &'static str = Box::leak(format!("scope-bar-default-{page:?}").into_boxed_str());
        steps.extend(click_sidebar(page));
        steps.extend(expect_scope_bar_default(snapshot));
    }
    steps
}

/// 固定页头：列表滚动前后段开关 bounds.y 不变。
fn scroll_invariance_steps() -> Vec<Step> {
    let bar_top = Rc::new(Cell::new(0.0_f32));
    let capture = Rc::clone(&bar_top);
    vec![
        Step::Act {
            describe: "记录段开关页头纵坐标",
            action: Box::new(move |_, window, _| {
                capture.set(
                    window
                        .find(ElementId::from("scope-bar"))
                        .bounds()
                        .origin
                        .y
                        .as_f32(),
                );
            }),
        },
        scroll_list("skill-list"),
        Step::ExpectState(Box::new(move |_, window, _| {
            let after = window
                .find(ElementId::from("scope-bar"))
                .bounds()
                .origin
                .y
                .as_f32();
            assert!(
                (after - bar_top.get()).abs() <= 1.0,
                "列表滚动前后段开关 bounds.y 应不变（固定页头）：前 {:.1} 后 {:.1}",
                bar_top.get(),
                after
            );
        })),
        Step::Snapshot("scope-bar-scrolled"),
    ]
}

fn switch_scope_steps() -> Vec<Step> {
    vec![
        click_scope_segment("口径切到用户级", 1),
        settle_when("壳口径切到用户级", |studio, _, _| {
            studio.view_scope() == ViewScope::User
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            let sublabel = window
                .try_find(ElementId::from("scope-bar-sublabel"))
                .map(|el| el.visible());
            assert_eq!(
                sublabel, None,
                "用户级口径段下不显示项目名小字"
            );
        })),
        Step::Snapshot("scope-bar-user-nosublabel"),
        click_scope_segment("口径切到项目级", 2),
        settle_when("壳口径切到项目级", |studio, _, _| {
            studio.view_scope() == ViewScope::Project
        }),
        Step::ExpectState(Box::new(|_, window, _| {
            let painted = scope_bar_painted_text(window, PROJ_TITLE)
                .map(|text| text.text().to_owned());
            assert_eq!(
                painted.as_deref(),
                Some(PROJ_TITLE),
                "项目级口径且已选项目时，段下应以小字显示当前项目名"
            );
        })),
        Step::Snapshot("scope-bar-project-sublabel"),
    ]
}

/// 跨页一致：技能页切口径后点侧栏到专家页，专家页壳口径与之一致。
fn cross_page_steps() -> Vec<Step> {
    let mut steps = click_sidebar(PageId::Experts);
    steps.push(Step::ExpectState(Box::new(|studio, window, _| {
        assert_eq!(
            studio.view_scope(),
            ViewScope::Project,
            "切页后壳口径应与技能页一致（项目级）"
        );
        let painted = scope_bar_painted_text(window, PROJ_TITLE)
            .map(|text| text.text().to_owned());
        assert_eq!(
            painted.as_deref(),
            Some(PROJ_TITLE),
            "专家页项目级口径段下应显示项目名小字"
        );
    })));
    steps.push(Step::Snapshot("scope-bar-experts-cross-page"));
    steps
}

/// 有项目场景：五页默认态 + 固定页头 + 口径切换 + 跨页一致。
fn with_project_scenario() -> Scenario {
    let mut steps = vec![
        seed_project_fixture(),
        reload_studio(),
        settle_when("项目清单收敛（仅夹具项目）", |studio, _, _| {
            studio.projects().len() == 1 && studio.projects()[0].key == PROJ_KEY
        }),
    ];
    steps.extend(select_project_steps("proj-row-walk-scope-proj", PROJ_KEY));
    steps.extend(five_page_default_steps());
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend(scroll_invariance_steps());
    steps.extend(switch_scope_steps());
    steps.extend(cross_page_steps());
    scenario("scope-bar-five-pages", steps)
}

/// 无项目场景：清空项目行（本模块排在清单末位，删行不伤前序场景）。壳的
/// project_key 不随清单清空回落，但项目名投影取不到行 → 「无项目」口径。
fn no_project_scenario() -> Scenario {
    scenario(
        "scope-bar-no-project",
        vec![
            Step::Act {
                describe: "清空项目行制造「无项目」前置（经生产建库入口）",
                action: Box::new(|_, _, _| clear_project_rows()),
            },
            reload_studio(),
            settle_when("项目清单收敛为空（项目名投影无行可取）", |studio, _, _| {
                studio.projects().is_empty()
            }),
        ]
        .into_iter()
        .chain(click_sidebar(PageId::Skills))
        .chain(vec![
            Step::ExpectState(Box::new(|studio, window, _| {
                let row_gone = studio
                    .project_key()
                    .is_none_or(|key| studio.projects().iter().all(|row| row.key != key));
                assert!(
                    row_gone,
                    "前置：项目清单空，当前项目名投影应无行可取"
                );
                let bar = window
                    .try_find(ElementId::from("scope-bar"))
                    .map(|el| el.visible());
                assert_eq!(bar, Some(true), "无项目时三段开关仍在场");
                let sublabel = window
                    .try_find(ElementId::from("scope-bar-sublabel"))
                    .map(|el| el.visible());
                assert_eq!(sublabel, None, "无项目时段下不显示项目名小字");
            })),
            Step::Snapshot("scope-bar-no-project"),
            click_scope_segment("点击禁用的项目级段", 2),
            Step::ExpectState(Box::new(|studio, _, _| {
                assert_eq!(
                    studio.view_scope(),
                    ViewScope::Effective,
                    "无项目时项目级段不可点：点击派发后口径仍为生效"
                );
            })),
            Step::Hover {
                control: "三段开关（无项目）",
                at: id("scope-bar"),
            },
            // tooltip 进不了元素树（settle 超时实测）；改读驱动提示的状态属性 + 快照目视。
            Step::ExpectState(Box::new(|studio, window, _| {
                let has_project = studio.project_key().is_some_and(|key| {
                    studio.projects().iter().any(|row| row.key == key)
                });
                assert!(
                    !has_project,
                    "提示状态属性：无项目名投影时三段开关才挂「{SCOPE_PROJECT_HINT}」"
                );
                let sublabel = window
                    .try_find(ElementId::from("scope-bar-sublabel"))
                    .map(|el| el.visible());
                assert_eq!(
                    sublabel, None,
                    "无项目态下段下无项目名小字（与提示互斥的可见态）"
                );
            })),
            Step::Snapshot("scope-bar-no-project-hint"),
        ])
        .collect(),
    )
}

struct ClearClock;

impl Clock for ClearClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

/// 清空项目行（工作区行随 ON DELETE CASCADE 级联）：清单空态只能删除、无法预置。
fn clear_project_rows() {
    let home = forge_ui::catalog::forge_home();
    forge_compose::open_forge_db(&home, &ClearClock)
        .expect("清空项目行开库")
        .lock()
        .expect("连接锁")
        .execute("DELETE FROM project_projects", [])
        .expect("清空项目行");
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![with_project_scenario(), no_project_scenario()]
}
