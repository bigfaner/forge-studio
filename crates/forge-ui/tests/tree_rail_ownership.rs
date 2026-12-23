//! 左树所有权上收：TreeRailState 由 Studio 壳层持有，页面挂载只接线渲染——
//! 导航前后树实体同一实例，`load_tree_rail` 恰在项目选中时装载一次，
//! 换页不再重建树。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use forge_ui::pages::NavTarget;
use forge_ui::studio_read::list_projects;
use forge_ui::{
    CountsLoader, Studio, TreeRailLoader, load_shell_counts, production_reader,
    shell_project_counts, stderr_diag_sink,
};
use gpui_kit::AppContext as _;

#[path = "visual/fixtures.rs"]
mod fixtures;
#[path = "support/project_seed.rs"]
mod project_seed;

use fixtures::{FIX_PROJECT_KEY, FixtureEnv, fx_multi_roadmap};

fn counting_tree_loader(calls: &Arc<AtomicU64>) -> TreeRailLoader {
    let calls = Arc::clone(calls);
    Arc::new(move |reader, key| {
        calls.fetch_add(1, Ordering::SeqCst);
        forge_ui::pages::project::tree_source::load_tree_rail(reader, key, stderr_diag_sink())
    })
}

#[gpui_kit::test]
fn tree_rail_is_owned_by_shell_and_survives_navigation(cx: &mut gpui_kit::TestAppContext) {
    let home = FixtureEnv::create();
    fx_multi_roadmap(&home);
    project_seed::seed_project_row(
        home.root.path(),
        FIX_PROJECT_KEY,
        FIX_PROJECT_KEY,
        "左树所有权夹具",
    );
    let home = Arc::new(home.root);

    let tree_calls = Arc::new(AtomicU64::new(0));
    let tree_loader = counting_tree_loader(&tree_calls);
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
    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
    });
    let mut entity = None;
    let window = cx.add_window(|_, cx| {
        let studio = Studio::with_loaders_at(
            home.path(),
            counts_loader,
            Arc::new(|root, reader| list_projects(root, &reader, stderr_diag_sink())),
            Arc::new(shell_project_counts),
            Arc::clone(&tree_loader),
            cx,
        );
        entity = Some(cx.entity());
        studio
    });
    let studio = entity.expect("壳实体应在开窗时构造");
    cx.run_until_parked();

    let rail_before = studio.update(cx, |studio, _| studio.rail());
    let rail_before = rail_before.expect("项目选中后壳层持有左树实体");
    assert_eq!(tree_calls.load(Ordering::SeqCst), 1, "项目选中时装载恰一次");

    // 导航到台账页：页面视图重建，树实体不得重建、装载不得重跑。
    studio.update(cx, |studio, cx| {
        studio.navigate(NavTarget::Ledger, None);
        cx.notify();
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .expect("渲染失败");
    cx.run_until_parked();

    studio.update(cx, |studio, _| {
        assert_eq!(studio.current_page(), forge_ui::pages::PageId::Ledger);
        let rail_after = studio.rail().expect("导航后壳层仍持有左树实体");
        assert_eq!(
            rail_before, rail_after,
            "导航前后左树实体为同一实例（TreeRailState 不随页面重建）"
        );
    });
    assert_eq!(
        tree_calls.load(Ordering::SeqCst),
        1,
        "页面挂载零 load_tree_rail 调用"
    );
}
