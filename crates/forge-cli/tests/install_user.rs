//! 用户级与项目级安装的落点判据：技能文件、托管块的追加与原位替换。
//! 断言针对 Claude Code 渲染产物（经生产渲染函数），不针对正本字面内容。
#[path = "../src/install/mod.rs"]
mod install;

use std::fs;
use std::path::Path;
use tempfile::tempdir;

use forge_infra::ports::{RunError, RunOutput};

use forge_agents::{Agent, SKILLS, TENETS, render_method_text};

use install::{
    CommandRunner, InstallArgs,
    args::{AgentArg, Scope},
};

fn grilling() -> &'static str {
    match SKILLS.iter().find(|(name, _)| *name == "grilling") {
        Some((_, text)) => text,
        None => unreachable!("公开清单缺技能 grilling"),
    }
}
const BEGIN: &str = "<!-- forge-studio:tenets v0 -->";
const END: &str = "<!-- /forge-studio:tenets -->";

fn claude_rendered(text: &str) -> String {
    must(render_method_text(Agent::ClaudeCode.definition(), text))
}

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

fn write_home_claude_md(home: &Path, content: &str) {
    let file = home.join(".claude").join("CLAUDE.md");
    must(fs::create_dir_all(some(file.parent())));
    must(fs::write(file, content));
}

#[test]
fn user_install_writes_grilling_skill() {
    let home = must(tempdir());
    let runner = NoopRunner;
    must(install::run(
        &install_args(Scope::User),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    ));

    let skill = home
        .path()
        .join(".claude")
        .join("skills")
        .join("grilling")
        .join("SKILL.md");
    assert_eq!(
        must(fs::read_to_string(skill)),
        claude_rendered(grilling()),
        "装出的技能应是 Claude Code 渲染产物"
    );
}

#[test]
fn user_install_appends_managed_block_keeping_existing_bytes() {
    let home = must(tempdir());
    write_home_claude_md(home.path(), "# 我自己的笔记\n");
    let runner = NoopRunner;
    must(install::run(
        &install_args(Scope::User),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    ));

    let content = must(fs::read_to_string(
        home.path().join(".claude").join("CLAUDE.md"),
    ));
    assert!(
        content.starts_with("# 我自己的笔记\n"),
        "标记之外已有内容应在最前"
    );
    assert_eq!(content.matches(BEGIN).count(), 1, "托管块只有一对标记");
    assert!(content.contains(END), "缺尾部标记");
    assert!(
        content.contains(claude_rendered(TENETS).trim_end()),
        "块内是 Claude Code 渲染的信条全文"
    );
}

#[test]
fn repeated_install_replaces_block_in_place() {
    let home = must(tempdir());
    let runner = NoopRunner;
    must(install::run(
        &install_args(Scope::User),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    ));
    must(install::run(
        &install_args(Scope::User),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    ));

    let content = must(fs::read_to_string(
        home.path().join(".claude").join("CLAUDE.md"),
    ));
    let expected = format!(
        "{BEGIN}\n{}\n{END}\n",
        claude_rendered(TENETS).trim_end_matches(['\n', '\r'])
    );
    assert_eq!(content, expected, "重复安装后文件恰为前置空内容加托管块");
}

#[test]
fn repeated_install_keeps_bytes_outside_block() {
    let home = must(tempdir());
    write_home_claude_md(home.path(), "# 头部笔记\n");
    let runner = NoopRunner;
    must(install::run(
        &install_args(Scope::User),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    ));
    must(install::run(
        &install_args(Scope::User),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    ));
    let after_second = must(fs::read_to_string(
        home.path().join(".claude").join("CLAUDE.md"),
    ));

    assert!(after_second.starts_with("# 头部笔记\n"), "标记之外内容不变");
    assert_eq!(after_second.matches(BEGIN).count(), 1, "不残留旧块");
}

#[test]
fn project_install_writes_project_skill_and_keeps_instructions() {
    let home = must(tempdir());
    let project = must(tempdir());
    let instructions = project.path().join(".claude").join("CLAUDE.md");
    must(fs::create_dir_all(some(instructions.parent())));
    must(fs::write(&instructions, "项目指令正文\n"));

    let runner = NoopRunner;
    must(install::run(
        &install_args(Scope::Project),
        home.path(),
        project.path(),
        &runner,
        Some("claude"),
    ));

    let skill = project
        .path()
        .join(".claude")
        .join("skills")
        .join("grilling")
        .join("SKILL.md");
    assert_eq!(
        must(fs::read_to_string(skill)),
        claude_rendered(grilling()),
        "装出的技能应是 Claude Code 渲染产物"
    );
    assert_eq!(
        must(fs::read_to_string(&instructions)),
        "项目指令正文\n",
        "项目级安装不改项目指令文件"
    );
}
