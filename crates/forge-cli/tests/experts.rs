//! 专家分发的编排落盘判据：文件名集合、无标记同名文件不覆盖、卸载只摘带标记的。
//! 渲染判据（快照逐字节比对等）迁 forge-agents tests/experts.rs。
#[path = "../src/install/mod.rs"]
mod install;

use std::fs;
use std::path::Path;
use tempfile::tempdir;

use forge_agents::{Agent, MARKER, render_expert};
use forge_infra::ports::{RunError, RunOutput};

use install::{
    CommandRunner, InstallArgs,
    args::{AgentArg, Scope},
    expert,
};

/// 缺席判定不在本组判据焦点内：统一注入 claude 已在 PATH 上的形态。
fn run_ok(
    args: &InstallArgs,
    home: &Path,
    project: &Path,
    runner: &dyn CommandRunner,
) -> Result<(), install::InstallError> {
    install::run(args, home, project, runner, Some("claude"))
}

const EXPERT_NAMES: &[&str] = &[
    "architect",
    "design-reviewer",
    "formal-verifier",
    "ui-designer",
    "test-master",
    "security-auditor",
    "task-reviewer",
    "ac-auditor",
    "feature-builder",
    "refactor-surgeon",
    "ui-craftsman",
    "tech-writer",
    "test-runner",
    "test-script-author",
    "test-contract-author",
    "test-journey-author",
    "triage-analyst",
    "forge-worker",
];

/// 只让登记路径返回成功，判据焦点在专家文件落点上。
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

fn agents_dir(root: &Path) -> std::path::PathBuf {
    root.join(".claude").join("agents")
}

fn installed_names(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = must(fs::read_dir(agents_dir(root)))
        .filter_map(|entry| must(entry).file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

fn frontmatter(content: &str) -> (&str, &str) {
    let close = some(content[4..].find("\n---\n")) + 4;
    (&content[4..close], &content[close + 5..])
}

#[test]
fn file_set_user_and_project_match_expected() {
    let mut expected: Vec<String> = EXPERT_NAMES.iter().map(|n| format!("{n}.md")).collect();
    expected.sort();
    for scope in [Scope::User, Scope::Project] {
        let root = must(tempdir());
        must(run_ok(
            &install_args(scope),
            root.path(),
            root.path(),
            &NoopRunner,
        ));
        assert_eq!(installed_names(root.path()), expected, "{scope} 文件名集合");
    }
}

#[test]
fn install_skips_existing_file_without_marker() {
    let root = must(tempdir());
    must(fs::create_dir_all(agents_dir(root.path())));
    let target = agents_dir(root.path()).join("architect.md");
    must(fs::write(&target, "外来的同名文件\n"));
    let before = must(fs::read_to_string(&target));

    must(run_ok(
        &install_args(Scope::User),
        root.path(),
        root.path(),
        &NoopRunner,
    ));

    assert_eq!(
        must(fs::read_to_string(&target)),
        before,
        "无标记同名文件不覆盖"
    );
    assert_eq!(
        installed_names(root.path()).len(),
        EXPERT_NAMES.len(),
        "其余专家照常写入"
    );
}

#[test]
fn repeated_install_overwrites_file_with_marker() {
    let root = must(tempdir());
    must(run_ok(
        &install_args(Scope::User),
        root.path(),
        root.path(),
        &NoopRunner,
    ));
    let (_, content) = frontmatter(some(
        expert::EXPERTS
            .iter()
            .find(|(name, _)| *name == "architect")
            .map(|(_, c)| *c),
    ));
    let target = agents_dir(root.path()).join("architect.md");
    must(fs::write(
        &target,
        format!("---\nname: architect\ndescription: 旧描述\n---\n{content}{MARKER}\n"),
    ));

    must(run_ok(
        &install_args(Scope::User),
        root.path(),
        root.path(),
        &NoopRunner,
    ));

    let asset = some(
        expert::EXPERTS
            .iter()
            .find(|(name, _)| *name == "architect")
            .map(|(_, c)| *c),
    );
    let rendered = must(render_expert(Agent::ClaudeCode.definition(), asset));
    assert_eq!(
        must(fs::read_to_string(&target)),
        rendered,
        "带标记同名文件被覆盖为渲染产物"
    );
}

#[test]
fn uninstall_removes_only_marked_files() {
    let root = must(tempdir());
    must(run_ok(
        &install_args(Scope::User),
        root.path(),
        root.path(),
        &NoopRunner,
    ));
    let target = agents_dir(root.path()).join("architect.md");
    must(fs::write(&target, "外来的同名文件\n"));

    must(run_ok(
        &uninstall_args(Scope::User),
        root.path(),
        root.path(),
        &NoopRunner,
    ));

    assert_eq!(
        installed_names(root.path()),
        vec!["architect.md".to_string()],
        "只移除带标记的专家文件"
    );
    assert_eq!(
        must(fs::read_to_string(&target)),
        "外来的同名文件\n",
        "不带标记的同名文件不动"
    );
}

#[test]
fn uninstall_without_install_is_noop() {
    let root = must(tempdir());
    must(run_ok(
        &uninstall_args(Scope::User),
        root.path(),
        root.path(),
        &NoopRunner,
    ));
    assert!(!agents_dir(root.path()).exists(), "无安装时不建目录");
}
