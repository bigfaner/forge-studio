use std::path::Path;
use std::process::ExitCode;

use clap::Args;
use forge_infra::worktree::{CompletionRole, push as kernel_push};

use super::render;
use super::{deps, normalize_target, process_cwd};
use crate::completions;

#[derive(Debug, Args)]
pub(crate) struct PushArgs {
    #[arg(add = completions::arg_completer(CompletionRole::WorktreeTarget))]
    target: Option<String>,
    #[arg(long)]
    json: bool,
}

impl PushArgs {
    pub(crate) fn run(self, worktrees_root: Option<&Path>) -> ExitCode {
        let cwd = process_cwd();
        let target = self
            .target
            .as_deref()
            .map(|target| normalize_target(target, &cwd));
        match kernel_push(&deps(), &cwd, worktrees_root, target.as_deref()) {
            Ok(outcome) => render::push(&outcome, self.json),
            Err(error) if self.json => render::fail_json(&error),
            Err(error) => render::fail_text(&error),
        }
    }
}
