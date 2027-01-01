//! 资产渲染解释器：agent 应用无关正本里的占位符与 frontmatter 按定义分派渲染，
//! 格式差异全部经 `ExpertFormat` 臂与 `install.tools`、`expert_tool_map` 承载。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::definition::{AgentDefinition, ExpertFileLayout};
use crate::format::{ExpertFormat, MarkdownRules, TomlRules};

pub const MARKER: &str = "<!-- forge-studio:expert -->";

#[derive(Debug, PartialEq)]
pub enum RenderError {
    UnrecognizedPlaceholder(String),
    UnmappedTool(String),
    MalformedFrontmatter,
    UnsupportedFrontmatterField(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::UnrecognizedPlaceholder(p) => {
                write!(f, "正本里的占位符无法识别：{p}")
            }
            RenderError::UnmappedTool(t) => {
                write!(f, "正本里的工具名没有到该宿主的映射：{t}")
            }
            RenderError::MalformedFrontmatter => {
                write!(f, "正本缺少成对的 frontmatter 定界符")
            }
            RenderError::UnsupportedFrontmatterField(k) => {
                write!(f, "正本 frontmatter 里有不支持的字段：{k}")
            }
        }
    }
}

fn markdown_rules(definition: &AgentDefinition) -> Option<MarkdownRules> {
    match definition.install.expert {
        ExpertFormat::Markdown(rules) => Some(rules),
        ExpertFormat::Toml(_) => None,
    }
}

fn tool_name(definition: &AgentDefinition, tool: &str) -> String {
    format!("{}{tool}", definition.install.tools.mcp_prefix)
}

const FORGE_MCP_TOOLS: &[&str] = &[
    "add_tasks",
    "claim_task",
    "create_milestone",
    "create_roadmap",
    "create_schedule",
    "create_spec",
    "forge_dirs",
    "forge_resolve_path",
    "get_bug",
    "knowledge_browse",
    "knowledge_read",
    "knowledge_search",
    "list_bugs",
    "list_milestones",
    "list_roadmaps",
    "list_specs",
    "list_tasks",
    "move_milestone",
    "query_impl_checkpoints",
    "query_milestone",
    "query_roadmap",
    "query_spec",
    "query_task",
    "record_bug",
    "record_impl_checkpoint",
    "replace_spec_goals",
    "requeue_task",
    "resolve_bug",
    "restore_context",
    "review_task_ac",
    "stop_schedule",
    "stop_task_loop",
    "submit_task",
    "submit_triage",
    "task_stats",
    "transition_milestone",
    "transition_roadmap",
    "transition_spec",
    "transition_task",
    "update_bug",
    "update_milestone",
    "update_roadmap",
    "update_schedule",
    "update_spec",
    "update_task",
];

fn host_emits_mcp_tools(definition: &AgentDefinition) -> bool {
    let prefix = definition.install.tools.mcp_prefix;
    definition
        .install
        .expert_tool_map
        .entries
        .iter()
        .any(|(_, names)| names.iter().any(|name| name.starts_with(prefix)))
}

fn mapped_tool_names(definition: &AgentDefinition, tool: &str) -> Result<Vec<String>, RenderError> {
    if let Some((_, names)) = definition
        .install
        .expert_tool_map
        .entries
        .iter()
        .find(|(raw, _)| *raw == tool)
    {
        return Ok(names.iter().map(|name| (*name).to_string()).collect());
    }
    if FORGE_MCP_TOOLS.contains(&tool) {
        return Ok(if host_emits_mcp_tools(definition) {
            vec![tool_name(definition, tool)]
        } else {
            Vec::new()
        });
    }
    Err(RenderError::UnmappedTool(tool.to_string()))
}

#[must_use]
pub fn expert_mcp_allowlist(
    definition: &AgentDefinition,
    forge_home: &Path,
    expert_name: &str,
) -> Option<Vec<String>> {
    let canonical = crate::assets::EXPERTS
        .iter()
        .find(|(name, _)| *name == expert_name)
        .map(|(_, content)| (*content).to_owned())
        .or_else(|| crate::capabilities::read_expert(forge_home, expert_name).ok())?;
    let normalized = canonical.replace("\r\n", "\n");
    let (fields, _) = parse_expert_frontmatter(&normalized).ok()?;
    let prefix = definition.install.tools.mcp_prefix;
    let tools = fields
        .tools
        .into_iter()
        .map(|tool| {
            tool.strip_prefix(prefix)
                .or_else(|| tool.strip_prefix("mcp__forge__"))
                .or_else(|| tool.strip_prefix("mcp_forge_"))
                .unwrap_or(tool)
                .to_owned()
        })
        .collect();
    Some(tools)
}

pub fn render_expert_tools(
    definition: &AgentDefinition,
    tools: &[&str],
) -> Result<Option<String>, RenderError> {
    let Some(rules) = markdown_rules(definition) else {
        return Ok(None);
    };
    if definition.install.expert_tool_map.entries.is_empty() {
        return Ok(None);
    }
    let mut names: Vec<String> = Vec::new();
    for tool in tools {
        for name in mapped_tool_names(definition, tool)? {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    if names.is_empty() {
        return Ok(None);
    }
    Ok(Some(if rules.tools_inline {
        format!("tools: {}", names.join(", "))
    } else {
        format!(
            "tools:\n{}",
            names
                .iter()
                .map(|name| format!("  - {name}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    }))
}

pub(crate) struct ExpertFrontmatter<'a> {
    pub(crate) name: &'a str,
    pub(crate) description: &'a str,
    pub(crate) tools: Vec<&'a str>,
}

pub(crate) fn parse_expert_frontmatter(
    source: &str,
) -> Result<(ExpertFrontmatter<'_>, &str), RenderError> {
    let (frontmatter, body) =
        forge_infra::frontmatter::split(source).ok_or(RenderError::MalformedFrontmatter)?;
    let mut fields = ExpertFrontmatter {
        name: "",
        description: "",
        tools: Vec::new(),
    };
    let mut name: Option<&str> = None;
    let mut description: Option<&str> = None;
    for line in frontmatter.lines() {
        if let Some(item) = line.strip_prefix("  - ") {
            fields.tools.push(item.trim());
            continue;
        }
        let (key, value) = line
            .split_once(':')
            .ok_or(RenderError::MalformedFrontmatter)?;
        let value = value.trim();
        match key {
            "name" => name = Some(value),
            "description" => description = Some(value),
            "tools" => {
                fields
                    .tools
                    .extend(value.split(',').map(str::trim).filter(|t| !t.is_empty()));
            }
            _ => return Err(RenderError::UnsupportedFrontmatterField(key.to_string())),
        }
    }
    fields.name = name.ok_or(RenderError::MalformedFrontmatter)?;
    fields.description = description.ok_or(RenderError::MalformedFrontmatter)?;
    Ok((fields, body))
}

fn render_frontmatter_fields(
    definition: &AgentDefinition,
    rules: MarkdownRules,
    fields: &ExpertFrontmatter<'_>,
) -> Result<String, RenderError> {
    let mut out = format!(
        "---\nname: {}\ndescription: {}\n",
        fields.name, fields.description
    );
    if let Some(tools) = render_expert_tools(definition, &fields.tools)? {
        out.push_str(&tools);
        out.push('\n');
    }
    for (key, value) in rules.extra_fields {
        out.push_str(key);
        out.push_str(": ");
        out.push_str(value);
        out.push('\n');
    }
    if !rules.readonly_deny_actions.is_empty() && is_readonly_expert(&fields.tools) {
        out.push_str("permissions:\n");
        for action in rules.readonly_deny_actions {
            out.push_str("  - action: ");
            out.push_str(action);
            out.push_str("\n    resource: \"*\"\n    effect: deny\n");
        }
    }
    out.push_str("---\n");
    Ok(out)
}

pub(crate) fn is_readonly_expert(tools: &[&str]) -> bool {
    !tools
        .iter()
        .any(|tool| matches!(*tool, "write" | "edit" | "pwsh"))
}

fn strip_trailing_expert_marker(body: &str) -> String {
    let trimmed = body.trim_end_matches(['\r', '\n']);
    let Some(without_marker) = trimmed.strip_suffix(MARKER) else {
        return body.to_string();
    };
    let clean = without_marker.trim_end_matches(['\r', '\n']);
    if clean.is_empty() {
        String::new()
    } else {
        format!("{clean}\n")
    }
}

fn render_toml_expert(fields: &ExpertFrontmatter<'_>, body: &str, rules: TomlRules) -> String {
    let mut doc = toml_edit::DocumentMut::new();
    doc["name"] = toml_edit::value(fields.name);
    doc["description"] = toml_edit::value(fields.description);
    if is_readonly_expert(&fields.tools) {
        doc["sandbox_mode"] = toml_edit::value(rules.readonly_sandbox_mode);
    }
    doc["developer_instructions"] = toml_edit::value(strip_trailing_expert_marker(body));
    let mut out = doc.to_string();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(rules.marker);
    out.push('\n');
    out
}

pub fn render_expert(definition: &AgentDefinition, canonical: &str) -> Result<String, RenderError> {
    let (fields, body) = parse_expert_frontmatter(canonical)?;
    match definition.install.expert {
        ExpertFormat::Markdown(rules) => {
            let mut out = render_frontmatter_fields(definition, rules, &fields)?;
            out.push_str(body);
            if !body.trim_end().ends_with(MARKER) {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(MARKER);
                out.push('\n');
            }
            Ok(out)
        }
        ExpertFormat::Toml(rules) => Ok(render_toml_expert(&fields, body, rules)),
    }
}

pub(crate) fn has_disable_model_invocation(canonical: &str) -> bool {
    let Some((frontmatter, _)) = forge_infra::frontmatter::split(canonical) else {
        return false;
    };
    frontmatter.lines().any(|line| {
        line.split_once(':')
            .is_some_and(|(k, v)| k.trim() == "disable-model-invocation" && v.trim() == "true")
    })
}

pub fn render_skill_files(
    definition: &AgentDefinition,
    canonical: &str,
) -> Result<BTreeMap<PathBuf, String>, RenderError> {
    let mut files = BTreeMap::new();
    files.insert(
        PathBuf::from("SKILL.md"),
        render_method_text(definition, canonical)?,
    );
    if let ExpertFormat::Toml(_) = definition.install.expert
        && has_disable_model_invocation(canonical)
    {
        files.insert(
            PathBuf::from("agents/openai.yaml"),
            "policy:\n  allow_implicit_invocation: false\n".to_string(),
        );
    }
    Ok(files)
}

pub fn render_method_text(definition: &AgentDefinition, text: &str) -> Result<String, RenderError> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        let Some(end) = after_open.find("}}") else {
            return Err(RenderError::UnrecognizedPlaceholder(
                rest[start..].to_string(),
            ));
        };
        let placeholder = &rest[start..start + 2 + end + 2];
        let body = &after_open[..end];
        let replacement = if let Some(tool) = body.strip_prefix("tool:") {
            tool_name(definition, tool)
        } else if body == "ask" {
            definition.install.tools.ask.to_string()
        } else if body == "subagent" {
            definition.install.tools.dispatch.to_string()
        } else {
            return Err(RenderError::UnrecognizedPlaceholder(
                placeholder.to_string(),
            ));
        };
        out.push_str(&replacement);
        rest = &after_open[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

#[must_use]
pub fn expert_file(definition: &AgentDefinition, agents: &Path, name: &str) -> PathBuf {
    let ExpertFileLayout {
        extension,
        nested_file,
    } = definition.install.expert_file;
    match nested_file {
        Some(nested) => agents.join(name).join(nested),
        None => agents.join(format!("{name}.{extension}")),
    }
}

#[must_use]
pub fn marker_for(definition: &AgentDefinition) -> &'static str {
    match definition.install.expert {
        ExpertFormat::Markdown(_) => MARKER,
        ExpertFormat::Toml(rules) => rules.marker,
    }
}

pub(crate) fn normalize_external_expert(
    definition: &AgentDefinition,
    target_name: &str,
    raw: &str,
) -> Result<String, RenderError> {
    match definition.install.expert {
        ExpertFormat::Markdown(_) => normalize_markdown_expert(definition, target_name, raw),
        ExpertFormat::Toml(rules) => normalize_toml_expert(target_name, raw, rules),
    }
}

fn parse_indented_frontmatter_line(
    definition: &AgentDefinition,
    current_key: Option<&str>,
    trimmed: &str,
    tools: &mut Vec<String>,
    has_deny_effect: &mut bool,
) {
    match current_key {
        Some("tools") => {
            let item = trimmed.strip_prefix("- ").unwrap_or("").trim();
            if !item.is_empty() {
                push_reverse_mapped_tools(definition, item, tools);
            }
        }
        Some("permissions") => {
            let kv_line = trimmed.strip_prefix("- ").unwrap_or(trimmed);
            let Some((k, v)) = kv_line.split_once(':') else {
                return;
            };
            let v = v.trim().trim_matches(|c| c == '"' || c == '\'');
            if k.trim() == "effect" && v == "deny" {
                *has_deny_effect = true;
            }
        }
        _ => {}
    }
}

fn normalize_markdown_expert(
    definition: &AgentDefinition,
    target_name: &str,
    raw: &str,
) -> Result<String, RenderError> {
    let normalized = raw.replace("\r\n", "\n");
    let (frontmatter, body) =
        forge_infra::frontmatter::split(&normalized).ok_or(RenderError::MalformedFrontmatter)?;
    let rules = markdown_rules(definition);
    let mut description = String::new();
    let mut tools = Vec::new();
    let mut current_key: Option<&str> = None;
    let mut has_permissions = false;
    let mut has_deny_effect = false;
    for line in frontmatter.lines() {
        let trimmed = line.trim_start();
        if line.starts_with(char::is_whitespace) {
            parse_indented_frontmatter_line(
                definition,
                current_key,
                trimmed,
                &mut tools,
                &mut has_deny_effect,
            );
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        let (key, value) = line
            .split_once(':')
            .ok_or(RenderError::MalformedFrontmatter)?;
        let key = key.trim();
        let value = value.trim();
        current_key = Some(key);
        match key {
            "description" => value.clone_into(&mut description),
            "tools" => {
                for item in value.split(',').map(str::trim).filter(|t| !t.is_empty()) {
                    push_reverse_mapped_tools(definition, item, &mut tools);
                }
            }
            "permissions" => {
                has_permissions = true;
            }
            _ => {}
        }
    }
    let has_readonly_rules = rules.is_some_and(|r| !r.readonly_deny_actions.is_empty());
    if tools.is_empty() && (has_permissions || has_readonly_rules) {
        let fallback = if has_deny_effect {
            ["read", "grep", "glob"].as_slice()
        } else {
            ["read", "grep", "glob", "edit", "write", "pwsh"].as_slice()
        };
        tools.extend(fallback.iter().map(|s| (*s).to_owned()));
    }
    Ok(format_canonical_expert(
        target_name,
        &description,
        &tools,
        body,
    ))
}

fn normalize_toml_expert(
    target_name: &str,
    raw: &str,
    rules: TomlRules,
) -> Result<String, RenderError> {
    let doc = raw
        .parse::<toml_edit::DocumentMut>()
        .map_err(|_| RenderError::MalformedFrontmatter)?;
    let description = match doc.get("description") {
        Some(item) => item
            .as_str()
            .ok_or(RenderError::MalformedFrontmatter)?
            .to_owned(),
        None => String::new(),
    };
    let instructions = doc
        .get("developer_instructions")
        .and_then(|item| item.as_str())
        .ok_or(RenderError::MalformedFrontmatter)?;
    let is_readonly = match doc.get("sandbox_mode") {
        Some(item) => {
            let mode = item.as_str().ok_or(RenderError::MalformedFrontmatter)?;
            mode == rules.readonly_sandbox_mode
        }
        None => false,
    };
    let tools: Vec<String> = if is_readonly {
        ["read", "grep", "glob"]
            .into_iter()
            .map(str::to_owned)
            .collect()
    } else {
        ["read", "grep", "glob", "edit", "write", "pwsh"]
            .into_iter()
            .map(str::to_owned)
            .collect()
    };
    let body = strip_trailing_marker(instructions, rules.marker);
    let body = strip_trailing_expert_marker(&body);
    Ok(format_canonical_expert(
        target_name,
        &description,
        &tools,
        &body,
    ))
}

fn push_reverse_mapped_tools(definition: &AgentDefinition, host_tool: &str, out: &mut Vec<String>) {
    let entries = definition.install.expert_tool_map.entries;
    if let Some((canonical, _)) = entries
        .iter()
        .find(|(_, host_names)| host_names.contains(&host_tool))
    {
        if !out.iter().any(|existing| existing == canonical) {
            out.push((*canonical).to_owned());
        }
        return;
    }
    if entries.iter().any(|(canonical, _)| *canonical == host_tool)
        && !out.iter().any(|existing| existing == host_tool)
    {
        out.push(host_tool.to_owned());
    }
}

fn strip_trailing_marker(body: &str, marker: &str) -> String {
    let trimmed = body.trim_end_matches(['\r', '\n']);
    let Some(without_marker) = trimmed.strip_suffix(marker) else {
        return body.to_string();
    };
    let clean = without_marker.trim_end_matches(['\r', '\n']);
    if clean.is_empty() {
        String::new()
    } else {
        format!("{clean}\n")
    }
}

fn format_canonical_expert(
    target_name: &str,
    description: &str,
    tools: &[String],
    body: &str,
) -> String {
    let mut out = format!("---\nname: {target_name}\ndescription: {description}\n");
    if !tools.is_empty() {
        out.push_str("tools: ");
        out.push_str(&tools.join(", "));
        out.push('\n');
    }
    out.push_str("---\n");
    out.push_str(body);
    if !body.trim_end().ends_with(MARKER) {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(MARKER);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::Agent;

    fn rendered(agent: Agent, text: &str) -> String {
        render_method_text(agent.definition(), text).expect("正本占位符应可全部识别")
    }

    #[test]
    fn agy_forge_tools_are_mcp_forge_names() {
        assert_eq!(
            rendered(Agent::Antigravity, "调 {{tool:forge_dirs}} 查目录"),
            "调 mcp_forge_forge_dirs 查目录"
        );
    }

    #[test]
    fn agy_ask_is_ask_question() {
        assert_eq!(rendered(Agent::Antigravity, "{{ask}}"), "ask_question");
    }

    #[test]
    fn agy_subagent_is_invoke_subagent() {
        assert_eq!(
            rendered(Agent::Antigravity, "{{subagent}}"),
            "invoke_subagent"
        );
    }

    #[test]
    fn claude_code_tools_are_mcp_dunderforge_names() {
        assert_eq!(
            rendered(Agent::ClaudeCode, "{{tool:create_spec}}"),
            "mcp__forge__create_spec"
        );
        assert_eq!(rendered(Agent::ClaudeCode, "{{ask}}"), "AskUserQuestion");
        assert_eq!(rendered(Agent::ClaudeCode, "{{subagent}}"), "Task");
    }

    #[test]
    fn plain_text_passes_through() {
        let text = "没有占位符的一段话，含 { 单花括号。";
        assert_eq!(rendered(Agent::Antigravity, text), text);
    }

    #[test]
    fn multiple_placeholders_in_one_text() {
        assert_eq!(
            rendered(Agent::Antigravity, "先 {{tool:list_bugs}} 再 {{ask}}"),
            "先 mcp_forge_list_bugs 再 ask_question"
        );
    }

    #[test]
    fn unrecognized_placeholder_is_rejected() {
        assert!(matches!(
            render_method_text(Agent::Antigravity.definition(), "{{nope}}"),
            Err(RenderError::UnrecognizedPlaceholder(p)) if p == "{{nope}}"
        ));
    }

    #[test]
    fn unterminated_placeholder_is_rejected() {
        assert!(matches!(
            render_method_text(Agent::Antigravity.definition(), "{{tool:x"),
            Err(RenderError::UnrecognizedPlaceholder(_))
        ));
    }

    fn expert_tools(agent: Agent, tools: &[&str]) -> String {
        render_expert_tools(agent.definition(), tools)
            .expect("dsh 白名单工具名应可全部映射")
            .expect("非空清单应产出 tools 行")
    }

    #[test]
    fn agy_tools_are_yaml_block_array_one_item_per_line() {
        let rendered = expert_tools(Agent::Antigravity, &["edit", "write"]);
        assert!(rendered.starts_with("tools:\n"));
        assert!(rendered.lines().skip(1).all(|l| l.starts_with("  - ")));
    }

    #[test]
    fn agy_read_grep_glob_map_to_read_file() {
        assert_eq!(
            expert_tools(Agent::Antigravity, &["read", "grep", "glob"]),
            "tools:\n  - read_file"
        );
    }

    #[test]
    fn agy_edit_maps_to_edit_file() {
        assert_eq!(
            expert_tools(Agent::Antigravity, &["edit"]),
            "tools:\n  - edit_file"
        );
    }

    #[test]
    fn agy_write_maps_to_write_file() {
        assert_eq!(
            expert_tools(Agent::Antigravity, &["write"]),
            "tools:\n  - write_file"
        );
    }

    #[test]
    fn agy_pwsh_maps_to_run_command_and_manage_task() {
        assert_eq!(
            expert_tools(Agent::Antigravity, &["pwsh"]),
            "tools:\n  - run_command\n  - manage_task"
        );
    }

    #[test]
    fn agy_todo_write_is_dropped() {
        assert_eq!(
            expert_tools(Agent::Antigravity, &["read", "todo_write"]),
            "tools:\n  - read_file"
        );
    }

    #[test]
    fn agy_dedups_preserving_order() {
        assert_eq!(
            expert_tools(Agent::Antigravity, &["pwsh", "read", "pwsh"]),
            "tools:\n  - run_command\n  - manage_task\n  - read_file"
        );
    }

    #[test]
    fn agy_test_master_omits_tools_field() {
        assert_eq!(
            render_expert_tools(Agent::Antigravity.definition(), &["todo_write"])
                .expect("dsh 白名单工具名应可全部映射"),
            None
        );
    }

    #[test]
    fn claude_code_expert_tools_keep_existing_names() {
        assert_eq!(
            expert_tools(
                Agent::ClaudeCode,
                &[
                    "read",
                    "write",
                    "edit",
                    "grep",
                    "glob",
                    "pwsh",
                    "todo_write"
                ]
            ),
            "tools: Read, Write, Edit, Grep, Glob, Bash, TodoWrite"
        );
    }

    #[test]
    fn unmapped_tool_is_rejected() {
        assert!(matches!(
            render_expert_tools(Agent::Antigravity.definition(), &["nope"]),
            Err(RenderError::UnmappedTool(t)) if t == "nope"
        ));
    }

    #[test]
    fn claude_code_settlement_tools_map_to_mcp_forge_names() {
        assert_eq!(
            expert_tools(
                Agent::ClaudeCode,
                &["submit_task", "query_task", "task_stats", "list_tasks"]
            ),
            "tools: mcp__forge__submit_task, mcp__forge__query_task, mcp__forge__task_stats, mcp__forge__list_tasks"
        );
        assert_eq!(
            expert_tools(
                Agent::ClaudeCode,
                &["submit_triage", "get_bug", "list_bugs"]
            ),
            "tools: mcp__forge__submit_triage, mcp__forge__get_bug, mcp__forge__list_bugs"
        );
        assert_eq!(
            expert_tools(
                Agent::ClaudeCode,
                &[
                    "record_bug",
                    "resolve_bug",
                    "knowledge_search",
                    "knowledge_browse",
                    "knowledge_read"
                ]
            ),
            "tools: mcp__forge__record_bug, mcp__forge__resolve_bug, mcp__forge__knowledge_search, mcp__forge__knowledge_browse, mcp__forge__knowledge_read"
        );
    }

    #[test]
    fn agy_omits_forge_mcp_tools_from_agent_frontmatter() {
        for raw_tools in [
            "submit_task, query_task, task_stats, list_tasks",
            "submit_triage, get_bug, list_bugs",
            "record_bug, resolve_bug, knowledge_search, knowledge_browse, knowledge_read",
        ] {
            let rendered = render_expert(Agent::Antigravity.definition(), &canonical(raw_tools))
                .expect("渲染应成功");
            assert!(!rendered.contains("tools:"), "纯 MCP 工具不应输出 tools 行");
            assert!(!rendered.contains("mcp_"), "frontmatter 不应含 mcp_ 项");
        }
        let mixed = expert_tools(Agent::Antigravity, &["read", "submit_task", "query_task"]);
        assert_eq!(mixed, "tools:\n  - read_file");
        assert!(!mixed.contains("mcp_"));
    }

    const EXPERT_BODY: &str = "\n你是架构专家。\n\n## 职责\n\n- 审视分层与依赖方向。\n\n## 边界\n\n- 最小必要。\n\n## 信条\n\n好的架构让每一次迭代都比上一次更便宜。\n\n<!-- forge-studio:expert -->\n";

    fn canonical(tools: &str) -> String {
        let tools_line = if tools.is_empty() {
            String::new()
        } else {
            format!("\ntools: {tools}")
        };
        format!("---\nname: architect\ndescription: 架构专家。{tools_line}\n---{EXPERT_BODY}")
    }

    fn agy_rendered(canonical: &str) -> String {
        render_expert(Agent::Antigravity.definition(), canonical)
            .expect("正本 frontmatter 应可解析")
    }

    fn agy_frontmatter_of(canonical: &str) -> String {
        let rendered = agy_rendered(canonical);
        let delimiter = "\n---\n";
        let end = rendered
            .find(delimiter)
            .expect("渲染产物应含 frontmatter 定界符")
            + delimiter.len();
        rendered[..end].to_string()
    }

    #[test]
    fn agy_sets_subagent_true() {
        assert!(agy_frontmatter_of(&canonical("read")).contains("subagent: true\n"));
    }

    #[test]
    fn agy_sets_main_agent_false() {
        assert!(agy_frontmatter_of(&canonical("read")).contains("mainAgent: false\n"));
    }

    #[test]
    fn agy_sets_model_inherit() {
        assert!(agy_frontmatter_of(&canonical("read")).contains("model: inherit\n"));
    }

    #[test]
    fn agy_sets_command_execution_policy_sandbox() {
        assert!(
            agy_frontmatter_of(&canonical("read")).contains("commandExecutionPolicy: sandbox\n")
        );
    }

    #[test]
    fn agy_omits_inherit_fields() {
        let rendered = agy_rendered(&canonical("read"));
        assert!(!rendered.contains("inheritMcp"));
        assert!(!rendered.contains("inheritCustomizations"));
    }

    #[test]
    fn agy_body_is_copied_verbatim() {
        let canonical = canonical("read");
        let rendered = agy_rendered(&canonical);
        let fm = agy_frontmatter_of(&canonical);
        assert_eq!(rendered, format!("{fm}{}", &EXPERT_BODY[1..]));
        assert!(rendered.contains("## 职责\n\n- 审视分层与依赖方向。"));
        assert!(rendered.contains("## 边界\n\n- 最小必要。"));
        assert!(rendered.contains("## 信条\n\n好的架构让每一次迭代都比上一次更便宜。"));
    }

    #[test]
    fn agy_keeps_trailing_marker() {
        assert!(agy_rendered(&canonical("read")).ends_with("<!-- forge-studio:expert -->\n"));
    }

    #[test]
    fn markdown_appends_marker_when_canonical_lacks_it() {
        let canonical = "---\nname: architect\ndescription: 架构专家。\n---\n正文。\n";
        let rendered = agy_rendered(canonical);
        assert!(rendered.ends_with("正文。\n<!-- forge-studio:expert -->\n"));
        assert_eq!(rendered.matches(MARKER).count(), 1);
    }

    #[test]
    fn markdown_appends_marker_when_body_lacks_trailing_newline() {
        let canonical = "---\nname: architect\ndescription: 架构专家。\n---\n正文。";
        let rendered = agy_rendered(canonical);
        assert!(rendered.ends_with("正文。\n<!-- forge-studio:expert -->\n"));
    }

    #[test]
    fn markdown_does_not_duplicate_existing_marker() {
        let rendered = agy_rendered(&canonical("read"));
        assert_eq!(rendered.matches(MARKER).count(), 1);
    }

    #[test]
    fn agy_omits_tools_field_when_canonical_has_none() {
        let rendered = agy_rendered(&canonical(""));
        assert!(!rendered.contains("tools:"));
    }

    #[test]
    fn agy_reads_block_style_canonical_tools() {
        let canonical = "---\nname: architect\ndescription: 架构专家。\ntools:\n  - read\n  - pwsh\n---\n正文。\n";
        let rendered = agy_rendered(canonical);
        assert!(rendered.contains("tools:\n  - read_file\n  - run_command\n  - manage_task\n"));
    }

    #[test]
    fn claude_code_frontmatter_reproduces_existing_form() {
        let rendered = render_expert(
            Agent::ClaudeCode.definition(),
            &canonical("read, write, edit, grep, glob, pwsh, todo_write"),
        )
        .expect("正本 frontmatter 应可解析");
        assert_eq!(
            rendered,
            format!(
                "---\nname: architect\ndescription: 架构专家。\ntools: Read, Write, Edit, Grep, Glob, Bash, TodoWrite\n---{EXPERT_BODY}"
            )
        );
    }

    #[test]
    fn claude_code_omits_tools_field_for_test_master_shape() {
        let rendered = render_expert(Agent::ClaudeCode.definition(), &canonical(""))
            .expect("正本 frontmatter 应可解析");
        assert!(rendered.starts_with("---\nname: architect\ndescription: 架构专家。\n---\n"));
    }

    #[test]
    fn missing_frontmatter_is_rejected() {
        assert!(matches!(
            render_expert(Agent::Antigravity.definition(), "没有 frontmatter 的正文"),
            Err(RenderError::MalformedFrontmatter)
        ));
    }

    #[test]
    fn missing_name_or_description_is_rejected() {
        assert!(matches!(
            render_expert(
                Agent::Antigravity.definition(),
                "---\ntools: read\n---\n正文\n"
            ),
            Err(RenderError::MalformedFrontmatter)
        ));
    }

    #[test]
    fn unterminated_frontmatter_is_rejected() {
        assert!(matches!(
            render_expert(Agent::Antigravity.definition(), "---\nname: architect\n"),
            Err(RenderError::MalformedFrontmatter)
        ));
    }

    #[test]
    fn unknown_frontmatter_field_is_rejected() {
        assert!(matches!(
            render_expert(Agent::Antigravity.definition(), "---\nname: architect\ndescription: d\ninheritMcp: true\n---\n正文\n"),
            Err(RenderError::UnsupportedFrontmatterField(k)) if k == "inheritMcp"
        ));
    }

    #[test]
    fn codex_placeholders_map_to_codex_names() {
        assert_eq!(
            rendered(Agent::Codex, "{{tool:create_spec}}"),
            "mcp__forge__create_spec"
        );
        assert_eq!(rendered(Agent::Codex, "{{ask}}"), "request_user_input");
        assert_eq!(rendered(Agent::Codex, "{{subagent}}"), "spawn_agent");
    }

    #[test]
    fn codex_render_skill_files_generates_openai_yaml_only_when_disabled() {
        let disabled =
            "---\nname: grilling\ndescription: d\ndisable-model-invocation: true\n---\n正文。\n";
        let codex_files =
            render_skill_files(Agent::Codex.definition(), disabled).expect("渲染应成功");
        assert_eq!(codex_files.len(), 2);
        assert_eq!(
            codex_files
                .get(&PathBuf::from("SKILL.md"))
                .map(String::as_str),
            Some(disabled)
        );
        assert_eq!(
            codex_files
                .get(&PathBuf::from("agents/openai.yaml"))
                .map(String::as_str),
            Some("policy:\n  allow_implicit_invocation: false\n")
        );

        let body_mentions_only = "---\nname: to-spec\ndescription: d\n---\n正文里提到 disable-model-invocation: true。\n";
        let no_yaml =
            render_skill_files(Agent::Codex.definition(), body_mentions_only).expect("渲染应成功");
        assert_eq!(no_yaml.len(), 1);
        assert!(no_yaml.contains_key(&PathBuf::from("SKILL.md")));

        for other in [Agent::ClaudeCode, Agent::Antigravity] {
            let other_files = render_skill_files(other.definition(), disabled).expect("渲染应成功");
            assert_eq!(other_files.len(), 1);
            assert!(other_files.contains_key(&PathBuf::from("SKILL.md")));
        }
    }

    #[test]
    fn codex_render_expert_tools_returns_none() {
        assert_eq!(
            render_expert_tools(Agent::Codex.definition(), &["read", "write", "pwsh"])
                .expect("不应报错"),
            None
        );
    }

    #[test]
    fn codex_render_expert_escapes_backslashes_and_triple_quotes() {
        let source = "---\nname: architect\ndescription: 描述含\"引号\"与\\反斜杠\ntools: read, write\n---\n\n路径 C:\\Users\\test\\file\n代码块：\n\"\"\"python\nprint('hi')\n\"\"\"\n<!-- forge-studio:expert -->\n";
        let rendered = render_expert(Agent::Codex.definition(), source).expect("Codex 渲染应成功");
        assert!(rendered.ends_with("# forge-studio:expert\n"));
        let doc: toml_edit::DocumentMut = rendered.parse().expect("产物必须是合法 TOML");
        assert_eq!(doc["name"].as_str(), Some("architect"));
        assert_eq!(
            doc["description"].as_str(),
            Some("描述含\"引号\"与\\反斜杠")
        );
        assert!(doc.get("sandbox_mode").is_none());
        assert_eq!(
            doc["developer_instructions"].as_str(),
            Some("\n路径 C:\\Users\\test\\file\n代码块：\n\"\"\"python\nprint('hi')\n\"\"\"\n")
        );
    }

    #[test]
    fn codex_render_expert_sets_sandbox_mode_for_readonly_only() {
        for tools in ["", "read, grep, glob"] {
            let rendered =
                render_expert(Agent::Codex.definition(), &canonical(tools)).expect("渲染应成功");
            let doc: toml_edit::DocumentMut = rendered.parse().expect("合法 TOML");
            assert_eq!(doc["sandbox_mode"].as_str(), Some("read-only"));
        }
        for tools in ["read, write", "read, edit", "read, pwsh"] {
            let rendered =
                render_expert(Agent::Codex.definition(), &canonical(tools)).expect("渲染应成功");
            let doc: toml_edit::DocumentMut = rendered.parse().expect("合法 TOML");
            assert!(doc.get("sandbox_mode").is_none());
        }
    }

    #[test]
    fn expert_file_follows_layout_extension_and_nesting() {
        let agents = Path::new("Z:\\agents");
        assert_eq!(
            expert_file(Agent::ClaudeCode.definition(), agents, "architect"),
            agents.join("architect.md")
        );
        assert_eq!(
            expert_file(Agent::Antigravity.definition(), agents, "architect"),
            agents.join("architect").join("agent.md")
        );
        assert_eq!(
            expert_file(Agent::Codex.definition(), agents, "architect"),
            agents.join("architect.toml")
        );
    }

    #[test]
    fn marker_for_selects_marker_by_format_arm() {
        assert_eq!(marker_for(Agent::ClaudeCode.definition()), MARKER);
        assert_eq!(marker_for(Agent::Antigravity.definition()), MARKER);
        assert_eq!(
            marker_for(Agent::Codex.definition()),
            "# forge-studio:expert"
        );
    }

    #[test]
    fn normalize_external_expert_handles_claude_markdown() {
        let raw = "---\nname: OldName\ndescription: 审阅代码\ntools: Read, Edit, Bash, WebSearch\nmodel: sonnet\n---\n\n请审阅。\n";
        let canonical = normalize_external_expert(Agent::ClaudeCode.definition(), "reviewer", raw)
            .expect("规整应成功");
        assert!(canonical.starts_with(
            "---\nname: reviewer\ndescription: 审阅代码\ntools: read, edit, pwsh\n---\n"
        ));
        assert!(!canonical.contains("model:"));
        assert!(!canonical.contains("WebSearch"));
        assert!(canonical.ends_with("<!-- forge-studio:expert -->\n"));
        render_expert(Agent::ClaudeCode.definition(), &canonical).expect("应可再渲染");
    }

    #[test]
    fn normalize_external_expert_handles_antigravity_block_tools_and_extra_fields() {
        let raw = "---\nname: old\ndescription: 架构师\ntools:\n  - read_file\n  - run_command\n  - manage_task\nsubagent: true\nmainAgent: false\nmodel: inherit\ncommandExecutionPolicy: sandbox\n---\n\n正文。\n";
        let canonical =
            normalize_external_expert(Agent::Antigravity.definition(), "arch-custom", raw)
                .expect("规整应成功");
        assert!(canonical.contains("name: arch-custom\n"));
        assert!(canonical.contains("tools: read, pwsh\n"));
        assert!(!canonical.contains("subagent:"));
        assert!(!canonical.contains("commandExecutionPolicy:"));
        assert!(canonical.ends_with("<!-- forge-studio:expert -->\n"));
        for agent in &crate::AGENTS {
            render_expert(agent.definition(), &canonical).expect("所有 Agent 均应可再渲染");
        }
    }

    #[test]
    fn normalize_external_expert_handles_codex_toml_readonly_and_writable() {
        let readonly_toml = r#"
name = "ro"
description = "只读审阅"
sandbox_mode = "read-only"
developer_instructions = "只读正文。\n"
"#;
        let readonly_canonical =
            normalize_external_expert(Agent::Codex.definition(), "ro-expert", readonly_toml)
                .expect("只读 TOML 应规整成功");
        assert!(readonly_canonical.contains("tools: read, grep, glob\n"));
        assert!(readonly_canonical.ends_with("<!-- forge-studio:expert -->\n"));
        let readonly_rendered =
            render_expert(Agent::Codex.definition(), &readonly_canonical).expect("应可再渲染");
        let readonly_doc: toml_edit::DocumentMut = readonly_rendered.parse().expect("合法 TOML");
        assert_eq!(readonly_doc["sandbox_mode"].as_str(), Some("read-only"));
        assert!(readonly_rendered.ends_with("# forge-studio:expert\n"));

        let writable_toml = r#"
name = "rw"
description = "读写开发"
developer_instructions = "开发正文。\n"
# forge-studio:expert
"#;
        let writable_canonical =
            normalize_external_expert(Agent::Codex.definition(), "rw-expert", writable_toml)
                .expect("读写 TOML 应规整成功");
        assert!(writable_canonical.contains("tools: read, grep, glob, edit, write, pwsh\n"));
        let writable_rendered =
            render_expert(Agent::Codex.definition(), &writable_canonical).expect("应可再渲染");
        let writable_doc: toml_edit::DocumentMut = writable_rendered.parse().expect("合法 TOML");
        assert!(writable_doc.get("sandbox_mode").is_none());
    }

    #[test]
    fn normalize_external_expert_rejects_corrupt_inputs() {
        assert_eq!(
            normalize_external_expert(Agent::ClaudeCode.definition(), "bad", "no frontmatter"),
            Err(RenderError::MalformedFrontmatter)
        );
        assert_eq!(
            normalize_external_expert(
                Agent::Antigravity.definition(),
                "bad",
                "---\nname: x\nunclosed"
            ),
            Err(RenderError::MalformedFrontmatter)
        );
        assert_eq!(
            normalize_external_expert(Agent::Codex.definition(), "bad", "not = [valid toml"),
            Err(RenderError::MalformedFrontmatter)
        );
        assert_eq!(
            normalize_external_expert(
                Agent::Codex.definition(),
                "bad",
                "name = \"only-name\"\ndescription = \"missing instructions\"\n"
            ),
            Err(RenderError::MalformedFrontmatter)
        );
    }

    #[test]
    fn expert_mcp_allowlist_covers_builtin_and_custom_experts() {
        let dir =
            std::env::temp_dir().join(format!("forge-agents-allowlist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let custom_dir = dir.join("capabilities").join("experts");
        std::fs::create_dir_all(&custom_dir).expect("create custom experts dir");
        std::fs::write(
            custom_dir.join("custom-auditor.md"),
            "---\nname: custom-auditor\ndescription: 自定义审计员\ntools: read, query_spec, mcp__forge__list_tasks\n---\n正文。\n",
        )
        .expect("write custom expert");

        let ac_tools = expert_mcp_allowlist(Agent::ClaudeCode.definition(), &dir, "ac-auditor")
            .expect("ac-auditor should exist");
        assert!(ac_tools.contains(&"query_spec".to_owned()));
        assert!(ac_tools.contains(&"forge_resolve_path".to_owned()));
        assert!(ac_tools.contains(&"submit_task".to_owned()));

        let master_tools =
            expert_mcp_allowlist(Agent::Antigravity.definition(), &dir, "test-master")
                .expect("test-master should exist");
        assert!(master_tools.contains(&"query_spec".to_owned()));
        assert!(master_tools.contains(&"submit_task".to_owned()));
        assert!(master_tools.contains(&"list_tasks".to_owned()));

        let custom_tools = expert_mcp_allowlist(Agent::Codex.definition(), &dir, "custom-auditor")
            .expect("custom expert should be loaded");
        assert_eq!(custom_tools, vec!["read", "query_spec", "list_tasks"]);

        assert_eq!(
            expert_mcp_allowlist(Agent::ClaudeCode.definition(), &dir, "non-existent"),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn render_expert_accepts_crlf_frontmatter() {
        let crlf_canonical = "---\r\nname: win-expert\r\ndescription: Windows CRLF 正本\r\ntools: read, grep\r\n---\r\n正文第一行。\r\n";
        let codex = render_expert(Agent::Codex.definition(), crlf_canonical)
            .expect("Codex 渲染应支持 CRLF frontmatter");
        let doc: toml_edit::DocumentMut = codex.parse().expect("合法 TOML");
        assert_eq!(doc["name"].as_str(), Some("win-expert"));
        assert_eq!(doc["description"].as_str(), Some("Windows CRLF 正本"));

        let claude = render_expert(Agent::ClaudeCode.definition(), crlf_canonical)
            .expect("Claude 渲染应支持 CRLF frontmatter");
        assert!(claude.contains("name: win-expert\n"));
        assert!(claude.contains("正文第一行。"));
    }

    #[test]
    fn opencode_renders_readonly_permissions_and_normalizes_both_ways() {
        let readonly_canonical = "---\nname: ro-oc\ndescription: 只读 OpenCode 专家\ntools: read, grep, glob\n---\n只读正文。\n";
        let readonly_rendered = render_expert(Agent::OpenCode.definition(), readonly_canonical)
            .expect("OpenCode 只读渲染应成功");
        assert!(!readonly_rendered.contains("tools:"));
        assert!(readonly_rendered.contains("mode: subagent\n"));
        assert!(readonly_rendered.contains(
            "permissions:\n  - action: edit\n    resource: \"*\"\n    effect: deny\n  - action: write\n    resource: \"*\"\n    effect: deny\n  - action: patch\n    resource: \"*\"\n    effect: deny\n  - action: shell\n    resource: \"*\"\n    effect: deny\n"
        ));

        let readonly_normalized =
            normalize_external_expert(Agent::OpenCode.definition(), "ro-oc", &readonly_rendered)
                .expect("OpenCode 只读逆向规整应成功");
        assert!(readonly_normalized.contains("tools: read, grep, glob\n"));

        let writable_canonical = "---\nname: rw-oc\ndescription: 可写 OpenCode 专家\ntools: read, grep, glob, edit, write, pwsh\n---\n可写正文。\n";
        let writable_rendered = render_expert(Agent::OpenCode.definition(), writable_canonical)
            .expect("OpenCode 可写渲染应成功");
        assert!(!writable_rendered.contains("tools:"));
        assert!(writable_rendered.contains("mode: subagent\n"));
        assert!(!writable_rendered.contains("permissions:"));

        let writable_normalized =
            normalize_external_expert(Agent::OpenCode.definition(), "rw-oc", &writable_rendered)
                .expect("OpenCode 可写逆向规整应成功");
        assert!(writable_normalized.contains("tools: read, grep, glob, edit, write, pwsh\n"));
    }
}
