mod agents;
mod definition;
pub mod envelope;
mod format;
pub mod hooks_config;
mod layout;
pub mod normalize;
pub mod probe;
pub mod render;

pub use definition::{
    AGENTS, Agent, AgentDefinition, CallToolFields, ExpertFileLayout, ExpertToolMap, HintScope,
    HookDefinition, HookEntry, HookEvent, HookInput, HookInstall, HooksShape, Identity,
    InstallDefinition, SessionParamMerge, ToolCallShape, ToolNames, WorkerDetection,
    WorkerStartAssembly, agent_index, from_session_prefix,
};
pub use envelope::HookOutcome;
pub use format::{
    DecisionTemplate, EnvelopeFill, ExpertFormat, HookEnvelope, MarkdownRules, McpFormat, TomlRules,
};
pub use hooks_config::{Outcome, install, uninstall, validate};
pub use layout::{DuplicatePolicy, Layout, McpConfig, RelPath, Scope};
pub use normalize::{
    EntryKind, NormalizeError, NormalizedInput, SessionCtx, StopInput, ToolCall, normalize,
};
pub use probe::{agents_dir, is_expert_file_installed};
pub use render::{
    MARKER, RenderError, expert_file, marker_for, render_expert, render_expert_tools,
    render_method_text, render_skill_files,
};
