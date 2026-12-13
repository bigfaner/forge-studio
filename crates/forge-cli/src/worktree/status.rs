use std::path::Path;
use std::process::ExitCode;

use clap::Args;
use forge_infra::worktree::{CompletionRole, status as kernel_status};

use super::render;
use super::{deps, normalize_target, process_cwd};
use crate::completions;

#[derive(Debug, Args)]
pub(crate) struct StatusArgs {
    #[arg(add = completions::arg_completer(CompletionRole::WorktreeTarget))]
    target: Option<String>,
    #[arg(long)]
    json: bool,
}

impl StatusArgs {
    pub(crate) fn run(self, worktrees_root: Option<&Path>) -> ExitCode {
        let cwd = process_cwd();
        let target = self
            .target
            .as_deref()
            .map(|target| normalize_target(target, &cwd));
        match kernel_status(&deps(), &cwd, worktrees_root, target.as_deref()) {
            Ok(report) => render::status(&report, self.json),
            Err(error) if self.json => render::fail_json(&error),
            Err(error) => render::fail_text(&error),
        }
    }
}
