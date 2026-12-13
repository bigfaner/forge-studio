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
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::UnrecognizedPlaceholder(p) => {
                write!(f, "正本里的占位符无法识别：{p}")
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
}
