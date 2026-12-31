use std::path::{Path, PathBuf};

use crate::format::McpFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    User,
    Project,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelPath(pub &'static str);

impl RelPath {
    #[must_use]
    pub fn resolve(&self, root: &Path) -> PathBuf {
        root.join(self.0.replace('/', std::path::MAIN_SEPARATOR_STR))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpConfig {
    pub format: McpFormat,
    pub duplicate: DuplicatePolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplicatePolicy {
    Skip,
    Overwrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub mcp: McpConfig,
    pub mcp_file: Option<RelPath>,
    pub agents_md: Option<RelPath>,
    pub skill_dir: RelPath,
    pub agents_dir: RelPath,
    pub permissions: Option<RelPath>,
    pub hooks_file: RelPath,
}

#[cfg(test)]
mod tests {
    use super::{DuplicatePolicy, Layout, McpConfig, RelPath};
    use crate::agents::{ANTIGRAVITY, CLAUDE_CODE, CODEX, OPENCODE, PI};
    use crate::definition::AgentDefinition;
    use crate::format::McpFormat;
    use std::path::Path;

    const CLAUDE: AgentDefinition = CLAUDE_CODE;
    const AGY: AgentDefinition = ANTIGRAVITY;
    const CODEX_DEF: AgentDefinition = CODEX;
    const PI_DEF: AgentDefinition = PI;
    const OPENCODE_DEF: AgentDefinition = OPENCODE;

    const CLAUDE_MCP: McpConfig = McpConfig {
        format: McpFormat::Registry,
        duplicate: DuplicatePolicy::Skip,
    };
    const CLAUDE_PROJECT_MCP: McpConfig = McpConfig {
        format: McpFormat::JsonEntry,
        duplicate: DuplicatePolicy::Skip,
    };
    const AGY_MCP: McpConfig = McpConfig {
        format: McpFormat::JsonEntryWithEagerTools,
        duplicate: DuplicatePolicy::Overwrite,
    };
    const CODEX_MCP: McpConfig = McpConfig {
        format: McpFormat::Toml,
        duplicate: DuplicatePolicy::Overwrite,
    };
    const PI_MCP: McpConfig = McpConfig {
        format: McpFormat::JsonEntryWithDirectExposure,
        duplicate: DuplicatePolicy::Overwrite,
    };
    const OPENCODE_MCP: McpConfig = McpConfig {
        format: McpFormat::OpenCodeJson,
        duplicate: DuplicatePolicy::Overwrite,
    };

    #[test]
    fn claude_user_layout_matches_existing_targets() {
        assert_eq!(
            CLAUDE.install.user,
            Layout {
                mcp: CLAUDE_MCP,
                mcp_file: None,
                agents_md: Some(RelPath(".claude/CLAUDE.md")),
                skill_dir: RelPath(".claude/skills"),
                agents_dir: RelPath(".claude/agents"),
                permissions: None,
                hooks_file: RelPath(".claude/settings.json"),
            }
        );
    }

    #[test]
    fn claude_project_layout_matches_existing_targets() {
        assert_eq!(
            CLAUDE.install.project,
            Layout {
                mcp: CLAUDE_PROJECT_MCP,
                mcp_file: Some(RelPath(".mcp.json")),
                agents_md: None,
                skill_dir: RelPath(".claude/skills"),
                agents_dir: RelPath(".claude/agents"),
                permissions: None,
                hooks_file: RelPath(".claude/settings.json"),
            }
        );
    }

    #[test]
    fn antigravity_user_layout_matches_existing_targets() {
        assert_eq!(
            AGY.install.user,
            Layout {
                mcp: AGY_MCP,
                mcp_file: Some(RelPath(".gemini/config/mcp_config.json")),
                agents_md: Some(RelPath(".gemini/config/AGENTS.md")),
                skill_dir: RelPath(".gemini/config/skills"),
                agents_dir: RelPath(".gemini/config/agents"),
                permissions: Some(RelPath(".gemini/antigravity-cli/settings.json")),
                hooks_file: RelPath(".gemini/config/hooks.json"),
            }
        );
    }

    #[test]
    fn antigravity_project_layout_matches_existing_targets() {
        assert_eq!(
            AGY.install.project,
            Layout {
                mcp: AGY_MCP,
                mcp_file: Some(RelPath(".agents/mcp_config.json")),
                agents_md: None,
                skill_dir: RelPath(".agents/skills"),
                agents_dir: RelPath(".agents/agents"),
                permissions: None,
                hooks_file: RelPath(".agents/hooks.json"),
            }
        );
    }

    #[test]
    fn codex_user_layout_matches_existing_targets() {
        assert_eq!(
            CODEX_DEF.install.user,
            Layout {
                mcp: CODEX_MCP,
                mcp_file: Some(RelPath(".codex/config.toml")),
                agents_md: Some(RelPath(".codex/AGENTS.md")),
                skill_dir: RelPath(".codex/skills"),
                agents_dir: RelPath(".codex/agents"),
                permissions: None,
                hooks_file: RelPath(".codex/hooks.json"),
            }
        );
    }

    #[test]
    fn codex_project_layout_pins_cross_tree_skill_dir() {
        assert_eq!(
            CODEX_DEF.install.project,
            Layout {
                mcp: CODEX_MCP,
                mcp_file: Some(RelPath(".codex/config.toml")),
                agents_md: None,
                skill_dir: RelPath(".agents/skills"),
                agents_dir: RelPath(".codex/agents"),
                permissions: None,
                hooks_file: RelPath(".codex/hooks.json"),
            }
        );
    }

    #[test]
    fn resolve_rewrites_slashes_to_platform_separator() {
        assert_eq!(
            CODEX_DEF
                .install
                .project
                .skill_dir
                .resolve(Path::new("PROJ")),
            Path::new("PROJ").join(".agents").join("skills")
        );
        assert_eq!(
            CLAUDE
                .install
                .user
                .agents_md
                .as_ref()
                .map(|p| p.resolve(Path::new("HOME"))),
            Some(Path::new("HOME").join(".claude").join("CLAUDE.md"))
        );
    }

    #[test]
    fn pi_user_layout_matches_existing_targets() {
        assert_eq!(
            PI_DEF.install.user,
            Layout {
                mcp: PI_MCP,
                mcp_file: Some(RelPath(".pi/agent/mcp.json")),
                agents_md: Some(RelPath(".pi/agent/AGENTS.md")),
                skill_dir: RelPath(".pi/agent/skills"),
                agents_dir: RelPath(".pi/agent/agents"),
                permissions: None,
                hooks_file: RelPath(".pi/agent/extensions/forge.ts"),
            }
        );
    }

    #[test]
    fn pi_project_layout_matches_existing_targets() {
        assert_eq!(
            PI_DEF.install.project,
            Layout {
                mcp: PI_MCP,
                mcp_file: Some(RelPath(".pi/mcp.json")),
                agents_md: None,
                skill_dir: RelPath(".pi/skills"),
                agents_dir: RelPath(".pi/agents"),
                permissions: None,
                hooks_file: RelPath(".pi/extensions/forge.ts"),
            }
        );
    }

    #[test]
    fn opencode_user_layout_matches_existing_targets() {
        assert_eq!(
            OPENCODE_DEF.install.user,
            Layout {
                mcp: OPENCODE_MCP,
                mcp_file: Some(RelPath(".config/opencode/opencode.json")),
                agents_md: Some(RelPath(".config/opencode/AGENTS.md")),
                skill_dir: RelPath(".config/opencode/skills"),
                agents_dir: RelPath(".config/opencode/agents"),
                permissions: None,
                hooks_file: RelPath(".config/opencode/plugins/forge.ts"),
            }
        );
    }

    #[test]
    fn opencode_project_layout_matches_existing_targets() {
        assert_eq!(
            OPENCODE_DEF.install.project,
            Layout {
                mcp: OPENCODE_MCP,
                mcp_file: Some(RelPath(".opencode/opencode.json")),
                agents_md: None,
                skill_dir: RelPath(".opencode/skills"),
                agents_dir: RelPath(".opencode/agents"),
                permissions: None,
                hooks_file: RelPath(".opencode/plugins/forge.ts"),
            }
        );
    }

    #[test]
    fn each_agent_has_one_layout_per_scope() {
        for def in [CLAUDE, AGY, CODEX_DEF, PI_DEF, OPENCODE_DEF] {
            assert_ne!(def.install.user, def.install.project);
        }
    }
}
