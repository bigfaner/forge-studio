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

#[derive(Debug)]
pub(crate) enum RenderError {
    UnrecognizedPlaceholder(String),
    UnmappedTool(String),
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

fn expert_tool_name(host: Host, tool: &str) -> Result<Vec<&'static str>, RenderError> {
    let name = |n: &'static str| Ok(vec![n]);
    match host {
        Host::ClaudeCode => match tool {
            "read" => name("Read"),
            "grep" => name("Grep"),
            "glob" => name("Glob"),
            "edit" => name("Edit"),
            "write" => name("Write"),
            "pwsh" => name("Bash"),
            "todo_write" => name("TodoWrite"),
            _ => Err(RenderError::UnmappedTool(tool.to_string())),
        },
        Host::Antigravity => match tool {
            "read" | "grep" | "glob" => name("read_file"),
            "edit" => name("edit_file"),
            "write" => name("write_file"),
            "pwsh" => Ok(vec!["run_command", "manage_task"]),
            "todo_write" => Ok(vec![]),
            _ => Err(RenderError::UnmappedTool(tool.to_string())),
        },
    }
}

pub(crate) fn render_expert_tools(
    host: Host,
    tools: &[&str],
) -> Result<Option<String>, RenderError> {
    let mut names: Vec<&'static str> = Vec::new();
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
}
