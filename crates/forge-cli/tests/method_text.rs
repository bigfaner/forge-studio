//! 方法文本正本的内容判据：断言各节与关键条目在场、工具名是 Claude Code 的真实名字。
//! 结构性的条目另由人对照正本核对。

const GRILLING: &str = include_str!("../assets/grilling.md");
const TENETS: &str = include_str!("../assets/tenets.md");

#[test]
fn grilling_has_five_steps() {
    for step in [
        "Step 1：建设计树",
        "Step 2：分轮访谈",
        "Step 3：终局确认",
        "Step 4：成文",
        "Step 5：注册",
    ] {
        assert!(GRILLING.contains(step), "技能缺「{step}」");
    }
}

#[test]
fn grilling_lists_six_tiers_with_meanings() {
    for (tier, meaning) in [
        ("| ui |", "终端用户界面交互"),
        ("| public-api |", "系统边界之外的调用接口"),
        ("| internal-api |", "系统边界之内的接口"),
        ("| function |", "全部用替身完成"),
        ("| chore |", "行为中性的工程事务"),
        ("| docs |", "给人读的说明"),
    ] {
        let row = GRILLING
            .lines()
            .find(|line| line.starts_with(tier))
            .unwrap_or_default();
        assert!(row.contains(meaning), "档位 {tier} 的含义不对或缺失：{row}");
    }
}

#[test]
fn grilling_has_tier_decision_flowchart() {
    let start = GRILLING.find("```mermaid").unwrap_or_default();
    let block = &GRILLING[start..];
    assert!(block.contains("交付物是实现代码吗"), "缺判别流程图的首问");
    assert!(
        block.contains("验证需要真实模块或外部资源参与吗"),
        "缺第二问"
    );
    assert!(block.contains("在系统边界之外"), "缺第三问");
}

#[test]
fn grilling_has_unanchored_rules() {
    for text in ["无锚起步", "可用工具：", "成文前先调"] {
        assert!(GRILLING.contains(text), "技能缺无锚起步规则「{text}」");
    }
}

#[test]
fn grilling_has_draft_writing_rules() {
    for text in [
        "成文门槛（缺一不成文）",
        "五章齐备",
        "一致性检查",
        "AC 判据逐条原子化",
    ] {
        assert!(GRILLING.contains(text), "技能缺草稿成文规则「{text}」");
    }
}

#[test]
fn grilling_states_slug_rule_and_dedupes_before_writing() {
    assert!(
        GRILLING.contains("slug 用小写英文、连字符分词"),
        "缺 slug 取值规则"
    );
    assert!(
        GRILLING.contains("成文前先调 `mcp__forge__list_specs` 查重"),
        "缺成文前查重"
    );
}

#[test]
fn grilling_treats_send_for_review_and_approval_as_consent() {
    assert!(
        GRILLING.contains("用户指向送审或批准，即视为同意"),
        "缺送审与批准视为同意的规则"
    );
}

#[test]
fn grilling_forbids_delegating_human_only_transitions() {
    assert!(GRILLING.contains("人专流转不代做"), "缺人专流转不代做");
}

#[test]
fn grilling_does_not_reference_dsh_only_tools_or_skills() {
    for banned in [
        "enter_spec",
        "exit_spec",
        "knowledge_search",
        "to-design",
        "系统提示词",
    ] {
        assert!(!GRILLING.contains(banned), "技能不该引用「{banned}」");
    }
}

#[test]
fn grilling_resolves_doc_location_via_forge_dirs() {
    assert!(
        GRILLING.contains("成文位置：由 `mcp__forge__forge_dirs` 现查"),
        "成文位置应由 forge_dirs 现查"
    );
}

#[test]
fn grilling_first_step_passes_absolute_working_directory() {
    assert!(
        GRILLING.contains("第一步就是把自己的工作目录（绝对路径）作为 `project_path` 传给"),
        "第一步应把绝对路径的工作目录作为 project_path 传给 forge_dirs"
    );
    assert!(
        GRILLING.contains("必须是**可达的绝对路径**"),
        "应规定 project_path 传绝对路径"
    );
}

#[test]
fn grilling_uses_real_claude_code_tool_names_only() {
    for name in [
        "AskUserQuestion",
        "mcp__forge__create_spec",
        "mcp__forge__forge_dirs",
    ] {
        assert!(GRILLING.contains(name), "缺真实工具名「{name}」");
    }
    for name in [
        "create_spec",
        "transition_spec",
        "list_specs",
        "forge_dirs",
        "forge_resolve_path",
    ] {
        assert!(
            every_occurrence_prefixed(GRILLING, name, "mcp__forge__"),
            "工具「{name}」每次出现都应带 mcp__forge__ 前缀"
        );
    }
}

/// 文本里 `needle` 的每一处出现，前面是否紧跟 `prefix`。
fn every_occurrence_prefixed(text: &str, needle: &str, prefix: &str) -> bool {
    text.match_indices(needle)
        .all(|(i, _)| i >= prefix.len() && &text[i - prefix.len()..i] == prefix)
}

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
