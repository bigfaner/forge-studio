//! 拆解技能的编排落盘判据：安装落盘与 Codex 两范围产物对比。
//! 内容判据（快照逐字节比对等）迁 forge-agents tests/skills.rs。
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
use std::path::Path;
use tempfile::tempdir;

use forge_agents::{Agent, SKILLS, render_method_text};
use forge_infra::ports::{RunError, RunOutput};

use install::{
    CommandRunner, InstallArgs,
    args::{AgentArg, Scope},
};

/// 只让登记路径返回成功，判据焦点在技能文件落点上。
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

fn install_args(scope: Scope) -> InstallArgs {
    InstallArgs {
        agent: AgentArg::Claude,
        scope,
        uninstall: false,
    }
}

#[test]
fn install_writes_to_tasks_alongside_grilling() {
    let home = must(tempdir());
    must(install::run(
        &install_args(Scope::User),
        home.path(),
        home.path(),
        &NoopRunner,
        Some("claude"),
    ));

    for (name, content) in SKILLS {
        let file = home
            .path()
            .join(".claude")
            .join("skills")
            .join(name)
            .join("SKILL.md");
        assert_eq!(
            must(fs::read_to_string(&file)),
            must(render_method_text(Agent::ClaudeCode.definition(), content)),
            "{name} 装出的应是 Claude Code 渲染产物"
        );
    }
}

#[test]
fn codex_install_writes_skills_and_openai_yaml_by_scope() {
    let home = must(tempdir());
    let project = must(tempdir());
    let runner = NoopRunner;

    must(install::run(
        &InstallArgs {
            agent: AgentArg::Codex,
            scope: Scope::User,
            uninstall: false,
        },
        home.path(),
        project.path(),
        &runner,
        None,
    ));

    for (name, content) in SKILLS {
        let dir = home.path().join(".codex").join("skills").join(name);
        assert_eq!(
            must(fs::read_to_string(dir.join("SKILL.md"))),
            must(render_method_text(Agent::Codex.definition(), content)),
        );
        let yaml = dir.join("agents").join("openai.yaml");
        if *name == "grilling" {
            assert!(must(fs::read_to_string(yaml)).contains("allow_implicit_invocation: false"));
        } else {
            assert!(!yaml.exists());
        }
    }

    must(install::run(
        &InstallArgs {
            agent: AgentArg::Codex,
            scope: Scope::Project,
            uninstall: false,
        },
        home.path(),
        project.path(),
        &runner,
        None,
    ));

    for (name, content) in SKILLS {
        let dir = project.path().join(".agents").join("skills").join(name);
        assert_eq!(
            must(fs::read_to_string(dir.join("SKILL.md"))),
            must(render_method_text(Agent::Codex.definition(), content)),
        );
        let yaml = dir.join("agents").join("openai.yaml");
        if *name == "grilling" {
            assert!(must(fs::read_to_string(yaml)).contains("allow_implicit_invocation: false"));
        } else {
            assert!(!yaml.exists());
        }
    }
}
