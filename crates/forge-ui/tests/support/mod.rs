//! 读模型装饰器（studio-read-faces G5）：`RecordingReader` 包裹真实读模型，逐次
//! 记录 (方法名, typed 入参键)；`new` 走计数模式（装配请求数断言），`timing` 额外
//! 逐调用计时（首屏预算取证）。只存在于测试侧组合根：测试经构造把装饰器注入壳
//! 计数入口与 `StudioReaderHandle`，正式装配路径恒走 `production_reader`，无任何
//! 测试开关。

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use forge_dispatch::studio_read::{
    AttemptPage, AttemptPageInput, BugIdInput, BugListPage, BugStats, BugStatsInput,
    GetBugResponse, ListBugsInput, MilestoneView, MilestoneViewInput, OverviewInput,
    OverviewSummary, ProjectInput, ProjectTree, ProjectTreeInput, ReadError, RoadmapXray,
    RoadmapXrayInput, ShellStatus, ShellStatusInput, SpecCardPage, SpecCardsInput, SpecDetailCard,
    SpecDetailInput, StudioReader, TaskDetailCard, TaskDetailCardInput, WorkerCard, WorkerDetail,
    WorkerDetailInput,
};
use forge_ui::SharedReader;

#[derive(Debug)]
struct Call {
    method: &'static str,
    key: String,
    project_keys: usize,
    duration: Option<Duration>,
    finished: Option<Instant>,
}

/// 单次读模型调用样本（计时模式），供首屏预算取证逐调用打印。
#[derive(Debug, Clone)]
pub struct ReadSample {
    pub method: &'static str,
    pub project_keys: usize,
    pub duration: Duration,
    pub finished: Instant,
}

trait ProjectKeyCount {
    fn project_key_count(&self) -> usize;
}

impl ProjectKeyCount for ShellStatusInput {
    fn project_key_count(&self) -> usize {
        self.project_keys.len()
    }
}

macro_rules! single_project_key_count {
    ($($t:ty),+ $(,)?) => {
        $(
            impl ProjectKeyCount for $t {
                fn project_key_count(&self) -> usize {
                    1
                }
            }
        )+
    };
}

single_project_key_count!(
    OverviewInput,
    ProjectTreeInput,
    SpecCardsInput,
    RoadmapXrayInput,
    MilestoneViewInput,
    SpecDetailInput,
    TaskDetailCardInput,
    ProjectInput,
    WorkerDetailInput,
    AttemptPageInput,
    BugStatsInput,
    ListBugsInput,
    BugIdInput,
);

#[derive(Clone)]
pub struct RecordingReader {
    inner: SharedReader,
    timed: bool,
    calls: Arc<Mutex<Vec<Call>>>,
}

impl std::fmt::Debug for RecordingReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordingReader")
            .field("timed", &self.timed)
            .finish_non_exhaustive()
    }
}

impl RecordingReader {
    pub const SHELL_STATUS: &'static str = "shell_status";
    pub const OVERVIEW_SUMMARY: &'static str = "overview_summary";
    pub const SPEC_CARDS: &'static str = "spec_cards";
    pub const PROJECT_TREE: &'static str = "project_tree";
    pub const ROADMAP_XRAY: &'static str = "roadmap_xray";
    pub const MILESTONE_VIEW: &'static str = "milestone_view";
    pub const SPEC_DETAIL_CARD: &'static str = "spec_detail_card";
    pub const TASK_DETAIL_CARD: &'static str = "task_detail_card";
    pub const ACTIVE_WORKERS: &'static str = "active_workers";
    pub const WORKER_DETAIL: &'static str = "worker_detail";
    pub const LIST_ATTEMPTS: &'static str = "list_attempts";
    pub const BUG_STATS: &'static str = "bug_stats";
    pub const BUG_LIST: &'static str = "bug_list";
    pub const BUG_DETAIL: &'static str = "bug_detail";

    /// 计数模式：记录调用次数与入参键。
    pub fn new(inner: SharedReader) -> Self {
        Self::with_mode(inner, false)
    }

    /// 计时模式：在计数之上逐调用记录耗时与完成时刻。
    pub fn timing(inner: SharedReader) -> Self {
        Self::with_mode(inner, true)
    }

    fn with_mode(inner: SharedReader, timed: bool) -> Self {
        Self {
            inner,
            timed,
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    #[must_use]
    pub fn shared(&self) -> SharedReader {
        Arc::new(self.clone())
    }

    #[must_use]
    pub fn count(&self, method: &str) -> usize {
        self.lock_calls()
            .iter()
            .filter(|call| call.method == method)
            .count()
    }

    /// 方法级去重计数：逐行换参调用（总次数凑对）会被此值识破。
    #[must_use]
    pub fn distinct_keys(&self, method: &str) -> usize {
        self.lock_calls()
            .iter()
            .filter(|call| call.method == method)
            .map(|call| call.key.clone())
            .collect::<HashSet<_>>()
            .len()
    }

    #[must_use]
    pub fn samples(&self) -> Vec<ReadSample> {
        self.lock_calls()
            .iter()
            .filter_map(|call| {
                Some(ReadSample {
                    method: call.method,
                    project_keys: call.project_keys,
                    duration: call.duration?,
                    finished: call.finished?,
                })
            })
            .collect()
    }

    #[must_use]
    pub fn assembly_completed_at(&self) -> Option<Instant> {
        self.samples().iter().map(|s| s.finished).max()
    }

    fn lock_calls(&self) -> MutexGuard<'_, Vec<Call>> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn record<T>(
        &self,
        method: &'static str,
        key: String,
        input: &impl ProjectKeyCount,
        read: impl FnOnce() -> Result<T, ReadError>,
    ) -> Result<T, ReadError> {
        let started = Instant::now();
        let result = read();
        let finished = Instant::now();
        let duration = self.timed.then(|| finished.duration_since(started));
        let finished = self.timed.then_some(finished);
        self.lock_calls().push(Call {
            method,
            key,
            project_keys: input.project_key_count(),
            duration,
            finished,
        });
        result
    }
}

macro_rules! delegate_recorded {
    ($name:ident, $const:expr, $input:ty, $out:ty, |$inp:ident| $key:expr) => {
        fn $name(&self, input: &$input) -> Result<$out, ReadError> {
            let $inp = input;
            self.record($const, $key, input, || self.inner.$name(input))
        }
    };
}

impl StudioReader for RecordingReader {
    delegate_recorded!(
        shell_status,
        Self::SHELL_STATUS,
        ShellStatusInput,
        ShellStatus,
        |input| input.project_keys.join(",")
    );
    delegate_recorded!(
        overview_summary,
        Self::OVERVIEW_SUMMARY,
        OverviewInput,
        OverviewSummary,
        |input| input.project_key.clone()
    );
    delegate_recorded!(
        spec_cards,
        Self::SPEC_CARDS,
        SpecCardsInput,
        SpecCardPage,
        |input| format!(
            "{}|{:?}|{}/{}",
            input.project_key, input.milestone_id, input.offset, input.limit
        )
    );
    delegate_recorded!(
        project_tree,
        Self::PROJECT_TREE,
        ProjectTreeInput,
        ProjectTree,
        |input| input.project_key.clone()
    );
    delegate_recorded!(
        roadmap_xray,
        Self::ROADMAP_XRAY,
        RoadmapXrayInput,
        RoadmapXray,
        |input| input.roadmap_slug.clone()
    );
    delegate_recorded!(
        milestone_view,
        Self::MILESTONE_VIEW,
        MilestoneViewInput,
        MilestoneView,
        |input| input.milestone_id.clone()
    );
    delegate_recorded!(
        spec_detail_card,
        Self::SPEC_DETAIL_CARD,
        SpecDetailInput,
        SpecDetailCard,
        |input| input.slug.clone()
    );
    delegate_recorded!(
        task_detail_card,
        Self::TASK_DETAIL_CARD,
        TaskDetailCardInput,
        TaskDetailCard,
        |input| format!("{}|{}", input.slug, input.local_id)
    );
    delegate_recorded!(
        active_workers,
        Self::ACTIVE_WORKERS,
        ProjectInput,
        Vec<WorkerCard>,
        |input| input.project_key.clone()
    );
    delegate_recorded!(
        worker_detail,
        Self::WORKER_DETAIL,
        WorkerDetailInput,
        WorkerDetail,
        |input| input.session_id.clone()
    );
    delegate_recorded!(
        list_attempts,
        Self::LIST_ATTEMPTS,
        AttemptPageInput,
        AttemptPage,
        |input| format!("{}|{}/{}", input.project_key, input.offset, input.limit)
    );
    delegate_recorded!(
        bug_stats,
        Self::BUG_STATS,
        BugStatsInput,
        BugStats,
        |input| format!(
            "{:?}|{:?}|{:?}|{:?}|{:?}",
            input.project_key, input.status, input.search, input.error_types, input.recurrence_only
        )
    );
    delegate_recorded!(
        bug_list,
        Self::BUG_LIST,
        ListBugsInput,
        BugListPage,
        |input| format!(
            "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}/{:?}",
            input.project_key,
            input.status,
            input.search,
            input.error_types,
            input.recurrence_only,
            input.sort,
            input.offset,
            input.limit
        )
    );
    delegate_recorded!(
        bug_detail,
        Self::BUG_DETAIL,
        BugIdInput,
        GetBugResponse,
        |input| input.bug_id.clone()
    );
}
