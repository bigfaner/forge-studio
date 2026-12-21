//! 概览首屏装配性能取证（studio-read-faces G5，test-strategy §8.6 首屏预算）：
//! `fx_scale_real()` 真实规模夹具、release 构建，从壳创建到概览页全部首屏读模型
//! （shell_status ×2 + project_tree ×1）装配完成的端到端耗时 ≤ 300 ms，逐调用
//! 落耗时明细。计时装饰器只存在于测试侧组合根，正式装配恒走 `production_reader`。
//!
//! 跑法（不进常规门，收口取证跑）：
//! `cargo test -p forge-ui --release --test overview_first_paint_budget -- --ignored --nocapture`

#[path = "visual/fixtures.rs"]
mod fixtures;

const READ_SHELL_STATUS: &str = "shell_status";
const READ_PROJECT_TREE: &str = "project_tree";
const ON_DEMAND_READS: [&str; 8] = [
    "overview_summary",
    "spec_cards",
    "roadmap_xray",
    "milestone_view",
    "spec_detail_card",
    "active_workers",
    "worker_detail",
    "list_attempts",
];

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use fixtures::FixtureEnv;
use fixtures::scale::fx_scale_real;
use forge_dispatch::studio_read::{
    AttemptPage, AttemptPageInput, MilestoneView, MilestoneViewInput, OverviewInput,
    OverviewSummary, ProjectInput, ProjectTree, ProjectTreeInput, ReadError, RoadmapXray,
    RoadmapXrayInput, ShellStatus, ShellStatusInput, SpecCardPage, SpecCardsInput, SpecDetailCard,
    SpecDetailInput, StudioReader, WorkerCard, WorkerDetail, WorkerDetailInput,
};
use forge_ui::studio_read::{
    StudioReaderHandle, list_projects, load_shell_counts, stderr_diag_sink,
};
use forge_ui::{SharedReader, production_reader};
use gpui_kit::AppContext as _;
use gpui_kit::test::TestWindowExt as _;

const FIRST_PAINT_BUDGET: Duration = Duration::from_millis(300);
const SHELL_STATUS_CALLS: usize = 2;
const PROJECT_TREE_CALLS: usize = 1;

#[derive(Clone)]
struct TimingReader {
    inner: SharedReader,
    samples: Arc<Mutex<Vec<ReadSample>>>,
}

#[derive(Debug, Clone)]
struct ReadSample {
    method: &'static str,
    project_keys: usize,
    duration: Duration,
    finished: Instant,
}

impl TimingReader {
    fn new(inner: SharedReader) -> Self {
        Self {
            inner,
            samples: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn shared(&self) -> SharedReader {
        Arc::new(self.clone())
    }

    fn count(&self, method: &str) -> usize {
        self.lock_samples()
            .iter()
            .filter(|sample| sample.method == method)
            .count()
    }

    fn assembly_completed_at(&self) -> Option<Instant> {
        self.lock_samples().iter().map(|s| s.finished).max()
    }

    fn lock_samples(&self) -> MutexGuard<'_, Vec<ReadSample>> {
        self.samples
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn timed<T>(
        &self,
        method: &'static str,
        input: &impl ProjectKeyCount,
        read: impl FnOnce() -> Result<T, ReadError>,
    ) -> Result<T, ReadError> {
        let started = Instant::now();
        let result = read();
        self.lock_samples().push(ReadSample {
            method,
            project_keys: input.project_key_count(),
            duration: started.elapsed(),
            finished: Instant::now(),
        });
        result
    }
}

trait ProjectKeyCount {
    fn project_key_count(&self) -> usize;
}

impl ProjectKeyCount for ShellStatusInput {
    fn project_key_count(&self) -> usize {
        self.project_keys.len()
    }
}

impl ProjectKeyCount for ProjectTreeInput {
    fn project_key_count(&self) -> usize {
        1
    }
}

impl ProjectKeyCount for OverviewInput {
    fn project_key_count(&self) -> usize {
        1
    }
}

impl ProjectKeyCount for ProjectInput {
    fn project_key_count(&self) -> usize {
        1
    }
}

macro_rules! delegate_timed {
    ($name:ident, $const:expr, $input:ty, $out:ty) => {
        fn $name(&self, input: &$input) -> Result<$out, ReadError> {
            self.timed($const, input, || self.inner.$name(input))
        }
    };
}

impl StudioReader for TimingReader {
    delegate_timed!(
        shell_status,
        READ_SHELL_STATUS,
        ShellStatusInput,
        ShellStatus
    );
    delegate_timed!(
        overview_summary,
        ON_DEMAND_READS[0],
        OverviewInput,
        OverviewSummary
    );
    delegate_timed!(
        project_tree,
        READ_PROJECT_TREE,
        ProjectTreeInput,
        ProjectTree
    );

    fn spec_cards(&self, input: &SpecCardsInput) -> Result<SpecCardPage, ReadError> {
        self.inner.spec_cards(input)
    }
    fn roadmap_xray(&self, input: &RoadmapXrayInput) -> Result<RoadmapXray, ReadError> {
        self.inner.roadmap_xray(input)
    }
    fn milestone_view(&self, input: &MilestoneViewInput) -> Result<MilestoneView, ReadError> {
        self.inner.milestone_view(input)
    }
    fn spec_detail_card(&self, input: &SpecDetailInput) -> Result<SpecDetailCard, ReadError> {
        self.inner.spec_detail_card(input)
    }
    fn active_workers(&self, input: &ProjectInput) -> Result<Vec<WorkerCard>, ReadError> {
        self.inner.active_workers(input)
    }
    fn worker_detail(&self, input: &WorkerDetailInput) -> Result<WorkerDetail, ReadError> {
        self.inner.worker_detail(input)
    }
    fn list_attempts(&self, input: &AttemptPageInput) -> Result<AttemptPage, ReadError> {
        self.inner.list_attempts(input)
    }
}

fn shell_loader(forge_root: PathBuf, timing: &TimingReader) -> forge_ui::CountsLoader {
    let reader = timing.shared();
    Arc::new(move |_root, _reader| load_shell_counts(&forge_root, &reader, stderr_diag_sink()))
}

fn projects_loader(
    forge_root: PathBuf,
    timing: &TimingReader,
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
    let timing = TimingReader::new(production_reader(&forge_root));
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
        timing.count(READ_SHELL_STATUS),
        SHELL_STATUS_CALLS,
        "首屏装配 shell_status 次数偏离常量，计时段不是首屏装配本身"
    );
    assert_eq!(
        timing.count(READ_PROJECT_TREE),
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
    let samples = timing.lock_samples().clone();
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
