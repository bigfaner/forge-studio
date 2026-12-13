use std::path::Path;
use std::process::ExitCode;

use clap::Args;
use forge_infra::worktree::list as kernel_list;

use super::render;
use super::{deps, process_cwd};

#[derive(Debug, Args)]
pub(crate) struct ListArgs {
    #[arg(long)]
    json: bool,
}

impl ListArgs {
    pub(crate) fn run(self, worktrees_root: Option<&Path>) -> ExitCode {
        let cwd = process_cwd();
        match kernel_list(&deps(), &cwd, worktrees_root) {
            Ok(outcome) => render::list(&outcome, self.json),
            Err(error) if self.json => render::fail_json(&error),
            Err(error) => render::fail_text(&error),
        }
    }
}
