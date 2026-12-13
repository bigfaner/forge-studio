use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::ValueEnum;
use clap_complete::engine::{ArgValueCompleter, CompletionCandidate};
use clap_complete::shells::{Bash, Fish, PowerShell, Zsh};
use forge_infra::ports::{Canonicalize, CommandRunner, FsCanonicalize, SystemRunner};
use forge_infra::project_key::{branch_short_name, parse_worktree_porcelain};
use forge_infra::worktree::{CompletionInputs, CompletionRole, WorktreeItem, collect_candidates};

#[derive(Debug, clap::Args)]
pub(crate) struct CompletionsArgs {
    #[arg(value_name = "SHELL")]
    shell: Shell,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Shell {
    Powershell,
    Bash,
    Zsh,
    Fish,
}

impl Shell {
    fn generator(self) -> &'static dyn clap_complete::Generator {
        match self {
            Self::Powershell => &PowerShell,
            Self::Bash => &Bash,
            Self::Zsh => &Zsh,
            Self::Fish => &Fish,
        }
    }
}

pub(crate) fn run(args: &CompletionsArgs, command: &mut clap::Command) -> ExitCode {
    #[expect(
        clippy::print_stdout,
        reason = "completions 的契约输出面就是 stdout 注册脚本"
    )]
    fn print_script(script: &str) {
        println!("{script}");
    }

    command.build();
    command.set_bin_name("forge-cli");
    let mut buffer = Vec::new();
    args.shell.generator().generate(command, &mut buffer);
    print_script(&String::from_utf8_lossy(&buffer));
    ExitCode::SUCCESS
}

pub(crate) fn arg_completer(role: CompletionRole) -> ArgValueCompleter {
    ArgValueCompleter::new(move |current: &std::ffi::OsStr| {
        let Some(cwd) = std::env::current_dir().ok() else {
            return Vec::new();
        };
        let Some(inputs) = probe_inputs(&cwd) else {
            return Vec::new();
        };
        let prefix = current.to_string_lossy();
        collect_candidates(&inputs, role)
            .into_iter()
            .filter(|name| name.starts_with(prefix.as_ref()))
            .map(CompletionCandidate::new)
            .collect()
    })
}

fn probe_inputs(cwd: &Path) -> Option<CompletionInputs> {
    let entries = porcelain_entries(cwd)?;
    let main_root = FsCanonicalize.canonical(Path::new(&entries[0].path)).ok()?;
    let default_root = effective_default_root(&main_root);
    let worktrees = entries
        .iter()
        .map(|entry| WorktreeItem {
            name: registered_name(entry, &default_root, &FsCanonicalize),
            path: entry.path.clone(),
            branch: branch_short_name(entry).map(str::to_owned),
            head: entry.head.clone(),
            is_main: entry.path == entries[0].path,
            detached: entry.detached,
            bare: entry.bare,
            prunable: entry.prunable,
        })
        .collect();
    Some(CompletionInputs {
        spec_slugs: spec_slugs(&main_root),
        worktrees,
        local_branches: branch_refs(cwd, "refs/heads"),
        origin_branches: branch_refs(cwd, "refs/remotes/origin"),
    })
}

fn porcelain_entries(cwd: &Path) -> Option<Vec<forge_infra::project_key::WorktreeEntry>> {
    let output = SystemRunner
        .run("git", &["worktree", "list", "--porcelain"], Some(cwd))
        .ok()?;
    if output.code != 0 {
        return None;
    }
    let entries = parse_worktree_porcelain(&output.stdout);
    if entries.is_empty() {
        None
    } else {
        Some(entries)
    }
}

fn effective_default_root(main_root: &Path) -> PathBuf {
    main_root.join(".forge").join("worktrees")
}

fn registered_name(
    entry: &forge_infra::project_key::WorktreeEntry,
    default_root: &Path,
    canonicalize: &dyn Canonicalize,
) -> Option<String> {
    let path = canonicalize.canonical(Path::new(&entry.path)).ok()?;
    let relative = path.strip_prefix(default_root).ok()?;
    let name = relative.to_string_lossy().into_owned();
    if name.is_empty() { None } else { Some(name) }
}

fn spec_slugs(main_root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(main_root.join(".forge").join("specs")) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

fn branch_refs(cwd: &Path, pattern: &str) -> Vec<String> {
    let Ok(output) = SystemRunner.run(
        "git",
        &["for-each-ref", pattern, "--format=%(refname:short)"],
        Some(cwd),
    ) else {
        return Vec::new();
    };
    output
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}
