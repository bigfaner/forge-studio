use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Args;
use forge_infra::ports::{FsCanonicalize, SystemRunner};
use forge_infra::worktree::WorktreeDeps;

mod checkout;
mod create;
mod list;
mod push;
mod remove;
mod status;

pub(crate) mod render;

pub(crate) use checkout::CheckoutArgs;
pub(crate) use create::CreateArgs;
pub(crate) use list::ListArgs;
pub(crate) use push::PushArgs;
pub(crate) use remove::RemoveArgs;
pub(crate) use status::StatusArgs;

pub(crate) fn deps() -> WorktreeDeps<'static> {
    WorktreeDeps {
        runner: &SystemRunner,
        canonicalize: &FsCanonicalize,
    }
}

fn absolute(cwd: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    }
}

fn normalize_target(target: &str, cwd: &Path) -> String {
    if is_name_form(target) {
        return target.to_owned();
    }
    absolute(cwd, Path::new(target))
        .to_string_lossy()
        .into_owned()
}

fn is_name_form(target: &str) -> bool {
    !target.trim().is_empty()
        && !target.starts_with('/')
        && !target.starts_with('\\')
        && !is_windows_drive_absolute(target)
        && !target.split(['/', '\\']).any(|segment| segment == "..")
}

fn is_windows_drive_absolute(target: &str) -> bool {
    let bytes = target.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn process_cwd() -> Result<PathBuf, std::io::Error> {
    env::current_dir()
}

#[derive(Debug, Args)]
pub(crate) struct WorktreeArgs {
    #[command(subcommand)]
    command: WorktreeCommand,
    #[arg(long, global = true, value_name = "目录")]
    worktrees_root: Option<PathBuf>,
}

impl WorktreeArgs {
    pub(crate) fn run(self) -> ExitCode {
        let cwd = match process_cwd() {
            Ok(cwd) => cwd,
            Err(error) => {
                return render::fail_message(&format!(
                    "worktree failed: 无法读取进程当前目录：{error}"
                ));
            }
        };
        let worktrees_root = self
            .worktrees_root
            .as_deref()
            .map(|root| absolute(&cwd, root));
        match self.command {
            WorktreeCommand::Create(args) => args.run(worktrees_root.as_deref(), &cwd),
            WorktreeCommand::List(args) => args.run(worktrees_root.as_deref(), &cwd),
            WorktreeCommand::Remove(args) => args.run(worktrees_root.as_deref(), &cwd),
            WorktreeCommand::Checkout(args) => args.run(worktrees_root.as_deref(), &cwd),
            WorktreeCommand::Status(args) => args.run(worktrees_root.as_deref(), &cwd),
            WorktreeCommand::Push(args) => args.run(worktrees_root.as_deref(), &cwd),
        }
    }
}

#[derive(Debug, clap::Subcommand)]
enum WorktreeCommand {
    #[command(about = "创建 worktree（缺省同名分支，默认根 主检出/.forge/worktrees）")]
    Create(CreateArgs),
    #[command(about = "列出全部 worktree")]
    List(ListArgs),
    #[command(about = "删除 worktree（默认非 force、保留分支）")]
    Remove(RemoveArgs),
    #[command(about = "在既有 worktree 上切换分支")]
    Checkout(CheckoutArgs),
    #[command(about = "查询 worktree 只读状态")]
    Status(StatusArgs),
    #[command(about = "推送 worktree 当前分支")]
    Push(PushArgs),
}
