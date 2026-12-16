use crate::definition::{
    AgentDefinition, ExpertFileLayout, ExpertToolMap, HintScope, HookDefinition, HookEntry,
    HookEvent, HookInput, HookInstall, HooksShape, Identity, InstallDefinition, SessionParamMerge,
    ToolCallShape, ToolNames, WorkerDetection, WorkerStartAssembly,
};
use crate::format::{EnvelopeFill, ExpertFormat, HookEnvelope, McpFormat, TomlRules};
use crate::layout::{DuplicatePolicy, Layout, McpConfig, RelPath};

pub(crate) const CODEX: AgentDefinition = AgentDefinition {
    identity: Identity {
        cli_name: "codex",
        session_prefix: "codex:",
    },
    install: InstallDefinition {
        user: Layout {
            mcp: McpConfig {
                format: McpFormat::Toml,
                duplicate: DuplicatePolicy::Overwrite,
            },
            mcp_file: Some(RelPath(".codex/config.toml")),
            agents_md: Some(RelPath(".codex/AGENTS.md")),
            skill_dir: RelPath(".codex/skills"),
            agents_dir: RelPath(".codex/agents"),
            permissions: None,
            hooks_file: RelPath(".codex/hooks.json"),
        },
        project: Layout {
            mcp: McpConfig {
                format: McpFormat::Toml,
                duplicate: DuplicatePolicy::Overwrite,
            },
            mcp_file: Some(RelPath(".codex/config.toml")),
            agents_md: None,
            skill_dir: RelPath(".agents/skills"),
            agents_dir: RelPath(".codex/agents"),
            permissions: None,
            hooks_file: RelPath(".codex/hooks.json"),
        },
        expert: ExpertFormat::Toml(TomlRules {
            readonly_sandbox_mode: "read-only",
            marker: "# forge-studio:expert",
        }),
        expert_file: ExpertFileLayout {
            extension: "toml",
            nested_file: None,
        },
        expert_tool_map: ExpertToolMap { entries: &[] },
        tools: ToolNames {
            mcp_prefix: "mcp__forge__",
            ask: "request_user_input",
            dispatch: "spawn_agent",
        },
        hints: &[
            (
                HintScope::Always,
                "提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。",
            ),
            (
                HintScope::Always,
                "提示：Codex 对本地/项目 hooks.json 按内容哈希做信任审查，请在 Codex 交互界面中执行一次 /hooks 确认信任。",
            ),
            (
                HintScope::ProjectOnly,
                "提示：项目级 .codex/config.toml 仅在 Codex 受信任项目中生效。",
            ),
            (
                HintScope::ProjectOnly,
                "提示：项目级 .agents/skills/ 与 Antigravity 项目级技能路径重合，请留意跨宿主覆盖冲突风险。",
            ),
        ],
    },
    hook: HookDefinition {
        install: HookInstall {
            shape: HooksShape::HooksKey,
            entries: &[
                (
                    HookEvent::PreToolUse,
                    Some("mcp__forge__.*"),
                    HookEntry::PreToolUse,
                ),
                (HookEvent::SubagentStart, None, HookEntry::WorkerStart),
                (HookEvent::SubagentStop, None, HookEntry::WorkerStop),
                (HookEvent::Stop, None, HookEntry::Stop),
            ],
            keep_empty_hooks_on_uninstall: true,
        },
        input: HookInput {
            session_id: "session_id",
            root_session_id: None,
            agent_type: None,
            worker: WorkerDetection::AgentIdPresent,
            required: &[
                (HookEntry::PreToolUse, &["session_id", "tool_name"]),
                (
                    HookEntry::WorkerStart,
                    &["session_id", "agent_id", "agent_type", "cwd"],
                ),
                (HookEntry::WorkerStop, &["session_id", "agent_id"]),
                (HookEntry::Stop, &["session_id"]),
            ],
            tool_call: ToolCallShape::Flat {
                dispatch_tools: &[],
            },
        },
        envelope: HookEnvelope::HookSpecific(EnvelopeFill {
            pre_tool_use_event: "PreToolUse",
            worker_start_event: "SubagentStart",
        }),
        worker_start: WorkerStartAssembly::Merged,
        session_params: SessionParamMerge::IntoInput,
    },
};
