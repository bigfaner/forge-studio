//! 卸载与异常形态的判据：按标记整删、标记不成对不动文件、技能目录移除。
mod install {
    use std::path::Path;

    pub(crate) use forge_agents::install::{InstallError, InstallRequest};

    pub(crate) use forge_infra::ports::CommandRunner;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum AgentArg {
        Claude,
        #[expect(
            dead_code,
            reason = "测试装配 shim 保留完整枚举形状，本文件用例不构造该变体"
        )]
        Antigravity,
        #[expect(
            dead_code,
            reason = "测试装配 shim 保留完整枚举形状，本文件用例不构造该变体"
        )]
        Codex,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) enum Scope {
        #[default]
        User,
        Project,
    }

    impl std::fmt::Display for Scope {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Scope::User => write!(f, "user"),
                Scope::Project => write!(f, "project"),
            }
        }
    }

    pub(crate) mod args {
        pub(crate) use super::{AgentArg, Scope};
    }

    #[derive(Debug)]
    pub(crate) struct InstallArgs {
        pub(crate) agent: AgentArg,
        pub(crate) scope: Scope,
        pub(crate) uninstall: bool,
    }

    #[cfg(test)]
    fn dispatch(
        args: &InstallArgs,
        home_root: &Path,
        project_root: &Path,
        runner: &dyn CommandRunner,
        claude_command: Option<&str>,
        now_utc: chrono::DateTime<chrono::Utc>,
        emit: &mut dyn FnMut(bool, &str),
    ) -> Result<(), InstallError> {
        let agent = match args.agent {
            AgentArg::Claude => forge_agents::Agent::ClaudeCode,
            AgentArg::Antigravity => forge_agents::Agent::Antigravity,
            AgentArg::Codex => forge_agents::Agent::Codex,
        };
        let scope = match args.scope {
            Scope::User => forge_agents::Scope::User,
            Scope::Project => forge_agents::Scope::Project,
        };
        let exe = std::env::current_exe().map_err(InstallError::Io)?;
        let request = InstallRequest {
            scope,
            uninstall: args.uninstall,
            forge_home: home_root,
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
        forge_agents::install::run(agent, &request, emit)
    }

    #[cfg(test)]
    pub(crate) fn run(
        args: &InstallArgs,
        home_root: &Path,
        project_root: &Path,
        runner: &dyn CommandRunner,
        claude_command: Option<&str>,
    ) -> Result<(), InstallError> {
        dispatch(
            args,
            home_root,
            project_root,
            runner,
            claude_command,
            chrono::Utc::now(),
            &mut |stdout, line| {
                if stdout {
                    println!("{line}");
                } else {
                    eprintln!("{line}");
                }
            },
        )
    }
}

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

use forge_infra::ports::{RunError, RunOutput};

use forge_agents::install::BlockError;
use install::{
    CommandRunner, InstallArgs, InstallError,
    args::{AgentArg, Scope},
};

const BEGIN: &str = "<!-- forge-studio:tenets v0 -->";
const END: &str = "<!-- /forge-studio:tenets -->";

/// 只让登记路径返回成功，判据焦点在文件落点上。
struct NoopRunner;

impl CommandRunner for NoopRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Ok(RunOutput {
            stdout: String::new(),
            stderr: String::new(),
            code: 0,
        })
    }
}

/// 测试里的确定性取值：失败即视为用例前置步骤被破坏。
fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(e) => unreachable!("前置步骤失败：{e:?}"),
    }
}

fn some<T>(value: Option<T>) -> T {
    match value {
        Some(v) => v,
        None => unreachable!("前置步骤失败：缺值"),
    }
}

fn install_args(scope: Scope) -> InstallArgs {
    InstallArgs {
        agent: AgentArg::Claude,
        scope,
        uninstall: false,
    }
}

fn uninstall_args(scope: Scope) -> InstallArgs {
    InstallArgs {
        agent: AgentArg::Claude,
        scope,
        uninstall: true,
    }
}

fn claude_md(root: &Path) -> PathBuf {
    root.join(".claude").join("CLAUDE.md")
}

fn skill_dir(root: &Path) -> PathBuf {
    root.join(".claude").join("skills").join("grilling")
}

#[test]
fn user_install_registration_failure_writes_nothing() {
    let home = must(tempdir());
    let runner = NoopRunner;
    let result = install::run(
        &install_args(Scope::User),
        home.path(),
        home.path(),
        &runner,
        None,
    );
    assert!(
        matches!(result, Err(InstallError::Registry(_))),
        "claude 缺席应显式报错：{result:?}"
    );
    assert!(
        !home.path().join(".claude").exists(),
        "登记失败应在任何文件写入之前返回，盘上零写入"
    );
}

#[test]
fn uninstall_removes_block_with_manual_edits_inside() {
    let home = must(tempdir());
    let runner = NoopRunner;
    must(install::run(
        &install_args(Scope::User),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    ));

    let file = claude_md(home.path());
    must(fs::write(
        &file,
        format!("头部内容\n{BEGIN}\n手工改动过\n{END}\n尾部内容\n"),
    ));
    must(install::run(
        &uninstall_args(Scope::User),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    ));

    assert_eq!(
        must(fs::read_to_string(&file)),
        "头部内容\n尾部内容\n",
        "按标记整删，标记之外不变"
    );
}

#[test]
fn install_with_unpaired_markers_errors_and_keeps_file_intact() {
    let home = must(tempdir());
    let file = claude_md(home.path());
    let before = format!("头部内容\n{BEGIN}\n内容\n");
    must(fs::create_dir_all(some(file.parent())));
    must(fs::write(&file, &before));

    let runner = NoopRunner;
    let result = install::run(
        &install_args(Scope::User),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    );
    assert!(
        matches!(result, Err(InstallError::Block(BlockError::Unpaired))),
        "不成对应报错"
    );
    assert_eq!(must(fs::read_to_string(&file)), before, "报错时文件零变化");
}

#[test]
fn user_uninstall_removes_skill_dir() {
    let home = must(tempdir());
    let runner = NoopRunner;
    must(install::run(
        &install_args(Scope::User),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    ));
    assert!(skill_dir(home.path()).exists(), "安装后技能目录在");
    must(install::run(
        &uninstall_args(Scope::User),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    ));
    assert!(!skill_dir(home.path()).exists(), "卸载后技能目录移除");
    assert!(
        !skill_dir(home.path())
            .parent()
            .expect("skills 目录")
            .exists(),
        "清空的 skills 目录一并移除"
    );
    assert!(
        !claude_md(home.path()).exists(),
        "卸载只留托管块的 CLAUDE.md 应恢复到不存在"
    );
}

#[test]
fn project_uninstall_removes_project_skill_dir() {
    let home = must(tempdir());
    let project = must(tempdir());
    let runner = NoopRunner;
    must(install::run(
        &install_args(Scope::Project),
        home.path(),
        project.path(),
        &runner,
        Some("claude"),
    ));
    assert!(skill_dir(project.path()).exists(), "安装后项目技能目录在");
    must(install::run(
        &uninstall_args(Scope::Project),
        home.path(),
        project.path(),
        &runner,
        Some("claude"),
    ));
    assert!(
        !skill_dir(project.path()).exists(),
        "卸载后项目技能目录移除"
    );
}
#[test]
fn exe_path_failure_message_is_pinned() {
    let err = InstallError::Io(io::Error::other("boom"));
    assert_eq!(
        format!("install failed: {err}"),
        "install failed: 安装写入失败：boom",
        "可执行文件路径取值失败的最终文案与现状一致"
    );
}
