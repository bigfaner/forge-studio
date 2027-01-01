use crate::bundled::{BuiltinSourceDefinition, PluginLayoutDefinition};
use crate::definition::{
    AgentDefinition, ExpertFileLayout, ExpertToolMap, FieldKind, FieldSpec, HintScope,
    HookDefinition, HookEntry, HookEvent, HookInput, HookInstall, HooksShape, Identity,
    InstallDefinition, SessionParamMerge, ToolCallShape, ToolNames, WindowsHookShell,
    WorkerDetection, WorkerStartAssembly,
};
use crate::format::{DecisionTemplate, ExpertFormat, HookEnvelope, MarkdownRules, McpFormat};
use crate::layout::{DuplicatePolicy, Layout, McpConfig, RelPath};

pub(crate) const ANTIGRAVITY: AgentDefinition = AgentDefinition {
    identity: Identity {
        cli_name: "agy",
        display_name: "Antigravity",
    },
    builtin: BuiltinSourceDefinition {
        system_skills_dir: None,
        plugins: Some(PluginLayoutDefinition {
            root: ".gemini/config/plugins",
            manifest: "plugin.json",
            marketplace_versioned: false,
            skills: &["skills"],
            agents: "agents",
        }),
        static_table: Some(crate::assets::AGY_BUILTIN_TABLE),
    },
    install: InstallDefinition {
        user: Layout {
            mcp: McpConfig {
                format: McpFormat::JsonEntryWithEagerTools,
                duplicate: DuplicatePolicy::Overwrite,
            },
            mcp_file: Some(RelPath(".gemini/config/mcp_config.json")),
            agents_md: Some(RelPath(".gemini/config/AGENTS.md")),
            skill_dir: RelPath(".gemini/config/skills"),
            agents_dir: RelPath(".gemini/config/agents"),
            permissions: Some(RelPath(".gemini/antigravity-cli/settings.json")),
            hooks_file: RelPath(".gemini/config/hooks.json"),
        },
        project: Layout {
            mcp: McpConfig {
                format: McpFormat::JsonEntryWithEagerTools,
                duplicate: DuplicatePolicy::Overwrite,
            },
            mcp_file: Some(RelPath(".agents/mcp_config.json")),
            agents_md: None,
            skill_dir: RelPath(".agents/skills"),
            agents_dir: RelPath(".agents/agents"),
            permissions: None,
            hooks_file: RelPath(".agents/hooks.json"),
        },
        expert: ExpertFormat::Markdown(MarkdownRules {
            tools_inline: false,
            extra_fields: &[
                ("subagent", "true"),
                ("mainAgent", "false"),
                ("model", "inherit"),
                ("commandExecutionPolicy", "sandbox"),
            ],
            readonly_deny_actions: &[],
        }),
        expert_file: ExpertFileLayout {
            extension: "md",
            nested_file: Some("agent.md"),
        },
        expert_tool_map: ExpertToolMap {
            entries: &[
                ("read", &["read_file"]),
                ("grep", &["read_file"]),
                ("glob", &["read_file"]),
                ("edit", &["edit_file"]),
                ("write", &["write_file"]),
                ("pwsh", &["run_command", "manage_task"]),
                ("todo_write", &[]),
                ("job_list", &[]),
                ("job_output", &[]),
                ("job_kill", &[]),
                ("submit_task", &[]),
                ("query_task", &[]),
                ("task_stats", &[]),
                ("list_tasks", &[]),
                ("submit_triage", &[]),
                ("get_bug", &[]),
                ("list_bugs", &[]),
                ("record_bug", &[]),
                ("resolve_bug", &[]),
                ("knowledge_search", &[]),
                ("knowledge_browse", &[]),
                ("knowledge_read", &[]),
            ],
        },
        tools: ToolNames {
            mcp_prefix: "mcp_forge_",
            ask: "ask_question",
            dispatch: "invoke_subagent",
        },
        hints: &[
            (
                HintScope::Always,
                "提示：请在 Antigravity App 界面放行 forge 的 MCP 工具（App 侧权限不在本命令写入范围内）。",
            ),
            (
                HintScope::Always,
                "提示：全局与项目级同时定义同名服务 forge 时会冲突，先运行的服务占住名字。",
            ),
        ],
    },
    hook: HookDefinition {
        install: HookInstall {
            windows_shell: WindowsHookShell::Posix,
            shape: HooksShape::TopLevelKey("forge-studio"),
            entries: &[
                (
                    HookEvent::PreToolUse,
                    Some("call_mcp_tool|mcp_forge_.*|invoke_subagent"),
                    HookEntry::PreToolUse,
                ),
                (HookEvent::SessionStart, None, HookEntry::WorkerStart),
                (HookEvent::Stop, None, HookEntry::Stop),
            ],
            keep_empty_hooks_on_uninstall: false,
        },
        input: HookInput {
            session_id: "conversationId",
            root_session_id: Some("rootConversationId"),
            agent_type: Some("TypeName"),
            worker: WorkerDetection::RootDiffersFromConversation,
            required: &[],
            tool_call: ToolCallShape::Nested {
                mcp: crate::definition::CallToolFields {
                    container: "toolCall",
                    name: "name",
                    args: "args",
                    server: "ServerName",
                    server_name: "forge",
                    tool: "ToolName",
                    arguments: "Arguments",
                    eager_prefix: "mcp_forge_",
                },
                dispatch_tools: &["invoke_subagent"],
            },
        },
        envelope: HookEnvelope::Decision(DecisionTemplate { stop_pass: "stop" }),
        worker_start: WorkerStartAssembly::Plain,
        session_params: SessionParamMerge::ReplaceInput,
        fields: &[
            FieldSpec {
                name: "conversationId",
                display_name: "会话号",
                kind: FieldKind::Text,
            },
            FieldSpec {
                name: "rootConversationId",
                display_name: "根会话号",
                kind: FieldKind::Text,
            },
            FieldSpec {
                name: "TypeName",
                display_name: "代理类型名",
                kind: FieldKind::Text,
            },
        ],
        purposes: &[
            (
                HookEntry::PreToolUse,
                "拦截 call_mcp_tool、mcp_forge_* 工具与 invoke_subagent 派发调用，把会话与工具参数合并后转发给 forge hook 处理。",
            ),
            (
                HookEntry::WorkerStart,
                "在 SessionStart 事件里以根会话号与会话号是否不同判别工作进程，向 forge 登记新会话。",
            ),
            (
                HookEntry::Stop,
                "在 Stop 事件里向 forge 上报会话结束，等 forge 给出放行裁决后才放行。",
            ),
        ],
    },
};
