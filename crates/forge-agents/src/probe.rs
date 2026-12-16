use std::path::{Path, PathBuf};

use crate::definition::AgentDefinition;
use crate::layout::Scope;
use crate::render::expert_file;

#[must_use]
pub fn agents_dir(definition: &AgentDefinition, scope: Scope, root: &Path) -> PathBuf {
    definition.install.layout(scope).agents_dir.resolve(root)
}

#[must_use]
pub fn is_expert_file_installed(
    definition: &AgentDefinition,
    agents_dir: &Path,
    name: &str,
) -> bool {
    std::fs::metadata(expert_file(definition, agents_dir, name)).is_ok_and(|meta| meta.is_file())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::{agents_dir, is_expert_file_installed};
    use crate::definition::{AGENTS, Agent};
    use crate::layout::Scope;

    #[test]
    fn agents_dir_resolves_six_layouts() {
        let home = tempdir().expect("home tempdir");
        let project = tempdir().expect("project tempdir");
        for agent in AGENTS {
            let def = agent.definition();
            assert_eq!(
                agents_dir(def, Scope::User, home.path()),
                home.path().join(
                    def.install
                        .user
                        .agents_dir
                        .0
                        .replace('/', std::path::MAIN_SEPARATOR_STR)
                )
            );
            assert_eq!(
                agents_dir(def, Scope::Project, project.path()),
                project.path().join(
                    def.install
                        .project
                        .agents_dir
                        .0
                        .replace('/', std::path::MAIN_SEPARATOR_STR)
                )
            );
        }
    }

    #[test]
    fn expert_file_installed_follows_layout_shape() {
        let dir = tempdir().expect("agents tempdir");
        let claude = Agent::ClaudeCode.definition();
        let agy = Agent::Antigravity.definition();
        let codex = Agent::Codex.definition();

        assert!(!is_expert_file_installed(claude, dir.path(), "architect"));
        fs::write(dir.path().join("architect.md"), "md").expect("write md");
        assert!(is_expert_file_installed(claude, dir.path(), "architect"));
        assert!(!is_expert_file_installed(codex, dir.path(), "architect"));

        fs::write(dir.path().join("agy.toml"), "toml").expect("write toml");
        assert!(!is_expert_file_installed(agy, dir.path(), "agy"));
        fs::create_dir_all(dir.path().join("agy")).expect("mkdir nested");
        fs::write(dir.path().join("agy").join("agent.md"), "md").expect("write nested");
        assert!(is_expert_file_installed(agy, dir.path(), "agy"));
    }
}
