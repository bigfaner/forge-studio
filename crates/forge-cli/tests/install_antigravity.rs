//! Antigravity 宿主技能与专家文件的落点判据：两个范围的 SKILL.md 与六份专家档案，
//! 项目级不碰 AGENTS.md，无归属标记的同名专家文件不覆盖。
#[path = "../src/install/mod.rs"]
mod install;

use std::fs;
use std::path::Path;
use tempfile::tempdir;

use forge_infra::ports::{RunError, RunOutput};

use install::{
    CommandRunner, GRILLING, InstallArgs,
    args::{Agent, Scope},
    expert,
    render::{Host, render_expert, render_method_text},
};

const EXPERT_NAMES: &[&str] = &[
    "architect",
    "design-reviewer",
    "formal-verifier",
    "ui-designer",
    "test-master",
    "security-auditor",
];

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

fn install_args(scope: Scope) -> InstallArgs {
    InstallArgs {
        agent: Agent::Antigravity,
        scope,
        uninstall: false,
    }
}

fn agy_rendered(text: &str) -> String {
    must(render_method_text(Host::Antigravity, text))
}

fn installed_expert_names(agents: &Path) -> Vec<String> {
    let mut names: Vec<String> = must(fs::read_dir(agents))
        .filter_map(|entry| must(entry).file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

fn expected_expert_names() -> Vec<String> {
    let mut names: Vec<String> = EXPERT_NAMES.iter().map(|n| format!("{n}.md")).collect();
    names.sort();
    names
}

fn agy_user(root: &Path) -> (&Path, std::path::PathBuf, std::path::PathBuf) {
    (
        root,
        root.join(".gemini")
            .join("config")
            .join("skills")
            .join("grilling")
            .join("SKILL.md"),
        root.join(".gemini").join("config").join("agents"),
    )
}

fn agy_project(root: &Path) -> (&Path, std::path::PathBuf, std::path::PathBuf) {
    (
        root,
        root.join(".agents")
            .join("skills")
            .join("grilling")
            .join("SKILL.md"),
        root.join(".agents").join("agents"),
    )
}

#[test]
fn user_install_writes_grilling_skill_under_home() {
    let root = must(tempdir());
    let (home, skill, _) = agy_user(root.path());
    must(install::run(
        &install_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    assert_eq!(
        must(fs::read_to_string(skill)),
        agy_rendered(GRILLING),
        "用户级技能应是 Antigravity 渲染产物"
    );
}

#[test]
fn project_install_writes_grilling_skill_under_project() {
    let home = must(tempdir());
    let project = must(tempdir());
    let (_, skill, _) = agy_project(project.path());
    must(install::run(
        &install_args(Scope::Project),
        home.path(),
        project.path(),
        &NoopRunner,
        Some("claude"),
    ));

    assert_eq!(
        must(fs::read_to_string(skill)),
        agy_rendered(GRILLING),
        "项目级技能应是 Antigravity 渲染产物"
    );
}

#[test]
fn user_install_writes_six_experts_under_home() {
    let root = must(tempdir());
    let (home, _, agents) = agy_user(root.path());
    must(install::run(
        &install_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    assert_eq!(installed_expert_names(&agents), expected_expert_names());
    for (name, content) in expert::EXPERTS {
        let rendered = must(render_expert(Host::Antigravity, content));
        assert_eq!(
            must(fs::read_to_string(agents.join(format!("{name}.md")))),
            rendered,
            "{name} 应是 Antigravity 渲染产物"
        );
    }
}

#[test]
fn project_install_writes_six_experts_under_project() {
    let home = must(tempdir());
    let project = must(tempdir());
    let (_, _, agents) = agy_project(project.path());
    must(install::run(
        &install_args(Scope::Project),
        home.path(),
        project.path(),
        &NoopRunner,
        Some("claude"),
    ));

    assert_eq!(installed_expert_names(&agents), expected_expert_names());
}

#[test]
fn project_install_does_not_touch_project_agents_md() {
    let home = must(tempdir());
    let project = must(tempdir());
    let agents_md = project.path().join("AGENTS.md");
    must(fs::write(&agents_md, "# 项目指令\n\n正文不动。\n"));
    let before = must(fs::read(&agents_md));

    must(install::run(
        &install_args(Scope::Project),
        home.path(),
        project.path(),
        &NoopRunner,
        Some("claude"),
    ));

    assert_eq!(
        must(fs::read(&agents_md)),
        before,
        "项目级安装不改项目的 AGENTS.md"
    );
}

#[test]
fn install_skips_existing_expert_file_without_marker() {
    let root = must(tempdir());
    let (home, _, agents) = agy_user(root.path());
    must(fs::create_dir_all(&agents));
    let target = agents.join("architect.md");
    must(fs::write(&target, "外来的同名文件\n"));
    let before = must(fs::read_to_string(&target));

    must(install::run(
        &install_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    assert_eq!(
        must(fs::read_to_string(&target)),
        before,
        "无标记同名专家文件不覆盖"
    );
    assert_eq!(
        installed_expert_names(&agents).len(),
        EXPERT_NAMES.len(),
        "其余专家照常写入"
    );
}
