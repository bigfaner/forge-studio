use std::path::Path;
use std::process::ExitCode;

use clap::Args;
use forge_infra::worktree::{CheckoutRequest, CompletionRole, checkout as kernel_checkout};

use super::render;
use super::{deps, normalize_target, process_cwd};
use crate::completions;

#[derive(Debug, Args)]
pub(crate) struct CheckoutArgs {
    #[arg(add = completions::arg_completer(CompletionRole::BranchRef))]
    branch: String,
    #[arg(long, add = completions::arg_completer(CompletionRole::WorktreeTarget))]
    worktree: Option<String>,
    #[arg(long, add = completions::arg_completer(CompletionRole::BranchRef))]
    from: Option<String>,
    #[arg(long)]
    create: bool,
    #[arg(long)]
    json: bool,
}

impl CheckoutArgs {
    pub(crate) fn run(self, worktrees_root: Option<&Path>) -> ExitCode {
        let cwd = process_cwd();
        let target = self
            .worktree
            .as_deref()
            .map(|target| normalize_target(target, &cwd));
        let request = CheckoutRequest {
            cwd: &cwd,
            branch: &self.branch,
            target: target.as_deref(),
            worktrees_root,
            from: self.from.as_deref(),
            create: self.create,
        };
        match kernel_checkout(&deps(), &request) {
            Ok(outcome) => render::checkout(&outcome, self.json),
            Err(error) if self.json => render::fail_json(&error),
            Err(error) => render::fail_text(&error),
        }
    }
}
