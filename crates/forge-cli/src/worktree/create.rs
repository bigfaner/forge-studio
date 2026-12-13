use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Args;
use forge_infra::worktree::{CompletionRole, CreateRequest, create as kernel_create};

use super::render;
use super::{absolute, deps, process_cwd};
use crate::completions;

#[derive(Debug, Args)]
pub(crate) struct CreateArgs {
    #[arg(add = completions::arg_completer(CompletionRole::CreateName))]
    name: String,
    #[arg(long, add = completions::arg_completer(CompletionRole::BranchRef))]
    branch: Option<String>,
    #[arg(long, value_name = "目录")]
    path: Option<PathBuf>,
    #[arg(long, add = completions::arg_completer(CompletionRole::BranchRef))]
    from: Option<String>,
    #[arg(long, value_name = "相对路径")]
    include: Vec<String>,
    #[arg(long)]
    json: bool,
}

impl CreateArgs {
    pub(crate) fn run(self, worktrees_root: Option<&Path>) -> ExitCode {
        let cwd = process_cwd();
        let path = self.path.as_deref().map(|p| absolute(&cwd, p));
        let request = CreateRequest {
            cwd: &cwd,
            name: &self.name,
            branch: self.branch.as_deref(),
            path: path.as_deref(),
            worktrees_root,
            from: self.from.as_deref(),
            includes: &self.include,
        };
        match kernel_create(&deps(), &request) {
            Ok(outcome) => render::create(&outcome, self.json),
            Err(error) if self.json => render::fail_json(&error),
            Err(error) => render::fail_text(&error),
        }
    }
}
