//! hooks 配置读写的薄调用层：解释器在 hooks_config，这里按 Agent 查定义转发。

use std::io;
use std::path::Path;

use crate::hooks_config;
pub(crate) use crate::hooks_config::Outcome;
use crate::{Agent, HookEntry};

pub(crate) fn validate(agent: Agent, file: &Path) -> Result<(), io::Error> {
    hooks_config::validate(agent.definition(), file)
}

pub(crate) fn install(agent: Agent, file: &Path, exe: &Path) -> Result<Outcome, io::Error> {
    hooks_config::install(agent.definition(), file, exe)
}

pub(crate) fn uninstall(agent: Agent, file: &Path) -> Result<Outcome, io::Error> {
    hooks_config::uninstall(agent.definition(), file)
}

pub(crate) fn install_entry(
    agent: Agent,
    file: &Path,
    entry: HookEntry,
    exe: &Path,
) -> Result<Outcome, io::Error> {
    hooks_config::install_entry(agent.definition(), file, entry, exe)
}

pub(crate) fn uninstall_entry(
    agent: Agent,
    file: &Path,
    entry: HookEntry,
) -> Result<Outcome, io::Error> {
    hooks_config::uninstall_entry(agent.definition(), file, entry)
}
