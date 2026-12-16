//! hooks 配置读写的薄调用层：解释器在 forge-agents 的 hooks_config，这里按 Agent 查定义转发。

use std::io;
use std::path::Path;

use forge_agents::Agent;

pub(crate) use forge_agents::hooks_config::Outcome;

pub(crate) fn validate(agent: Agent, file: &Path) -> Result<(), io::Error> {
    forge_agents::validate(agent.definition(), file)
}

pub(crate) fn install(agent: Agent, file: &Path, exe: &Path) -> Result<Outcome, io::Error> {
    forge_agents::install(agent.definition(), file, exe)
}

pub(crate) fn uninstall(agent: Agent, file: &Path) -> Result<Outcome, io::Error> {
    forge_agents::uninstall(agent.definition(), file)
}
