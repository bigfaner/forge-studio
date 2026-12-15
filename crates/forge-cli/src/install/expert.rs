//! 专家分发：档案清单经宿主渲染后落点，frontmatter 由宿主渲染生成，
//! 按文件尾归属标记决定覆盖与卸载。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub(crate) const MARKER: &str = "<!-- forge-studio:expert -->";
pub(crate) const CODEX_MARKER: &str = "# forge-studio:expert";

pub(crate) fn marker_for(host: super::render::Host) -> &'static str {
    match host {
        super::render::Host::ClaudeCode | super::render::Host::Antigravity => MARKER,
        super::render::Host::Codex => CODEX_MARKER,
    }
}

/// (文件名, 正本)；正本经 `include_str!` 编译内嵌。
pub(crate) const EXPERTS: &[(&str, &str)] = &[
    (
        "architect",
        include_str!("../../assets/experts/architect.md"),
    ),
    (
        "design-reviewer",
        include_str!("../../assets/experts/design-reviewer.md"),
    ),
    (
        "formal-verifier",
        include_str!("../../assets/experts/formal-verifier.md"),
    ),
    (
        "ui-designer",
        include_str!("../../assets/experts/ui-designer.md"),
    ),
    (
        "test-master",
        include_str!("../../assets/experts/test-master.md"),
    ),
    (
        "security-auditor",
        include_str!("../../assets/experts/security-auditor.md"),
    ),
    (
        "task-reviewer",
        include_str!("../../assets/experts/task-reviewer.md"),
    ),
    (
        "ac-auditor",
        include_str!("../../assets/experts/ac-auditor.md"),
    ),
    (
        "feature-builder",
        include_str!("../../assets/experts/feature-builder.md"),
    ),
    (
        "refactor-surgeon",
        include_str!("../../assets/experts/refactor-surgeon.md"),
    ),
    (
        "ui-craftsman",
        include_str!("../../assets/experts/ui-craftsman.md"),
    ),
    (
        "tech-writer",
        include_str!("../../assets/experts/tech-writer.md"),
    ),
    (
        "test-runner",
        include_str!("../../assets/experts/test-runner.md"),
    ),
    (
        "test-script-author",
        include_str!("../../assets/experts/test-script-author.md"),
    ),
    (
        "test-contract-author",
        include_str!("../../assets/experts/test-contract-author.md"),
    ),
    (
        "test-journey-author",
        include_str!("../../assets/experts/test-journey-author.md"),
    ),
    (
        "triage-analyst",
        include_str!("../../assets/experts/triage-analyst.md"),
    ),
    (
        "forge-worker",
        include_str!("../../assets/experts/forge-worker.md"),
    ),
];

fn expert_file(host: super::render::Host, agents: &Path, name: &str) -> PathBuf {
    match host {
        super::render::Host::ClaudeCode => agents.join(format!("{name}.md")),
        super::render::Host::Antigravity => agents.join(name).join("agent.md"),
        super::render::Host::Codex => agents.join(format!("{name}.toml")),
    }
}

#[expect(
    clippy::print_stderr,
    reason = "跳过已有非托管专家文件时需向标准错误提示用户"
)]
pub(crate) fn install(agents: &Path, host: super::render::Host) -> Result<(), super::InstallError> {
    let marker = marker_for(host);
    for (name, content) in EXPERTS {
        let target = expert_file(host, agents, name);
        if let Ok(existing) = fs::read_to_string(&target)
            && !existing.contains(marker)
        {
            eprintln!(
                "[forge-studio] 跳过已存在的专家文件（无归属标记）：{}",
                target.display()
            );
            continue;
        }
        let rendered = super::render::render_expert(host, content)?;
        super::write_atomic(&target, &rendered)?;
    }
    Ok(())
}

pub(crate) fn uninstall(agents: &Path, host: super::render::Host) -> io::Result<()> {
    let marker = marker_for(host);
    for (name, _) in EXPERTS {
        let target = expert_file(host, agents, name);
        let Ok(existing) = fs::read_to_string(&target) else {
            continue;
        };
        if existing.contains(marker) {
            fs::remove_file(&target)?;
            if host == super::render::Host::Antigravity
                && let Some(dir) = target.parent()
                && dir != agents
            {
                super::prune_dir_if_empty(dir);
            }
        }
    }
    super::prune_dir_if_empty(agents);
    Ok(())
}
