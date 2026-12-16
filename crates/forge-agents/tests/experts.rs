//! 专家档案渲染的判据：工具字段映射、快照逐字节比对、内置子代理不重名、TOML 契约。
//! 编排落盘判据（install::run 驱动）留 forge-cli tests/experts.rs。

use std::fs;

use forge_agents::{Agent, MARKER, marker_for, render_expert, render_method_text};

/// 专家正典清单；正本经 `include_str!` 编译内嵌（物理资产随 forge-cli）。
const EXPERTS: &[(&str, &str)] = &[
    (
        "architect",
        include_str!("../../forge-cli/assets/experts/architect.md"),
    ),
    (
        "design-reviewer",
        include_str!("../../forge-cli/assets/experts/design-reviewer.md"),
    ),
    (
        "formal-verifier",
        include_str!("../../forge-cli/assets/experts/formal-verifier.md"),
    ),
    (
        "ui-designer",
        include_str!("../../forge-cli/assets/experts/ui-designer.md"),
    ),
    (
        "test-master",
        include_str!("../../forge-cli/assets/experts/test-master.md"),
    ),
    (
        "security-auditor",
        include_str!("../../forge-cli/assets/experts/security-auditor.md"),
    ),
    (
        "task-reviewer",
        include_str!("../../forge-cli/assets/experts/task-reviewer.md"),
    ),
    (
        "ac-auditor",
        include_str!("../../forge-cli/assets/experts/ac-auditor.md"),
    ),
    (
        "feature-builder",
        include_str!("../../forge-cli/assets/experts/feature-builder.md"),
    ),
    (
        "refactor-surgeon",
        include_str!("../../forge-cli/assets/experts/refactor-surgeon.md"),
    ),
    (
        "ui-craftsman",
        include_str!("../../forge-cli/assets/experts/ui-craftsman.md"),
    ),
    (
        "tech-writer",
        include_str!("../../forge-cli/assets/experts/tech-writer.md"),
    ),
    (
        "test-runner",
        include_str!("../../forge-cli/assets/experts/test-runner.md"),
    ),
    (
        "test-script-author",
        include_str!("../../forge-cli/assets/experts/test-script-author.md"),
    ),
    (
        "test-contract-author",
        include_str!("../../forge-cli/assets/experts/test-contract-author.md"),
    ),
    (
        "test-journey-author",
        include_str!("../../forge-cli/assets/experts/test-journey-author.md"),
    ),
    (
        "triage-analyst",
        include_str!("../../forge-cli/assets/experts/triage-analyst.md"),
    ),
    (
        "forge-worker",
        include_str!("../../forge-cli/assets/experts/forge-worker.md"),
    ),
];

/// 结算/读面工具：执行阶段专家与通用 worker 白名单必含的 MCP 工具名（档案正本经适配表变换得出）。
const SETTLEMENT_READ_TOOLS: &[&str] = &[
    "mcp__forge__submit_task",
    "mcp__forge__query_task",
    "mcp__forge__task_stats",
    "mcp__forge__list_tasks",
];

/// 阻塞处置读面与提交：triage-analyst 白名单必含的 MCP 工具名。
const TRIAGE_TOOLS: &[&str] = &[
    "mcp__forge__submit_triage",
    "mcp__forge__get_bug",
    "mcp__forge__list_bugs",
];

fn with_settlement<'a>(name: &str, mapped: Vec<&'a str>) -> Vec<&'a str> {
    let settlement = if name == "triage-analyst" {
        TRIAGE_TOOLS
    } else {
        SETTLEMENT_READ_TOOLS
    };
    mapped
        .into_iter()
        .chain(settlement.iter().copied())
        .collect()
}

/// dsh 工具名 → Claude Code 工具名；job_* 丢弃，title/provider/skills/model 不进产物。
const TOOL_MAP: &[(&str, &str)] = &[
    ("read", "Read"),
    ("write", "Write"),
    ("edit", "Edit"),
    ("grep", "Grep"),
    ("glob", "Glob"),
    ("pwsh", "Bash"),
    ("todo_write", "TodoWrite"),
];

/// 测试里的确定性取值：失败即视为用例前置步骤被破坏。
fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(e) => unreachable!("前置步骤失败：{e:?}"),
    }
}

fn some<T>(value: Option<T>) -> T {
    match value {
        Some(v) => v,
        None => unreachable!("前置步骤失败：缺值"),
    }
}

fn frontmatter(content: &str) -> (&str, &str) {
    let close = some(content[4..].find("\n---\n")) + 4;
    (&content[4..close], &content[close + 5..])
}

fn fm_field(fm: &str, key: &str) -> Option<String> {
    fm.lines()
        .find(|line| line.starts_with(&format!("{key}: ")))
        .map(|line| line[key.len() + 2..].to_string())
}

/// dsh 档案快照 → 产出文本：剥来源头注释、行尾归一、按替换表重建 frontmatter、正文照搬、文件尾带归属标记。
fn transformed_snapshot(fixture: &str) -> String {
    let header_end = some(fixture.find("-->\n\n")) + 5;
    let dsh = fixture[header_end..].replace("\r\n", "\n");

    let (fm, body) = frontmatter(&dsh);
    let name = some(fm_field(fm, "name"));
    let description = some(fm_field(fm, "description"));

    let mut out = format!("---\nname: {name}\ndescription: {description}\n");
    if name != "test-master" {
        let raw = some(fm_field(fm, "tools"));
        let raw = raw.trim_start_matches('[').trim_end_matches(']');
        let tools: Vec<&str> = raw
            .split(", ")
            .filter(|tool| !tool.starts_with("job_"))
            .map(|tool| {
                some(
                    TOOL_MAP
                        .iter()
                        .find(|(from, _)| *from == tool.trim())
                        .map(|(_, to)| *to),
                )
            })
            .collect();
        let tools = with_settlement(&name, tools);
        out.push_str("tools: ");
        out.push_str(&tools.join(", "));
        out.push('\n');
    }
    out.push_str("---\n");
    let body = if body.ends_with('\n') {
        body.to_string()
    } else {
        format!("{body}\n")
    };
    format!("{out}{body}{MARKER}\n")
}

#[test]
fn tool_mapping_follows_replacement_table() {
    for (name, content) in EXPERTS {
        let rendered = must(render_expert(Agent::ClaudeCode.definition(), content));
        let (fm, _) = frontmatter(&rendered);
        match *name {
            "architect" | "formal-verifier" | "feature-builder" | "refactor-surgeon"
            | "forge-worker" => {
                assert_eq!(
                    some(fm_field(fm, "tools")),
                    format!(
                        "Read, Write, Edit, Grep, Glob, Bash, TodoWrite, {}",
                        SETTLEMENT_READ_TOOLS.join(", ")
                    ),
                    "{name} 工具白名单"
                );
            }
            "design-reviewer" | "ui-designer" => {
                assert_eq!(
                    some(fm_field(fm, "tools")),
                    format!(
                        "Read, Grep, Glob, Write, {}",
                        SETTLEMENT_READ_TOOLS.join(", ")
                    ),
                    "{name} 工具白名单"
                );
            }
            "security-auditor" | "ac-auditor" => {
                assert_eq!(
                    some(fm_field(fm, "tools")),
                    format!(
                        "Read, Grep, Glob, Bash, {}",
                        SETTLEMENT_READ_TOOLS.join(", ")
                    ),
                    "{name} 工具白名单"
                );
            }
            "task-reviewer" => {
                assert_eq!(
                    some(fm_field(fm, "tools")),
                    format!("Read, Glob, Grep, {}", SETTLEMENT_READ_TOOLS.join(", ")),
                    "{name} 工具白名单"
                );
            }
            "test-master" => {
                assert!(fm_field(fm, "tools").is_none(), "test-master 不写工具字段");
            }
            "ui-craftsman" => {
                assert_eq!(
                    some(fm_field(fm, "tools")),
                    format!(
                        "Read, Write, Edit, Grep, Glob, Bash, {}",
                        SETTLEMENT_READ_TOOLS.join(", ")
                    ),
                    "{name} 工具白名单"
                );
            }
            "tech-writer" => {
                assert_eq!(
                    some(fm_field(fm, "tools")),
                    format!(
                        "Read, Write, Edit, Grep, Glob, {}",
                        SETTLEMENT_READ_TOOLS.join(", ")
                    ),
                    "{name} 工具白名单"
                );
            }
            "test-runner"
            | "test-script-author"
            | "test-contract-author"
            | "test-journey-author" => {
                assert_eq!(
                    some(fm_field(fm, "tools")),
                    format!(
                        "Read, Write, Grep, Glob, Bash, TodoWrite, {}",
                        SETTLEMENT_READ_TOOLS.join(", ")
                    ),
                    "{name} 工具白名单"
                );
            }
            "triage-analyst" => {
                assert_eq!(
                    some(fm_field(fm, "tools")),
                    format!("Read, Grep, Glob, {}", TRIAGE_TOOLS.join(", ")),
                    "{name} 工具白名单"
                );
            }
            other => unreachable!("未知专家：{other}"),
        }
    }
}

#[test]
fn body_snapshot_byte_identical_after_transform() {
    for (name, content) in EXPERTS {
        if *name == "forge-worker" {
            continue;
        }
        let path = format!(
            "{}/tests/fixture/experts-dsh/{name}.md",
            env!("CARGO_MANIFEST_DIR")
        );
        let snapshot = must(fs::read_to_string(path));
        let rendered = must(render_expert(Agent::ClaudeCode.definition(), content));
        assert_eq!(
            rendered,
            transformed_snapshot(&snapshot),
            "{name} 渲染产物与快照变换后逐字节相同"
        );
        let (fm, _) = frontmatter(content);
        assert_eq!(some(fm_field(fm, "name")), *name, "{name} 与 dsh 档案一致");
    }
}

const BUILTIN_SUBAGENT_NAMES: &[&str] = &["self", "browser", "research"];

#[test]
fn expert_names_do_not_collide_with_builtin_subagents() {
    for (name, content) in EXPERTS {
        let (fm, _) = frontmatter(content);
        let expert_name = some(fm_field(fm, "name"));
        assert_eq!(expert_name, *name, "{name} 正本 name 与文件名一致");
        assert!(
            !BUILTIN_SUBAGENT_NAMES.contains(&expert_name.as_str()),
            "专家名 {expert_name} 与 Antigravity 内置子代理重名"
        );
    }
}

#[test]
fn claude_code_render_matches_pre_change_baseline_byte_for_byte() {
    let baseline = |relative: &str| {
        let path = format!(
            "{}/tests/fixture/agy-baseline/{relative}",
            env!("CARGO_MANIFEST_DIR")
        );
        fs::read(&path).ok()
    };
    for (name, content) in EXPERTS {
        let Some(baseline) = baseline(&format!("experts/{name}.md")) else {
            continue;
        };
        let rendered = must(render_expert(Agent::ClaudeCode.definition(), content));
        assert_eq!(
            rendered.as_bytes(),
            baseline,
            "{name} 按 Claude Code 渲染与改动前逐字节相同"
        );
    }
    let tenets = include_str!("../../forge-cli/assets/prompts/tenets.md");
    if let Some(baseline) = baseline("tenets.md") {
        assert_eq!(
            must(render_method_text(Agent::ClaudeCode.definition(), tenets)).as_bytes(),
            baseline,
            "tenets 按 Claude Code 渲染与改动前逐字节相同"
        );
    }
}

#[test]
fn agy_render_matches_baseline_byte_for_byte() {
    let baseline = |relative: &str| {
        let path = format!(
            "{}/tests/fixture/agy-baseline/experts-agy/{relative}",
            env!("CARGO_MANIFEST_DIR")
        );
        fs::read(&path).ok()
    };
    for (name, content) in EXPERTS {
        let Some(baseline) = baseline(&format!("{name}.md")) else {
            continue;
        };
        let rendered = must(render_expert(Agent::Antigravity.definition(), content));
        assert_eq!(
            rendered.as_bytes(),
            baseline,
            "{name} 按 Antigravity 渲染与基线逐字节相同"
        );
    }
}

const CODEX_BUILTIN_SUBAGENT_NAMES: &[&str] = &["default", "worker", "explorer"];
const CODEX_READONLY_EXPERTS: &[&str] = &["task-reviewer", "triage-analyst", "test-master"];

#[test]
fn expert_names_do_not_collide_with_codex_builtin_subagents() {
    for (name, content) in EXPERTS {
        let (fm, _) = frontmatter(content);
        let expert_name = some(fm_field(fm, "name"));
        assert_eq!(expert_name, *name);
        assert!(
            !CODEX_BUILTIN_SUBAGENT_NAMES.contains(&expert_name.as_str()),
            "专家名 {expert_name} 与 Codex 内置子代理重名"
        );
    }
}

#[test]
fn codex_render_all_experts_produces_valid_toml_and_matches_contract() {
    assert_eq!(EXPERTS.len(), 18);
    let codex_marker = marker_for(Agent::Codex.definition());
    for (name, content) in EXPERTS {
        let (fm, body) = frontmatter(content);
        let expected_desc = some(fm_field(fm, "description"));
        let expected_body = body
            .trim_end_matches(['\r', '\n'])
            .strip_suffix(MARKER)
            .map_or_else(
                || body.to_string(),
                |s| format!("{}\n", s.trim_end_matches(['\r', '\n'])),
            );

        let rendered = must(render_expert(Agent::Codex.definition(), content));
        assert!(
            rendered.ends_with(&format!("{codex_marker}\n")),
            "{name} 尾行应带 Codex 归属标记"
        );

        let doc: toml_edit::DocumentMut = must(rendered.parse());
        assert_eq!(doc["name"].as_str(), Some(*name), "{name} TOML name 一致");
        assert_eq!(
            doc["description"].as_str(),
            Some(expected_desc.as_str()),
            "{name} TOML description 一致"
        );
        let instructions = some(doc["developer_instructions"].as_str());
        assert!(
            !instructions.contains(MARKER),
            "{name} developer_instructions 应剥离 HTML 归属标记"
        );
        assert_eq!(
            instructions, expected_body,
            "{name} developer_instructions 应完整保留正文"
        );

        if CODEX_READONLY_EXPERTS.contains(name) {
            assert_eq!(
                doc["sandbox_mode"].as_str(),
                Some("read-only"),
                "{name} 只读专家应输出 sandbox_mode = read-only"
            );
        } else {
            assert!(
                doc.get("sandbox_mode").is_none(),
                "{name} 非只读专家应省略 sandbox_mode"
            );
        }
    }
}
