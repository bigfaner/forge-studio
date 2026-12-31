#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpertFormat {
    Markdown(MarkdownRules),
    Toml(TomlRules),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkdownRules {
    pub tools_inline: bool,
    pub extra_fields: &'static [(&'static str, &'static str)],
    pub readonly_deny_actions: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TomlRules {
    pub readonly_sandbox_mode: &'static str,
    pub marker: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpFormat {
    Registry,
    JsonEntry,
    JsonEntryWithEagerTools,
    JsonEntryWithDirectExposure,
    OpenCodeJson,
    Toml,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEnvelope {
    HookSpecific(EnvelopeFill),
    Decision(DecisionTemplate),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnvelopeFill {
    pub pre_tool_use_event: &'static str,
    pub worker_start_event: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecisionTemplate {
    pub stop_pass: &'static str,
}
