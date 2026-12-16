//! 专家分发：档案清单经渲染后落点，frontmatter 由渲染生成，
//! 按文件尾归属标记决定覆盖与卸载；渲染与文件形态解释在 forge-agents。

use forge_agents::AgentDefinition;
use std::fs;
use std::io;
use std::path::Path;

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

#[expect(
    clippy::print_stderr,
    reason = "跳过已有非托管专家文件时需向标准错误提示用户"
)]
pub(crate) fn install(
    agents: &Path,
    definition: &AgentDefinition,
) -> Result<(), super::InstallError> {
    let marker = forge_agents::marker_for(definition);
    for (name, content) in EXPERTS {
        let target = forge_agents::expert_file(definition, agents, name);
        if let Ok(existing) = fs::read_to_string(&target)
            && !existing.contains(marker)
        {
            eprintln!(
                "[forge-studio] 跳过已存在的专家文件（无归属标记）：{}",
                target.display()
            );
            continue;
        }
        let rendered = forge_agents::render_expert(definition, content)?;
        super::write_atomic(&target, &rendered)?;
    }
    Ok(())
}

pub(crate) fn uninstall(agents: &Path, definition: &AgentDefinition) -> io::Result<()> {
    let marker = forge_agents::marker_for(definition);
    for (name, _) in EXPERTS {
        let target = forge_agents::expert_file(definition, agents, name);
        let Ok(existing) = fs::read_to_string(&target) else {
            continue;
        };
        if existing.contains(marker) {
            fs::remove_file(&target)?;
            if definition.install.expert_file.nested_file.is_some()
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
