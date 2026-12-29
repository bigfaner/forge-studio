//! 专家档案渲染的判据：工具字段映射、快照逐字节比对、内置子代理不重名、TOML 契约。
//! 编排落盘判据（install::run 驱动）留 forge-cli tests/experts.rs。

use std::fs;

use forge_agents::{
    Agent, EXPERTS, MARKER, TENETS, expert_mcp_allowlist, marker_for, render_expert,
    render_method_text,
};

/// 结算/读面工具：执行阶段专家与通用 worker 白名单必含的 MCP 工具名（档案正本经适配表变换得出）。
const SETTLEMENT_READ_TOOLS: &[&str] = &[
    "mcp__forge__submit_task",
    "mcp__forge__query_task",
    "mcp__forge__task_stats",
    "mcp__forge__list_tasks",
];

/// 阻塞处置只读工具：triage-analyst 只分析不提交，白名单不含 submit_triage。
const TRIAGE_TOOLS: &[&str] = &["mcp__forge__get_bug", "mcp__forge__list_bugs"];

fn extra_readonly_tools(name: &str) -> &'static [&'static str] {
    match name {
        "ac-auditor" => &["mcp__forge__query_spec", "mcp__forge__forge_resolve_path"],
        "architect" => &["mcp__forge__list_specs", "mcp__forge__query_spec"],
        "bug-hunter" => &[
            "mcp__forge__get_bug",
            "mcp__forge__list_bugs",
            "mcp__forge__record_bug",
            "mcp__forge__resolve_bug",
        ],
        "task-reviewer" | "test-master" => &["mcp__forge__query_spec"],
        "test-contract-author" => &["mcp__forge__forge_resolve_path"],
        _ => &[],
    }
}

fn with_settlement<'a>(name: &str, mapped: Vec<&'a str>) -> Vec<&'a str> {
    let settlement = if name == "triage-analyst" {
        TRIAGE_TOOLS
    } else {
        SETTLEMENT_READ_TOOLS
    };
    mapped
        .into_iter()
        .chain(settlement.iter().copied())
        .chain(extra_readonly_tools(name).iter().copied())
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

fn expected_claude_tools(name: &str) -> String {
    let base = match name {
        "architect" | "formal-verifier" | "feature-builder" | "refactor-surgeon"
        | "forge-worker" | "bug-hunter" => "Read, Write, Edit, Grep, Glob, Bash, TodoWrite",
        "design-reviewer" | "ui-designer" | "test-master" => "Read, Grep, Glob, Write",
        "security-auditor" | "ac-auditor" => "Read, Grep, Glob, Bash",
        "task-reviewer" => "Read, Glob, Grep",
        "code-reviewer" => "Read, Grep, Glob",
        "ui-craftsman" | "tech-writer" => "Read, Write, Edit, Grep, Glob, Bash",
        "test-runner" | "test-script-author" | "test-contract-author" | "test-journey-author" => {
            "Read, Write, Grep, Glob, Bash, TodoWrite"
        }
        "triage-analyst" => return format!("Read, Grep, Glob, {}", TRIAGE_TOOLS.join(", ")),
        other => unreachable!("未知专家：{other}"),
    };
    let mut parts = vec![base.to_owned(), SETTLEMENT_READ_TOOLS.join(", ")];
    let extra = extra_readonly_tools(name);
    if !extra.is_empty() {
        parts.push(extra.join(", "));
    }
    parts.join(", ")
}

#[test]
fn tool_mapping_follows_replacement_table() {
    for (name, content) in EXPERTS {
        let rendered = must(render_expert(Agent::ClaudeCode.definition(), content));
        let (fm, _) = frontmatter(&rendered);
        assert_eq!(
            fm_field(fm, "tools").as_deref(),
            Some(expected_claude_tools(name).as_str()),
            "{name} 工具白名单"
        );
    }
}

/// 已在 Forge Studio 独立演进、不再与历史 dsh/agy 基线逐字节对齐的专家正本。
const STUDIO_EVOLVED_EXPERTS: &[&str] = &[
    "forge-worker",
    "code-reviewer",
    "bug-hunter",
    "ac-auditor",
    "feature-builder",
    "refactor-surgeon",
    "tech-writer",
    "test-master",
    "test-runner",
    "test-script-author",
    "test-contract-author",
    "test-journey-author",
    "triage-analyst",
];

#[test]
fn body_snapshot_byte_identical_after_transform() {
    for (name, content) in EXPERTS {
        if STUDIO_EVOLVED_EXPERTS.contains(name) {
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
        if STUDIO_EVOLVED_EXPERTS.contains(name) {
            continue;
        }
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
    let tenets = TENETS;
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
        if STUDIO_EVOLVED_EXPERTS.contains(name) {
            continue;
        }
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
const CODEX_READONLY_EXPERTS: &[&str] = &["code-reviewer", "task-reviewer", "triage-analyst"];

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
    assert_eq!(EXPERTS.len(), 20);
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

#[test]
fn code_reviewer_renders_readonly_across_all_three_hosts() {
    let (_, content) = some(EXPERTS.iter().find(|(name, _)| *name == "code-reviewer"));

    let claude = must(render_expert(Agent::ClaudeCode.definition(), content));
    let (claude_fm, _) = frontmatter(&claude);
    assert_eq!(
        fm_field(claude_fm, "name").as_deref(),
        Some("code-reviewer")
    );
    assert_eq!(
        fm_field(claude_fm, "tools").as_deref(),
        Some(
            "Read, Grep, Glob, mcp__forge__submit_task, mcp__forge__query_task, mcp__forge__task_stats, mcp__forge__list_tasks"
        )
    );
    assert!(claude.ends_with(&format!("{MARKER}\n")));

    let agy = must(render_expert(Agent::Antigravity.definition(), content));
    let (agy_fm, _) = frontmatter(&agy);
    assert_eq!(fm_field(agy_fm, "name").as_deref(), Some("code-reviewer"));
    assert!(agy_fm.contains("tools:\n  - read_file"));
    assert!(!agy_fm.contains("write_file"));
    assert!(!agy_fm.contains("edit_file"));
    assert!(!agy_fm.contains("run_command"));
    assert!(!agy_fm.contains("mcp_"));
    assert!(agy.ends_with(&format!("{MARKER}\n")));

    let codex = must(render_expert(Agent::Codex.definition(), content));
    let doc: toml_edit::DocumentMut = must(codex.parse());
    assert_eq!(doc["name"].as_str(), Some("code-reviewer"));
    assert_eq!(doc["sandbox_mode"].as_str(), Some("read-only"));
    assert!(codex.ends_with(&format!("{}\n", marker_for(Agent::Codex.definition()))));
}

#[test]
fn bug_hunter_renders_and_exposes_bug_ledger_allowlist_across_hosts() {
    let (_, content) = some(EXPERTS.iter().find(|(name, _)| *name == "bug-hunter"));

    let claude = must(render_expert(Agent::ClaudeCode.definition(), content));
    let (claude_fm, _) = frontmatter(&claude);
    assert_eq!(fm_field(claude_fm, "name").as_deref(), Some("bug-hunter"));
    let claude_tools = some(fm_field(claude_fm, "tools"));
    for tool in [
        "mcp__forge__submit_task",
        "mcp__forge__get_bug",
        "mcp__forge__list_bugs",
        "mcp__forge__record_bug",
        "mcp__forge__resolve_bug",
    ] {
        assert!(claude_tools.contains(tool), "Claude 缺工具：{tool}");
    }
    assert!(!claude_tools.contains("update_bug"));
    assert!(!claude_tools.contains("add_tasks"));

    let agy = must(render_expert(Agent::Antigravity.definition(), content));
    let (agy_fm, _) = frontmatter(&agy);
    assert!(agy_fm.contains("  - read_file"));
    assert!(agy_fm.contains("  - edit_file"));
    assert!(agy_fm.contains("  - write_file"));
    assert!(agy_fm.contains("  - run_command"));

    let codex = must(render_expert(Agent::Codex.definition(), content));
    let doc: toml_edit::DocumentMut = must(codex.parse());
    assert_eq!(doc["name"].as_str(), Some("bug-hunter"));
    assert!(doc.get("sandbox_mode").is_none());

    let allowlist = some(expert_mcp_allowlist(
        Agent::ClaudeCode.definition(),
        std::path::Path::new("."),
        "bug-hunter",
    ));
    for tool in [
        "submit_task",
        "get_bug",
        "list_bugs",
        "record_bug",
        "resolve_bug",
    ] {
        assert!(allowlist.iter().any(|t| t == tool), "白名单缺 {tool}");
    }
    assert!(!allowlist.iter().any(|t| t == "update_bug"));
    assert!(!allowlist.iter().any(|t| t == "add_tasks"));
}

#[test]
fn all_experts_have_no_legacy_ghost_references_and_valid_allowlists() {
    for (name, content) in EXPERTS {
        for legacy in [
            "code-master",
            "review_goal",
            "submitTask",
            "job_list",
            "data-dockkit-",
            "DELIVERY_TIER_MEANINGS",
            "coding-feature",
            "coding-enhance",
            "coding-refactor",
            "coding-fix",
            "test-gen-scripts",
            "test-gen-contracts",
            "test-gen-journeys",
        ] {
            assert!(
                !content.contains(legacy),
                "专家 {name} 不应残留旧引用：{legacy}"
            );
        }
        let allowlist = some(expert_mcp_allowlist(
            Agent::ClaudeCode.definition(),
            std::path::Path::new("."),
            name,
        ));
        if *name == "triage-analyst" {
            assert!(
                allowlist.iter().any(|t| t == "get_bug")
                    && allowlist.iter().any(|t| t == "list_bugs"),
                "triage-analyst 白名单应含 get_bug 与 list_bugs"
            );
        } else {
            assert!(
                allowlist.iter().any(|t| t == "submit_task"),
                "专家 {name} 白名单应含 submit_task"
            );
        }
    }
    let triage_allowlist = some(expert_mcp_allowlist(
        Agent::ClaudeCode.definition(),
        std::path::Path::new("."),
        "triage-analyst",
    ));
    assert!(!triage_allowlist.iter().any(|t| t == "submit_triage"));
}
