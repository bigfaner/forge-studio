//! 专家分发：档案清单经渲染后落点，frontmatter 由渲染生成，
//! 按文件尾归属标记决定覆盖与卸载。

use std::fs;
use std::io;
use std::path::Path;

use crate::{AgentDefinition, EXPERTS, expert_file, marker_for, render_expert};

use super::InstallError;
use super::write_atomic;

pub(crate) fn install(agents: &Path, definition: &AgentDefinition) -> Result<(), InstallError> {
    for (name, content) in EXPERTS {
        install_one(agents, definition, name, content)?;
    }
    Ok(())
}

pub(crate) fn install_one(
    agents: &Path,
    definition: &AgentDefinition,
    name: &str,
    content: &str,
) -> Result<(), InstallError> {
    let target = expert_file(definition, agents, name);
    if foreign_unmanaged(&target, marker_for(definition)) {
        skip_foreign(&target);
        return Ok(());
    }
    let rendered = render_expert(definition, content)?;
    write_atomic(&target, &rendered)?;
    Ok(())
}

pub(crate) fn install_custom(
    agents: &Path,
    definition: &AgentDefinition,
    name: &str,
    rendered: &str,
) -> Result<(), InstallError> {
    let target = expert_file(definition, agents, name);
    if foreign_unmanaged(&target, marker_for(definition)) {
        skip_foreign(&target);
        return Ok(());
    }
    write_atomic(&target, rendered)?;
    Ok(())
}

#[expect(
    clippy::print_stderr,
    reason = "跳过已有非托管专家文件时需向标准错误提示用户"
)]
fn skip_foreign(target: &Path) {
    eprintln!(
        "[forge-studio] 跳过已存在的专家文件（无归属标记）：{}",
        target.display()
    );
}

fn foreign_unmanaged(target: &Path, marker: &str) -> bool {
    fs::read_to_string(target).is_ok_and(|existing| !existing.contains(marker))
}

pub(crate) fn uninstall(agents: &Path, definition: &AgentDefinition) -> io::Result<()> {
    for (name, _) in EXPERTS {
        uninstall_one(agents, definition, name)?;
    }
    super::prune_dir_if_empty(agents);
    Ok(())
}

pub(crate) fn uninstall_one(
    agents: &Path,
    definition: &AgentDefinition,
    name: &str,
) -> io::Result<bool> {
    let target = expert_file(definition, agents, name);
    let Ok(existing) = fs::read_to_string(&target) else {
        return Ok(false);
    };
    if !existing.contains(marker_for(definition)) {
        return Ok(false);
    }
    fs::remove_file(&target)?;
    if definition.install.expert_file.nested_file.is_some()
        && let Some(dir) = target.parent()
        && dir != agents
    {
        super::prune_dir_if_empty(dir);
    }
    super::prune_dir_if_empty(agents);
    Ok(true)
}
