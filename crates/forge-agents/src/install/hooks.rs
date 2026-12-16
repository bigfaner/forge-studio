//! hooks 配置读写的薄调用层：解释器在 hooks_config，这里按 Agent 查定义转发。

use std::io;
use std::path::Path;

use crate::Agent;
use crate::hooks_config;
pub(crate) use crate::hooks_config::Outcome;

pub(crate) fn validate(agent: Agent, file: &Path) -> Result<(), io::Error> {
    hooks_config::validate(agent.definition(), file)
}

pub(crate) fn install(agent: Agent, file: &Path, exe: &Path) -> Result<Outcome, io::Error> {
    hooks_config::install(agent.definition(), file, exe)
}

pub(crate) fn uninstall(agent: Agent, file: &Path) -> Result<Outcome, io::Error> {
    hooks_config::uninstall(agent.definition(), file)
}
