//! 拆解技能的编排落盘判据：安装落盘与 Codex 两范围产物对比。
//! 内容判据（快照逐字节比对等）迁 forge-agents tests/skills.rs。
#[path = "../src/install/mod.rs"]
mod install;

use std::fs;
use std::path::Path;
use tempfile::tempdir;

use forge_agents::{Agent, render_method_text};
use forge_infra::ports::{RunError, RunOutput};

use install::{
    CommandRunner, InstallArgs, SKILLS,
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
