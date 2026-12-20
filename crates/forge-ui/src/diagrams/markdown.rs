use std::sync::OnceLock;

use gpui_kit::base::text::{MarkdownExtensions, MarkdownNode, markdown_ast};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, TestSupportExt as _, Window,
};

use crate::diagrams;

const NODE_NAME: &str = "mermaid";

pub fn extensions() -> MarkdownExtensions {
    static EXTENSIONS: OnceLock<MarkdownExtensions> = OnceLock::new();
    EXTENSIONS.get_or_init(build).clone()
}

fn build() -> MarkdownExtensions {
    MarkdownExtensions::default()
        .block_parser(|node, _| mermaid_block(node))
        .block_renderer(NODE_NAME, render_block)
}

fn mermaid_block(node: &markdown_ast::Node) -> Option<MarkdownNode> {
    let markdown_ast::Node::Code(code) = node else {
        return None;
    };
    let is_mermaid = code
        .lang
        .as_deref()
        .is_some_and(|lang| lang.eq_ignore_ascii_case(NODE_NAME));
    if !is_mermaid {
        return None;
    }
    let source = SharedString::from(code.value.clone());
    Some(MarkdownNode::new(NODE_NAME, ()).text(source))
}

fn render_block(node: &MarkdownNode, window: &mut Window, cx: &mut App) -> AnyElement {
    let source = node.as_text();
    let id = SharedString::from(format!(
        "mermaid-block-{}",
        node.source_range().map_or(0, |range| range.start)
    ));
    v_flex()
        .w_full()
        .min_w_0()
        .id(id)
        .test_support()
        .child(h_flex().child(diagrams::render(window, cx, source)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_of(lang: Option<&str>, value: &str) -> Option<MarkdownNode> {
        mermaid_block(&markdown_ast::Node::Code(markdown_ast::Code {
            lang: lang.map(str::to_string),
            meta: None,
            value: value.to_string(),
            position: None,
        }))
    }

    #[test]
    fn mermaid_fence_becomes_custom_block() {
        let name = block_of(Some("mermaid"), "flowchart LR\n    A --> B")
            .map(|node| node.name().to_string());
        assert_eq!(name, Some("mermaid".to_string()));
    }

    #[test]
    fn other_code_blocks_stay_default() {
        assert!(block_of(Some("rust"), "fn main() {}").is_none());
        assert!(block_of(Some("mermaid2"), "x").is_none());
        assert!(block_of(None, "x").is_none());
    }

    #[test]
    fn mermaid_node_carries_source_text() {
        let node = block_of(Some("MERMAID"), "flowchart TD\n    读[读 Spec]").expect("mermaid");
        assert_eq!(node.as_text(), "flowchart TD\n    读[读 Spec]");
    }
}
