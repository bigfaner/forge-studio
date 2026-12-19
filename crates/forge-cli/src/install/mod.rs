//! install 子命令的适配层：编排与各落点写入在 forge-agents 的 `install::run`，
//! 这里只做 clap 参数到内核注入值的转换，并在命令行装配可执行文件路径与报告；
//! 时钟与 stdout/stderr 报告回调由 main.rs 装配。

pub(crate) mod args;

use std::path::Path;

pub(crate) use args::InstallArgs;
use args::Scope;
pub(crate) use forge_agents::install::InstallError;
use forge_agents::install::InstallRequest;
pub(crate) use forge_infra::ports::CommandRunner;

pub(crate) fn run_with_reporter_at(
    args: &InstallArgs,
    home_root: &Path,
    project_root: &Path,
    runner: &dyn CommandRunner,
    claude_command: Option<&str>,
    now_utc: chrono::DateTime<chrono::Utc>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    let exe = std::env::current_exe().map_err(InstallError::Io)?;
    let agent = forge_agents::Agent::from(args.agent);
    let request = InstallRequest {
        scope: kernel_scope(args.scope),
        uninstall: args.uninstall,
        home_root,
        project_root,
        exe: &exe,
        runner,
        claude_command,
        now_utc,
        eager_tool_names: &forge_mcp::tools::TOOL_NAMES,
    };
    forge_agents::install::run(agent, &request, emit)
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
    fn claude_absence_surfaces_as_registry_error_before_any_write() {
        let home = tempdir().expect("临时 HOME");
        let project = tempdir().expect("临时项目");
        let result = run_with_reporter_at(
            &args(Scope::User, false),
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
}
