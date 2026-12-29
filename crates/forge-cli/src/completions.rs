use std::path::Path;
use std::process::ExitCode;

use clap::ValueEnum;
use clap_complete::engine::{ArgValueCompleter, CompletionCandidate};
use clap_complete::env::{Bash, EnvCompleter, Fish, Powershell, Zsh};
use forge_infra::ports::{FsCanonicalize, SystemRunner};
use forge_infra::worktree::{
    CompletionInputs, CompletionRole, WorktreeDeps, collect_candidates, probe_completion_inputs,
};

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
    fn completer(self) -> &'static dyn EnvCompleter {
        match self {
            Self::Powershell => &Powershell,
            Self::Bash => &Bash,
            Self::Zsh => &Zsh,
            Self::Fish => &Fish,
        }
    }
}

const BIN_NAME: &str = "forge";

pub(crate) fn run(args: &CompletionsArgs, command: &mut clap::Command) -> ExitCode {
    #[expect(
        clippy::print_stdout,
        reason = "completions 的契约输出面就是 stdout 注册脚本"
    )]
    fn print_script(script: &str) {
        println!("{script}");
    }

    command.build();
    command.set_bin_name(BIN_NAME);
    let mut buffer = Vec::new();
    let registration = args.shell.completer().write_registration(
        "COMPLETE",
        BIN_NAME,
        BIN_NAME,
        BIN_NAME,
        &mut buffer,
    );
    let script = match registration {
        Ok(()) => String::from_utf8_lossy(&buffer).into_owned(),
        Err(_) => return ExitCode::FAILURE,
    };
    print_script(&script);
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
    probe_completion_inputs(
        cwd,
        &WorktreeDeps {
            runner: &SystemRunner,
            canonicalize: &FsCanonicalize,
        },
    )
}
