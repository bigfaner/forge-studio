use crate::bundled::{BuiltinSourceDefinition, PluginLayoutDefinition};
use crate::definition::{
    AgentDefinition, ExpertFileLayout, ExpertToolMap, FieldKind, FieldSpec, HintScope,
    HookDefinition, HookEntry, HookEvent, HookInput, HookInstall, HooksShape, Identity,
    InstallDefinition, SessionParamMerge, ToolCallShape, ToolNames, WindowsHookShell,
    WorkerDetection, WorkerStartAssembly,
};
use crate::format::{EnvelopeFill, ExpertFormat, HookEnvelope, McpFormat, TomlRules};
use crate::layout::{DuplicatePolicy, Layout, McpConfig, RelPath};

pub(crate) const CODEX: AgentDefinition = AgentDefinition {
    identity: Identity {
        cli_name: "codex",
        display_name: "Codex",
    },
    builtin: BuiltinSourceDefinition {
        system_skills_dir: Some(".codex/skills/.system"),
        plugins: Some(PluginLayoutDefinition {
            root: ".codex/plugins/cache",
            manifest: ".codex-plugin/plugin.json",
            marketplace_versioned: true,
            skills: &[],
            agents: "agents",
        }),
        static_table: Some(crate::assets::CODEX_BUILTIN_TABLE),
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
            windows_shell: WindowsHookShell::PowerShell,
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
        fields: &[
            FieldSpec {
                name: "session_id",
                display_name: "会话 ID",
                kind: FieldKind::Text,
            },
            FieldSpec {
                name: "tool_name",
                display_name: "工具名",
                kind: FieldKind::Text,
            },
            FieldSpec {
                name: "agent_id",
                display_name: "代理 ID",
                kind: FieldKind::Text,
            },
            FieldSpec {
                name: "agent_type",
                display_name: "代理类型",
                kind: FieldKind::Text,
            },
            FieldSpec {
                name: "cwd",
                display_name: "工作目录",
                kind: FieldKind::Path,
            },
        ],
        purposes: &[
            (
                HookEntry::PreToolUse,
                "拦截对 forge MCP 工具的调用，把会话与工具参数合并后转发给 forge hook 处理。",
            ),
            (
                HookEntry::WorkerStart,
                "在 SubagentStart 事件里以会话 ID、代理 ID、代理类型与工作目录四个必需字段向 forge 登记子代理。",
            ),
            (
                HookEntry::WorkerStop,
                "在 SubagentStop 事件里以会话 ID 与代理 ID 识别结束的子代理，向 forge 注销。",
            ),
            (
                HookEntry::Stop,
                "在 Stop 事件里以会话 ID 向 forge 上报主会话结束，等 forge 给出放行裁决后才放行。",
            ),
        ],
    },
};
