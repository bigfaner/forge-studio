//! Antigravity 宿主技能与专家文件的落点判据：两个范围的 SKILL.md 与六份专家档案，
//! 项目级不碰 AGENTS.md，无归属标记的同名专家文件不覆盖。
mod install {
    use std::path::Path;

    pub(crate) use forge_agents::install::{InstallError, InstallRequest};

    pub(crate) use forge_infra::ports::CommandRunner;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum AgentArg {
        #[expect(
            dead_code,
            reason = "测试装配 shim 保留完整枚举形状，本文件用例不构造该变体"
        )]
        Claude,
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

    #[cfg(test)]
    pub(crate) fn run_with_reporter(
        args: &InstallArgs,
        home_root: &Path,
        project_root: &Path,
        runner: &dyn CommandRunner,
        claude_command: Option<&str>,
        emit: &mut dyn FnMut(bool, &str),
    ) -> Result<(), InstallError> {
        dispatch(
            args,
            home_root,
            project_root,
            runner,
            claude_command,
            chrono::Utc::now(),
            emit,
        )
    }
}

use std::fs;
use std::path::Path;
use tempfile::tempdir;

use forge_infra::ports::{RunError, RunOutput};

use forge_agents::{Agent, EXPERTS, SKILLS, render_expert, render_method_text};

use install::{
    CommandRunner, InstallArgs,
    args::{AgentArg, Scope},
};

const GRILLING: &str = SKILLS[0].1;

const EXPERT_NAMES: &[&str] = &[
    "architect",
    "design-reviewer",
    "code-reviewer",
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
    "bug-hunter",
];

const BEGIN_BLOCK: &str = "<!-- forge-studio:tenets v0 -->";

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
        agent: AgentArg::Antigravity,
        scope,
        uninstall: false,
    }
}

fn agy_rendered(text: &str) -> String {
    must(render_method_text(Agent::Antigravity.definition(), text))
}

fn installed_expert_names(agents: &Path) -> Vec<String> {
    let mut names: Vec<String> = must(fs::read_dir(agents))
        .filter_map(|entry| must(entry).file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

fn expected_expert_names() -> Vec<String> {
    let mut names: Vec<String> = EXPERT_NAMES.iter().map(ToString::to_string).collect();
    names.sort();
    names
}

fn expert_file(agents: &Path, name: &str) -> std::path::PathBuf {
    agents.join(name).join("agent.md")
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
fn user_install_writes_seven_experts_under_home() {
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
    for (name, content) in EXPERTS {
        let rendered = must(render_expert(Agent::Antigravity.definition(), content));
        assert_eq!(
            must(fs::read_to_string(expert_file(&agents, name))),
            rendered,
            "{name} 应是 Antigravity 渲染产物"
        );
    }
}

#[test]
fn project_install_writes_seven_experts_under_project() {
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

fn collect_output(args: &InstallArgs) -> (Vec<String>, Vec<String>) {
    let home = must(tempdir());
    let project = must(tempdir());
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let outcome = install::run_with_reporter(
        args,
        home.path(),
        project.path(),
        &NoopRunner,
        Some("claude"),
        &mut |to_stdout, line| {
            if to_stdout {
                stdout.push(line.to_owned());
            } else {
                stderr.push(line.to_owned());
            }
        },
    );
    must(outcome);
    (stdout, stderr)
}

#[test]
fn install_prints_app_permission_hint_on_stdout() {
    let (stdout, _) = collect_output(&install_args(Scope::User));
    assert!(
        stdout
            .iter()
            .any(|line| line.contains("App") && line.contains("放行") && line.contains("forge")),
        "stdout 应提示在 App 里放行 forge 的 MCP 工具：{stdout:?}"
    );
}

#[test]
fn install_prints_same_name_service_conflict_hint_on_stdout() {
    let (stdout, _) = collect_output(&install_args(Scope::Project));
    assert!(
        stdout
            .iter()
            .any(|line| line.contains("全局") && line.contains("项目级") && line.contains("forge")),
        "stdout 应提示全局与项目级同名服务冲突：{stdout:?}"
    );
}

#[test]
fn install_hints_are_absent_from_stderr_and_uninstall() {
    let (_, stderr) = collect_output(&install_args(Scope::User));
    assert!(
        stderr.iter().all(|line| !line.contains("提示")),
        "提示不应写进 stderr：{stderr:?}"
    );

    let home = must(tempdir());
    let uninstall = InstallArgs {
        agent: AgentArg::Antigravity,
        scope: Scope::User,
        uninstall: true,
    };
    must(install::run_with_reporter(
        &uninstall,
        home.path(),
        home.path(),
        &NoopRunner,
        Some("claude"),
        &mut |_, _| {},
    ));
}

fn agy_uninstall_args(scope: Scope) -> InstallArgs {
    InstallArgs {
        agent: AgentArg::Antigravity,
        scope,
        uninstall: true,
    }
}

fn user_mcp_config(home: &Path) -> std::path::PathBuf {
    home.join(".gemini").join("config").join("mcp_config.json")
}

fn project_mcp_config(project: &Path) -> std::path::PathBuf {
    project.join(".agents").join("mcp_config.json")
}

const SEEDED_MCP_CONFIG: &str = r#"{
  "mcpServers": {
    "forge": { "command": "stale-forge", "args": ["mcp"] },
    "other": { "command": "node", "args": ["server.js"] }
  },
  "extraTopLevel": true
}
"#;

#[test]
fn uninstall_removes_forge_key_and_keeps_other_entries_user_scope() {
    let root = must(tempdir());
    let home = root.path();
    let file = user_mcp_config(home);
    must(fs::create_dir_all(file.parent().expect("父目录")));
    must(fs::write(&file, SEEDED_MCP_CONFIG));

    must(install::run(
        &agy_uninstall_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    let root: serde_json::Value =
        serde_json::from_str(&must(fs::read_to_string(&file))).expect("应为合法 JSON");
    let servers = root["mcpServers"].as_object().expect("mcpServers");
    assert!(!servers.contains_key("forge"), "forge 键应被移除");
    assert_eq!(servers.len(), 1, "其余条目不动");
    assert_eq!(
        servers["other"],
        serde_json::json!({ "command": "node", "args": ["server.js"] })
    );
    assert_eq!(root["extraTopLevel"], serde_json::json!(true), "顶层键不动");
}

#[test]
fn uninstall_removes_forge_key_and_keeps_other_entries_project_scope() {
    let home = must(tempdir());
    let project = must(tempdir());
    let file = project_mcp_config(project.path());
    must(fs::create_dir_all(file.parent().expect("父目录")));
    must(fs::write(&file, SEEDED_MCP_CONFIG));

    must(install::run(
        &agy_uninstall_args(Scope::Project),
        home.path(),
        project.path(),
        &NoopRunner,
        Some("claude"),
    ));

    let root: serde_json::Value =
        serde_json::from_str(&must(fs::read_to_string(&file))).expect("应为合法 JSON");
    let servers = root["mcpServers"].as_object().expect("mcpServers");
    assert!(!servers.contains_key("forge"), "forge 键应被移除");
    assert_eq!(servers["other"]["command"], "node", "其余条目不动");
}

fn user_settings_json(home: &Path) -> std::path::PathBuf {
    home.join(".gemini")
        .join("antigravity-cli")
        .join("settings.json")
}

#[test]
fn uninstall_removes_forge_allow_rule_and_keeps_other_entries() {
    let root = must(tempdir());
    let home = root.path();
    let file = user_settings_json(home);
    must(fs::create_dir_all(file.parent().expect("父目录")));
    must(fs::write(
        &file,
        r#"{"permissions":{"allow":["shell(npm /*)","mcp(forge/*)"],"deny":["shell(rm /*)"]},"theme":"dark"}"#,
    ));

    must(install::run(
        &agy_uninstall_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    let parsed: serde_json::Value =
        serde_json::from_str(&must(fs::read_to_string(&file))).expect("应为合法 JSON");
    assert_eq!(
        parsed["permissions"]["allow"],
        serde_json::json!(["shell(npm /*)"]),
        "只移除 mcp(forge/*) 这一条"
    );
    assert_eq!(
        parsed["permissions"]["deny"],
        serde_json::json!(["shell(rm /*)"]),
        "其余键不动"
    );
    assert_eq!(parsed["theme"], serde_json::json!("dark"));
}

#[test]
fn uninstall_keeps_empty_permissions_allow_array() {
    let root = must(tempdir());
    let home = root.path();
    let file = user_settings_json(home);
    must(fs::create_dir_all(file.parent().expect("父目录")));
    must(fs::write(
        &file,
        r#"{"permissions":{"allow":["mcp(forge/*)"]}}"#,
    ));

    must(install::run(
        &agy_uninstall_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    let parsed: serde_json::Value =
        serde_json::from_str(&must(fs::read_to_string(&file))).expect("应为合法 JSON");
    assert_eq!(
        parsed["permissions"]["allow"],
        serde_json::json!([]),
        "移除后保留空的 allow 数组"
    );
}

#[test]
fn user_install_adds_allow_rule_uninstall_keeps_empty_array() {
    let root = must(tempdir());
    let home = root.path();
    let file = user_settings_json(home);

    must(install::run(
        &install_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));
    let parsed: serde_json::Value =
        serde_json::from_str(&must(fs::read_to_string(&file))).expect("应为合法 JSON");
    assert!(
        parsed["permissions"]["allow"]
            .as_array()
            .expect("allow 应为数组")
            .iter()
            .any(|v| v == "mcp(forge/*)"),
        "安装应写入 mcp(forge/*) 放行规则"
    );

    must(install::run(
        &agy_uninstall_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));
    let parsed: serde_json::Value =
        serde_json::from_str(&must(fs::read_to_string(&file))).expect("应为合法 JSON");
    assert_eq!(parsed["permissions"]["allow"], serde_json::json!([]));
}

#[test]
fn uninstall_removes_managed_block_and_keeps_surrounding_content() {
    let root = must(tempdir());
    let home = root.path();
    let agents_md = home.join(".gemini").join("config").join("AGENTS.md");
    must(fs::create_dir_all(agents_md.parent().expect("父目录")));
    must(fs::write(
        &agents_md,
        "# 我的指令\n\n<!-- forge-studio:tenets v0 -->\n陈旧信条\n<!-- /forge-studio:tenets -->\n\n结尾一段。\n",
    ));

    must(install::run(
        &agy_uninstall_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    let after = must(fs::read_to_string(&agents_md));
    assert_eq!(
        after, "# 我的指令\n\n\n结尾一段。\n",
        "标记之外的内容逐字节不变，托管块整体移除"
    );
    assert!(!after.contains("forge-studio:tenets"), "托管块标记不应残留");
}

#[test]
fn uninstall_with_missing_files_does_not_error() {
    let root = must(tempdir());
    let home = root.path();
    let project = must(tempdir());

    must(install::run(
        &agy_uninstall_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));
    must(install::run(
        &agy_uninstall_args(Scope::Project),
        home,
        project.path(),
        &NoopRunner,
        Some("claude"),
    ));

    assert!(
        !user_mcp_config(home).exists(),
        "文件缺席时不应落出 mcp_config.json"
    );
    assert!(
        !home
            .join(".gemini")
            .join("config")
            .join("AGENTS.md")
            .exists(),
        "文件缺席时不应落出 AGENTS.md"
    );
}

#[test]
fn uninstall_removes_skill_dir_user() {
    let root = must(tempdir());
    let (home, skill, _) = agy_user(root.path());
    must(install::run(
        &install_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));
    must(install::run(
        &agy_uninstall_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));
    assert!(
        !skill.parent().expect("技能目录").exists(),
        "卸载应移除技能目录"
    );
}

#[test]
fn uninstall_removes_skill_dir_project() {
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
    must(install::run(
        &agy_uninstall_args(Scope::Project),
        home.path(),
        project.path(),
        &NoopRunner,
        Some("claude"),
    ));
    assert!(
        !skill.parent().expect("技能目录").exists(),
        "项目级卸载应移除技能目录"
    );
}

#[test]
fn uninstall_removes_expert_files_with_marker() {
    let root = must(tempdir());
    let (home, _, agents) = agy_user(root.path());
    must(install::run(
        &install_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    must(install::run(
        &agy_uninstall_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    assert!(
        !agents.exists(),
        "带本应用标记的专家文件应全部移除，清空的 agents 目录一并移除"
    );
}

#[test]
fn uninstall_keeps_same_name_expert_file_without_marker() {
    let root = must(tempdir());
    let (home, _, agents) = agy_user(root.path());
    let foreign = expert_file(&agents, "architect");
    must(fs::create_dir_all(foreign.parent().expect("父目录")));
    must(fs::write(&foreign, "外来的同名文件\n"));
    let before = must(fs::read_to_string(&foreign));
    must(install::run(
        &install_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    must(install::run(
        &agy_uninstall_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    assert_eq!(
        must(fs::read_to_string(&foreign)),
        before,
        "无标记的同名专家文件不动"
    );
    assert_eq!(
        installed_expert_names(&agents),
        vec!["architect".to_string()],
        "带标记的专家文件全部移除，只留无标记文件"
    );
}

#[test]
fn install_skips_existing_expert_file_without_marker() {
    let root = must(tempdir());
    let (home, _, agents) = agy_user(root.path());
    let target = expert_file(&agents, "architect");
    must(fs::create_dir_all(target.parent().expect("父目录")));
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

#[test]
fn uninstall_restores_absent_config_paths_after_install() {
    let root = must(tempdir());
    let (home, _, _) = agy_user(root.path());
    let config = home.join(".gemini").join("config");
    let agents_md = config.join("AGENTS.md");
    let skills = config.join("skills");
    let agents = config.join("agents");

    must(install::run(
        &install_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));
    assert!(agents_md.exists(), "安装应写出 AGENTS.md");
    must(install::run(
        &agy_uninstall_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    assert!(!agents_md.exists(), "卸载后本应用创建的 AGENTS.md 不应残留");
    assert!(!skills.exists(), "卸载后清空的 skills 目录不应残留");
    assert!(!agents.exists(), "卸载后清空的 agents 目录不应残留");
}

#[test]
fn uninstall_keeps_preexisting_agents_md_with_user_content() {
    let root = must(tempdir());
    let home = root.path();
    let agents_md = home.join(".gemini").join("config").join("AGENTS.md");
    must(fs::create_dir_all(agents_md.parent().expect("父目录")));
    must(fs::write(&agents_md, "# 用户内容\n\n用户自己写的正文。\n"));

    must(install::run(
        &install_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));
    assert!(
        must(fs::read_to_string(&agents_md)).contains(BEGIN_BLOCK),
        "安装应在既有文件上追加托管块"
    );

    must(install::run(
        &agy_uninstall_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));
    assert_eq!(
        must(fs::read_to_string(&agents_md)),
        "# 用户内容\n\n用户自己写的正文。\n",
        "卸载只摘托管块，用户内容逐字节保留"
    );
}

#[test]
fn uninstall_keeps_nonempty_skill_dir_with_foreign_files() {
    let root = must(tempdir());
    let (home, skill, _) = agy_user(root.path());
    let foreign = skill.parent().expect("技能目录").join("用户自己的笔记.txt");
    must(fs::create_dir_all(
        foreign.parent().expect("skills/grilling"),
    ));
    must(fs::write(&foreign, "用户内容\n"));

    must(install::run(
        &install_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    must(install::run(
        &agy_uninstall_args(Scope::User),
        home,
        home,
        &NoopRunner,
        Some("claude"),
    ));

    assert!(!skill.exists(), "本应用的 SKILL.md 应移除");
    assert_eq!(
        must(fs::read_to_string(&foreign)),
        "用户内容\n",
        "非空技能目录里的用户文件不动"
    );
    assert!(
        skill.parent().expect("技能目录").exists(),
        "非空技能目录不删除"
    );
}
