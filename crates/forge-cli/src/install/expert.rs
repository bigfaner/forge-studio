//! 专家分发：六份 Claude Code 子代理文件，按文件尾归属标记决定覆盖与卸载。

use std::fs;
use std::io;
use std::path::Path;

pub(crate) const MARKER: &str = "<!-- forge-studio:expert -->";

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
];

#[expect(
    clippy::print_stderr,
    reason = "跳过已有非托管专家文件时需向标准错误提示用户"
)]
pub(crate) fn install(root: &Path) -> io::Result<()> {
    let agents = root.join(".claude").join("agents");
    for (name, content) in EXPERTS {
        let target = agents.join(format!("{name}.md"));
        if let Ok(existing) = fs::read_to_string(&target)
            && !existing.contains(MARKER)
        {
            eprintln!(
                "[forge-studio] 跳过已存在的专家文件（无归属标记）：{}",
                target.display()
            );
            continue;
        }
        super::write_atomic(&target, content)?;
    }
    Ok(())
}

pub(crate) fn uninstall(root: &Path) -> io::Result<()> {
    let agents = root.join(".claude").join("agents");
    for (name, _) in EXPERTS {
        let target = agents.join(format!("{name}.md"));
        let Ok(existing) = fs::read_to_string(&target) else {
            continue;
        };
        if existing.contains(MARKER) {
            fs::remove_file(&target)?;
        }
    }
    Ok(())
}
