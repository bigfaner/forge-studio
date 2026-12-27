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

use serde_json::Value;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::tempdir;

use forge_infra::ports::{RunError, RunOutput};

use forge_agents::{Agent, EXPERTS, SKILLS, render_expert, render_method_text};

use install::{
    CommandRunner, InstallArgs,
    args::{AgentArg, Scope},
};

const BEGIN_BLOCK: &str = "<!-- forge-studio:tenets v0 -->";
const END_BLOCK: &str = "<!-- /forge-studio:tenets -->";

struct RejectAnyCallRunner {
    calls: AtomicUsize,
}

impl RejectAnyCallRunner {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl CommandRunner for RejectAnyCallRunner {
    fn run(&self, program: &str, args: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        unreachable!("Codex 安装卸载不应调用外部命令，实际收到：{program} {args:?}");
    }
}

fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(e) => unreachable!("前置步骤失败：{e:?}"),
    }
}

fn codex_args(scope: Scope, uninstall: bool) -> InstallArgs {
    InstallArgs {
        agent: AgentArg::Codex,
        scope,
        uninstall,
    }
}

fn run_with_log(
    args: &InstallArgs,
    home: &Path,
    project: &Path,
) -> Result<Vec<(bool, String)>, install::InstallError> {
    let runner = RejectAnyCallRunner::new();
    let mut lines = Vec::new();
    let res =
        install::run_with_reporter(args, home, project, &runner, None, &mut |stdout, line| {
            lines.push((stdout, line.to_string()));
        });
    assert_eq!(runner.call_count(), 0);
    res.map(|()| lines)
}

fn assert_user_hooks_written(home_hooks: &Path) {
    let home_hooks_json: Value = must(serde_json::from_slice(&must(fs::read(home_hooks))));
    assert_eq!(home_hooks_json.get("user_hook"), Some(&Value::Bool(true)));
    let Some(hooks_obj) = home_hooks_json.get("hooks").and_then(Value::as_object) else {
        unreachable!("user install must write hooks object into ~/.codex/hooks.json");
    };
    for event in ["PreToolUse", "SubagentStart", "SubagentStop", "Stop"] {
        assert!(
            hooks_obj.contains_key(event),
            "missing Codex hook event {event}"
        );
    }
}

#[test]
fn user_install_writes_config_tenets_skills_experts_and_respects_sentinels() {
    let home = must(tempdir());
    let project = must(tempdir());

    let home_hooks = home.path().join(".codex").join("hooks.json");
    let project_hooks = project.path().join(".codex").join("hooks.json");
    let project_agents_md = project.path().join("AGENTS.md");
    must(fs::create_dir_all(
        home_hooks.parent().unwrap_or(home.path()),
    ));
    must(fs::create_dir_all(
        project_hooks.parent().unwrap_or(project.path()),
    ));
    must(fs::write(&home_hooks, b"{\"user_hook\":true}\n"));
    must(fs::write(&project_hooks, b"{\"project_hook\":true}\n"));
    must(fs::write(&project_agents_md, b"# Project Agents\n"));

    let lines = must(run_with_log(
        &codex_args(Scope::User, false),
        home.path(),
        project.path(),
    ));

    let config_path = home.path().join(".codex").join("config.toml");
    let config = must(fs::read_to_string(&config_path));
    assert!(config.contains("[mcp_servers.forge]"));
    assert!(config.contains("default_tools_approval_mode = \"approve\""));
    assert!(config.contains("args = [\"mcp\"]"));

    let agents_md = must(fs::read_to_string(
        home.path().join(".codex").join("AGENTS.md"),
    ));
    assert!(agents_md.contains(BEGIN_BLOCK));
    assert!(agents_md.contains(END_BLOCK));
    assert!(!agents_md.contains("{{"));

    for (name, content) in SKILLS {
        let skill_dir = home.path().join(".codex").join("skills").join(name);
        let skill_md = must(fs::read_to_string(skill_dir.join("SKILL.md")));
        assert_eq!(
            skill_md,
            must(render_method_text(Agent::Codex.definition(), content))
        );
        let yaml_path = skill_dir.join("agents").join("openai.yaml");
        if *name == "grilling" {
            let yaml = must(fs::read_to_string(&yaml_path));
            assert!(yaml.contains("allow_implicit_invocation: false"));
        } else {
            assert!(!yaml_path.exists());
        }
    }

    for (name, content) in EXPERTS {
        let toml_path = home
            .path()
            .join(".codex")
            .join("agents")
            .join(format!("{name}.toml"));
        assert_eq!(
            must(fs::read_to_string(&toml_path)),
            must(render_expert(Agent::Codex.definition(), content))
        );
    }

    assert_user_hooks_written(&home_hooks);
    assert_eq!(must(fs::read(&project_hooks)), b"{\"project_hook\":true}\n");
    assert_eq!(must(fs::read(&project_agents_md)), b"# Project Agents\n");
    assert!(!home.path().join(".agents").join("skills").exists());

    let stdout_text: Vec<&str> = lines
        .iter()
        .filter(|(out, _)| *out)
        .map(|(_, s)| s.as_str())
        .collect();
    assert!(
        stdout_text
            .iter()
            .any(|s| s.contains("用户级与项目级") && s.contains("forge") && s.contains("冲突"))
    );
    assert!(!stdout_text.iter().any(|s| s.contains("受信任项目")));
}

#[test]
fn project_install_writes_project_paths_skips_agents_md_and_emits_project_hints() {
    let home = must(tempdir());
    let project = must(tempdir());
    let project_agents_md = project.path().join("AGENTS.md");
    must(fs::write(&project_agents_md, b"# Keep Me\n"));

    let lines = must(run_with_log(
        &codex_args(Scope::Project, false),
        home.path(),
        project.path(),
    ));

    let config = must(fs::read_to_string(
        project.path().join(".codex").join("config.toml"),
    ));
    assert!(config.contains("[mcp_servers.forge]"));
    assert_eq!(must(fs::read(&project_agents_md)), b"# Keep Me\n");

    for (name, content) in SKILLS {
        let skill_dir = project.path().join(".agents").join("skills").join(name);
        let skill_md = must(fs::read_to_string(skill_dir.join("SKILL.md")));
        assert_eq!(
            skill_md,
            must(render_method_text(Agent::Codex.definition(), content))
        );
        let yaml_path = skill_dir.join("agents").join("openai.yaml");
        if *name == "grilling" {
            let yaml = must(fs::read_to_string(&yaml_path));
            assert!(yaml.contains("allow_implicit_invocation: false"));
        } else {
            assert!(!yaml_path.exists());
        }
    }

    for (name, content) in EXPERTS {
        let toml_path = project
            .path()
            .join(".codex")
            .join("agents")
            .join(format!("{name}.toml"));
        assert_eq!(
            must(fs::read_to_string(&toml_path)),
            must(render_expert(Agent::Codex.definition(), content))
        );
    }

    let stdout_text: Vec<&str> = lines
        .iter()
        .filter(|(out, _)| *out)
        .map(|(_, s)| s.as_str())
        .collect();
    assert!(
        stdout_text
            .iter()
            .any(|s| s.contains("用户级与项目级") && s.contains("forge") && s.contains("冲突"))
    );
    assert!(
        stdout_text
            .iter()
            .any(|s| s.contains(".codex/config.toml") && s.contains("受信任项目"))
    );
    assert!(
        stdout_text
            .iter()
            .any(|s| s.contains(".agents/skills/") && s.contains("Antigravity"))
    );
}

#[test]
fn agents_md_managed_block_preserves_surroundings_replaces_on_repeat_and_rejects_unpaired() {
    let home = must(tempdir());
    let project = must(tempdir());
    let agents_md_path = home.path().join(".codex").join("AGENTS.md");
    must(fs::create_dir_all(
        agents_md_path.parent().unwrap_or(home.path()),
    ));
    let prefix = "# User Header\n\nKeep top.\n";
    let suffix = "\n# User Footer\nKeep bottom.\n";
    must(fs::write(&agents_md_path, format!("{prefix}{suffix}")));

    must(run_with_log(
        &codex_args(Scope::User, false),
        home.path(),
        project.path(),
    ));
    let after_first = must(fs::read_to_string(&agents_md_path));
    assert!(after_first.starts_with(prefix));
    assert!(after_first.contains(suffix));
    assert!(after_first.contains(BEGIN_BLOCK));

    let stale_block = format!("{prefix}{BEGIN_BLOCK}\nOLD TENETS\n{END_BLOCK}\n{suffix}");
    must(fs::write(&agents_md_path, stale_block));

    must(run_with_log(
        &codex_args(Scope::User, false),
        home.path(),
        project.path(),
    ));
    let after_repeat = must(fs::read_to_string(&agents_md_path));
    assert!(!after_repeat.contains("OLD TENETS"));
    assert_eq!(after_repeat.matches(BEGIN_BLOCK).count(), 1);
    assert!(after_repeat.starts_with(prefix));
    assert!(after_repeat.ends_with(suffix));

    must(run_with_log(
        &codex_args(Scope::User, true),
        home.path(),
        project.path(),
    ));
    let after_uninstall = must(fs::read_to_string(&agents_md_path));
    assert!(!after_uninstall.contains(BEGIN_BLOCK));
    assert_eq!(after_uninstall, format!("{prefix}{suffix}"));

    let broken = format!("{prefix}\n{BEGIN_BLOCK}\nBROKEN\n");
    must(fs::write(&agents_md_path, &broken));
    let err = run_with_log(&codex_args(Scope::User, false), home.path(), project.path());
    assert!(matches!(err, Err(install::InstallError::Block(_))));
    assert_eq!(must(fs::read_to_string(&agents_md_path)), broken);
}

#[test]
fn invalid_config_toml_aborts_before_writing_any_asset() {
    let home = must(tempdir());
    let project = must(tempdir());
    let config_path = home.path().join(".codex").join("config.toml");
    must(fs::create_dir_all(
        config_path.parent().unwrap_or(home.path()),
    ));
    let raw = "[mcp_servers\nbroken = ";
    must(fs::write(&config_path, raw));

    let res = run_with_log(&codex_args(Scope::User, false), home.path(), project.path());
    assert!(matches!(res, Err(install::InstallError::Io(_))));
    assert_eq!(must(fs::read_to_string(&config_path)), raw);
    assert!(!home.path().join(".codex").join("AGENTS.md").exists());
    assert!(!home.path().join(".codex").join("skills").exists());
    assert!(!home.path().join(".codex").join("agents").exists());
}

#[test]
fn expert_conflict_without_marker_is_skipped_on_install_and_kept_on_uninstall() {
    let home = must(tempdir());
    let project = must(tempdir());
    let agents_dir = home.path().join(".codex").join("agents");
    must(fs::create_dir_all(&agents_dir));
    let custom_toml = agents_dir.join("architect.toml");
    let custom_content =
        "name = \"architect\"\ndescription = \"user custom\"\n<!-- forge-studio:expert -->\n";
    must(fs::write(&custom_toml, custom_content));

    must(run_with_log(
        &codex_args(Scope::User, false),
        home.path(),
        project.path(),
    ));
    assert_eq!(must(fs::read_to_string(&custom_toml)), custom_content);
    assert!(agents_dir.join("task-reviewer.toml").exists());

    must(run_with_log(
        &codex_args(Scope::User, true),
        home.path(),
        project.path(),
    ));
    assert_eq!(must(fs::read_to_string(&custom_toml)), custom_content);
    assert!(!agents_dir.join("task-reviewer.toml").exists());
}

#[test]
fn uninstall_prunes_empty_skill_dirs_and_preserves_user_files() {
    let home = must(tempdir());
    let project = must(tempdir());

    must(run_with_log(
        &codex_args(Scope::User, false),
        home.path(),
        project.path(),
    ));

    let grilling_dir = home.path().join(".codex").join("skills").join("grilling");
    let user_note = grilling_dir.join("notes.txt");
    let user_yaml = grilling_dir.join("agents").join("custom.yaml");
    must(fs::write(&user_note, "keep note"));
    must(fs::write(&user_yaml, "keep yaml"));

    must(run_with_log(
        &codex_args(Scope::User, true),
        home.path(),
        project.path(),
    ));

    assert!(!grilling_dir.join("SKILL.md").exists());
    assert!(!grilling_dir.join("agents").join("openai.yaml").exists());
    assert_eq!(must(fs::read_to_string(&user_note)), "keep note");
    assert_eq!(must(fs::read_to_string(&user_yaml)), "keep yaml");
    assert!(
        !home
            .path()
            .join(".codex")
            .join("skills")
            .join("to-spec")
            .exists()
    );
}

#[test]
fn uninstall_when_all_skills_clean_removes_skills_root_and_config_entry() {
    let home = must(tempdir());
    let project = must(tempdir());

    must(run_with_log(
        &codex_args(Scope::Project, false),
        home.path(),
        project.path(),
    ));
    must(run_with_log(
        &codex_args(Scope::Project, true),
        home.path(),
        project.path(),
    ));

    assert!(!project.path().join(".agents").join("skills").exists());
    assert!(!project.path().join(".codex").join("agents").exists());
    let config = must(fs::read_to_string(
        project.path().join(".codex").join("config.toml"),
    ));
    assert!(!config.contains("mcp_servers"));
}
