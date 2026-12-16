//! 专家分发：档案清单经渲染后落点，frontmatter 由渲染生成，
//! 按文件尾归属标记决定覆盖与卸载。

use std::fs;
use std::io;
use std::path::Path;

use crate::{AgentDefinition, EXPERTS, expert_file, marker_for, render_expert};

use super::InstallError;
use super::write_atomic;

#[expect(
    clippy::print_stderr,
    reason = "跳过已有非托管专家文件时需向标准错误提示用户"
)]
pub(crate) fn install(agents: &Path, definition: &AgentDefinition) -> Result<(), InstallError> {
    let marker = marker_for(definition);
    for (name, content) in EXPERTS {
        let target = expert_file(definition, agents, name);
        if let Ok(existing) = fs::read_to_string(&target)
            && !existing.contains(marker)
        {
            eprintln!(
                "[forge-studio] 跳过已存在的专家文件（无归属标记）：{}",
                target.display()
            );
            continue;
        }
        let rendered = render_expert(definition, content)?;
        write_atomic(&target, &rendered)?;
    }
    Ok(())
}

pub(crate) fn uninstall(agents: &Path, definition: &AgentDefinition) -> io::Result<()> {
    let marker = marker_for(definition);
    for (name, _) in EXPERTS {
        let target = expert_file(definition, agents, name);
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
