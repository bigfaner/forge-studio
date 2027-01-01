use crate::bundled::BuiltinSourceDefinition;
use crate::definition::{
    AgentDefinition, ExpertFileLayout, ExpertToolMap, FieldKind, FieldSpec, HintScope,
    HookDefinition, HookEntry, HookEvent, HookInput, HookInstall, HooksShape, Identity,
    InstallDefinition, SessionParamMerge, ToolCallShape, ToolNames, WindowsHookShell,
    WorkerDetection, WorkerStartAssembly,
};
use crate::format::{EnvelopeFill, ExpertFormat, HookEnvelope, MarkdownRules, McpFormat};
use crate::layout::{DuplicatePolicy, Layout, McpConfig, RelPath};

pub(crate) const PI: AgentDefinition = AgentDefinition {
    identity: Identity {
        cli_name: "pi",
        display_name: "Pi",
    },
    builtin: BuiltinSourceDefinition::EMPTY,
    install: InstallDefinition {
        user: Layout {
            mcp: McpConfig {
                format: McpFormat::JsonEntryWithDirectExposure,
                duplicate: DuplicatePolicy::Overwrite,
            },
            mcp_file: Some(RelPath(".pi/agent/mcp.json")),
            agents_md: Some(RelPath(".pi/agent/AGENTS.md")),
            skill_dir: RelPath(".pi/agent/skills"),
            agents_dir: RelPath(".pi/agent/agents"),
            permissions: None,
            hooks_file: RelPath(".pi/agent/extensions/forge.ts"),
        },
        project: Layout {
            mcp: McpConfig {
                format: McpFormat::JsonEntryWithDirectExposure,
                duplicate: DuplicatePolicy::Overwrite,
            },
            mcp_file: Some(RelPath(".pi/mcp.json")),
            agents_md: None,
            skill_dir: RelPath(".pi/skills"),
            agents_dir: RelPath(".pi/agents"),
            permissions: None,
            hooks_file: RelPath(".pi/extensions/forge.ts"),
        },
        expert: ExpertFormat::Markdown(MarkdownRules {
            tools_inline: true,
            extra_fields: &[],
            readonly_deny_actions: &[],
        }),
        expert_file: ExpertFileLayout {
            extension: "md",
            nested_file: None,
        },
        expert_tool_map: ExpertToolMap {
            entries: &[
                ("read", &["read"]),
                ("grep", &["grep"]),
                ("glob", &["find", "ls"]),
                ("edit", &["edit"]),
                ("write", &["write"]),
                ("pwsh", &["bash"]),
                ("todo_write", &[]),
                ("job_list", &[]),
                ("job_output", &[]),
                ("job_kill", &[]),
                ("submit_task", &["mcp__forge__submit_task"]),
                ("query_task", &["mcp__forge__query_task"]),
                ("task_stats", &["mcp__forge__task_stats"]),
                ("list_tasks", &["mcp__forge__list_tasks"]),
                ("submit_triage", &["mcp__forge__submit_triage"]),
                ("get_bug", &["mcp__forge__get_bug"]),
                ("list_bugs", &["mcp__forge__list_bugs"]),
                ("record_bug", &["mcp__forge__record_bug"]),
                ("resolve_bug", &["mcp__forge__resolve_bug"]),
                ("knowledge_search", &["mcp__forge__knowledge_search"]),
                ("knowledge_browse", &["mcp__forge__knowledge_browse"]),
                ("knowledge_read", &["mcp__forge__knowledge_read"]),
            ],
        },
        tools: ToolNames {
            mcp_prefix: "mcp__forge__",
            ask: "AskUserQuestion",
            dispatch: "forge_subagent",
        },
        hints: &[
            (
                HintScope::Always,
                "提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。",
            ),
            (
                HintScope::ProjectOnly,
                "提示：Pi 对未受信任项目的 .pi/ 扩展与配置默认不自动生效，请在项目目录执行 pi --approve 或在 Pi 交互界面确认项目信任。",
            ),
        ],
    },
    hook: HookDefinition {
        install: HookInstall {
            windows_shell: WindowsHookShell::Posix,
            shape: HooksShape::ManagedScript {
                marker: "forge-studio:managed-hook",
                template: crate::assets::PI_EXTENSION,
            },
            entries: &[
                (
                    HookEvent::PreToolUse,
                    Some("mcp__forge__|^forge_subagent$"),
                    HookEntry::PreToolUse,
                ),
                (HookEvent::SubagentStart, None, HookEntry::WorkerStart),
                (HookEvent::SubagentStop, None, HookEntry::WorkerStop),
                (HookEvent::Stop, None, HookEntry::Stop),
            ],
            keep_empty_hooks_on_uninstall: false,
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
                    &["session_id", "agent_id", "agent_type"],
                ),
                (HookEntry::WorkerStop, &["session_id", "agent_id"]),
                (HookEntry::Stop, &["session_id"]),
            ],
            tool_call: ToolCallShape::Flat {
                dispatch_tools: &["forge_subagent"],
            },
        },
        envelope: HookEnvelope::HookSpecific(EnvelopeFill {
            pre_tool_use_event: "PreToolUse",
            worker_start_event: "SubagentStart",
        }),
        worker_start: WorkerStartAssembly::Plain,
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
        ],
        purposes: &[
            (
                HookEntry::PreToolUse,
                "拦截对 forge MCP 工具与 forge_subagent 派发工具的调用，把会话与工具参数合并后转发给 forge hook 处理。",
            ),
            (
                HookEntry::WorkerStart,
                "在 SubagentStart 事件里凭 agent_id 识别新起的子代理会话，向 forge 登记一个工作进程。",
            ),
            (
                HookEntry::WorkerStop,
                "在 SubagentStop 事件里凭 agent_id 识别结束的子代理会话，向 forge 注销对应工作进程。",
            ),
            (
                HookEntry::Stop,
                "在 Stop 事件里向 forge 上报主会话结束，等 forge 给出放行裁决后才放行。",
            ),
        ],
    },
};
