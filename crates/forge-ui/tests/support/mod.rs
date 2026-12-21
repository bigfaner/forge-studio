//! 计数装饰器（studio-read-faces G5 装配请求数断言）：包裹真实读模型，逐次记录
//! (方法名, typed 入参键)，供集成测断言装配调用次数为常量、且与数据规模无关。
//! 只存在于测试侧组合根：测试经构造把本装饰器注入壳计数入口与 `StudioReaderHandle`，
//! 正式装配路径恒走 `production_reader`，无任何测试开关。

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};

use forge_dispatch::studio_read::{
    AttemptPage, AttemptPageInput, MilestoneView, MilestoneViewInput, OverviewInput,
    OverviewSummary, ProjectInput, ProjectTree, ProjectTreeInput, ReadError, RoadmapXray,
    RoadmapXrayInput, ShellStatus, ShellStatusInput, SpecCardPage, SpecCardsInput, SpecDetailCard,
    SpecDetailInput, StudioReader, WorkerCard, WorkerDetail, WorkerDetailInput,
};
use forge_ui::SharedReader;

#[derive(Debug)]
struct Call {
    method: &'static str,
    key: String,
}

#[derive(Clone)]
pub(crate) struct CountingReader {
    inner: SharedReader,
    calls: Arc<Mutex<Vec<Call>>>,
}

impl CountingReader {
    pub(crate) const SHELL_STATUS: &'static str = "shell_status";
    pub(crate) const OVERVIEW_SUMMARY: &'static str = "overview_summary";
    pub(crate) const SPEC_CARDS: &'static str = "spec_cards";
    pub(crate) const PROJECT_TREE: &'static str = "project_tree";
    pub(crate) const ROADMAP_XRAY: &'static str = "roadmap_xray";
    pub(crate) const MILESTONE_VIEW: &'static str = "milestone_view";
    pub(crate) const SPEC_DETAIL_CARD: &'static str = "spec_detail_card";
    pub(crate) const ACTIVE_WORKERS: &'static str = "active_workers";
    pub(crate) const WORKER_DETAIL: &'static str = "worker_detail";
    pub(crate) const LIST_ATTEMPTS: &'static str = "list_attempts";

    pub(crate) fn new(inner: SharedReader) -> Self {
        Self {
            inner,
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub(crate) fn shared(&self) -> SharedReader {
        Arc::new(self.clone())
    }

    pub(crate) fn count(&self, method: &str) -> usize {
        self.lock_calls()
            .iter()
            .filter(|call| call.method == method)
            .count()
    }

    /// 方法级去重计数：逐行换参调用（总次数凑对）会被此值识破。
    pub(crate) fn distinct_keys(&self, method: &str) -> usize {
        self.lock_calls()
            .iter()
            .filter(|call| call.method == method)
            .map(|call| call.key.clone())
            .collect::<HashSet<_>>()
            .len()
    }

    fn lock_calls(&self) -> MutexGuard<'_, Vec<Call>> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn record(&self, method: &'static str, key: String) {
        self.lock_calls().push(Call { method, key });
    }
}

impl StudioReader for CountingReader {
    fn shell_status(&self, input: &ShellStatusInput) -> Result<ShellStatus, ReadError> {
        self.record(Self::SHELL_STATUS, input.project_keys.join(","));
        self.inner.shell_status(input)
    }

    fn overview_summary(&self, input: &OverviewInput) -> Result<OverviewSummary, ReadError> {
        self.record(Self::OVERVIEW_SUMMARY, input.project_key.clone());
        self.inner.overview_summary(input)
    }

    fn spec_cards(&self, input: &SpecCardsInput) -> Result<SpecCardPage, ReadError> {
        self.record(
            Self::SPEC_CARDS,
            format!(
                "{}|{:?}|{}/{}",
                input.project_key, input.milestone_id, input.offset, input.limit
            ),
        );
        self.inner.spec_cards(input)
    }

    fn project_tree(&self, input: &ProjectTreeInput) -> Result<ProjectTree, ReadError> {
        self.record(Self::PROJECT_TREE, input.project_key.clone());
        self.inner.project_tree(input)
    }

    fn roadmap_xray(&self, input: &RoadmapXrayInput) -> Result<RoadmapXray, ReadError> {
        self.record(Self::ROADMAP_XRAY, input.roadmap_slug.clone());
        self.inner.roadmap_xray(input)
    }

    fn milestone_view(&self, input: &MilestoneViewInput) -> Result<MilestoneView, ReadError> {
        self.record(Self::MILESTONE_VIEW, input.milestone_id.clone());
        self.inner.milestone_view(input)
    }

    fn spec_detail_card(&self, input: &SpecDetailInput) -> Result<SpecDetailCard, ReadError> {
        self.record(Self::SPEC_DETAIL_CARD, input.slug.clone());
        self.inner.spec_detail_card(input)
    }

    fn active_workers(&self, input: &ProjectInput) -> Result<Vec<WorkerCard>, ReadError> {
        self.record(Self::ACTIVE_WORKERS, input.project_key.clone());
        self.inner.active_workers(input)
    }

    fn worker_detail(&self, input: &WorkerDetailInput) -> Result<WorkerDetail, ReadError> {
        self.record(Self::WORKER_DETAIL, input.session_id.clone());
        self.inner.worker_detail(input)
    }

    fn list_attempts(&self, input: &AttemptPageInput) -> Result<AttemptPage, ReadError> {
        self.record(
            Self::LIST_ATTEMPTS,
            format!("{}|{}/{}", input.project_key, input.offset, input.limit),
        );
        self.inner.list_attempts(input)
    }
}
