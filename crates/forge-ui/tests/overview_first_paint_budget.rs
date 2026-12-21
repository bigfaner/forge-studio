//! 概览首屏装配性能取证（studio-read-faces G5，test-strategy §8.6 首屏预算）：
//! `fx_scale_real()` 真实规模夹具 + release，从壳创建到概览页全部首屏读模型
//! （shell_status ×2 + project_tree ×1）装配完成端到端 ≤ 300 ms，逐调用落耗时明细；
//! 计时装饰器只存在于测试侧组合根。跑法（收口取证跑，不进常规门）：
//! `cargo test -p forge-ui --release --test overview_first_paint_budget -- --ignored --nocapture`

#[path = "visual/fixtures.rs"]
mod fixtures;
#[path = "support/project_seed.rs"]
pub mod project_seed;
#[path = "support/mod.rs"]
pub mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fixtures::FixtureEnv;
use fixtures::scale::fx_scale_real;
use forge_ui::production_reader;
use forge_ui::studio_read::{
    StudioReaderHandle, list_projects, load_shell_counts, stderr_diag_sink,
};
use gpui_kit::AppContext as _;
use gpui_kit::test::TestWindowExt as _;
use support::RecordingReader;

const FIRST_PAINT_BUDGET: Duration = Duration::from_millis(300);
const SHELL_STATUS_CALLS: usize = 2;
const PROJECT_TREE_CALLS: usize = 1;
const ON_DEMAND_READS: [&str; 8] = [
    RecordingReader::OVERVIEW_SUMMARY,
    RecordingReader::SPEC_CARDS,
    RecordingReader::ROADMAP_XRAY,
    RecordingReader::MILESTONE_VIEW,
    RecordingReader::SPEC_DETAIL_CARD,
    RecordingReader::ACTIVE_WORKERS,
    RecordingReader::WORKER_DETAIL,
    RecordingReader::LIST_ATTEMPTS,
];

fn shell_loader(forge_root: PathBuf, timing: &RecordingReader) -> forge_ui::CountsLoader {
    let reader = timing.shared();
    Arc::new(move |_root, _reader| load_shell_counts(&forge_root, &reader, stderr_diag_sink()))
}

fn projects_loader(
    forge_root: PathBuf,
    timing: &RecordingReader,
) -> forge_ui::project_list::ProjectListSource {
    let reader = timing.shared();
    Arc::new(move |_root, _reader| list_projects(&forge_root, &reader, stderr_diag_sink()))
}

#[gpui_kit::test]
#[ignore = "性能预算取证（test-strategy §8.6）：真实规模夹具 + release，仅收口跑"]
fn overview_first_paint_assembly_completes_within_budget(cx: &mut gpui_kit::TestAppContext) {
    let env = FixtureEnv::create();
    let build = fx_scale_real(&env);
    let forge_root = env.root.path().to_path_buf();

    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
    });
    let timing = RecordingReader::timing(production_reader(&forge_root));
    let mut entity = None;
    let shell_created_at = Instant::now();
    let window = {
        let shell = shell_loader(forge_root.clone(), &timing);
        let projects = projects_loader(forge_root.clone(), &timing);
        cx.add_window(|_, cx| {
            let studio = forge_ui::Studio::with_loaders(
                shell,
                projects,
                Arc::new(forge_ui::studio_read::shell_project_counts),
                cx,
            );
            entity = Some(cx.entity());
            studio
        })
    };
    let studio = entity.expect("壳实体应在开窗时构造");
    cx.update(|cx| {
        cx.set_global(StudioReaderHandle(timing.shared()));
    });
    studio.update(cx, |studio, _| {
        studio.navigate(forge_ui::pages::NavTarget::Overview, None);
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("渲染失败");
    cx.run_until_parked();

    assert_eq!(
        timing.count(RecordingReader::SHELL_STATUS),
        SHELL_STATUS_CALLS,
        "首屏装配 shell_status 次数偏离常量，计时段不是首屏装配本身"
    );
    assert_eq!(
        timing.count(RecordingReader::PROJECT_TREE),
        PROJECT_TREE_CALLS,
        "首屏装配 project_tree 次数偏离常量，计时段不是首屏装配本身"
    );
    for on_demand in ON_DEMAND_READS {
        assert_eq!(
            timing.count(on_demand),
            0,
            "按需读面 {on_demand} 不得计入首屏装配"
        );
    }

    let expected_calls = SHELL_STATUS_CALLS + PROJECT_TREE_CALLS;
    let samples = timing.samples();
    assert_eq!(
        samples.len(),
        expected_calls,
        "首屏读模型调用清单与装配常量不一致"
    );

    let completed_at = timing
        .assembly_completed_at()
        .expect("首屏读模型装配必须至少有一次调用");
    let e2e = completed_at.duration_since(shell_created_at);

    println!("scale 夹具规模：{:?}", build.counts);
    println!("── 概览首屏装配耗时明细（阈值 300 ms）──");
    for (seq, sample) in samples.iter().enumerate() {
        println!(
            "{:>2}. {:<13} 项目键 {:>3} 个  耗时 {:>8.2?} ms",
            seq + 1,
            sample.method,
            sample.project_keys,
            sample.duration.as_secs_f64() * 1000.0
        );
    }
    println!(
        "端到端（壳创建 → 全部首屏读模型装配完成）：{:.2} ms",
        e2e.as_secs_f64() * 1000.0
    );

    assert!(
        e2e <= FIRST_PAINT_BUDGET,
        "概览首屏装配端到端 {e2e:?} 超出 300 ms 预算（明细见上方输出）"
    );
}
