//! 专家分发的判据：文件名集合、工具字段映射、快照逐字节比对、归属标记四种处置。
#[path = "../src/install/mod.rs"]
mod install;

use std::fs;
use std::path::Path;
use tempfile::tempdir;

use forge_infra::ports::{RunError, RunOutput};

use install::{
    CommandRunner, InstallArgs,
    args::{AgentArg, Scope},
    expert,
    render::{Host, render_expert, render_method_text},
};

/// 缺席判定不在本组判据焦点内：统一注入 claude 已在 PATH 上的形态。
fn run_ok(
    args: &InstallArgs,
    home: &Path,
    project: &Path,
    runner: &dyn CommandRunner,
) -> Result<(), install::InstallError> {
    install::run(args, home, project, runner, Some("claude"))
}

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

const EXPERT_NAMES: &[&str] = &[
    "architect",
    "design-reviewer",
    "formal-verifier",
    "ui-designer",
    "test-master",
    "security-auditor",
    "task-reviewer",
    "ac-auditor",
    "feature-builder",
    "refactor-surgeon",
    "ui-craftsman",
    "tech-writer",
    "test-runner",
    "test-script-author",
    "test-contract-author",
    "test-journey-author",
    "triage-analyst",
    "forge-worker",
];

/// 只让登记路径返回成功，判据焦点在专家文件落点上。
struct NoopRunner;

impl CommandRunner for NoopRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Ok(RunOutput {
            stdout: String::new(),
            stderr: String::new(),
            code: 0,
        })
    }
}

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

fn install_args(scope: Scope) -> InstallArgs {
    InstallArgs {
        agent: AgentArg::Claude,
        scope,
        uninstall: false,
    }
}

fn uninstall_args(scope: Scope) -> InstallArgs {
    InstallArgs {
        agent: AgentArg::Claude,
        scope,
        uninstall: true,
    }
}

fn agents_dir(root: &Path) -> std::path::PathBuf {
    root.join(".claude").join("agents")
}

fn installed_names(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = must(fs::read_dir(agents_dir(root)))
        .filter_map(|entry| must(entry).file_name().into_string().ok())
        .collect();
    names.sort();
    names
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
    format!("{out}{body}{}\n", expert::MARKER)
}

#[test]
fn file_set_user_and_project_match_expected() {
    let mut expected: Vec<String> = EXPERT_NAMES.iter().map(|n| format!("{n}.md")).collect();
    expected.sort();
    for scope in [Scope::User, Scope::Project] {
        let root = must(tempdir());
        must(run_ok(
            &install_args(scope),
            root.path(),
            root.path(),
            &NoopRunner,
        ));
        assert_eq!(installed_names(root.path()), expected, "{scope} 文件名集合");
    }
}

#[test]
fn tool_mapping_follows_replacement_table() {
    for (name, content) in expert::EXPERTS {
        let rendered = must(render_expert(Host::ClaudeCode, content));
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
    for (name, content) in expert::EXPERTS {
        if *name == "forge-worker" {
            continue;
        }
        let path = format!(
            "{}/tests/fixture/experts-dsh/{name}.md",
            env!("CARGO_MANIFEST_DIR")
        );
        let snapshot = must(fs::read_to_string(path));
        let rendered = must(render_expert(Host::ClaudeCode, content));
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
    for (name, content) in expert::EXPERTS {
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
    for (name, content) in expert::EXPERTS {
        let Some(baseline) = baseline(&format!("experts/{name}.md")) else {
            continue;
        };
        let rendered = must(render_expert(Host::ClaudeCode, content));
        assert_eq!(
            rendered.as_bytes(),
            baseline,
            "{name} 按 Claude Code 渲染与改动前逐字节相同"
        );
    }
    let tenets = install::TENETS;
    if let Some(baseline) = baseline("tenets.md") {
        assert_eq!(
            must(render_method_text(Host::ClaudeCode, tenets)).as_bytes(),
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
    for (name, content) in expert::EXPERTS {
        let Some(baseline) = baseline(&format!("{name}.md")) else {
            continue;
        };
        let rendered = must(render_expert(Host::Antigravity, content));
        assert_eq!(
            rendered.as_bytes(),
            baseline,
            "{name} 按 Antigravity 渲染与基线逐字节相同"
        );
    }
}

#[test]
fn install_skips_existing_file_without_marker() {
    let root = must(tempdir());
    must(fs::create_dir_all(agents_dir(root.path())));
    let target = agents_dir(root.path()).join("architect.md");
    must(fs::write(&target, "外来的同名文件\n"));
    let before = must(fs::read_to_string(&target));

    must(run_ok(
        &install_args(Scope::User),
        root.path(),
        root.path(),
        &NoopRunner,
    ));

    assert_eq!(
        must(fs::read_to_string(&target)),
        before,
        "无标记同名文件不覆盖"
    );
    assert_eq!(
        installed_names(root.path()).len(),
        EXPERT_NAMES.len(),
        "其余专家照常写入"
    );
}

#[test]
fn repeated_install_overwrites_file_with_marker() {
    let root = must(tempdir());
    must(run_ok(
        &install_args(Scope::User),
        root.path(),
        root.path(),
        &NoopRunner,
    ));
    let (_, content) = frontmatter(some(
        expert::EXPERTS
            .iter()
            .find(|(name, _)| *name == "architect")
            .map(|(_, c)| *c),
    ));
    let target = agents_dir(root.path()).join("architect.md");
    must(fs::write(
        &target,
        format!(
            "---\nname: architect\ndescription: 旧描述\n---\n{content}{}\n",
            expert::MARKER
        ),
    ));

    must(run_ok(
        &install_args(Scope::User),
        root.path(),
        root.path(),
        &NoopRunner,
    ));

    let asset = some(
        expert::EXPERTS
            .iter()
            .find(|(name, _)| *name == "architect")
            .map(|(_, c)| *c),
    );
    let rendered = must(render_expert(Host::ClaudeCode, asset));
    assert_eq!(
        must(fs::read_to_string(&target)),
        rendered,
        "带标记同名文件被覆盖为渲染产物"
    );
}

#[test]
fn uninstall_removes_only_marked_files() {
    let root = must(tempdir());
    must(run_ok(
        &install_args(Scope::User),
        root.path(),
        root.path(),
        &NoopRunner,
    ));
    let target = agents_dir(root.path()).join("architect.md");
    must(fs::write(&target, "外来的同名文件\n"));

    must(run_ok(
        &uninstall_args(Scope::User),
        root.path(),
        root.path(),
        &NoopRunner,
    ));

    assert_eq!(
        installed_names(root.path()),
        vec!["architect.md".to_string()],
        "只移除带标记的专家文件"
    );
    assert_eq!(
        must(fs::read_to_string(&target)),
        "外来的同名文件\n",
        "不带标记的同名文件不动"
    );
}

#[test]
fn uninstall_without_install_is_noop() {
    let root = must(tempdir());
    must(run_ok(
        &uninstall_args(Scope::User),
        root.path(),
        root.path(),
        &NoopRunner,
    ));
    assert!(!agents_dir(root.path()).exists(), "无安装时不建目录");
}

const CODEX_BUILTIN_SUBAGENT_NAMES: &[&str] = &["default", "worker", "explorer"];
const CODEX_READONLY_EXPERTS: &[&str] = &["task-reviewer", "triage-analyst", "test-master"];

#[test]
fn expert_names_do_not_collide_with_codex_builtin_subagents() {
    for (name, content) in expert::EXPERTS {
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
    assert_eq!(expert::EXPERTS.len(), 18);
    for (name, content) in expert::EXPERTS {
        let (fm, body) = frontmatter(content);
        let expected_desc = some(fm_field(fm, "description"));
        let expected_body = body
            .trim_end_matches(['\r', '\n'])
            .strip_suffix(expert::MARKER)
            .map_or_else(
                || body.to_string(),
                |s| format!("{}\n", s.trim_end_matches(['\r', '\n'])),
            );

        let rendered = must(render_expert(Host::Codex, content));
        assert!(
            rendered.ends_with(&format!("{}\n", expert::CODEX_MARKER)),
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
            !instructions.contains(expert::MARKER),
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
