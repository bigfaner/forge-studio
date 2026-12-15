//! 占位符适配表与渲染：宿主无关正本里的占位符按宿主映射为方法文本。
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "消费方（block/skill/expert 的宿主渲染接线）由同一 spec 的后续任务接入"
    )
)]

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Host {
    ClaudeCode,
    Antigravity,
}

#[derive(Debug, PartialEq)]
pub(crate) enum RenderError {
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

fn tool_name(host: Host, tool: &str) -> String {
    match host {
        Host::ClaudeCode => format!("mcp__forge__{tool}"),
        Host::Antigravity => format!("mcp_forge_{tool}"),
    }
}

fn ask_name(host: Host) -> &'static str {
    match host {
        Host::ClaudeCode => "AskUserQuestion",
        Host::Antigravity => "ask_question",
    }
}

fn subagent_name(host: Host) -> &'static str {
    match host {
        Host::ClaudeCode => "Task",
        Host::Antigravity => "invoke_subagent",
    }
}

fn expert_tool_name(host: Host, tool: &str) -> Result<Vec<String>, RenderError> {
    let name = |n: &'static str| Ok(vec![n.to_string()]);
    match host {
        Host::ClaudeCode => match tool {
            "read" => name("Read"),
            "grep" => name("Grep"),
            "glob" => name("Glob"),
            "edit" => name("Edit"),
            "write" => name("Write"),
            "pwsh" => name("Bash"),
            "todo_write" => name("TodoWrite"),
            "job_list" | "job_output" | "job_kill" => Ok(vec![]),
            "submit_task" => name("mcp__forge__submit_task"),
            "query_task" => name("mcp__forge__query_task"),
            "task_stats" => name("mcp__forge__task_stats"),
            "list_tasks" => name("mcp__forge__list_tasks"),
            "submit_triage" => name("mcp__forge__submit_triage"),
            "get_bug" => name("mcp__forge__get_bug"),
            "list_bugs" => name("mcp__forge__list_bugs"),
            "record_bug" => name("mcp__forge__record_bug"),
            "resolve_bug" => name("mcp__forge__resolve_bug"),
            "knowledge_search" => name("mcp__forge__knowledge_search"),
            "knowledge_browse" => name("mcp__forge__knowledge_browse"),
            "knowledge_read" => name("mcp__forge__knowledge_read"),
            _ => Err(RenderError::UnmappedTool(tool.to_string())),
        },
        Host::Antigravity => match tool {
            "read" | "grep" | "glob" => name("read_file"),
            "edit" => name("edit_file"),
            "write" => name("write_file"),
            "pwsh" => Ok(vec!["run_command".to_string(), "manage_task".to_string()]),
            "todo_write" | "job_list" | "job_output" | "job_kill" => Ok(vec![]),
            "submit_task" | "query_task" | "task_stats" | "list_tasks" | "submit_triage"
            | "get_bug" | "list_bugs" | "record_bug" | "resolve_bug" | "knowledge_search"
            | "knowledge_browse" | "knowledge_read" => Ok(vec![tool_name(host, tool)]),
            _ => Err(RenderError::UnmappedTool(tool.to_string())),
        },
    }
}

pub(crate) fn render_expert_tools(
    host: Host,
    tools: &[&str],
) -> Result<Option<String>, RenderError> {
    let mut names: Vec<String> = Vec::new();
    for tool in tools {
        for name in expert_tool_name(host, tool)? {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    if names.is_empty() {
        return Ok(None);
    }
    Ok(Some(match host {
        Host::ClaudeCode => format!("tools: {}", names.join(", ")),
        Host::Antigravity => format!(
            "tools:\n{}",
            names
                .iter()
                .map(|name| format!("  - {name}"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    }))
}

struct ExpertFrontmatter<'a> {
    name: &'a str,
    description: &'a str,
    tools: Vec<&'a str>,
}

fn parse_expert_frontmatter(source: &str) -> Result<(ExpertFrontmatter<'_>, &str), RenderError> {
    let rest = source
        .strip_prefix("---\n")
        .ok_or(RenderError::MalformedFrontmatter)?;
    let (frontmatter, body) = split_at_closing_delimiter(rest)?;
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

fn split_at_closing_delimiter(rest: &str) -> Result<(&str, &str), RenderError> {
    if let Some((frontmatter, body)) = rest.split_once("\n---\n") {
        return Ok((frontmatter, body));
    }
    match rest.strip_suffix("\n---") {
        Some(frontmatter) => Ok((frontmatter, "")),
        None => Err(RenderError::MalformedFrontmatter),
    }
}

fn render_frontmatter_fields(host: Host, fields: &ExpertFrontmatter<'_>) -> String {
    let mut out = format!(
        "---\nname: {}\ndescription: {}\n",
        fields.name, fields.description
    );
    if let Ok(Some(tools)) = render_expert_tools(host, &fields.tools) {
        out.push_str(&tools);
        out.push('\n');
    }
    if host == Host::Antigravity {
        out.push_str("subagent: true\n");
        out.push_str("mainAgent: false\n");
        out.push_str("model: inherit\n");
        out.push_str("commandExecutionPolicy: sandbox\n");
    }
    out.push_str("---\n");
    out
}

pub(crate) fn render_expert(host: Host, canonical: &str) -> Result<String, RenderError> {
    let (fields, body) = parse_expert_frontmatter(canonical)?;
    let mut out = render_frontmatter_fields(host, &fields);
    out.push_str(body);
    Ok(out)
}

pub(crate) fn render_method_text(host: Host, text: &str) -> Result<String, RenderError> {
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
            tool_name(host, tool)
        } else if body == "ask" {
            ask_name(host).to_string()
        } else if body == "subagent" {
            subagent_name(host).to_string()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(host: Host, text: &str) -> String {
        render_method_text(host, text).expect("正本占位符应可全部识别")
    }

    #[test]
    fn agy_forge_tools_are_mcp_forge_names() {
        assert_eq!(
            rendered(Host::Antigravity, "调 {{tool:forge_dirs}} 查目录"),
            "调 mcp_forge_forge_dirs 查目录"
        );
    }

    #[test]
    fn agy_ask_is_ask_question() {
        assert_eq!(rendered(Host::Antigravity, "{{ask}}"), "ask_question");
    }

    #[test]
    fn agy_subagent_is_invoke_subagent() {
        assert_eq!(
            rendered(Host::Antigravity, "{{subagent}}"),
            "invoke_subagent"
        );
    }

    #[test]
    fn claude_code_tools_are_mcp_dunderforge_names() {
        assert_eq!(
            rendered(Host::ClaudeCode, "{{tool:create_spec}}"),
            "mcp__forge__create_spec"
        );
        assert_eq!(rendered(Host::ClaudeCode, "{{ask}}"), "AskUserQuestion");
        assert_eq!(rendered(Host::ClaudeCode, "{{subagent}}"), "Task");
    }

    #[test]
    fn plain_text_passes_through() {
        let text = "没有占位符的一段话，含 { 单花括号。";
        assert_eq!(rendered(Host::Antigravity, text), text);
    }

    #[test]
    fn multiple_placeholders_in_one_text() {
        assert_eq!(
            rendered(Host::Antigravity, "先 {{tool:list_bugs}} 再 {{ask}}"),
            "先 mcp_forge_list_bugs 再 ask_question"
        );
    }

    #[test]
    fn unrecognized_placeholder_is_rejected() {
        assert!(matches!(
            render_method_text(Host::Antigravity, "{{nope}}"),
            Err(RenderError::UnrecognizedPlaceholder(p)) if p == "{{nope}}"
        ));
    }

    #[test]
    fn unterminated_placeholder_is_rejected() {
        assert!(matches!(
            render_method_text(Host::Antigravity, "{{tool:x"),
            Err(RenderError::UnrecognizedPlaceholder(_))
        ));
    }

    fn expert_tools(host: Host, tools: &[&str]) -> String {
        render_expert_tools(host, tools)
            .expect("dsh 白名单工具名应可全部映射")
            .expect("非空清单应产出 tools 行")
    }

    #[test]
    fn agy_tools_are_yaml_block_array_one_item_per_line() {
        let rendered = expert_tools(Host::Antigravity, &["edit", "write"]);
        assert!(rendered.starts_with("tools:\n"));
        assert!(rendered.lines().skip(1).all(|l| l.starts_with("  - ")));
    }

    #[test]
    fn agy_read_grep_glob_map_to_read_file() {
        assert_eq!(
            expert_tools(Host::Antigravity, &["read", "grep", "glob"]),
            "tools:\n  - read_file"
        );
    }

    #[test]
    fn agy_edit_maps_to_edit_file() {
        assert_eq!(
            expert_tools(Host::Antigravity, &["edit"]),
            "tools:\n  - edit_file"
        );
    }

    #[test]
    fn agy_write_maps_to_write_file() {
        assert_eq!(
            expert_tools(Host::Antigravity, &["write"]),
            "tools:\n  - write_file"
        );
    }

    #[test]
    fn agy_pwsh_maps_to_run_command_and_manage_task() {
        assert_eq!(
            expert_tools(Host::Antigravity, &["pwsh"]),
            "tools:\n  - run_command\n  - manage_task"
        );
    }

    #[test]
    fn agy_todo_write_is_dropped() {
        assert_eq!(
            expert_tools(Host::Antigravity, &["read", "todo_write"]),
            "tools:\n  - read_file"
        );
    }

    #[test]
    fn agy_dedups_preserving_order() {
        assert_eq!(
            expert_tools(Host::Antigravity, &["pwsh", "read", "pwsh"]),
            "tools:\n  - run_command\n  - manage_task\n  - read_file"
        );
    }

    #[test]
    fn agy_test_master_omits_tools_field() {
        assert_eq!(
            render_expert_tools(Host::Antigravity, &["todo_write"])
                .expect("dsh 白名单工具名应可全部映射"),
            None
        );
    }

    #[test]
    fn claude_code_expert_tools_keep_existing_names() {
        assert_eq!(
            expert_tools(
                Host::ClaudeCode,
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
            render_expert_tools(Host::Antigravity, &["nope"]),
            Err(RenderError::UnmappedTool(t)) if t == "nope"
        ));
    }

    #[test]
    fn claude_code_settlement_tools_map_to_mcp_forge_names() {
        assert_eq!(
            expert_tools(
                Host::ClaudeCode,
                &["submit_task", "query_task", "task_stats", "list_tasks"]
            ),
            "tools: mcp__forge__submit_task, mcp__forge__query_task, mcp__forge__task_stats, mcp__forge__list_tasks"
        );
        assert_eq!(
            expert_tools(Host::ClaudeCode, &["submit_triage", "get_bug", "list_bugs"]),
            "tools: mcp__forge__submit_triage, mcp__forge__get_bug, mcp__forge__list_bugs"
        );
        assert_eq!(
            expert_tools(
                Host::ClaudeCode,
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
    fn agy_maps_forge_settlement_tools_to_mcp_forge_names() {
        assert_eq!(
            expert_tools(
                Host::Antigravity,
                &["submit_task", "query_task", "task_stats", "list_tasks"]
            ),
            "tools:\n  - mcp_forge_submit_task\n  - mcp_forge_query_task\n  - mcp_forge_task_stats\n  - mcp_forge_list_tasks"
        );
        assert_eq!(
            expert_tools(
                Host::Antigravity,
                &["submit_triage", "get_bug", "list_bugs"]
            ),
            "tools:\n  - mcp_forge_submit_triage\n  - mcp_forge_get_bug\n  - mcp_forge_list_bugs"
        );
        assert_eq!(
            expert_tools(
                Host::Antigravity,
                &[
                    "record_bug",
                    "resolve_bug",
                    "knowledge_search",
                    "knowledge_browse",
                    "knowledge_read"
                ]
            ),
            "tools:\n  - mcp_forge_record_bug\n  - mcp_forge_resolve_bug\n  - mcp_forge_knowledge_search\n  - mcp_forge_knowledge_browse\n  - mcp_forge_knowledge_read"
        );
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
        render_expert(Host::Antigravity, canonical).expect("正本 frontmatter 应可解析")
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
            Host::ClaudeCode,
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
        let rendered =
            render_expert(Host::ClaudeCode, &canonical("")).expect("正本 frontmatter 应可解析");
        assert!(rendered.starts_with("---\nname: architect\ndescription: 架构专家。\n---\n"));
    }

    #[test]
    fn missing_frontmatter_is_rejected() {
        assert!(matches!(
            render_expert(Host::Antigravity, "没有 frontmatter 的正文"),
            Err(RenderError::MalformedFrontmatter)
        ));
    }

    #[test]
    fn missing_name_or_description_is_rejected() {
        assert!(matches!(
            render_expert(Host::Antigravity, "---\ntools: read\n---\n正文\n"),
            Err(RenderError::MalformedFrontmatter)
        ));
    }

    #[test]
    fn unterminated_frontmatter_is_rejected() {
        assert!(matches!(
            render_expert(Host::Antigravity, "---\nname: architect\n"),
            Err(RenderError::MalformedFrontmatter)
        ));
    }

    #[test]
    fn unknown_frontmatter_field_is_rejected() {
        assert!(matches!(
            render_expert(Host::Antigravity, "---\nname: architect\ndescription: d\ninheritMcp: true\n---\n正文\n"),
            Err(RenderError::UnsupportedFrontmatterField(k)) if k == "inheritMcp"
        ));
    }
}
