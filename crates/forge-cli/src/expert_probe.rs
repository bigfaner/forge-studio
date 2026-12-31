//! 生产专家探针：按会话前缀反查执行器，再映射到 agent 应用定义，探测项目级与用户级 agents 目录。

use std::path::PathBuf;

use forge_agents::{AGENTS, AgentDefinition, Scope, agents_dir, is_expert_file_installed};
use forge_dispatch::session_identity::{Agent as SessionAgent, executor_of};
use forge_infra::ports::EnvProbe;
use forge_mcp::render::{ExpertProbe, ProbeContext};

fn definition_of(executor: SessionAgent) -> Option<&'static AgentDefinition> {
    definition_of_cli_name(executor.cli_name())
}

fn definition_of_cli_name(cli_name: &str) -> Option<&'static AgentDefinition> {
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use tempfile::tempdir;

    use super::*;

    struct StubEnvProbe {
        home: Option<PathBuf>,
    }

    impl EnvProbe for StubEnvProbe {
        fn env_var(&self, name: &str) -> Option<String> {
            if name == "HOME" {
                return self
                    .home
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned());
            }
            None
        }

        fn path_exists(&self, _path: &Path) -> bool {
            false
        }

        fn cwd(&self) -> PathBuf {
            PathBuf::new()
        }
    }

    fn write_expert(dir: &Path, expert: &str) {
        fs::create_dir_all(dir).expect("create agents dir");
        fs::write(dir.join(format!("{expert}.md")), "expert").expect("write expert");
    }

    #[test]
    fn every_session_agent_cli_name_resolves_to_exactly_one_agent_definition() {
        for executor in [
            SessionAgent::ClaudeCode,
            SessionAgent::Agy,
            SessionAgent::Codex,
            SessionAgent::Pi,
            SessionAgent::OpenCode,
        ] {
            let cli_name = executor.cli_name();
            let resolved: Vec<&str> = AGENTS
                .iter()
                .filter(|agent| agent.definition().identity.cli_name == cli_name)
                .map(|agent| agent.definition().identity.cli_name)
                .collect();
            assert_eq!(
                resolved,
                vec![cli_name],
                "{cli_name} 应对应且只对应一个 Agent 定义"
            );
            assert_eq!(
                definition_of(executor).map(|definition| definition.identity.cli_name),
                Some(cli_name)
            );
        }
    }

    #[test]
    fn pi_probe_finds_project_level_expert_in_dot_pi_agents() {
        let home = tempdir().expect("home tempdir");
        let project = tempdir().expect("project tempdir");
        write_expert(&project.path().join(".pi").join("agents"), "rust-expert");

        let env = StubEnvProbe {
            home: Some(home.path().to_path_buf()),
        };
        let probe = HostAgentDirProbe::from_env(&env);
        let ctx = ProbeContext {
            session_id: "pi:s1",
            project_root: Some(project.path()),
        };

        assert!(probe.is_installed("rust-expert", &ctx));
    }

    #[test]
    fn pi_probe_falls_back_to_user_level_expert_in_dot_pi_agent_agents() {
        let home = tempdir().expect("home tempdir");
        let project = tempdir().expect("project tempdir");
        write_expert(
            &home.path().join(".pi").join("agent").join("agents"),
            "rust-expert",
        );

        let env = StubEnvProbe {
            home: Some(home.path().to_path_buf()),
        };
        let probe = HostAgentDirProbe::from_env(&env);

        assert!(probe.is_installed(
            "rust-expert",
            &ProbeContext {
                session_id: "pi:s1",
                project_root: Some(project.path()),
            },
        ));
        assert!(probe.is_installed(
            "rust-expert",
            &ProbeContext {
                session_id: "pi:s1",
                project_root: None,
            },
        ));
    }

    #[test]
    fn pi_probe_returns_false_when_expert_is_absent() {
        let home = tempdir().expect("home tempdir");
        let project = tempdir().expect("project tempdir");

        let env_with_home = StubEnvProbe {
            home: Some(home.path().to_path_buf()),
        };
        let probe_with_home = HostAgentDirProbe::from_env(&env_with_home);
        assert!(!probe_with_home.is_installed(
            "missing",
            &ProbeContext {
                session_id: "pi:s1",
                project_root: Some(project.path()),
            },
        ));

        let env_without_home = StubEnvProbe { home: None };
        let probe_without_home = HostAgentDirProbe::from_env(&env_without_home);
        assert!(!probe_without_home.is_installed(
            "missing",
            &ProbeContext {
                session_id: "pi:s1",
                project_root: Some(project.path()),
            },
        ));
    }

    #[test]
    fn opencode_probe_finds_project_level_expert_in_dot_opencode_agents() {
        let home = tempdir().expect("home tempdir");
        let project = tempdir().expect("project tempdir");
        write_expert(
            &project.path().join(".opencode").join("agents"),
            "rust-expert",
        );

        let env = StubEnvProbe {
            home: Some(home.path().to_path_buf()),
        };
        let probe = HostAgentDirProbe::from_env(&env);
        let ctx = ProbeContext {
            session_id: "opencode:s1",
            project_root: Some(project.path()),
        };

        assert!(probe.is_installed("rust-expert", &ctx));
    }

    #[test]
    fn opencode_probe_falls_back_to_user_level_expert_in_dot_config_opencode_agents() {
        let home = tempdir().expect("home tempdir");
        let project = tempdir().expect("project tempdir");
        write_expert(
            &home.path().join(".config").join("opencode").join("agents"),
            "rust-expert",
        );

        let env = StubEnvProbe {
            home: Some(home.path().to_path_buf()),
        };
        let probe = HostAgentDirProbe::from_env(&env);

        assert!(probe.is_installed(
            "rust-expert",
            &ProbeContext {
                session_id: "opencode:s1",
                project_root: Some(project.path()),
            },
        ));
        assert!(probe.is_installed(
            "rust-expert",
            &ProbeContext {
                session_id: "opencode:s1",
                project_root: None,
            },
        ));
    }

    #[test]
    fn opencode_probe_returns_false_when_expert_is_absent() {
        let home = tempdir().expect("home tempdir");
        let project = tempdir().expect("project tempdir");

        let env_with_home = StubEnvProbe {
            home: Some(home.path().to_path_buf()),
        };
        let probe_with_home = HostAgentDirProbe::from_env(&env_with_home);
        assert!(!probe_with_home.is_installed(
            "missing",
            &ProbeContext {
                session_id: "opencode:s1",
                project_root: Some(project.path()),
            },
        ));

        let env_without_home = StubEnvProbe { home: None };
        let probe_without_home = HostAgentDirProbe::from_env(&env_without_home);
        assert!(!probe_without_home.is_installed(
            "missing",
            &ProbeContext {
                session_id: "opencode:s1",
                project_root: Some(project.path()),
            },
        ));
    }
}
