//! UI 读面失败诊断：读模型失败降级为零 / 空清单时必须输出
//! 结构化诊断（读面名、项目键、错误码），成功路径不输出；不再静默吞 `ReadError`。

use std::sync::{Arc, Mutex};

use forge_dispatch::studio_read::{
    AttemptPage, AttemptPageInput, BugIdInput, BugListPage, BugStats, BugStatsInput,
    GetBugResponse, ListBugsInput, MilestoneView, MilestoneViewInput, OverviewInput,
    OverviewSummary, ProjectInput, ProjectTree, ProjectTreeInput, ReadError, RoadmapXray,
    RoadmapXrayInput, ShellStatus, ShellStatusInput, SpecCardPage, SpecCardsInput, SpecDetailCard,
    SpecDetailInput, StudioReader, TaskDetailCard, TaskDetailCardInput, WorkerCard, WorkerDetail,
    WorkerDetailInput,
};
use forge_ui::common::bug_read::new_detail_cache;
use forge_ui::common::wire::TreeRailModel;
use forge_ui::pages::project::ledger::{load_ledger_snapshot, open_bug_diagnosed};
use forge_ui::pages::project::ledger_filter::LedgerFilter;
use forge_ui::pages::project::tree_source::load_tree_rail;
use forge_ui::studio_read::{
    ReadDiagSink, ShellCountsLoad, list_projects, load_shell_counts, production_reader,
};

/// 注入失败读模型：所有读面一律返回 typed `ReadError`。
struct FailReader;

fn injected_failure(on: &'static str) -> ReadError {
    ReadError::InvalidField {
        on,
        detail: "injected read failure".to_owned(),
    }
}

impl StudioReader for FailReader {
    fn shell_status(&self, _: &ShellStatusInput) -> Result<ShellStatus, ReadError> {
        Err(injected_failure("ShellStatusInput"))
    }
    fn overview_summary(&self, _: &OverviewInput) -> Result<OverviewSummary, ReadError> {
        Err(injected_failure("OverviewInput"))
    }
    fn spec_cards(&self, _: &SpecCardsInput) -> Result<SpecCardPage, ReadError> {
        Err(injected_failure("SpecCardsInput"))
    }
    fn project_tree(&self, _: &ProjectTreeInput) -> Result<ProjectTree, ReadError> {
        Err(injected_failure("ProjectTreeInput"))
    }
    fn roadmap_xray(&self, _: &RoadmapXrayInput) -> Result<RoadmapXray, ReadError> {
        Err(injected_failure("RoadmapXrayInput"))
    }
    fn milestone_view(&self, _: &MilestoneViewInput) -> Result<MilestoneView, ReadError> {
        Err(injected_failure("MilestoneViewInput"))
    }
    fn spec_detail_card(&self, _: &SpecDetailInput) -> Result<SpecDetailCard, ReadError> {
        Err(injected_failure("SpecDetailInput"))
    }
    fn task_detail_card(&self, _: &TaskDetailCardInput) -> Result<TaskDetailCard, ReadError> {
        Err(injected_failure("TaskDetailCardInput"))
    }
    fn active_workers(&self, _: &ProjectInput) -> Result<Vec<WorkerCard>, ReadError> {
        Err(injected_failure("ProjectInput"))
    }
    fn worker_detail(&self, _: &WorkerDetailInput) -> Result<WorkerDetail, ReadError> {
        Err(injected_failure("WorkerDetailInput"))
    }
    fn list_attempts(&self, _: &AttemptPageInput) -> Result<AttemptPage, ReadError> {
        Err(injected_failure("AttemptPageInput"))
    }
    fn bug_stats(&self, _: &BugStatsInput) -> Result<BugStats, ReadError> {
        Err(injected_failure("BugStatsInput"))
    }
    fn bug_list(&self, _: &ListBugsInput) -> Result<BugListPage, ReadError> {
        Err(injected_failure("ListBugsInput"))
    }
    fn bug_detail(&self, _: &BugIdInput) -> Result<GetBugResponse, ReadError> {
        Err(injected_failure("BugIdInput"))
    }
}

fn fail_reader() -> forge_ui::studio_read::SharedReader {
    Arc::new(FailReader)
}

#[cfg(test)]
fn capturing_sink() -> (ReadDiagSink, Arc<Mutex<Vec<String>>>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink: ReadDiagSink = {
        let lines = Arc::clone(&lines);
        Arc::new(move |line| lines.lock().expect("诊断缓冲").push(line.to_owned()))
    };
    (sink, lines)
}

#[cfg(test)]
fn captured(lines: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    lines.lock().expect("诊断缓冲").clone()
}

#[path = "support/project_seed.rs"]
mod project_seed;

use project_seed::seed_project_row;

#[test]
fn shell_counts_degradation_records_structured_diagnostic() {
    let root = tempfile::tempdir().expect("临时 FORGE_HOME");
    seed_project_row(root.path(), "diag-a", "diag-a", "诊断项目");
    let (sink, lines) = capturing_sink();

    let counts = load_shell_counts(root.path(), &fail_reader(), &sink);

    assert_eq!(counts, ShellCountsLoad::default(), "降级仍返回零计数");
    let diagnostics = captured(&lines);
    assert_eq!(diagnostics.len(), 1, "恰一条诊断：{diagnostics:?}");
    let line = &diagnostics[0];
    assert!(line.contains("face=load_shell_counts"), "{line}");
    assert!(line.contains("project=diag-a"), "{line}");
    assert!(
        line.contains("code=ERR_STUDIO_READ_INPUT_INVALID"),
        "{line}"
    );
}

#[test]
fn project_list_degradation_records_structured_diagnostic() {
    let root = tempfile::tempdir().expect("临时 FORGE_HOME");
    seed_project_row(root.path(), "diag-b", "diag-b", "诊断项目");
    let (sink, lines) = capturing_sink();

    let rows = list_projects(root.path(), &fail_reader(), &sink);

    assert!(
        rows.iter()
            .all(|row| row.pending == 0 && row.bugs == 0 && row.running == 0),
        "读模型失败时计数按零收敛：{rows:?}"
    );
    let diagnostics = captured(&lines);
    assert_eq!(diagnostics.len(), 1, "恰一条诊断：{diagnostics:?}");
    let line = &diagnostics[0];
    assert!(line.contains("face=list_projects"), "{line}");
    assert!(line.contains("project=diag-b"), "{line}");
    assert!(
        line.contains("code=ERR_STUDIO_READ_INPUT_INVALID"),
        "{line}"
    );
}

#[test]
fn tree_rail_degradation_records_structured_diagnostic() {
    let (sink, lines) = capturing_sink();

    let model = load_tree_rail(&fail_reader(), "diag-c", &sink).expect_err("失败不再吞错");
    assert_ne!(
        TreeRailModel {
            read_failed: true,
            ..TreeRailModel::default()
        },
        TreeRailModel::default(),
        "读失败折叠态与默认空树可分"
    );
    assert_eq!(
        model.code(),
        "ERR_STUDIO_READ_INPUT_INVALID",
        "Err 仍携带 typed 错误码"
    );
    let diagnostics = captured(&lines);
    assert_eq!(diagnostics.len(), 1, "恰一条诊断：{diagnostics:?}");
    let line = &diagnostics[0];
    assert!(line.contains("face=load_tree_rail"), "{line}");
    assert!(line.contains("project=diag-c"), "{line}");
    assert!(
        line.contains("code=ERR_STUDIO_READ_INPUT_INVALID"),
        "{line}"
    );
}

#[test]
fn open_database_failure_is_diagnosed_not_silent() {
    let root = tempfile::tempdir().expect("临时 FORGE_HOME");
    // forge_root 指向一个文件：db 落点无法创建，开库必失败。
    let bogus_root = root.path().join("not-a-dir");
    std::fs::write(&bogus_root, b"").expect("造文件占位");
    let (sink, lines) = capturing_sink();

    let counts = load_shell_counts(&bogus_root, &production_reader(root.path()), &sink);

    assert_eq!(counts, ShellCountsLoad::default());
    let diagnostics = captured(&lines);
    assert_eq!(
        diagnostics.len(),
        1,
        "开库失败也是一条诊断：{diagnostics:?}"
    );
    assert!(
        diagnostics[0].contains("face=load_shell_counts"),
        "{:?}",
        diagnostics[0]
    );
}

#[test]
fn ledger_view_degradation_records_face_diagnostics() {
    let (sink, lines) = capturing_sink();
    let filter = LedgerFilter::default();
    let stats_input = filter.to_stats_input("diag-e");
    let list_input = filter.to_list_input("diag-e");

    let snapshot = load_ledger_snapshot(&fail_reader(), &stats_input, &list_input, "diag-e", &sink);

    let failure = snapshot.expect_err("读模型失败应上抛失败槽");
    assert_eq!(
        failure.code, "ERR_STUDIO_READ_INPUT_INVALID",
        "失败槽携带注入 typed 码：{failure:?}"
    );
    let diagnostics = captured(&lines);
    assert_eq!(
        diagnostics.len(),
        2,
        "stats 与 list 各一条诊断：{diagnostics:?}"
    );
    let faces: Vec<&str> = diagnostics
        .iter()
        .map(|line| {
            line.split("face=")
                .nth(1)
                .and_then(|rest| rest.split(' ').next())
                .unwrap_or("")
        })
        .collect();
    assert_eq!(faces, vec!["bug_stats", "bug_list"], "{diagnostics:?}");
    assert!(
        diagnostics
            .iter()
            .all(|line| line.contains("code=ERR_STUDIO_READ_INPUT_INVALID")),
        "诊断行带 typed 错误码：{diagnostics:?}"
    );
}

#[test]
fn ledger_bug_detail_degradation_records_diagnostic() {
    let (sink, lines) = capturing_sink();
    let mut cache = new_detail_cache();

    let detail = open_bug_diagnosed(&mut cache, &fail_reader(), "bug-1", "diag-f", &sink);

    assert!(detail.is_none(), "详情读失败弹窗不开");
    let diagnostics = captured(&lines);
    assert_eq!(diagnostics.len(), 1, "恰一条诊断：{diagnostics:?}");
    assert!(
        diagnostics[0].contains("face=bug_detail"),
        "{:?}",
        diagnostics[0]
    );
    assert!(
        diagnostics[0].contains("code=ERR_STUDIO_READ_INPUT_INVALID"),
        "{:?}",
        diagnostics[0]
    );
}

#[test]
fn ledger_success_path_records_no_diagnostic() {
    let root = tempfile::tempdir().expect("临时 FORGE_HOME");
    seed_project_row(root.path(), "diag-g", "diag-g", "诊断项目");
    let (sink, lines) = capturing_sink();
    let mut cache = new_detail_cache();
    let reader = production_reader(root.path());
    let filter = LedgerFilter::default();
    let stats_input = filter.to_stats_input("diag-g");
    let list_input = filter.to_list_input("diag-g");

    let snapshot = load_ledger_snapshot(&reader, &stats_input, &list_input, "diag-g", &sink);
    let detail = open_bug_diagnosed(&mut cache, &reader, "bug-missing", "diag-g", &sink);

    let total = snapshot.map_or_else(
        |failure| panic!("成功路径正常装配：{failure:?}"),
        |s| s.rows.total,
    );
    assert_eq!(total, 0, "成功路径正常装配");
    assert!(detail.is_none(), "无此 bug 不开弹窗");
    let diagnostics = captured(&lines);
    assert_eq!(
        diagnostics.len(),
        1,
        "详情读 Err 输出一条诊断：{diagnostics:?}"
    );
    assert!(
        diagnostics[0].contains("face=bug_detail"),
        "{:?}",
        diagnostics[0]
    );
    assert!(
        diagnostics[0].contains("detail=input `BugIdInput`"),
        "{:?}",
        diagnostics[0]
    );
    assert!(
        diagnostics[0].contains("ERR_BUG_NOT_FOUND"),
        "{:?}",
        diagnostics[0]
    );
}

#[test]
fn success_path_records_no_diagnostic() {
    let root = tempfile::tempdir().expect("临时 FORGE_HOME");
    seed_project_row(root.path(), "diag-ok", "diag-ok", "诊断项目");
    let (sink, lines) = capturing_sink();
    let reader = production_reader(root.path());

    let counts = load_shell_counts(root.path(), &reader, &sink);
    let rows = list_projects(root.path(), &reader, &sink);
    let model = load_tree_rail(&reader, "diag-ok", &sink).expect("空项目树合法");

    assert!(counts.counts.slots > 0, "成功路径正常出数");
    assert_eq!(rows.len(), 1);
    assert!(!model.read_failed, "成功路径不带失败标记");
    assert_eq!(
        model,
        TreeRailModel::default(),
        "空项目树合法且等于默认模型"
    );
    assert!(
        captured(&lines).is_empty(),
        "成功路径不输出诊断：{:?}",
        captured(&lines)
    );
}
