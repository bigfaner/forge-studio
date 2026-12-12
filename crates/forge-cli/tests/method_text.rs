//! 方法文本正本的内容判据：断言各节与关键条目在场、工具名是 Claude Code 的真实名字。
//! 结构性的条目另由人对照正本核对。

const TENETS: &str = include_str!("../assets/tenets.md");

#[test]
fn tenets_has_communication_section() {
    for heading in ["### 交流方式", "先查后问", "一次性问完", "图文并茂"] {
        assert!(TENETS.contains(heading), "托管块缺「{heading}」");
    }
}

#[test]
fn tenets_has_code_and_comment_section() {
    for text in ["### 代码与注释", "代码就是最好的注释", "注释非必要不写"] {
        assert!(TENETS.contains(text), "托管块缺「{text}」");
    }
}

#[test]
fn tenets_has_document_style_section() {
    for text in ["## 文档风格", "mermaid", "逐点分行", "只写当前事实"] {
        assert!(TENETS.contains(text), "托管块缺「{text}」");
    }
}

#[test]
fn tenets_has_adr_convention() {
    for text in [
        "架构决策记录",
        ".forge/adr/YYYY-MM-DD-{slug}.md",
        "背景、决策、理由、影响",
    ] {
        assert!(TENETS.contains(text), "托管块缺「{text}」");
    }
}

#[test]
fn tenets_lists_doc_root_and_five_destinations() {
    for text in [
        "`.forge/`",
        ".forge/specs/{slug}/spec.md",
        "`.forge/probes/`",
        "`.forge/spikes/`",
        "`.forge/tmp/`",
        "`.forge/roundtables/{slug}/`",
    ] {
        assert!(TENETS.contains(text), "托管块缺落点「{text}」");
    }
}

#[test]
fn tenets_has_artifact_management_rules() {
    for text in [
        "git 内只放交付物与正本",
        "用完即清",
        "交付 → 复盘 → 知识沉淀 → 批准后清理",
    ] {
        assert!(TENETS.contains(text), "托管块缺「{text}」");
    }
}

#[test]
fn tenets_defers_directory_facts_to_tools_with_real_tool_names() {
    for text in [
        "mcp__forge__forge_dirs",
        "mcp__forge__forge_resolve_path",
        "以工具为准",
    ] {
        assert!(TENETS.contains(text), "托管块缺「{text}」");
    }
    let bare = TENETS
        .replace("mcp__forge__forge_dirs", "")
        .replace("mcp__forge__forge_resolve_path", "");
    assert!(
        !bare.contains("forge_dirs") && !bare.contains("forge_resolve_path"),
        "目录查询工具应写成 Claude Code 的真实名字 mcp__forge__forge_dirs，不留裸名"
    );
}
