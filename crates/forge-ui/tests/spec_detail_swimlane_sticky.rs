//! 规格详情泳道列头吸顶：泳道视图下 sd-canvas 垂直滚动后，
//! 四个状态列头仍吸顶可见（bounds 与滚动前一致且在视口内），
//! 卡片随内容滚动（滚动确已发生）。

#![expect(clippy::expect_used, reason = "夹具写径失败即测试失败，不静默降级")]
#![expect(clippy::panic, reason = "夹具写径失败即测试失败")]

use std::sync::Arc;

use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput};
use forge_task::add::{BatchAddTaskItem, BatchAddTasksInput, batch_add_tasks};
use forge_task::audit::AuditActor;
use forge_task::machines::TaskStatus;
use forge_task::transition::{TransitionInput, transition_human};
use forge_ui::pages::{NavTarget, SpecView};
use forge_ui::studio_read::list_projects;
use forge_ui::{
    CountsLoader, Studio, TreeRailLoader, apply_studio_theme, load_shell_counts, production_reader,
    shell_project_counts, stderr_diag_sink,
};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, ElementId, InputEvent, Modifiers, MouseMoveEvent, ScrollDelta, ScrollEvent,
    SharedString, point, px,
};

#[path = "visual/fixtures.rs"]
mod fixtures;

use fixtures::{FixtureEnv, fx_multi_roadmap};

#[path = "support/project_seed.rs"]
mod project_seed;

const PROJECT_KEY: &str = "";
const SLUG: &str = "swim-sticky";
const TASKS: usize = 20;
const AC: &str = "泳道吸顶判据";

struct WallClock;
impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc::now()
    }
}

/// 生产写径构造泳道夹具：20 张已完成卡（已完成列高超出内容区视口 → sd-canvas 可滚）。
fn build_fixture(home: &std::path::Path) {
    let conn = forge_compose::open_forge_db(home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: SLUG.to_owned(),
                title: "泳道吸顶走查规格".to_owned(),
                tiers: Some(vec!["chore".to_owned()]),
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![AC.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建泳道吸顶走查 spec");
    let ac_json: &'static str = Box::leak(format!("[{AC:?}]").into_boxed_str());
    let local_ids: Vec<&'static str> = (0..TASKS)
        .map(|index| -> &'static str {
            &*Box::leak(format!("swim-sticky-{index:02}").into_boxed_str())
        })
        .collect();
    let items: Vec<BatchAddTaskItem> = (0..TASKS)
        .map(|index| BatchAddTaskItem {
            local_id: local_ids[index],
            title: Box::leak(format!("泳道吸顶任务 {}", index + 1).into_boxed_str()),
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
                slug: SLUG,
                spec_tiers: None,
                tasks: &items,
            },
        )
        .expect("建泳道吸顶走查任务");
    }
    for local_id in &local_ids {
        let guard = conn.lock().expect("连接锁");
        let task_id = guard
            .prepare(
                "SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
            )
            .and_then(|mut statement| {
                statement.query_row([PROJECT_KEY, SLUG, local_id], |row| row.get::<_, String>(0))
            })
            .unwrap_or_else(|error| panic!("查泳道吸顶任务 {local_id} 失败：{error}"));
        transition_human(
            &guard,
            &WallClock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &task_id,
                to_status: TaskStatus::Completed,
                reason: "泳道吸顶走查任务流转",
            },
            AuditActor::Core,
        )
        .unwrap_or_else(|error| panic!("流转泳道吸顶任务 {local_id} 失败：{error}"));
    }
}

fn header_id(index: usize) -> ElementId {
    ElementId::from(SharedString::from(format!("sd-swim-col-h-{index}")))
}

fn card_id(local_id: &str) -> ElementId {
    ElementId::from(SharedString::from(format!("sd-swim-card-{local_id}")))
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "夹具构造、装载等待、滚动与吸顶断言一段成验，拆分会散落同一次滚动的上下文"
)]
fn swimlane_headers_stay_pinned_after_canvas_scroll(cx: &mut gpui_kit::TestAppContext) {
    let env = FixtureEnv::create();
    fx_multi_roadmap(&env);
    project_seed::seed_project_row(
        env.root.path(),
        PROJECT_KEY,
        PROJECT_KEY,
        "泳道吸顶夹具项目",
    );
    build_fixture(env.root.path());
    let home = Arc::new(env.root);

    let counts_loader: CountsLoader = {
        let home = Arc::clone(&home);
        Arc::new(move |_, _| {
            load_shell_counts(
                home.path(),
                &production_reader(home.path()),
                stderr_diag_sink(),
            )
        })
    };
    let tree_loader: TreeRailLoader = Arc::new(|reader, key| {
        forge_ui::pages::project::tree_source::load_tree_rail(reader, key, stderr_diag_sink())
    });

    cx.update(|cx| {
        gpui_kit::init(cx);
        apply_studio_theme(cx);
    });
    let mut entity = None;
    let window = cx.add_window(|window, cx| {
        let studio = cx.new(|cx| {
            Studio::with_loaders_at(
                home.path(),
                counts_loader,
                Arc::new(|root, reader| list_projects(root, &reader, stderr_diag_sink())),
                Arc::new(shell_project_counts),
                Arc::clone(&tree_loader),
                cx,
            )
        });
        entity = Some(studio.clone());
        gpui_kit::component::Root::new(studio, window, cx)
    });
    let studio = entity.expect("壳实体应在开窗时构造");
    cx.run_until_parked();

    studio.update(cx, |studio, _| {
        studio.navigate(
            NavTarget::SpecDetail {
                slug: SLUG.to_owned(),
                view: SpecView::Swimlane,
            },
            None,
        );
    });
    cx.run_until_parked();

    let before = std::cell::RefCell::new(Vec::new());
    let loaded = std::cell::Cell::new(false);
    for _ in 0..200 {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            if window.try_find(header_id(0)).is_none() {
                return;
            }
            let headers: Vec<_> = (0..4)
                .map(|index| window.find(header_id(index)).bounds())
                .collect();
            *before.borrow_mut() = headers;
            loaded.set(window.try_find(card_id("swim-sticky-00")).is_some());
        })
        .expect("渲染失败");
        cx.run_until_parked();
        if loaded.get() {
            break;
        }
    }
    assert!(loaded.get(), "泳道卡应在滚动前渲染在场");

    let before_card = before.borrow()[0];
    let before_headers = before.borrow().clone();

    let scrolled = std::cell::Cell::new(false);
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let canvas = window
            .try_find(card_id("swim-sticky-00"))
            .expect("swim-sticky-00 应在场")
            .bounds()
            .center();
        window.dispatch_event(
            MouseMoveEvent {
                position: canvas,
                modifiers: Modifiers::default(),
                pressed_button: None,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            ScrollEvent {
                position: canvas,
                delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
                modifiers: Modifiers::default(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.refresh();
        window.draw(cx).clear(cx);
        let after_card = window.find(card_id("swim-sticky-00")).bounds();
        scrolled.set(after_card.top() < before_card.top());
    })
    .expect("滚动失败");
    cx.run_until_parked();
    assert!(scrolled.get(), "滚动后泳道卡应上移（滚动确已发生）");

    let viewport = cx
        .update_window(window.into(), |_, window, _| window.viewport_size())
        .expect("视口读取失败");
    cx.update_window(window.into(), |_, window, _| {
        for (index, before) in before_headers.iter().enumerate() {
            let header = window
                .try_find(header_id(index))
                .unwrap_or_else(|| panic!("滚动后列头 {index} 应在场"));
            let bounds = header.bounds();
            assert!(header.visible(), "滚动后列头 {index} 应可见（吸顶）");
            assert_eq!(
                (bounds.origin, bounds.size),
                (before.origin, before.size),
                "滚动后列头 {index} bounds 应与滚动前一致（吸顶）"
            );
            assert!(
                bounds.top() >= px(0.)
                    && bounds.bottom() <= viewport.height
                    && bounds.left() >= px(0.)
                    && bounds.right() <= viewport.width,
                "滚动后列头 {index} 应在视口内：{bounds:?} viewport {viewport:?}"
            );
        }
    })
    .expect("断言失败");
}

const MIXED_SLUG: &str = "dag-swim-mixed";

fn mixed_item(
    local_id: &'static str,
    title: &'static str,
    ac_json: &'static str,
    depends_on: &'static [&'static str],
) -> BatchAddTaskItem<'static> {
    BatchAddTaskItem {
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
    }
}

fn build_mixed_fixture(home: &std::path::Path) {
    let conn = forge_compose::open_forge_db(home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: MIXED_SLUG.to_owned(),
                title: "DAG 与泳道混合夹具".to_owned(),
                tiers: Some(vec!["chore".to_owned()]),
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![AC.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建混合夹具 spec");
    let ac_json: &'static str = Box::leak(format!("[{AC:?}]").into_boxed_str());
    let items = vec![
        mixed_item("t-done", "已完成任务", ac_json, &[]),
        mixed_item("t-run", "进行中任务", ac_json, &["t-done"]),
        mixed_item("t-int", "中断任务", ac_json, &["t-done"]),
        mixed_item("t-wait", "待办任务", ac_json, &[]),
    ];
    {
        let guard = conn.lock().expect("连接锁");
        batch_add_tasks(
            &guard,
            &WallClock,
            &BatchAddTasksInput {
                project_key: PROJECT_KEY,
                slug: MIXED_SLUG,
                spec_tiers: None,
                tasks: &items,
            },
        )
        .expect("建混合夹具任务");
    }
    for (local_id, target) in [
        ("t-done", TaskStatus::Completed),
        ("t-run", TaskStatus::InProgress),
        ("t-int", TaskStatus::Interrupted),
    ] {
        let guard = conn.lock().expect("连接锁");
        let task_id = guard
            .prepare(
                "SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
            )
            .and_then(|mut statement| {
                statement.query_row([PROJECT_KEY, MIXED_SLUG, local_id], |row| {
                    row.get::<_, String>(0)
                })
            })
            .unwrap_or_else(|error| panic!("查任务 {local_id} 失败：{error}"));
        transition_human(
            &guard,
            &WallClock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &task_id,
                to_status: target,
                reason: "混合夹具流转",
            },
            AuditActor::Core,
        )
        .unwrap_or_else(|error| panic!("流转任务 {local_id} 失败：{error}"));
    }
}

fn open_mixed_studio(
    cx: &mut gpui_kit::TestAppContext,
    view: SpecView,
) -> (
    gpui_kit::AnyWindowHandle,
    gpui_kit::Entity<Studio>,
    FixtureEnv,
) {
    let env = FixtureEnv::create();
    fx_multi_roadmap(&env);
    project_seed::seed_project_row(env.root.path(), PROJECT_KEY, PROJECT_KEY, "混合夹具项目");
    build_mixed_fixture(env.root.path());
    let home = Arc::new(env.root.path().to_path_buf());

    let counts_loader: CountsLoader = {
        let home = Arc::clone(&home);
        Arc::new(move |_, _| {
            load_shell_counts(&home, &production_reader(&home), stderr_diag_sink())
        })
    };
    let tree_loader: TreeRailLoader = Arc::new(|reader, key| {
        forge_ui::pages::project::tree_source::load_tree_rail(reader, key, stderr_diag_sink())
    });

    cx.update(|cx| {
        gpui_kit::init(cx);
        apply_studio_theme(cx);
    });
    let mut entity = None;
    let window = cx.add_window(|window, cx| {
        let studio = cx.new(|cx| {
            Studio::with_loaders_at(
                &home,
                counts_loader,
                Arc::new(|root, reader| list_projects(root, &reader, stderr_diag_sink())),
                Arc::new(shell_project_counts),
                Arc::clone(&tree_loader),
                cx,
            )
        });
        entity = Some(studio.clone());
        gpui_kit::component::Root::new(studio, window, cx)
    });
    let studio = entity.expect("壳实体应在开窗时构造");
    cx.run_until_parked();

    studio.update(cx, |studio, _| {
        studio.navigate(
            NavTarget::SpecDetail {
                slug: MIXED_SLUG.to_owned(),
                view,
            },
            None,
        );
    });
    cx.run_until_parked();
    (window.into(), studio, env)
}

#[gpui_kit::test]
fn dag_kpi_filter_updates_nodes_and_keeps_scroll_container(cx: &mut gpui_kit::TestAppContext) {
    let (window, studio, _env) = open_mixed_studio(cx, SpecView::Dag);

    let loaded = std::cell::Cell::new(false);
    for _ in 0..200 {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            loaded.set(
                window.try_find(ElementId::from("sd-view-dag")).is_some()
                    && window.try_find(ElementId::from("node-task-4")).is_some(),
            );
        })
        .expect("渲染失败");
        cx.run_until_parked();
        if loaded.get() {
            break;
        }
    }
    assert!(loaded.get(), "DAG 应渲染 sd-dag-scroll 与 4 个任务节点");

    let page = studio.read_with(cx, |studio, _| {
        studio
            .page_view(forge_ui::pages::PageId::SpecDetail)
            .expect("应在 SpecDetail 页")
            .downcast::<forge_ui::pages::project::spec_detail::SpecDetailPage>()
            .expect("视图类型应为 SpecDetailPage")
    });
    page.update(cx, |page, cx| {
        page.toggle_kpi(
            Some(forge_ui::pages::project::detail_data::KpiKind::Done),
            cx,
        );
    });
    cx.run_until_parked();

    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let node1 = window
            .try_find(ElementId::from("node-task-1"))
            .expect("Done 筛选后应保留第 1 个已完成节点");
        assert!(node1.visible(), "Done 筛选后第 1 个已完成节点应可见");
        assert!(
            window.try_find(ElementId::from("node-task-2")).is_none(),
            "Done 筛选后不应保留其余任务节点"
        );
    })
    .expect("断言失败");

    page.update(cx, |page, cx| {
        page.toggle_kpi(None, cx);
    });
    cx.run_until_parked();

    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let node4 = window
            .try_find(ElementId::from("node-task-4"))
            .expect("取消筛选后应恢复全部 4 个任务节点");
        assert!(node4.visible(), "取消筛选后第 4 个节点应可见");
    })
    .expect("断言失败");
}

#[gpui_kit::test]
fn swimlane_fills_wide_viewport_scrolls_narrow_and_places_interrupted_in_col3(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (window, studio, _env) = open_mixed_studio(cx, SpecView::Swimlane);

    let loaded = std::cell::Cell::new(false);
    for _ in 0..200 {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            loaded.set(window.try_find(card_id("t-int")).is_some());
        })
        .expect("渲染失败");
        cx.run_until_parked();
        if loaded.get() {
            break;
        }
    }
    assert!(loaded.get(), "泳道混合夹具应渲染完成");

    let lanes = studio.read_with(cx, |studio, cx| {
        studio
            .page_view(forge_ui::pages::PageId::SpecDetail)
            .expect("应在 SpecDetail 页")
            .downcast::<forge_ui::pages::project::spec_detail::SpecDetailPage>()
            .expect("视图类型应为 SpecDetailPage")
            .read(cx)
            .swimlane()
            .expect("泳道投影应已缓存")
            .clone()
    });
    assert!(
        lanes[2].iter().any(|t| t.local_id == "t-int"),
        "interrupted 任务应归入第 3 列（阻塞 / 中断）"
    );

    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let frame = window.find(ElementId::from("sd-content")).bounds();
        let view = window.find(ElementId::from("sd-view-swimlane")).bounds();
        assert!(
            (view.size.width.as_f32() - frame.size.width.as_f32()).abs() <= 40.,
            "宽屏下泳道应铺满帧宽，frame={:?} view={:?}",
            frame.size,
            view.size
        );
        let col_bounds: Vec<_> = (0..4)
            .map(|i| {
                window
                    .find(ElementId::from(SharedString::from(format!(
                        "sd-swim-col-{i}"
                    ))))
                    .bounds()
            })
            .collect();
        let col2 = col_bounds[2];
        let card_int = window.find(card_id("t-int")).bounds();
        assert!(
            card_int.left() >= col2.left() && card_int.right() <= col2.right(),
            "t-int 卡片应落在第 3 列范围内：card={card_int:?} col2={col2:?}"
        );

        window.resize(gpui_kit::size(px(700.), px(900.)));
        window.refresh();
        window.draw(cx).clear(cx);
        let narrow_view = window.find(ElementId::from("sd-view-swimlane")).bounds();
        assert!(
            narrow_view.size.width >= px(850.),
            "窄屏下泳道应保持最小宽以触发横滚：{:?}",
            narrow_view.size
        );
    })
    .expect("几何断言失败");
}
