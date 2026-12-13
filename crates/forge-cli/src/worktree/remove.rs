use std::path::Path;
use std::process::ExitCode;

use clap::Args;
use forge_infra::worktree::{CompletionRole, RemoveRequest, remove as kernel_remove};

use super::render;
use super::{deps, normalize_target, process_cwd};
use crate::completions;

#[derive(Debug, Args)]
pub(crate) struct RemoveArgs {
    #[arg(add = completions::arg_completer(CompletionRole::RemoveTarget))]
    target: String,
    #[arg(long)]
    force: bool,
    #[arg(long)]
    delete_branch: bool,
    #[arg(long)]
    json: bool,
}

impl RemoveArgs {
    pub(crate) fn run(self, worktrees_root: Option<&Path>) -> ExitCode {
        let cwd = process_cwd();
        let target = normalize_target(&self.target, &cwd);
        let request = RemoveRequest {
            cwd: &cwd,
            target: &target,
            worktrees_root,
            force: self.force,
            delete_branch: self.delete_branch,
        };
        match kernel_remove(&deps(), &request) {
            Ok(outcome) => render::remove(&outcome, self.json),
            Err(error) if self.json => render::fail_json(&error),
            Err(error) => render::fail_text(&error),
        }
    }
}
