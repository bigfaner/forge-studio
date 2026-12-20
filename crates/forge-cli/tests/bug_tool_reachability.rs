//! 专家可达性判据：专家映射里的 bug 四读写工具必须能解析到 forge-mcp 已注册
//! 工具，`update_bug` 不进任何专家映射，技能正文里的工具引用同样必须在册。
//! 放 forge-cli 而非 forge-agents：断言同时依赖 forge-agents 的映射正本与
//! forge-mcp 的注册表，而 forge-agents 为此新增 dev 边会违反 lints 边界表。

use forge_agents::{AGENTS, SKILLS};
use forge_mcp::tools::TOOL_NAMES;

const EXPERT_BUG_TOOLS: &[&str] = &["record_bug", "resolve_bug", "get_bug", "list_bugs"];

const MAIN_SESSION_ONLY_BUG_TOOLS: &[&str] = &["update_bug"];

fn referenced_forge_tools(text: &str) -> Vec<&str> {
    let mut names = Vec::new();
    for (marker, offset) in [("mcp__forge__", "mcp__forge__".len()), ("{{tool:", 7)] {
        let mut rest = text;
        while let Some(idx) = rest.find(marker) {
            let after = &rest[idx + offset..];
            let end = after
                .find(|c: char| !(c.is_ascii_lowercase() || c == '_'))
                .unwrap_or(after.len());
            if end > 0 {
                names.push(&after[..end]);
            }
            rest = &after[end..];
        }
    }
    names
}

fn registered_name_if_forge(name: &str) -> Option<&str> {
    name.strip_prefix("mcp__forge__")
}

#[test]
fn expert_mapped_bug_tools_all_resolve_to_registered_tools() {
    for agent in AGENTS {
        for (tool, mapped) in agent.definition().install.expert_tool_map.entries {
            for name in *mapped {
                let Some(registered) = registered_name_if_forge(name) else {
                    continue;
                };
                if !EXPERT_BUG_TOOLS.contains(&registered) {
                    continue;
                }
                assert!(
                    TOOL_NAMES.contains(&registered),
                    "{agent:?} 专家工具 `{tool}` 映射到未注册工具 `{name}`"
                );
            }
        }
    }
}

#[test]
fn expert_bug_tools_are_registered_and_update_bug_stays_out_of_expert_map() {
    for name in EXPERT_BUG_TOOLS {
        assert!(
            TOOL_NAMES.contains(name),
            "专家映射登记的 bug 工具 `{name}` 未在 forge-mcp 注册"
        );
    }
    for agent in AGENTS {
        for (tool, mapped) in agent.definition().install.expert_tool_map.entries {
            assert!(
                !MAIN_SESSION_ONLY_BUG_TOOLS.contains(tool),
                "{agent:?} 专家工具映射不应登记主会话专用工具 `{tool}`"
            );
            for name in *mapped {
                let Some(registered) = registered_name_if_forge(name) else {
                    continue;
                };
                assert!(
                    !MAIN_SESSION_ONLY_BUG_TOOLS.contains(&registered),
                    "{agent:?} 专家工具 `{tool}` 不应映射到主会话专用工具 `{name}`"
                );
            }
        }
    }
}

#[test]
fn shipped_skill_forge_tool_references_all_resolve() {
    let mut checked = 0;
    for (name, body) in SKILLS {
        for reference in referenced_forge_tools(body) {
            assert!(
                TOOL_NAMES.contains(&reference),
                "技能 `{name}` 引用的 `{reference}` 未在 forge-mcp 注册"
            );
            checked += 1;
        }
        for banned in MAIN_SESSION_ONLY_BUG_TOOLS {
            assert!(
                !referenced_forge_tools(body).contains(banned),
                "技能 `{name}` 不应引用主会话专用工具 `mcp__forge__{banned}`"
            );
        }
    }
    assert!(checked > 0, "技能正本应至少引用一个工具");
}
