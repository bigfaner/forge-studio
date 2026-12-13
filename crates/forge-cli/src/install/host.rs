//! 瀹夸富钀界偣琛細姣忎釜锛堝涓?脳 鑼冨洿锛夌殑鐩爣璺緞涓庤涓哄樊寮傦紝钀界偣鍏ㄩ儴鐢辨缁欏嚭锛?//! 鍏朵綑妯″潡涓嶅嚭鐜?`.claude` / `.gemini` 瀛楅潰璺緞銆?
use std::path::{Path, PathBuf};

use super::args::{Agent, Scope};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum McpChannel {
    Registry,
    JsonFile,
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "閲嶅瀹夎璇箟鐢?install 缂栨帓娑堣垂锛屽湪鍚庣画浠诲姟鎺ュ叆"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DuplicatePolicy {
    Skip,
    Overwrite,
}

#[derive(Debug)]
pub(crate) struct Layout {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "落点表的消费方（install 编排的其余步骤）在后续任务接入"
        )
    )]
    pub mcp_channel: McpChannel,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "落点表的消费方（install 编排的其余步骤）在后续任务接入"
        )
    )]
    pub mcp_file: Option<PathBuf>,
    pub agents_md: Option<PathBuf>,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "落点表的消费方（install 编排的其余步骤）在后续任务接入"
        )
    )]
    pub skill_file: PathBuf,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "落点表的消费方（install 编排的其余步骤）在后续任务接入"
        )
    )]
    pub skill_dir: PathBuf,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "落点表的消费方（install 编排的其余步骤）在后续任务接入"
        )
    )]
    pub agents_dir: PathBuf,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "落点表的消费方（install 编排的其余步骤）在后续任务接入"
        )
    )]
    pub settings_file: Option<PathBuf>,
}

pub(crate) fn layout(agent: Agent, scope: Scope, home_root: &Path, project_root: &Path) -> Layout {
    match (agent, scope) {
        (Agent::Claude, Scope::User) => Layout {
            mcp_channel: McpChannel::Registry,
            mcp_file: None,
            agents_md: Some(home_root.join(".claude").join("CLAUDE.md")),
            skill_dir: home_root.join(".claude").join("skills").join("grilling"),
            skill_file: home_root
                .join(".claude")
                .join("skills")
                .join("grilling")
                .join("SKILL.md"),
            agents_dir: home_root.join(".claude").join("agents"),
            settings_file: None,
        },
        (Agent::Claude, Scope::Project) => Layout {
            mcp_channel: McpChannel::JsonFile,
            mcp_file: Some(project_root.join(".mcp.json")),
            agents_md: None,
            skill_dir: project_root.join(".claude").join("skills").join("grilling"),
            skill_file: project_root
                .join(".claude")
                .join("skills")
                .join("grilling")
                .join("SKILL.md"),
            agents_dir: project_root.join(".claude").join("agents"),
            settings_file: None,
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
            skill_dir: home_root
                .join(".gemini")
                .join("config")
                .join("skills")
                .join("grilling"),
            skill_file: home_root
                .join(".gemini")
                .join("config")
                .join("skills")
                .join("grilling")
                .join("SKILL.md"),
            agents_dir: home_root.join(".gemini").join("config").join("agents"),
            settings_file: Some(
                home_root
                    .join(".gemini")
                    .join("antigravity-cli")
                    .join("settings.json"),
            ),
        },
        (Agent::Antigravity, Scope::Project) => Layout {
            mcp_channel: McpChannel::JsonFile,
            mcp_file: Some(project_root.join(".agents").join("mcp_config.json")),
            agents_md: None,
            skill_dir: project_root.join(".agents").join("skills").join("grilling"),
            skill_file: project_root
                .join(".agents")
                .join("skills")
                .join("grilling")
                .join("SKILL.md"),
            agents_dir: project_root.join(".agents").join("agents"),
            settings_file: None,
        },
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "閲嶅瀹夎璇箟鐢?install 缂栨帓娑堣垂锛屽湪鍚庣画浠诲姟鎺ュ叆"
    )
)]
pub(crate) fn duplicate_policy(agent: Agent) -> DuplicatePolicy {
    match agent {
        Agent::Claude => DuplicatePolicy::Skip,
        Agent::Antigravity => DuplicatePolicy::Overwrite,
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
        let l = layout(Agent::Claude, Scope::User, &home(), &project());
        assert_eq!(l.mcp_channel, McpChannel::Registry);
        assert_eq!(l.mcp_file, None);
        assert_eq!(
            l.agents_md.as_deref(),
            Some(Path::new("HOME/.claude/CLAUDE.md"))
        );
        assert_eq!(
            l.skill_file,
            Path::new("HOME/.claude/skills/grilling/SKILL.md")
        );
        assert_eq!(l.skill_dir, Path::new("HOME/.claude/skills/grilling"));
        assert_eq!(l.agents_dir, Path::new("HOME/.claude/agents"));
        assert_eq!(l.settings_file, None);
        assert_eq!(duplicate_policy(Agent::Claude), DuplicatePolicy::Skip);
    }

    #[test]
    fn claude_project_keeps_existing_paths() {
        let l = layout(Agent::Claude, Scope::Project, &home(), &project());
        assert_eq!(l.mcp_channel, McpChannel::JsonFile);
        assert_eq!(l.mcp_file.as_deref(), Some(Path::new("PROJECT/.mcp.json")));
        assert_eq!(l.agents_md, None);
        assert_eq!(
            l.skill_file,
            Path::new("PROJECT/.claude/skills/grilling/SKILL.md")
        );
        assert_eq!(l.agents_dir, Path::new("PROJECT/.claude/agents"));
        assert_eq!(l.settings_file, None);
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
        assert_eq!(
            l.skill_file,
            Path::new("HOME/.gemini/config/skills/grilling/SKILL.md")
        );
        assert_eq!(
            l.skill_dir,
            Path::new("HOME/.gemini/config/skills/grilling")
        );
        assert_eq!(l.agents_dir, Path::new("HOME/.gemini/config/agents"));
        assert_eq!(
            l.settings_file.as_deref(),
            Some(Path::new("HOME/.gemini/antigravity-cli/settings.json"))
        );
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
        assert_eq!(
            l.skill_file,
            Path::new("PROJECT/.agents/skills/grilling/SKILL.md")
        );
        assert_eq!(l.agents_dir, Path::new("PROJECT/.agents/agents"));
        assert_eq!(l.agents_md, None);
        assert_eq!(l.settings_file, None);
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
                Some(l.skill_file.clone()),
                Some(l.agents_dir.clone()),
                l.settings_file.clone(),
            ];
            for p in targets.into_iter().flatten() {
                for f in &forbidden {
                    assert!(!p.starts_with(f), "{p:?} 涓庣鍐欒惤鐐?{f:?} 閲嶅彔");
                }
            }
        }
    }
}
