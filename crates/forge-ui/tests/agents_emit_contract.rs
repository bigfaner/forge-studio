use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use forge_agents::install::{AssetEnv, InstallRequest, SkillRef, install_skill, run};
use forge_agents::{AGENTS, Agent, HintScope, SKILLS, Scope};
use forge_infra::ports::{CommandRunner, RunError, RunOutput};
use forge_ui::catalog;
use tempfile::TempDir;

struct SkippingRunner;

impl CommandRunner for SkippingRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Ok(RunOutput {
            stdout: String::new(),
            stderr: String::from("exit 1"),
            code: 1,
        })
    }
}

#[test]
fn single_skill_backup_emit_matches_catalog_prefix_contract() {
    let home = TempDir::new().expect("home tempdir");
    let project = TempDir::new().expect("project tempdir");
    let skill_name = SKILLS[0].0;
    let agent = Agent::ClaudeCode;

    let conflict_dir = agent
        .definition()
        .install
        .layout(Scope::User)
        .skill_dir
        .resolve(home.path())
        .join(skill_name);
    fs::create_dir_all(&conflict_dir).expect("mkdir conflict skill");
    fs::write(conflict_dir.join("SKILL.md"), "# 冲突旧版本").expect("write conflict skill");

    let env = AssetEnv {
        scope: Scope::User,
        home_root: home.path(),
        project_root: project.path(),
        now_utc: Utc::now(),
    };
    let mut lines = Vec::new();
    install_skill(
        agent,
        &env,
        &SkillRef::Builtin { name: skill_name },
        &mut |ok, line| lines.push((ok, line.to_owned())),
    )
    .expect("install_skill should succeed");

    assert_eq!(
        catalog::EMIT_BACKUP_PREFIX,
        forge_agents::EMIT_BACKUP_PREFIX
    );
    assert!(catalog::emit_has_prefix(
        &lines,
        forge_agents::EMIT_BACKUP_PREFIX
    ));
    assert!(!catalog::emit_has_prefix(
        &lines,
        forge_agents::EMIT_MCP_SKIP_PREFIX
    ));
}

#[test]
fn run_backup_and_mcp_skip_emits_match_catalog_parsing_contract() {
    let home = TempDir::new().expect("home tempdir");
    let project = TempDir::new().expect("project tempdir");
    let agent = Agent::ClaudeCode;
    let skill_name = SKILLS[0].0;

    let conflict_dir = agent
        .definition()
        .install
        .layout(Scope::User)
        .skill_dir
        .resolve(home.path())
        .join(skill_name);
    fs::create_dir_all(&conflict_dir).expect("mkdir conflict skill");
    fs::write(conflict_dir.join("SKILL.md"), "# 冲突旧版本").expect("write conflict skill");

    let exe = PathBuf::from("forge-test");
    let request = InstallRequest {
        scope: Scope::User,
        uninstall: false,
        forge_home: home.path(),
        home_root: home.path(),
        project_root: project.path(),
        exe: &exe,
        runner: &SkippingRunner,
        claude_command: Some("claude"),
        now_utc: Utc::now(),
        eager_tool_names: &[],
        duplicate_override: None,
        custom_skills: &[],
        custom_experts: &[],
    };
    let mut lines = Vec::new();
    run(agent, &request, &mut |ok, line| {
        lines.push((ok, line.to_owned()));
    })
    .expect("run should succeed");

    assert_eq!(
        catalog::EMIT_MCP_SKIP_PREFIX,
        forge_agents::EMIT_MCP_SKIP_PREFIX
    );
    assert!(catalog::emit_has_prefix(
        &lines,
        catalog::EMIT_BACKUP_PREFIX
    ));
    assert!(catalog::emit_has_prefix(
        &lines,
        catalog::EMIT_MCP_SKIP_PREFIX
    ));
}

#[test]
fn run_host_hints_emit_matches_catalog_scope_filter() {
    let hint_agent = AGENTS
        .iter()
        .copied()
        .find(|agent| {
            agent
                .definition()
                .install
                .hints
                .iter()
                .any(|(scope, _)| *scope == HintScope::ProjectOnly)
        })
        .expect("at least one agent defines ProjectOnly hint");

    let home = TempDir::new().expect("home tempdir");
    let project = TempDir::new().expect("project tempdir");
    let exe = PathBuf::from("forge-test");

    let (_, project_only_hint) = hint_agent
        .definition()
        .install
        .hints
        .iter()
        .find(|(scope, _)| *scope == HintScope::ProjectOnly)
        .expect("ProjectOnly hint exists");
    let has_always_hint = hint_agent
        .definition()
        .install
        .hints
        .iter()
        .any(|(scope, _)| *scope == HintScope::Always);

    let mut user_lines = Vec::new();
    let user_req = InstallRequest {
        scope: Scope::User,
        uninstall: false,
        forge_home: home.path(),
        home_root: home.path(),
        project_root: project.path(),
        exe: &exe,
        runner: &SkippingRunner,
        claude_command: Some("claude"),
        now_utc: Utc::now(),
        eager_tool_names: &[],
        duplicate_override: None,
        custom_skills: &[],
        custom_experts: &[],
    };
    run(hint_agent, &user_req, &mut |ok, line| {
        user_lines.push((ok, line.to_owned()));
    })
    .expect("user run should succeed");
    assert!(!user_lines.iter().any(|(_, line)| line == project_only_hint));
    assert_eq!(
        catalog::emit_host_hint(
            &user_lines,
            hint_agent.definition().install.hints,
            Scope::User
        ),
        has_always_hint
    );

    let mut project_lines = Vec::new();
    let project_req = InstallRequest {
        scope: Scope::Project,
        ..user_req
    };
    run(hint_agent, &project_req, &mut |ok, line| {
        project_lines.push((ok, line.to_owned()));
    })
    .expect("project run should succeed");
    assert!(
        project_lines
            .iter()
            .any(|(_, line)| line == project_only_hint)
    );
    assert!(catalog::emit_host_hint(
        &project_lines,
        hint_agent.definition().install.hints,
        Scope::Project
    ));
}
