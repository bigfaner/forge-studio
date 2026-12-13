use std::process::ExitCode;

use forge_infra::worktree::{
    BranchState, CheckoutOutcome, CreateOutcome, HeadCommit, ListOutcome, PushOutcome,
    RemoveOutcome, StatusReport, WorktreeDiagnostic, WorktreeError,
};

const FAILURE: u8 = 2;

#[expect(
    clippy::print_stdout,
    reason = "CLI 渲染层 stdout 是文本模式契约输出面"
)]
fn print_stdout_line(line: &str) {
    println!("{line}");
}

#[expect(clippy::print_stderr, reason = "文本模式诊断与失败原因写 stderr")]
fn print_stderr_line(line: &str) {
    eprintln!("{line}");
}

pub(crate) fn create(outcome: &CreateOutcome, json: bool) -> ExitCode {
    if json {
        emit_ok(&serde_json::json!({
            "path": outcome.path.to_string_lossy(),
            "created": outcome.created,
            "diagnostics": diagnostics_json(&outcome.diagnostics),
        }));
        ExitCode::SUCCESS
    } else {
        print_diagnostics(&outcome.diagnostics);
        print_stdout_line(&outcome.path.to_string_lossy());
        ExitCode::SUCCESS
    }
}

pub(crate) fn list(outcome: &ListOutcome, json: bool) -> ExitCode {
    if json {
        let worktrees: Vec<_> = outcome
            .worktrees
            .iter()
            .map(|item| {
                serde_json::json!({
                    "name": item.name,
                    "path": item.path,
                    "branch": item.branch,
                    "head": item.head,
                    "is_main": item.is_main,
                    "detached": item.detached,
                    "bare": item.bare,
                    "prunable": item.prunable,
                })
            })
            .collect();
        emit_ok(&serde_json::json!({ "worktrees": worktrees }));
        ExitCode::SUCCESS
    } else {
        for item in &outcome.worktrees {
            let name = item.name.as_deref().unwrap_or("-");
            let branch = item.branch.as_deref().unwrap_or("-");
            print_stdout_line(&format!("{name} {branch} {}", item.path));
        }
        ExitCode::SUCCESS
    }
}

pub(crate) fn remove(outcome: &RemoveOutcome, json: bool) -> ExitCode {
    if json {
        emit_ok(&serde_json::json!({
            "path": outcome.path.to_string_lossy(),
            "branch_deleted": outcome.branch_deleted,
            "diagnostics": diagnostics_json(&outcome.diagnostics),
        }));
        ExitCode::SUCCESS
    } else {
        print_diagnostics(&outcome.diagnostics);
        print_stdout_line(&outcome.path.to_string_lossy());
        ExitCode::SUCCESS
    }
}

pub(crate) fn checkout(outcome: &CheckoutOutcome, json: bool) -> ExitCode {
    if json {
        emit_ok(&serde_json::json!({
            "path": outcome.path.to_string_lossy(),
            "branch": outcome.branch,
            "created_branch": outcome.created_branch,
            "diagnostics": diagnostics_json(&outcome.diagnostics),
        }));
        ExitCode::SUCCESS
    } else {
        print_diagnostics(&outcome.diagnostics);
        print_stderr_line(&format!(
            "switched to {} (created_branch={})",
            outcome.branch, outcome.created_branch
        ));
        print_stdout_line(&outcome.path.to_string_lossy());
        ExitCode::SUCCESS
    }
}

pub(crate) fn status(report: &StatusReport, json: bool) -> ExitCode {
    if json {
        emit_ok(&status_json(report));
        ExitCode::SUCCESS
    } else {
        let branch = match &report.branch {
            BranchState::On(name) => name.clone(),
            BranchState::Detached => "(detached)".to_owned(),
        };
        let head = match &report.head {
            HeadCommit::Commit(sha) => sha.clone(),
            HeadCommit::Unborn => "(no commits)".to_owned(),
        };
        print_stdout_line(&format!("branch: {branch}"));
        print_stdout_line(&format!("head: {head}"));
        for line in &report.uncommitted {
            print_stdout_line(line);
        }
        print_stdout_line(&format!(
            "upstream: {}",
            report.upstream.as_deref().unwrap_or("(none)")
        ));
        let unpushed = report
            .unpushed
            .map_or_else(|| "(none)".to_owned(), |count| count.to_string());
        print_stdout_line(&format!("unpushed: {unpushed}"));
        ExitCode::SUCCESS
    }
}

pub(crate) fn push(outcome: &PushOutcome, json: bool) -> ExitCode {
    if json {
        emit_ok(&serde_json::json!({ "pushed": outcome.pushed }));
        ExitCode::SUCCESS
    } else {
        print_stdout_line(&format!("pushed {} {}", outcome.remote, outcome.refspec));
        ExitCode::SUCCESS
    }
}

pub(crate) fn fail_text(error: &WorktreeError) -> ExitCode {
    print_stderr_line(&format!("{}: {}", error.code(), error));
    ExitCode::from(FAILURE)
}

pub(crate) fn fail_message(message: &str) -> ExitCode {
    print_stderr_line(message);
    ExitCode::from(FAILURE)
}

pub(crate) fn fail_json(error: &WorktreeError) -> ExitCode {
    emit_ok(&serde_json::json!({
        "code": error.code(),
        "message": error.to_string(),
    }));
    ExitCode::from(FAILURE)
}

#[expect(clippy::print_stdout, reason = "--json 模式 stdout 恒为单个 JSON 对象")]
fn emit_ok(value: &serde_json::Value) {
    println!("{}", serde_json::to_string(value).unwrap_or_default());
}

fn status_json(report: &StatusReport) -> serde_json::Value {
    serde_json::json!({
        "branch": match &report.branch {
            BranchState::On(name) => serde_json::json!(name),
            BranchState::Detached => serde_json::Value::Null,
        },
        "head": match &report.head {
            HeadCommit::Commit(sha) => serde_json::json!(sha),
            HeadCommit::Unborn => serde_json::Value::Null,
        },
        "uncommitted": report.uncommitted,
        "upstream": report.upstream,
        "unpushed": report.unpushed,
    })
}

fn print_diagnostics(diagnostics: &[WorktreeDiagnostic]) {
    for line in diagnostic_lines(diagnostics) {
        print_stderr_line(&line);
    }
}

fn diagnostic_lines(diagnostics: &[WorktreeDiagnostic]) -> Vec<String> {
    diagnostics
        .iter()
        .map(|diagnostic| {
            let detail = match diagnostic {
                WorktreeDiagnostic::FetchPruneFailed { reason } => reason.clone(),
                WorktreeDiagnostic::IdempotentIncludesIgnored { count } => count.to_string(),
                WorktreeDiagnostic::RemoveDetachedBranchSkipped { branch } => {
                    if branch.is_empty() {
                        "-".to_owned()
                    } else {
                        branch.clone()
                    }
                }
                WorktreeDiagnostic::BranchStillCheckedOut { branch } => branch.clone(),
            };
            format!("warning: [{}] {}", diagnostic.code(), detail)
        })
        .collect()
}

fn diagnostics_json(diagnostics: &[WorktreeDiagnostic]) -> Vec<String> {
    diagnostics
        .iter()
        .map(|diagnostic| match diagnostic {
            WorktreeDiagnostic::FetchPruneFailed { reason } => {
                format!("{}: {}", diagnostic.code(), reason)
            }
            WorktreeDiagnostic::IdempotentIncludesIgnored { count } => {
                format!("{}: count={}", diagnostic.code(), count)
            }
            WorktreeDiagnostic::RemoveDetachedBranchSkipped { branch } => {
                let shown = if branch.is_empty() {
                    "-".to_owned()
                } else {
                    branch.clone()
                };
                format!("{}: branch={}", diagnostic.code(), shown)
            }
            WorktreeDiagnostic::BranchStillCheckedOut { branch } => {
                format!("{}: branch={}", diagnostic.code(), branch)
            }
        })
        .collect()
}
