use crate::bundled::BuiltinSourceDefinition;
use crate::definition::{
    AgentDefinition, ExpertFileLayout, ExpertToolMap, FieldKind, FieldSpec, HintScope,
    HookDefinition, HookEntry, HookEvent, HookInput, HookInstall, HooksShape, Identity,
    InstallDefinition, SessionParamMerge, ToolCallShape, ToolNames, WindowsHookShell,
    WorkerDetection, WorkerStartAssembly,
};
use crate::format::{EnvelopeFill, ExpertFormat, HookEnvelope, MarkdownRules, McpFormat};
use crate::layout::{DuplicatePolicy, Layout, McpConfig, RelPath};

pub(crate) const OPENCODE: AgentDefinition = AgentDefinition {
    identity: Identity {
        cli_name: "opencode",
        display_name: "OpenCode",
    },
    builtin: BuiltinSourceDefinition {
        system_skills_dir: None,
        plugins: None,
        static_table: Some(crate::assets::OPENCODE_BUILTIN_TABLE),
    },
    install: InstallDefinition {
        user: Layout {
            mcp: McpConfig {
                format: McpFormat::OpenCodeJson,
                duplicate: DuplicatePolicy::Overwrite,
            },
            mcp_file: Some(RelPath(".config/opencode/opencode.json")),
            agents_md: Some(RelPath(".config/opencode/AGENTS.md")),
            skill_dir: RelPath(".config/opencode/skills"),
            agents_dir: RelPath(".config/opencode/agents"),
            permissions: None,
            hooks_file: RelPath(".config/opencode/plugins/forge.ts"),
        },
        project: Layout {
            mcp: McpConfig {
                format: McpFormat::OpenCodeJson,
                duplicate: DuplicatePolicy::Overwrite,
            },
            mcp_file: Some(RelPath(".opencode/opencode.json")),
            agents_md: None,
            skill_dir: RelPath(".opencode/skills"),
            agents_dir: RelPath(".opencode/agents"),
            permissions: None,
            hooks_file: RelPath(".opencode/plugins/forge.ts"),
        },
        expert: ExpertFormat::Markdown(MarkdownRules {
            tools_inline: false,
            extra_fields: &[("mode", "subagent")],
            readonly_deny_actions: &["edit", "write", "patch", "shell"],
        }),
        expert_file: ExpertFileLayout {
            extension: "md",
            nested_file: None,
        },
        expert_tool_map: ExpertToolMap { entries: &[] },
        tools: ToolNames {
            mcp_prefix: "forge_",
            ask: "question",
            dispatch: "subagent",
        },
        hints: &[
            (
                HintScope::Always,
                "提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。",
            ),
            (
                HintScope::Always,
                "提示：若目标为手写 opencode.jsonc，写回时将以标准格式化 JSON 覆盖且不保留手写注释。",
            ),
        ],
    },
    hook: HookDefinition {
        install: HookInstall {
            windows_shell: WindowsHookShell::Posix,
            shape: HooksShape::ManagedScript {
                marker: "forge-studio:managed-hook",
                template: crate::assets::OPENCODE_PLUGIN,
            },
            entries: &[
                (
                    HookEvent::PreToolUse,
                    Some("mcp__forge__|^subagent$"),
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
                dispatch_tools: &["subagent"],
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
                "拦截对 forge MCP 工具与 subagent 派发工具的调用，把会话与工具参数合并后转发给 forge hook 处理。",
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
