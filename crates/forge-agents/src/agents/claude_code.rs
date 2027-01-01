use crate::bundled::BuiltinSourceDefinition;
use crate::definition::{
    AgentDefinition, ExpertFileLayout, ExpertToolMap, FieldKind, FieldSpec, HookDefinition,
    HookEntry, HookEvent, HookInput, HookInstall, HooksShape, Identity, InstallDefinition,
    SessionParamMerge, ToolCallShape, ToolNames, WindowsHookShell, WorkerDetection,
    WorkerStartAssembly,
};
use crate::format::{EnvelopeFill, ExpertFormat, HookEnvelope, MarkdownRules, McpFormat};
use crate::layout::{DuplicatePolicy, Layout, McpConfig, RelPath};

pub(crate) const CLAUDE_CODE: AgentDefinition = AgentDefinition {
    identity: Identity {
        cli_name: "claude",
        display_name: "Claude Code",
    },
    builtin: BuiltinSourceDefinition::EMPTY,
    install: InstallDefinition {
        user: Layout {
            mcp: McpConfig {
                format: McpFormat::Registry,
                duplicate: DuplicatePolicy::Skip,
            },
            mcp_file: None,
            agents_md: Some(RelPath(".claude/CLAUDE.md")),
            skill_dir: RelPath(".claude/skills"),
            agents_dir: RelPath(".claude/agents"),
            permissions: None,
            hooks_file: RelPath(".claude/settings.json"),
        },
        project: Layout {
            mcp: McpConfig {
                format: McpFormat::JsonEntry,
                duplicate: DuplicatePolicy::Skip,
            },
            mcp_file: Some(RelPath(".mcp.json")),
            agents_md: None,
            skill_dir: RelPath(".claude/skills"),
            agents_dir: RelPath(".claude/agents"),
            permissions: None,
            hooks_file: RelPath(".claude/settings.json"),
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
                ("read", &["Read"]),
                ("grep", &["Grep"]),
                ("glob", &["Glob"]),
                ("edit", &["Edit"]),
                ("write", &["Write"]),
                ("pwsh", &["Bash"]),
                ("todo_write", &["TodoWrite"]),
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
            dispatch: "Task",
        },
        hints: &[],
    },
    hook: HookDefinition {
        install: HookInstall {
            windows_shell: WindowsHookShell::Posix,
            shape: HooksShape::HooksKey,
            entries: &[
                (
                    HookEvent::PreToolUse,
                    Some("mcp__forge__|^Agent$|^Task$"),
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
            required: &[],
            tool_call: ToolCallShape::Flat {
                dispatch_tools: &["Agent", "Task"],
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
                "拦截对 forge MCP 工具与 Agent/Task 派发工具的调用，把会话与工具参数合并后转发给 forge hook 处理。",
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
