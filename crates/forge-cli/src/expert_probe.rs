//! 生产专家探针：按会话前缀反查执行器，再映射到 agent 应用定义，探测项目级与用户级 agents 目录。

use std::path::PathBuf;

use forge_agents::{AGENTS, AgentDefinition, Scope, agents_dir, is_expert_file_installed};
use forge_dispatch::session_identity::{Executor, executor_of};
use forge_infra::ports::EnvProbe;
use forge_mcp::render::{ExpertProbe, ProbeContext};

const EXECUTOR_CLI_NAMES: [(Executor, &str); 3] = [
    (Executor::ClaudeCode, "claude"),
    (Executor::Agy, "agy"),
    (Executor::Codex, "codex"),
];

fn definition_of(executor: Executor) -> Option<&'static AgentDefinition> {
    let cli_name = EXECUTOR_CLI_NAMES
        .iter()
        .find(|(known, _)| *known == executor)
        .map(|(_, cli_name)| *cli_name)?;
    AGENTS
        .iter()
        .find(|agent| agent.definition().identity.cli_name == cli_name)
        .map(|agent| agent.definition())
}

#[derive(Debug, Clone)]
pub(crate) struct HostAgentDirProbe {
    home_root: Option<PathBuf>,
}

impl HostAgentDirProbe {
    #[must_use]
    pub(crate) fn from_env(probe: &dyn EnvProbe) -> Self {
        let home_root = probe
            .env_var("USERPROFILE")
            .filter(|home| !home.is_empty())
            .or_else(|| probe.env_var("HOME").filter(|home| !home.is_empty()))
            .map(PathBuf::from);
        Self { home_root }
    }
}

impl ExpertProbe for HostAgentDirProbe {
    fn is_installed(&self, expert: &str, ctx: &ProbeContext<'_>) -> bool {
        let Some(executor) = executor_of(ctx.session_id) else {
            return false;
        };
        let Some(definition) = definition_of(executor) else {
            return false;
        };
        if let Some(project_root) = ctx.project_root {
            let project_dir = agents_dir(definition, Scope::Project, project_root);
            if is_expert_file_installed(definition, &project_dir, expert) {
                return true;
            }
        }
        let Some(home_root) = self.home_root.as_deref() else {
            return false;
        };
        let user_dir = agents_dir(definition, Scope::User, home_root);
        is_expert_file_installed(definition, &user_dir, expert)
    }
}
