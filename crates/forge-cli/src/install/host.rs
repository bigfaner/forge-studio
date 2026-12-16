//! 宿主落点表：每个（宿主 × 范围）的目标路径与行为差异，落点全部由此给出；
//! 其余模块不出现 `.claude` / `.gemini` / `.codex` 字面路径。
use std::path::{Path, PathBuf};

use super::args::Scope;
use forge_agents::Agent;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum McpChannel {
    Registry,
    JsonFile,
    TomlFile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DuplicatePolicy {
    Skip,
    Overwrite,
}

#[derive(Debug)]
pub(crate) struct Layout {
    pub mcp_channel: McpChannel,
    pub mcp_file: Option<PathBuf>,
    pub agents_md: Option<PathBuf>,
    pub skill_dir: PathBuf,
    pub agents_dir: PathBuf,
    pub settings_file: Option<PathBuf>,
    pub hooks_file: PathBuf,
}

pub(crate) fn layout(agent: Agent, scope: Scope, home_root: &Path, project_root: &Path) -> Layout {
    match (agent, scope) {
        (Agent::ClaudeCode, Scope::User) => Layout {
            mcp_channel: McpChannel::Registry,
            mcp_file: None,
            agents_md: Some(home_root.join(".claude").join("CLAUDE.md")),
            skill_dir: home_root.join(".claude").join("skills"),
            agents_dir: home_root.join(".claude").join("agents"),
            settings_file: None,
            hooks_file: home_root.join(".claude").join("settings.json"),
        },
        (Agent::ClaudeCode, Scope::Project) => Layout {
            mcp_channel: McpChannel::JsonFile,
            mcp_file: Some(project_root.join(".mcp.json")),
            agents_md: None,
            skill_dir: project_root.join(".claude").join("skills"),
            agents_dir: project_root.join(".claude").join("agents"),
            settings_file: None,
            hooks_file: project_root.join(".claude").join("settings.json"),
        },
        (Agent::Antigravity, Scope::User) => Layout {
            mcp_channel: McpChannel::JsonFile,
            mcp_file: Some(
                home_root
                    .join(".gemini")
                    .join("config")
                    .join("mcp_config.json"),
            ),
            agents_md: Some(home_root.join(".gemini").join("config").join("AGENTS.md")),
            skill_dir: home_root.join(".gemini").join("config").join("skills"),
            agents_dir: home_root.join(".gemini").join("config").join("agents"),
            settings_file: Some(
                home_root
                    .join(".gemini")
                    .join("antigravity-cli")
                    .join("settings.json"),
            ),
            hooks_file: home_root.join(".gemini").join("config").join("hooks.json"),
        },
        (Agent::Antigravity, Scope::Project) => Layout {
            mcp_channel: McpChannel::JsonFile,
            mcp_file: Some(project_root.join(".agents").join("mcp_config.json")),
            agents_md: None,
            skill_dir: project_root.join(".agents").join("skills"),
            agents_dir: project_root.join(".agents").join("agents"),
            settings_file: None,
            hooks_file: project_root.join(".agents").join("hooks.json"),
        },
        (Agent::Codex, Scope::User) => Layout {
            mcp_channel: McpChannel::TomlFile,
            mcp_file: Some(home_root.join(".codex").join("config.toml")),
            agents_md: Some(home_root.join(".codex").join("AGENTS.md")),
            skill_dir: home_root.join(".codex").join("skills"),
            agents_dir: home_root.join(".codex").join("agents"),
            settings_file: None,
            hooks_file: home_root.join(".codex").join("hooks.json"),
        },
        (Agent::Codex, Scope::Project) => Layout {
            mcp_channel: McpChannel::TomlFile,
            mcp_file: Some(project_root.join(".codex").join("config.toml")),
            agents_md: None,
            skill_dir: project_root.join(".agents").join("skills"),
            agents_dir: project_root.join(".codex").join("agents"),
            settings_file: None,
            hooks_file: project_root.join(".codex").join("hooks.json"),
        },
    }
}

pub(crate) fn duplicate_policy(agent: Agent) -> DuplicatePolicy {
    match agent {
        Agent::ClaudeCode => DuplicatePolicy::Skip,
        Agent::Antigravity | Agent::Codex => DuplicatePolicy::Overwrite,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> PathBuf {
        PathBuf::from("HOME")
    }

    fn project() -> PathBuf {
        PathBuf::from("PROJECT")
    }

    #[test]
    fn claude_user_keeps_existing_paths() {
        let l = layout(Agent::ClaudeCode, Scope::User, &home(), &project());
        assert_eq!(l.mcp_channel, McpChannel::Registry);
        assert_eq!(l.mcp_file, None);
        assert_eq!(
            l.agents_md.as_deref(),
            Some(Path::new("HOME/.claude/CLAUDE.md"))
        );
        assert_eq!(l.skill_dir, Path::new("HOME/.claude/skills"));
        assert_eq!(l.agents_dir, Path::new("HOME/.claude/agents"));
        assert_eq!(l.settings_file, None);
        assert_eq!(l.hooks_file, Path::new("HOME/.claude/settings.json"));
        assert_eq!(duplicate_policy(Agent::ClaudeCode), DuplicatePolicy::Skip);
    }

    #[test]
    fn claude_project_keeps_existing_paths() {
        let l = layout(Agent::ClaudeCode, Scope::Project, &home(), &project());
        assert_eq!(l.mcp_channel, McpChannel::JsonFile);
        assert_eq!(l.mcp_file.as_deref(), Some(Path::new("PROJECT/.mcp.json")));
        assert_eq!(l.agents_md, None);
        assert_eq!(l.skill_dir, Path::new("PROJECT/.claude/skills"));
        assert_eq!(l.agents_dir, Path::new("PROJECT/.claude/agents"));
        assert_eq!(l.settings_file, None);
        assert_eq!(l.hooks_file, Path::new("PROJECT/.claude/settings.json"));
    }

    #[test]
    fn antigravity_user_paths() {
        let l = layout(Agent::Antigravity, Scope::User, &home(), &project());
        assert_eq!(l.mcp_channel, McpChannel::JsonFile);
        assert_eq!(
            l.mcp_file.as_deref(),
            Some(Path::new("HOME/.gemini/config/mcp_config.json"))
        );
        assert_eq!(
            l.agents_md.as_deref(),
            Some(Path::new("HOME/.gemini/config/AGENTS.md"))
        );
        assert_eq!(l.skill_dir, Path::new("HOME/.gemini/config/skills"));
        assert_eq!(l.agents_dir, Path::new("HOME/.gemini/config/agents"));
        assert_eq!(
            l.settings_file.as_deref(),
            Some(Path::new("HOME/.gemini/antigravity-cli/settings.json"))
        );
        assert_eq!(l.hooks_file, Path::new("HOME/.gemini/config/hooks.json"));
        assert_eq!(
            duplicate_policy(Agent::Antigravity),
            DuplicatePolicy::Overwrite
        );
    }

    #[test]
    fn antigravity_project_paths() {
        let l = layout(Agent::Antigravity, Scope::Project, &home(), &project());
        assert_eq!(l.mcp_channel, McpChannel::JsonFile);
        assert_eq!(
            l.mcp_file.as_deref(),
            Some(Path::new("PROJECT/.agents/mcp_config.json"))
        );
        assert_eq!(l.skill_dir, Path::new("PROJECT/.agents/skills"));
        assert_eq!(l.agents_dir, Path::new("PROJECT/.agents/agents"));
        assert_eq!(l.agents_md, None);
        assert_eq!(l.settings_file, None);
        assert_eq!(l.hooks_file, Path::new("PROJECT/.agents/hooks.json"));
    }

    #[test]
    fn antigravity_never_targets_app_ignored_locations() {
        for scope in [Scope::User, Scope::Project] {
            let l = layout(Agent::Antigravity, scope, &home(), &project());
            let forbidden = [
                home().join(".gemini").join("AGENTS.md"),
                home().join(".gemini").join("skills"),
                home()
                    .join(".gemini")
                    .join("antigravity-cli")
                    .join("skills"),
            ];
            let targets = [
                l.mcp_file.clone(),
                l.agents_md.clone(),
                Some(l.skill_dir.clone()),
                Some(l.agents_dir.clone()),
                l.settings_file.clone(),
            ];
            for p in targets.into_iter().flatten() {
                for f in &forbidden {
                    assert!(!p.starts_with(f), "{p:?} 与禁写落点 {f:?} 重叠");
                }
            }
        }
    }

    #[test]
    fn codex_user_paths() {
        let l = layout(Agent::Codex, Scope::User, &home(), &project());
        assert_eq!(l.mcp_channel, McpChannel::TomlFile);
        assert_eq!(
            l.mcp_file.as_deref(),
            Some(Path::new("HOME/.codex/config.toml"))
        );
        assert_eq!(
            l.agents_md.as_deref(),
            Some(Path::new("HOME/.codex/AGENTS.md"))
        );
        assert_eq!(l.skill_dir, Path::new("HOME/.codex/skills"));
        assert_eq!(l.agents_dir, Path::new("HOME/.codex/agents"));
        assert_eq!(l.settings_file, None);
        assert_eq!(l.hooks_file, Path::new("HOME/.codex/hooks.json"));
        assert_eq!(duplicate_policy(Agent::Codex), DuplicatePolicy::Overwrite);
    }

    #[test]
    fn codex_project_paths() {
        let l = layout(Agent::Codex, Scope::Project, &home(), &project());
        assert_eq!(l.mcp_channel, McpChannel::TomlFile);
        assert_eq!(
            l.mcp_file.as_deref(),
            Some(Path::new("PROJECT/.codex/config.toml"))
        );
        assert_eq!(l.agents_md, None);
        assert_eq!(l.skill_dir, Path::new("PROJECT/.agents/skills"));
        assert_eq!(l.agents_dir, Path::new("PROJECT/.codex/agents"));
        assert_eq!(l.settings_file, None);
        assert_eq!(l.hooks_file, Path::new("PROJECT/.codex/hooks.json"));
    }

    #[test]
    fn codex_user_never_targets_home_agents_skills() {
        let l = layout(Agent::Codex, Scope::User, &home(), &project());
        assert!(!l.skill_dir.starts_with(home().join(".agents")));
    }
}
