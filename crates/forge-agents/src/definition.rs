use crate::bundled::BuiltinSourceDefinition;
use crate::format::{ExpertFormat, HookEnvelope};
use crate::layout::{Layout, Scope};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Agent {
    ClaudeCode,
    Antigravity,
    Codex,
    Pi,
    OpenCode,
}

pub const AGENTS: [Agent; 5] = [
    Agent::ClaudeCode,
    Agent::Antigravity,
    Agent::Codex,
    Agent::Pi,
    Agent::OpenCode,
];

const _: () = assert!(
    Agent::ClaudeCode as usize == 0
        && Agent::Antigravity as usize == 1
        && Agent::Codex as usize == 2
        && Agent::Pi as usize == 3
        && Agent::OpenCode as usize == 4
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentDefinition {
    pub identity: Identity,
    pub builtin: BuiltinSourceDefinition,
    pub install: InstallDefinition,
    pub hook: HookDefinition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    pub cli_name: &'static str,
    pub display_name: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallDefinition {
    pub user: Layout,
    pub project: Layout,
    pub expert: ExpertFormat,
    pub expert_file: ExpertFileLayout,
    pub expert_tool_map: ExpertToolMap,
    pub tools: ToolNames,
    pub hints: &'static [(HintScope, &'static str)],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintScope {
    Always,
    ProjectOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpertToolMap {
    pub entries: &'static [(&'static str, &'static [&'static str])],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookDefinition {
    pub install: HookInstall,
    pub input: HookInput,
    pub envelope: HookEnvelope,
    pub worker_start: WorkerStartAssembly,
    pub session_params: SessionParamMerge,
    pub fields: &'static [FieldSpec],
    pub purposes: &'static [(HookEntry, &'static str)],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldSpec {
    pub name: &'static str,
    pub display_name: &'static str,
    pub kind: FieldKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Path,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsHookShell {
    Posix,
    PowerShell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookInstall {
    pub shape: HooksShape,
    pub windows_shell: WindowsHookShell,
    pub entries: &'static [(HookEvent, Option<&'static str>, HookEntry)],
    pub keep_empty_hooks_on_uninstall: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEvent {
    PreToolUse,
    SubagentStart,
    SubagentStop,
    SessionStart,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEntry {
    PreToolUse,
    WorkerStart,
    WorkerStop,
    Stop,
}

impl HookEntry {
    pub const ALL: [Self; 4] = [
        Self::PreToolUse,
        Self::WorkerStart,
        Self::WorkerStop,
        Self::Stop,
    ];

    #[must_use]
    pub const fn key(&self) -> &'static str {
        match self {
            Self::PreToolUse => "pre-tool-use",
            Self::WorkerStart => "worker-start",
            Self::WorkerStop => "worker-stop",
            Self::Stop => "stop",
        }
    }

    #[must_use]
    pub const fn display_name(&self) -> &'static str {
        match self {
            Self::PreToolUse => "工具调用前拦截",
            Self::WorkerStart => "子代理启动",
            Self::WorkerStop => "子代理结束",
            Self::Stop => "主会话结束",
        }
    }

    #[must_use]
    pub const fn description(&self) -> &'static str {
        match self {
            Self::PreToolUse => "拦截对 forge MCP 工具或派发工具的调用，注入会话上下文。",
            Self::WorkerStart => "在子代理或工作会话启动时向 forge 登记工作进程。",
            Self::WorkerStop => "在子代理结束时向 forge 注销对应工作进程。",
            Self::Stop => "在主会话结束时向 forge 上报并等待放行裁决。",
        }
    }

    #[must_use]
    pub const fn event_name(&self) -> &'static str {
        match self {
            Self::PreToolUse => "PreToolUse",
            Self::WorkerStart => "SubagentStart",
            Self::WorkerStop => "SubagentStop",
            Self::Stop => "Stop",
        }
    }

    #[must_use]
    pub const fn matcher(&self) -> Option<&'static str> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HooksShape {
    HooksKey,
    TopLevelKey(&'static str),
    ManagedScript {
        marker: &'static str,
        template: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookInput {
    pub session_id: &'static str,
    pub root_session_id: Option<&'static str>,
    pub agent_type: Option<&'static str>,
    pub worker: WorkerDetection,
    pub required: &'static [(HookEntry, &'static [&'static str])],
    pub tool_call: ToolCallShape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerDetection {
    AgentIdPresent,
    RootDiffersFromConversation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerStartAssembly {
    Plain,
    Merged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionParamMerge {
    IntoInput,
    ReplaceInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolCallShape {
    Flat {
        dispatch_tools: &'static [&'static str],
    },
    Nested {
        mcp: CallToolFields,
        dispatch_tools: &'static [&'static str],
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallToolFields {
    pub container: &'static str,
    pub name: &'static str,
    pub args: &'static str,
    pub server: &'static str,
    pub server_name: &'static str,
    pub tool: &'static str,
    pub arguments: &'static str,
    pub eager_prefix: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpertFileLayout {
    pub extension: &'static str,
    pub nested_file: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolNames {
    pub mcp_prefix: &'static str,
    pub ask: &'static str,
    pub dispatch: &'static str,
}

impl InstallDefinition {
    #[must_use]
    pub const fn layout(&self, scope: Scope) -> Layout {
        match scope {
            Scope::User => self.user,
            Scope::Project => self.project,
        }
    }
}

impl Agent {
    #[must_use]
    pub const fn definition(self) -> &'static AgentDefinition {
        use crate::agents::{ANTIGRAVITY, CLAUDE_CODE, CODEX, OPENCODE, PI};
        match self {
            Self::ClaudeCode => &CLAUDE_CODE,
            Self::Antigravity => &ANTIGRAVITY,
            Self::Codex => &CODEX,
            Self::Pi => &PI,
            Self::OpenCode => &OPENCODE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{DecisionTemplate, EnvelopeFill, MarkdownRules, McpFormat, TomlRules};

    #[test]
    fn agents_holds_exactly_five_variants_in_declaration_order() {
        assert_eq!(
            AGENTS,
            [
                Agent::ClaudeCode,
                Agent::Antigravity,
                Agent::Codex,
                Agent::Pi,
                Agent::OpenCode
            ]
        );
    }

    #[test]
    fn definition_has_expected_identity_install_builtin_and_hook_slots() {
        for ((((agent, cli_name), display_name), extension), has_builtin) in AGENTS
            .iter()
            .zip(["claude", "agy", "codex", "pi", "opencode"])
            .zip(["Claude Code", "Antigravity", "Codex", "Pi", "OpenCode"])
            .zip(["md", "md", "toml", "md", "md"])
            .zip([false, true, true, false, false])
        {
            let AgentDefinition {
                identity,
                builtin,
                install,
                hook: _,
            } = agent.definition();
            assert_eq!(identity.cli_name, cli_name);
            assert_eq!(identity.display_name, display_name);
            assert_eq!(install.expert_file.extension, extension);
            assert_eq!(!builtin.is_empty(), has_builtin, "{cli_name} builtin");
        }
    }

    #[test]
    fn every_install_entry_event_maps_to_its_matching_hook_entry() {
        for agent in AGENTS {
            for (event, _, entry) in agent.definition().hook.install.entries {
                assert_eq!(
                    match event {
                        HookEvent::PreToolUse => Some(HookEntry::PreToolUse),
                        HookEvent::SubagentStart | HookEvent::SessionStart => {
                            Some(HookEntry::WorkerStart)
                        }
                        HookEvent::SubagentStop => Some(HookEntry::WorkerStop),
                        HookEvent::Stop => Some(HookEntry::Stop),
                    },
                    Some(*entry),
                    "{agent:?} 条目 {event:?} 不在四入口映射内"
                );
            }
        }
    }

    #[test]
    fn hook_entry_tables_carry_app_event_names_and_matchers() {
        let claude = Agent::ClaudeCode.definition().hook.install;
        assert_eq!(
            claude,
            HookInstall {
                shape: HooksShape::HooksKey,
                windows_shell: WindowsHookShell::Posix,
                entries: &[
                    (
                        HookEvent::PreToolUse,
                        Some("mcp__forge__|^Agent$|^Task$"),
                        HookEntry::PreToolUse
                    ),
                    (HookEvent::SubagentStart, None, HookEntry::WorkerStart),
                    (HookEvent::SubagentStop, None, HookEntry::WorkerStop),
                    (HookEvent::Stop, None, HookEntry::Stop),
                ],
                keep_empty_hooks_on_uninstall: false,
            }
        );
        let agy = Agent::Antigravity.definition().hook.install;
        assert_eq!(
            agy,
            HookInstall {
                shape: HooksShape::TopLevelKey("forge-studio"),
                windows_shell: WindowsHookShell::Posix,
                entries: &[
                    (
                        HookEvent::PreToolUse,
                        Some("call_mcp_tool|mcp_forge_.*|invoke_subagent"),
                        HookEntry::PreToolUse
                    ),
                    (HookEvent::SessionStart, None, HookEntry::WorkerStart),
                    (HookEvent::Stop, None, HookEntry::Stop),
                ],
                keep_empty_hooks_on_uninstall: false,
            }
        );
        let codex = Agent::Codex.definition().hook.install;
        assert_eq!(
            codex,
            HookInstall {
                shape: HooksShape::HooksKey,
                windows_shell: WindowsHookShell::PowerShell,
                entries: &[
                    (
                        HookEvent::PreToolUse,
                        Some("mcp__forge__.*"),
                        HookEntry::PreToolUse
                    ),
                    (HookEvent::SubagentStart, None, HookEntry::WorkerStart),
                    (HookEvent::SubagentStop, None, HookEntry::WorkerStop),
                    (HookEvent::Stop, None, HookEntry::Stop),
                ],
                keep_empty_hooks_on_uninstall: true,
            }
        );
    }

    #[test]
    fn hook_input_tables_carry_field_names_worker_detection_and_required() {
        let claude = &Agent::ClaudeCode.definition().hook;
        assert_eq!(
            claude.input,
            HookInput {
                session_id: "session_id",
                root_session_id: None,
                agent_type: None,
                worker: WorkerDetection::AgentIdPresent,
                required: &[],
                tool_call: ToolCallShape::Flat {
                    dispatch_tools: &["Agent", "Task"],
                },
            }
        );
        assert_eq!(claude.worker_start, WorkerStartAssembly::Plain);
        assert_eq!(claude.session_params, SessionParamMerge::IntoInput);

        let agy = &Agent::Antigravity.definition().hook;
        assert_eq!(
            agy.input,
            HookInput {
                session_id: "conversationId",
                root_session_id: Some("rootConversationId"),
                agent_type: Some("TypeName"),
                worker: WorkerDetection::RootDiffersFromConversation,
                required: &[],
                tool_call: ToolCallShape::Nested {
                    mcp: CallToolFields {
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
            }
        );
        assert_eq!(agy.worker_start, WorkerStartAssembly::Plain);
        assert_eq!(agy.session_params, SessionParamMerge::ReplaceInput);

        let codex = &Agent::Codex.definition().hook;
        assert_eq!(
            codex.input,
            HookInput {
                session_id: "session_id",
                root_session_id: None,
                agent_type: None,
                worker: WorkerDetection::AgentIdPresent,
                required: &[
                    (
                        HookEntry::PreToolUse,
                        &["session_id", "tool_name"] as &'static [&'static str]
                    ),
                    (
                        HookEntry::WorkerStart,
                        &["session_id", "agent_id", "agent_type", "cwd"]
                    ),
                    (HookEntry::WorkerStop, &["session_id", "agent_id"]),
                    (HookEntry::Stop, &["session_id"]),
                ],
                tool_call: ToolCallShape::Flat {
                    dispatch_tools: &[],
                },
            }
        );
        assert_eq!(codex.worker_start, WorkerStartAssembly::Merged);
        assert_eq!(codex.session_params, SessionParamMerge::IntoInput);
    }

    #[test]
    fn required_field_names_are_all_documented_in_fields() {
        for agent in AGENTS {
            let hook = &agent.definition().hook;
            for (entry, names) in hook.input.required {
                for name in *names {
                    assert!(
                        hook.fields.iter().any(|spec| spec.name == *name),
                        "{agent:?} 入口 {entry:?} 必填字段 {name} 不在 fields 里"
                    );
                }
            }
        }
    }

    #[test]
    fn purposes_cover_exactly_the_mounted_entries() {
        for agent in AGENTS {
            let hook = agent.definition().hook;
            let mounted: Vec<HookEntry> = hook
                .install
                .entries
                .iter()
                .map(|(_, _, entry)| *entry)
                .collect();
            let documented: Vec<HookEntry> =
                hook.purposes.iter().map(|(entry, _)| *entry).collect();
            assert_eq!(
                documented, mounted,
                "{agent:?} 的 purposes 与挂载入口不一致"
            );
        }
    }

    #[test]
    fn hints_are_scoped_per_app() {
        let scopes = |agent: Agent| -> Vec<HintScope> {
            agent
                .definition()
                .install
                .hints
                .iter()
                .map(|(scope, _)| *scope)
                .collect()
        };
        assert_eq!(Agent::ClaudeCode.definition().install.hints, &[]);
        assert_eq!(
            scopes(Agent::Antigravity),
            vec![HintScope::Always, HintScope::Always]
        );
        assert_eq!(
            scopes(Agent::Codex),
            vec![
                HintScope::Always,
                HintScope::Always,
                HintScope::ProjectOnly,
                HintScope::ProjectOnly
            ]
        );
        assert_eq!(
            scopes(Agent::Pi),
            vec![HintScope::Always, HintScope::ProjectOnly]
        );
        assert_eq!(
            scopes(Agent::OpenCode),
            vec![HintScope::Always, HintScope::Always]
        );
    }

    #[test]
    fn codex_hints_pin_install_warning_texts() {
        let codex_hints = Agent::Codex.definition().install.hints;
        assert_eq!(
            codex_hints,
            &[
                (
                    HintScope::Always,
                    "提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。"
                ),
                (
                    HintScope::Always,
                    "提示：Codex 对本地/项目 hooks.json 按内容哈希做信任审查，请在 Codex 交互界面中执行一次 /hooks 确认信任。"
                ),
                (
                    HintScope::ProjectOnly,
                    "提示：项目级 .codex/config.toml 仅在 Codex 受信任项目中生效。"
                ),
                (
                    HintScope::ProjectOnly,
                    "提示：项目级 .agents/skills/ 与 Antigravity 项目级技能路径重合，请留意跨宿主覆盖冲突风险。"
                ),
            ]
        );
        let agy_hints = Agent::Antigravity.definition().install.hints;
        assert_eq!(
            agy_hints,
            &[
                (
                    HintScope::Always,
                    "提示：请在 Antigravity App 界面放行 forge 的 MCP 工具（App 侧权限不在本命令写入范围内）。"
                ),
                (
                    HintScope::Always,
                    "提示：全局与项目级同时定义同名服务 forge 时会冲突，先运行的服务占住名字。"
                ),
            ]
        );
    }

    #[test]
    fn expert_tool_maps_copy_existing_branch_tables() {
        let claude = Agent::ClaudeCode
            .definition()
            .install
            .expert_tool_map
            .entries;
        assert_eq!(
            claude,
            &[
                ("read", &["Read"] as &[&str]),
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
            ]
        );
        let agy = Agent::Antigravity
            .definition()
            .install
            .expert_tool_map
            .entries;
        assert_eq!(
            agy,
            &[
                ("read", &["read_file"] as &[&str]),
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
            ]
        );
        assert_eq!(
            Agent::Codex.definition().install.expert_tool_map.entries,
            &[] as &[(&str, &[&str])]
        );
        assert_eq!(
            Agent::OpenCode.definition().install.expert_tool_map.entries,
            &[] as &[(&str, &[&str])]
        );
        let pi = Agent::Pi.definition().install.expert_tool_map.entries;
        assert_eq!(
            pi,
            &[
                ("read", &["read"] as &[&str]),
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
            ]
        );
    }

    #[test]
    fn expert_file_shape_is_single_sourced() {
        let claude = Agent::ClaudeCode.definition().install.expert_file;
        let agy = Agent::Antigravity.definition().install.expert_file;
        let codex = Agent::Codex.definition().install.expert_file;
        let pi = Agent::Pi.definition().install.expert_file;
        let opencode = Agent::OpenCode.definition().install.expert_file;
        assert_eq!(
            claude,
            ExpertFileLayout {
                extension: "md",
                nested_file: None
            }
        );
        assert_eq!(
            agy,
            ExpertFileLayout {
                extension: "md",
                nested_file: Some("agent.md")
            }
        );
        assert_eq!(
            codex,
            ExpertFileLayout {
                extension: "toml",
                nested_file: None
            }
        );
        assert_eq!(
            pi,
            ExpertFileLayout {
                extension: "md",
                nested_file: None
            }
        );
        assert_eq!(
            opencode,
            ExpertFileLayout {
                extension: "md",
                nested_file: None
            }
        );
    }

    #[test]
    fn format_enums_carry_app_neutral_arms() {
        for agent in AGENTS {
            for scope in [Scope::User, Scope::Project] {
                let layout = agent.definition().install.layout(scope);
                match layout.mcp.format {
                    McpFormat::Registry
                    | McpFormat::JsonEntry
                    | McpFormat::JsonEntryWithEagerTools
                    | McpFormat::JsonEntryWithDirectExposure
                    | McpFormat::OpenCodeJson
                    | McpFormat::Toml => {}
                }
            }
            let install = &agent.definition().install;
            match install.expert {
                ExpertFormat::Markdown(MarkdownRules {
                    tools_inline: _,
                    extra_fields: _,
                    readonly_deny_actions: _,
                })
                | ExpertFormat::Toml(TomlRules {
                    readonly_sandbox_mode: _,
                    marker: _,
                }) => {}
            }
        }
        let agy_hook = Agent::Antigravity.definition().hook;
        let claude_hook = Agent::ClaudeCode.definition().hook;
        assert_eq!(
            agy_hook.envelope,
            HookEnvelope::Decision(DecisionTemplate { stop_pass: "stop" })
        );
        assert_eq!(
            claude_hook.envelope,
            HookEnvelope::HookSpecific(EnvelopeFill {
                pre_tool_use_event: "PreToolUse",
                worker_start_event: "SubagentStart",
            })
        );
    }

    #[test]
    fn hook_entry_neutral_metadata_covers_all_four_entries() {
        assert_eq!(
            HookEntry::ALL,
            [
                HookEntry::PreToolUse,
                HookEntry::WorkerStart,
                HookEntry::WorkerStop,
                HookEntry::Stop,
            ]
        );
        let keys: Vec<&str> = HookEntry::ALL.iter().map(HookEntry::key).collect();
        assert_eq!(
            keys,
            ["pre-tool-use", "worker-start", "worker-stop", "stop"]
        );
        let events: Vec<&str> = HookEntry::ALL.iter().map(HookEntry::event_name).collect();
        assert_eq!(
            events,
            ["PreToolUse", "SubagentStart", "SubagentStop", "Stop"]
        );
        let names: Vec<&str> = HookEntry::ALL.iter().map(HookEntry::display_name).collect();
        assert_eq!(
            names,
            ["工具调用前拦截", "子代理启动", "子代理结束", "主会话结束"]
        );
        let descriptions: Vec<&str> = HookEntry::ALL.iter().map(HookEntry::description).collect();
        assert_eq!(
            descriptions,
            [
                "拦截对 forge MCP 工具或派发工具的调用，注入会话上下文。",
                "在子代理或工作会话启动时向 forge 登记工作进程。",
                "在子代理结束时向 forge 注销对应工作进程。",
                "在主会话结束时向 forge 上报并等待放行裁决。",
            ]
        );
        for entry in HookEntry::ALL {
            assert_eq!(entry.matcher(), None);
        }
    }
}
