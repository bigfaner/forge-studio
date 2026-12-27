//! install 子命令的适配层：编排与各落点写入在 forge-agents 的 `install::run`，
//! 这里只做 clap 参数到内核注入值的转换，并在命令行装配可执行文件路径与报告；
//! 时钟与 stdout/stderr 报告回调由 main.rs 装配。
//!
//! 窗口语义：install 落盘成功后再逐条 record_rendered，任一失败即整体报错退出——
//! 此时文件落盘已完成，仅摘要缺失导致界面显示未知，重新 install 可收敛。

pub(crate) mod args;

use std::path::{Path, PathBuf};

pub(crate) use args::InstallArgs;
use args::Scope;
pub(crate) use forge_agents::install::InstallError;
use forge_agents::install::InstallRequest;
pub(crate) use forge_infra::ports::CommandRunner;
use forge_infra::ports::{EnvProbe, SystemProbe};

pub(crate) fn forge_root() -> Result<PathBuf, InstallError> {
    forge_root_with(&SystemProbe)
}

pub(crate) fn forge_root_with(probe: &impl EnvProbe) -> Result<PathBuf, InstallError> {
    forge_infra::forge_home::discover_forge_home(probe)
        .map(|home| home.root)
        .map_err(InstallError::ForgeHome)
}

#[expect(
    clippy::too_many_arguments,
    reason = "内核注入值逐项平铺，与 install::run 的请求字段一一对应"
)]
pub(crate) fn run_with_reporter_at(
    args: &InstallArgs,
    forge_home: &Path,
    home_root: &Path,
    project_root: &Path,
    runner: &dyn CommandRunner,
    claude_command: Option<&str>,
    now_utc: chrono::DateTime<chrono::Utc>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    run_with_exe_source_at(
        args,
        forge_home,
        home_root,
        project_root,
        runner,
        claude_command,
        now_utc,
        std::env::current_exe,
        emit,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "与 run_with_reporter_at 同形参，多出的 current_exe 供单测注入失败臂"
)]
fn run_with_exe_source_at(
    args: &InstallArgs,
    forge_home: &Path,
    home_root: &Path,
    project_root: &Path,
    runner: &dyn CommandRunner,
    claude_command: Option<&str>,
    now_utc: chrono::DateTime<chrono::Utc>,
    current_exe: impl FnOnce() -> std::io::Result<PathBuf>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    let exe = current_exe().map_err(InstallError::Io)?;
    let agent = forge_agents::Agent::from(args.agent);
    let listing = forge_agents::capabilities::list(forge_home)
        .map_err(|e| InstallError::Io(std::io::Error::other(e.to_string())))?;
    let request = InstallRequest {
        scope: kernel_scope(args.scope),
        uninstall: args.uninstall,
        forge_home,
        home_root,
        project_root,
        exe: &exe,
        runner,
        claude_command,
        now_utc,
        eager_tool_names: &forge_mcp::tools::TOOL_NAMES,
        duplicate_override: None,
        custom_skills: &[],
        custom_experts: &[],
    };
    let outcome =
        forge_agents::capabilities::run_with_enabled_custom(agent, &request, forge_home, emit)
            .map_err(|e| InstallError::Io(std::io::Error::other(e.to_string())));
    if outcome.is_ok() && !args.uninstall {
        for entry in listing.entries.iter().filter(|entry| entry.enabled) {
            forge_agents::capabilities::record_rendered(
                forge_home,
                entry.kind,
                &entry.name,
                agent,
                request.scope,
                project_root,
            )
            .map_err(|e| entry_error("自定义条目", &entry.name, &e))?;
        }
    }
    outcome
}

fn entry_error(
    kind: &str,
    name: &str,
    e: &forge_agents::capabilities::CapabilityError,
) -> InstallError {
    InstallError::Io(std::io::Error::other(format!("{kind} {name}：{e}")))
}

fn kernel_scope(scope: Scope) -> forge_agents::Scope {
    match scope {
        Scope::User => forge_agents::Scope::User,
        Scope::Project => forge_agents::Scope::Project,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use args::AgentArg;
    use tempfile::tempdir;

    struct BlockedHomeProbe {
        home: PathBuf,
    }

    impl EnvProbe for BlockedHomeProbe {
        fn env_var(&self, name: &str) -> Option<String> {
            matches!(name, "HOME" | "USERPROFILE").then(|| self.home.to_string_lossy().into_owned())
        }

        fn path_exists(&self, _: &Path) -> bool {
            false
        }

        fn cwd(&self) -> PathBuf {
            self.home.clone()
        }
    }

    #[test]
    fn forge_root_surfaces_typed_forge_home_variant() {
        let blocker = tempdir().expect("临时目录");
        let not_a_dir = blocker.path().join("home");
        std::fs::write(&not_a_dir, b"file").expect("写阻塞文件");
        let result = forge_root_with(&BlockedHomeProbe { home: not_a_dir });
        assert!(
            matches!(result, Err(InstallError::ForgeHome(_))),
            "根定位失败须以 ForgeHome 变体报错"
        );
    }

    struct RefuseRunner;

    impl CommandRunner for RefuseRunner {
        fn run(
            &self,
            _: &str,
            _: &[&str],
            _: Option<&Path>,
        ) -> Result<forge_infra::ports::RunOutput, forge_infra::ports::RunError> {
            Err(forge_infra::ports::RunError {
                message: "claude 缺席时不得发起命令调用".to_owned(),
                timed_out: false,
            })
        }
    }

    fn args(scope: Scope, uninstall: bool) -> InstallArgs {
        InstallArgs {
            agent: AgentArg::Claude,
            scope,
            uninstall,
        }
    }

    #[test]
    fn install_help_states_summary_record_window_semantics() {
        use clap::CommandFactory;
        let long_about = crate::Cli::command()
            .find_subcommand("install")
            .and_then(|cmd| cmd.get_long_about().map(ToString::to_string))
            .expect("install 子命令须带 long_about");
        assert!(long_about.contains("落盘已完成"));
        assert!(long_about.contains("重新执行 install"));
    }

    #[test]
    fn claude_absence_surfaces_as_registry_error_before_any_write() {
        let forge_home = tempdir().expect("临时 forge 根");
        let home = tempdir().expect("临时 HOME");
        let project = tempdir().expect("临时项目");
        let result = run_with_reporter_at(
            &args(Scope::User, false),
            forge_home.path(),
            home.path(),
            project.path(),
            &RefuseRunner,
            None,
            chrono::Utc::now(),
            &mut |_, _| {},
        );
        assert!(
            matches!(result, Err(InstallError::Registry(_))),
            "claude 缺席应显式报错，不静默跳过"
        );
    }

    #[test]
    fn current_exe_failure_surfaces_as_io_without_fallback() {
        let forge_home = tempdir().expect("临时 forge 根");
        let home = tempdir().expect("临时 HOME");
        let project = tempdir().expect("临时项目");
        let result = run_with_exe_source_at(
            &args(Scope::Project, false),
            forge_home.path(),
            home.path(),
            project.path(),
            &RefuseRunner,
            None,
            chrono::Utc::now(),
            || Err(std::io::Error::other("current_exe 不可用")),
            &mut |_, _| {},
        );
        assert!(
            matches!(result, Err(InstallError::Io(_))),
            "current_exe 失败须原样报 Io，不回退解析器"
        );
        assert!(
            std::fs::read_dir(project.path())
                .expect("读项目目录")
                .next()
                .is_none(),
            "current_exe 失败后不得有任何落盘"
        );
    }
}
