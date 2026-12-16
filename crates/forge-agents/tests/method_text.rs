//! 方法文本正本的内容判据：断言各节与关键条目在场、正本只写占位符、
//! 各应用渲染产物各自落在该应用的真实工具名与 frontmatter 约定上。
//! 结构性的条目另由人对照正本核对。

use std::path::PathBuf;

use forge_agents::{Agent, render_method_text, render_skill_files};

const GRILLING: &str = include_str!("../../forge-cli/assets/skills/grilling/SKILL.md");
const TO_SPEC: &str = include_str!("../../forge-cli/assets/skills/to-spec/SKILL.md");
const TENETS: &str = include_str!("../../forge-cli/assets/prompts/tenets.md");
const TO_DESIGN: &str = include_str!("../../forge-cli/assets/skills/to-design/SKILL.md");
const TO_TASKS: &str = include_str!("../../forge-cli/assets/skills/to-tasks/SKILL.md");
const RUN_TASKS: &str = include_str!("../../forge-cli/assets/skills/run-tasks/SKILL.md");
const SUBMIT_TASK: &str = include_str!("../../forge-cli/assets/skills/submit-task/SKILL.md");
const SKILLS_TEXTS: [(&str, &str); 3] = [
    ("grilling", GRILLING),
    ("to-spec", TO_SPEC),
    ("to-design", TO_DESIGN),
];

/// (技能名, 正本)，与 forge-cli install/mod.rs 的 SKILLS 清单同序。
const SKILLS: [(&str, &str); 6] = [
    ("grilling", GRILLING),
    ("to-spec", TO_SPEC),
    ("to-design", TO_DESIGN),
    ("to-tasks", TO_TASKS),
    ("run-tasks", RUN_TASKS),
    ("submit-task", SUBMIT_TASK),
];

fn rendered(agent: Agent, text: &str) -> String {
    match render_method_text(agent.definition(), text) {
        Ok(out) => out,
        Err(e) => unreachable!("正本占位符应可全部识别：{e}"),
    }
}

fn description(text: &str) -> &str {
    match text.lines().find(|line| line.starts_with("description: ")) {
        Some(line) => line,
        None => unreachable!("技能 frontmatter 应有 description"),
    }
}

fn frontmatter(agent: Agent, text: &str) -> String {
    let rendered = rendered(agent, text);
    let delimiter = "\n---\n";
    let end = match rendered.find(delimiter) {
        Some(end) => end + delimiter.len(),
        None => unreachable!("渲染产物应含 frontmatter 定界符"),
    };
    rendered[..end].to_string()
}

/// 文本里 `needle` 的每一处出现，前面是否紧跟 `prefix`。
fn every_occurrence_prefixed(text: &str, needle: &str, prefix: &str) -> bool {
    text.match_indices(needle)
        .all(|(i, _)| i >= prefix.len() && &text[i - prefix.len()..i] == prefix)
}
#[test]
fn grilling_has_four_steps_and_hands_off_to_to_spec() {
    for step in [
        "Step 1：复述对齐",
        "Step 2：建设计树",
        "Step 3：分轮访谈",
        "Step 4：终局确认",
        "交棒：共识清单",
    ] {
        assert!(GRILLING.contains(step), "技能缺「{step}」");
    }
    for moved in [
        "create_spec",
        "一致性检查",
        "AC 判据",
        "交付档位",
        "list_specs",
    ] {
        assert!(!GRILLING.contains(moved), "grilling 不该再承担「{moved}」");
    }
}

#[test]
fn grilling_restated_premise_is_the_design_tree_root() {
    for text in [
        "认可后的复述即设计树的根",
        "用户明确认可前不进下一步",
        "先问清分歧在哪一点",
        "先发散，再收敛",
        "此时不探索代码库、文档与既有 Spec",
    ] {
        assert!(GRILLING.contains(text), "技能缺「{text}」");
    }
}

#[test]
fn grilling_uses_requirements_analysis_vocabulary() {
    for text in [
        "需求验证",
        "决策记录",
        "零隐含假定",
        "可行性风险",
        "共识清单",
    ] {
        assert!(GRILLING.contains(text), "技能缺术语「{text}」");
    }
    for banned in [
        "共识包",
        "红旗",
        "Challenge Override",
        "Need Gate",
        "沉默假设",
        "触点",
    ] {
        assert!(!GRILLING.contains(banned), "技能不该用生造词「{banned}」");
    }
}

#[test]
fn to_spec_has_six_steps() {
    for step in [
        "Step 1：核收共识清单",
        "Step 2：定档位与改动范围",
        "Step 3：成文",
        "Step 4：一致性检查",
        "Step 5：注册",
        "### 提示送审",
    ] {
        assert!(TO_SPEC.contains(step), "技能缺「{step}」");
    }
}

#[test]
fn to_spec_lists_six_tiers_with_meanings() {
    for (tier, meaning) in [
        ("| ui |", "终端用户界面交互"),
        ("| public-api |", "系统边界之外的调用接口"),
        ("| internal-api |", "系统边界之内的接口"),
        ("| function |", "全部用替身完成"),
        ("| chore |", "行为中性的工程事务"),
        ("| docs |", "给人读的说明"),
    ] {
        let row = TO_SPEC
            .lines()
            .find(|line| line.starts_with(tier))
            .unwrap_or_default();
        assert!(row.contains(meaning), "档位 {tier} 的含义不对或缺失：{row}");
    }
    assert!(
        TO_SPEC.contains("## 交付档位") && TO_SPEC.contains("对照下文「交付档位」章定档"),
        "档位章应名为「交付档位」且被 Step 2 指向"
    );
}

#[test]
fn to_spec_has_tier_decision_flowchart() {
    let start = TO_SPEC.find("```mermaid\nflowchart TD").unwrap_or_default();
    let block = &TO_SPEC[start..];
    assert!(block.contains("交付物是实现代码吗"), "缺判别流程图的首问");
    assert!(
        block.contains("验证需要真实模块或外部资源参与吗"),
        "缺第二问"
    );
    assert!(block.contains("在系统边界之外"), "缺第三问");
}

#[test]
fn to_spec_has_startup_rules() {
    for text in ["起步：定位目录与 slug", "可用工具：", "成文前先调"] {
        assert!(TO_SPEC.contains(text), "技能缺起步规则「{text}」");
    }
}

#[test]
fn to_spec_has_draft_writing_rules() {
    for text in [
        "成文门槛（缺一不成文）",
        "五章齐备",
        "一致性检查",
        "AC 判据逐条原子化",
        "改动文件清单",
    ] {
        assert!(TO_SPEC.contains(text), "技能缺草稿成文规则「{text}」");
    }
}

#[test]
fn to_spec_states_slug_rule_and_dedupes_before_resolving_directory() {
    let dedupe_at = TO_SPEC
        .find("slug 用小写英文、连字符分词")
        .expect("缺 slug 取值规则");
    let resolve_at = TO_SPEC
        .find("调 `{{tool:forge_resolve_path}}`（dest = `spec.dir`")
        .expect("缺规格目录解析");
    assert!(dedupe_at < resolve_at, "slug 查重须在解析规格目录之前");
    assert!(
        rendered(Agent::ClaudeCode, TO_SPEC).contains("成文前先调 `mcp__forge__list_specs` 查重"),
        "缺成文前查重"
    );
}

#[test]
fn to_spec_treats_send_for_review_and_approval_as_consent() {
    assert!(
        TO_SPEC.contains("用户指向送审或批准，即视为同意"),
        "缺送审与批准视为同意的规则"
    );
}

#[test]
fn to_spec_forbids_delegating_human_only_transitions() {
    assert!(TO_SPEC.contains("人专流转不代做"), "缺人专流转不代做");
}

#[test]
fn skills_do_not_reference_dsh_only_tools_or_skills() {
    for banned in [
        "enter_spec",
        "exit_spec",
        "knowledge_search",
        "系统提示词",
        "ask_user_question",
        "delegate_expert",
        "Spec 状态段",
        "专家",
        "触点",
        "forge_dirs",
    ] {
        for (name, text) in SKILLS_TEXTS {
            assert!(!text.contains(banned), "{name} 不该引用「{banned}」");
        }
    }
}

#[test]
fn to_spec_resolves_doc_location_via_forge_resolve_path_only() {
    let rendered = rendered(Agent::ClaudeCode, TO_SPEC);
    assert!(
        rendered.contains("`mcp__forge__forge_resolve_path`（dest = `spec.dir`"),
        "规格目录应经 forge_resolve_path 解析"
    );
}

#[test]
fn canonical_assets_contain_no_host_tool_or_capability_names() {
    for banned in [
        "mcp__forge__",
        "mcp_forge_",
        "AskUserQuestion",
        "Task",
        "ask_question",
        "invoke_subagent",
    ] {
        for (name, text) in SKILLS_TEXTS {
            assert!(!text.contains(banned), "{name} 正本不该出现「{banned}」");
        }
        assert!(!TENETS.contains(banned), "正本不该出现「{banned}」");
    }
}

#[test]
fn rendered_assets_contain_no_leftover_placeholders() {
    for agent in [Agent::ClaudeCode, Agent::Antigravity, Agent::Codex] {
        for (asset, text) in SKILLS.iter().copied().chain([("tenets", TENETS)]) {
            let out = rendered(agent, text);
            assert!(
                !out.contains("{{") && !out.contains("}}"),
                "{asset} 按 {agent:?} 渲染后仍留有占位符记号"
            );
        }
    }
}

#[test]
fn codex_rendered_skills_and_tenets_use_codex_names_only() {
    let grilling = rendered(Agent::Codex, GRILLING);
    for name in ["request_user_input", "spawn_agent"] {
        assert!(
            grilling.contains(name),
            "grilling 缺 Codex 真实名「{name}」"
        );
    }
    for forbidden in [
        "mcp__forge__",
        "AskUserQuestion",
        "ask_question",
        "invoke_subagent",
    ] {
        assert!(
            !grilling.contains(forbidden),
            "Codex grilling 不应出现「{forbidden}」"
        );
    }

    let to_spec = rendered(Agent::Codex, TO_SPEC);
    for name in [
        "mcp__forge__create_spec",
        "mcp__forge__forge_resolve_path",
        "mcp__forge__list_specs",
    ] {
        assert!(
            to_spec.contains(name),
            "to-spec 缺 Codex 真实工具名「{name}」"
        );
    }
    assert!(
        !to_spec.contains("mcp_forge_"),
        "Codex to-spec 不应出现 Antigravity 前缀"
    );

    let tenets = rendered(Agent::Codex, TENETS);
    for name in ["mcp__forge__forge_dirs", "mcp__forge__forge_resolve_path"] {
        assert!(
            tenets.contains(name),
            "tenets 缺 Codex 真实工具名「{name}」"
        );
    }
}

#[test]
fn codex_render_skill_files_generates_openai_yaml_for_grilling_only() {
    for (name, content) in SKILLS {
        let files = match render_skill_files(Agent::Codex.definition(), content) {
            Ok(files) => files,
            Err(e) => unreachable!("{name} 渲染失败：{e}"),
        };
        assert!(files.contains_key(&PathBuf::from("SKILL.md")));
        if name == "grilling" {
            assert_eq!(
                files
                    .get(&PathBuf::from("agents/openai.yaml"))
                    .map(String::as_str),
                Some("policy:\n  allow_implicit_invocation: false\n")
            );
        } else {
            assert!(
                !files.contains_key(&PathBuf::from("agents/openai.yaml")),
                "{name} 不应生成 agents/openai.yaml"
            );
        }
    }
}

#[test]
fn skill_descriptions_state_output_lands_in_forge_spec_store() {
    for (name, text) in SKILLS_TEXTS {
        assert!(
            description(text).contains("Forge 的 spec 库"),
            "{name} description 应写明产出落 Forge 的 spec 库：{}",
            description(text)
        );
    }
}

#[test]
fn skill_descriptions_omit_trigger_conditions() {
    for (name, text) in SKILLS_TEXTS {
        let description = description(text);
        assert!(
            !description.contains("何时用") && !description.contains("触发"),
            "{name} description 不写触发条件：{description}"
        );
    }
}

#[test]
fn grilling_frontmatter_disables_model_invocation_for_both_hosts() {
    for agent in [Agent::ClaudeCode, Agent::Antigravity] {
        assert!(
            frontmatter(agent, GRILLING).contains("disable-model-invocation: true"),
            "{agent:?} 渲染出的 grilling SKILL.md frontmatter 应含 disable-model-invocation: true"
        );
    }
}

#[test]
fn to_spec_frontmatter_allows_model_invocation_for_both_hosts() {
    for agent in [Agent::ClaudeCode, Agent::Antigravity] {
        assert!(
            !frontmatter(agent, TO_SPEC).contains("disable-model-invocation"),
            "{agent:?} 渲染出的 to-spec SKILL.md frontmatter 不该禁用模型触发"
        );
    }
}

#[test]
fn claude_code_rendered_skills_use_real_claude_code_tool_names_only() {
    let grilling = rendered(Agent::ClaudeCode, GRILLING);
    for name in ["AskUserQuestion", "Task"] {
        assert!(grilling.contains(name), "grilling 缺真实名「{name}」");
    }
    assert!(
        !grilling.contains("mcp__forge__"),
        "grilling 不调 MCP 工具，不该出现 forge 工具名"
    );

    let to_spec = rendered(Agent::ClaudeCode, TO_SPEC);
    for name in [
        "mcp__forge__create_spec",
        "mcp__forge__forge_resolve_path",
        "mcp__forge__list_specs",
    ] {
        assert!(to_spec.contains(name), "to-spec 缺真实工具名「{name}」");
    }
    for name in [
        "create_spec",
        "create_roadmap",
        "create_milestone",
        "transition_spec",
        "update_spec",
        "replace_spec_goals",
        "list_specs",
        "forge_resolve_path",
    ] {
        assert!(
            every_occurrence_prefixed(&to_spec, name, "mcp__forge__"),
            "工具「{name}」每次出现都应带 mcp__forge__ 前缀"
        );
    }
}

#[test]
fn agy_rendered_skills_use_antigravity_names_only() {
    let grilling = rendered(Agent::Antigravity, GRILLING);
    for name in ["ask_question", "invoke_subagent"] {
        assert!(
            grilling.contains(name),
            "grilling 缺 Antigravity 真实名「{name}」"
        );
    }
    let to_spec = rendered(Agent::Antigravity, TO_SPEC);
    assert!(
        to_spec.contains("mcp_forge_forge_resolve_path"),
        "to-spec 缺 Antigravity 真实名「mcp_forge_forge_resolve_path」"
    );
    for claude_only in ["mcp__forge__", "AskUserQuestion", "Task"] {
        assert!(
            !grilling.contains(claude_only) && !to_spec.contains(claude_only),
            "Antigravity 渲染产物不应混入「{claude_only}」"
        );
    }
}

#[test]
fn to_design_has_six_steps_and_delegates_subagents_by_name() {
    for step in [
        "1. 读 Spec",
        "2. 拟产物清单与子代理名单",
        "3. 委派",
        "4. 复核",
        "5. 成文",
        "6. 呈交",
        "## 子代理分工",
        "## 产物",
        "按名点名委派",
        "architect",
        "ui-designer",
        "test-master",
    ] {
        assert!(TO_DESIGN.contains(step), "技能缺「{step}」");
    }
    let rendered = rendered(Agent::ClaudeCode, TO_DESIGN);
    assert!(
        rendered.contains("`mcp__forge__forge_resolve_path`（dest = `spec.dir`"),
        "设计目录应经 forge_resolve_path 解析"
    );
}

#[test]
fn to_design_frontmatter_allows_model_invocation_for_both_hosts() {
    for agent in [Agent::ClaudeCode, Agent::Antigravity] {
        assert!(
            !frontmatter(agent, TO_DESIGN).contains("disable-model-invocation"),
            "{agent:?} 渲染出的 to-design SKILL.md frontmatter 不该禁用模型触发"
        );
    }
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
fn rendered_tenets_defer_directory_facts_to_tools_with_real_tool_names() {
    let rendered = rendered(Agent::ClaudeCode, TENETS);
    for text in [
        "mcp__forge__forge_dirs",
        "mcp__forge__forge_resolve_path",
        "以工具为准",
    ] {
        assert!(rendered.contains(text), "托管块缺「{text}」");
    }
    let bare = rendered
        .replace("mcp__forge__forge_dirs", "")
        .replace("mcp__forge__forge_resolve_path", "");
    assert!(
        !bare.contains("forge_dirs") && !bare.contains("forge_resolve_path"),
        "目录查询工具应写成 Claude Code 的真实名字 mcp__forge__forge_dirs，不留裸名"
    );
}
