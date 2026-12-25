//! 装配请求数断言（studio-read-faces G5，api-usage §8）：测试组合根以
//! `RecordingReader` 装饰器替换 `StudioReader`，断言挂载壳 + 概览的装配调用次数
//! 为常量、且与夹具规模无关——同一装配序列在基准规模与翻倍规模下次数相同。
//! 规模档 `#[ignore]`（test-strategy §8.2：不进提交门禁常规跑，收口轮取证跑）。

#[path = "visual/fixtures.rs"]
mod fixtures;
#[path = "support/project_seed.rs"]
pub mod project_seed;
#[path = "support/mod.rs"]
pub mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fixtures::scale::{fx_scale, fx_scale_real};
use fixtures::{FIX_PROJECT_KEY, FixtureEnv};
use forge_ui::pages::project::tree_source::load_tree_rail;
use forge_ui::production_reader;
use forge_ui::studio_read::{
    StudioReaderHandle, list_projects, load_shell_counts, shell_project_counts, stderr_diag_sink,
};
use gpui_kit::AppContext as _;
use gpui_kit::test::TestWindowExt as _;
use support::RecordingReader;

/// 挂载壳 + 概览的期望次数：壳 shell_status 各 1（聚合计数 + 项目清单）；左树
/// 归壳层装载 1 + 概览首条 Roadmap 派生 1（project_tree 共 2）+ overview_summary
/// 1 + 工人 / 尝试 / spec_cards 各 1；其余按需，项目名经种子注入不加调用。
const MOUNT_SHELL_STATUS_CALLS: usize = 2;
const MOUNT_PROJECT_TREE_CALLS: usize = 2;
const MOUNT_OVERVIEW_SUMMARY_CALLS: usize = 1;
const MOUNT_ACTIVE_WORKERS_CALLS: usize = 1;
const MOUNT_LIST_ATTEMPTS_CALLS: usize = 1;
const MOUNT_SPEC_CARDS_CALLS: usize = 1;

fn counting_reader_of(env: &FixtureEnv) -> RecordingReader {
    RecordingReader::new(production_reader(env.root.path()))
}

fn mount_shell_and_overview(forge_root: &Path, counting: &RecordingReader) {
    let reader = counting.shared();
    let _ = load_shell_counts(forge_root, &reader, stderr_diag_sink());
    let _ = list_projects(forge_root, &reader, stderr_diag_sink());
    let _ = load_tree_rail(&reader, FIX_PROJECT_KEY, stderr_diag_sink()); // 壳层装载
    let _ = reader.project_tree(&forge_dispatch::studio_read::ProjectTreeInput {
        project_key: FIX_PROJECT_KEY.to_owned(),
    }); // 概览派生
}

fn assert_mount_constants(counting: &RecordingReader) {
    assert_eq!(
        counting.count(RecordingReader::SHELL_STATUS),
        MOUNT_SHELL_STATUS_CALLS,
        "壳装配 shell_status 次数偏离常量（聚合计数 + 项目清单各 1）"
    );
    assert_eq!(
        counting.distinct_keys(RecordingReader::SHELL_STATUS),
        1,
        "shell_status 应以同一批项目键读取，不得逐项目换参调用"
    );
    assert_eq!(
        counting.count(RecordingReader::PROJECT_TREE),
        MOUNT_PROJECT_TREE_CALLS,
        "概览左树 project_tree 次数偏离常量"
    );
    assert_eq!(
        counting.distinct_keys(RecordingReader::PROJECT_TREE),
        1,
        "project_tree 应以同一项目键读（壳层装载 + 概览派生），不得逐行换参调用"
    );
    assert_eq!(
        counting.count(RecordingReader::OVERVIEW_SUMMARY),
        MOUNT_OVERVIEW_SUMMARY_CALLS,
        "概览 KPI overview_summary 次数偏离常量"
    );
    assert_eq!(
        counting.count(RecordingReader::ACTIVE_WORKERS),
        MOUNT_ACTIVE_WORKERS_CALLS,
        "进行中工人分段 active_workers 次数偏离常量（挂载 1 次装配默认分段）"
    );
    assert_eq!(
        counting.count(RecordingReader::LIST_ATTEMPTS),
        MOUNT_LIST_ATTEMPTS_CALLS,
        "进行中尝试分段 list_attempts 次数偏离常量（挂载 1 页）"
    );
    assert_eq!(
        counting.count(RecordingReader::SPEC_CARDS),
        MOUNT_SPEC_CARDS_CALLS,
        "规格进度卡 spec_cards 次数偏离常量（挂载首页 1 次，筛选 / 翻页按需）"
    );
    assert_eq!(
        counting.distinct_keys(RecordingReader::SPEC_CARDS),
        MOUNT_SPEC_CARDS_CALLS,
        "spec_cards 应以同一项目键读首页，不得逐里程碑换参调用"
    );
    for on_demand in [
        RecordingReader::ROADMAP_XRAY,
        RecordingReader::MILESTONE_VIEW,
        RecordingReader::SPEC_DETAIL_CARD,
        RecordingReader::WORKER_DETAIL,
    ] {
        assert_eq!(
            counting.count(on_demand),
            0,
            "按需读面 {on_demand} 不得在装配期调用"
        );
    }
}

fn small_fixture(env: &FixtureEnv) {
    fixtures::seed_project_row(env, FIX_PROJECT_KEY);
    fixtures::fx_two_projects(env);
}

fn shell_loader(forge_root: PathBuf, counting: RecordingReader) -> forge_ui::CountsLoader {
    Arc::new(move |_root, _reader| {
        let reader = counting.shared();
        load_shell_counts(&forge_root, &reader, stderr_diag_sink())
    })
}

fn projects_loader(
    forge_root: PathBuf,
    counting: RecordingReader,
) -> forge_ui::project_list::ProjectListSource {
    Arc::new(move |_root, _reader| {
        let reader = counting.shared();
        list_projects(&forge_root, &reader, stderr_diag_sink())
    })
}

#[gpui_kit::test]
fn page_mount_counts_are_constant_at_small_scale(cx: &mut gpui_kit::TestAppContext) {
    let env = FixtureEnv::create();
    small_fixture(&env);
    let counting = counting_reader_of(&env);
    let root = env.root.path().to_path_buf();

    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
    });
    let mut entity = None;
    let window = {
        let counting = counting.clone();
        let root = root.clone();
        let projects = projects_loader(root.clone(), counting.clone());
        cx.add_window(|_, cx| {
            let studio = forge_ui::Studio::with_loaders(
                shell_loader(root, counting.clone()),
                projects,
                Arc::new(shell_project_counts),
                cx,
            );
            entity = Some(cx.entity());
            studio
        })
    };
    let studio = entity.expect("壳实体应在开窗时构造");
    // 启动默认选中（select_project_default）在首个 park 内经全局句柄装配左树并
    // park 概览 seed：先换计数装饰器，挂载常量才能覆盖这条启动链。
    cx.update(|cx| {
        let reader = counting.shared();
        cx.set_global(StudioReaderHandle(reader));
    });
    cx.run_until_parked();
    studio.update(cx, |studio, _| {
        if studio.current_page() != forge_ui::pages::PageId::Overview {
            studio.navigate(forge_ui::pages::NavTarget::Overview, None);
        }
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("渲染失败");
    cx.run_until_parked();
    assert_mount_constants(&counting);
}

#[test]
#[ignore = "真实规模取证（test-strategy §8.2）：基准与翻倍两档夹具，仅收口跑"]
fn mount_counts_are_scale_invariant_at_real_scale() {
    let base = FixtureEnv::create();
    let build = fx_scale_real(&base);
    let base_counting = counting_reader_of(&base);
    mount_shell_and_overview(base.root.path(), &base_counting);
    assert_mount_constants(&base_counting);

    let doubled = FixtureEnv::create();
    fx_scale(&doubled, 2);
    let doubled_counting = counting_reader_of(&doubled);
    mount_shell_and_overview(doubled.root.path(), &doubled_counting);
    assert_mount_constants(&doubled_counting);

    for method in [RecordingReader::SHELL_STATUS, RecordingReader::PROJECT_TREE] {
        assert_eq!(
            base_counting.count(method),
            doubled_counting.count(method),
            "规模翻倍后 {method} 装配次数必须不变"
        );
    }
    assert!(build.counts.tasks >= 1000);
    assert!(build.counts.bugs >= 400);
    assert!(build.counts.specs >= 50);
    assert!(build.counts.roadmaps >= 7);
}
