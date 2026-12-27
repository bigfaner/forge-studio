use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{CapabilityError, CapabilityKind, agent_digest_key};
use crate::install::write_atomic;
use crate::{Agent, Scope};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestsFile {
    #[serde(default)]
    pub skills: BTreeMap<String, EntryDigests>,
    #[serde(default)]
    pub experts: BTreeMap<String, EntryDigests>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryDigests {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical: Option<String>,
    #[serde(default)]
    pub agents: BTreeMap<String, Option<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<String, ProjectDigests>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDigests {
    #[serde(default)]
    pub agents: BTreeMap<String, Option<String>>,
}

impl DigestsFile {
    pub(super) fn lookup(
        &self,
        kind: CapabilityKind,
        name: &str,
        agent: Agent,
        scope: Scope,
        project_key: &str,
    ) -> Option<String> {
        let entry = match kind {
            CapabilityKind::Skill => self.skills.get(name)?,
            CapabilityKind::Expert => self.experts.get(name)?,
        };
        let agents = match scope {
            Scope::User => &entry.agents,
            Scope::Project => &entry.projects.get(project_key)?.agents,
        };
        agents.get(&agent_digest_key(agent)).cloned().flatten()
    }

    pub(super) fn set(
        &mut self,
        kind: CapabilityKind,
        name: &str,
        agent: Agent,
        scope: Scope,
        project_key: &str,
        digest: Option<String>,
    ) {
        let table = match kind {
            CapabilityKind::Skill => &mut self.skills,
            CapabilityKind::Expert => &mut self.experts,
        };
        let key = agent_digest_key(agent);
        if let Some(digest) = digest {
            let entry = table.entry(name.to_owned()).or_default();
            let agents = match scope {
                Scope::User => &mut entry.agents,
                Scope::Project => {
                    &mut entry
                        .projects
                        .entry(project_key.to_owned())
                        .or_default()
                        .agents
                }
            };
            agents.insert(key, Some(digest));
            return;
        }
        let Some(entry) = table.get_mut(name) else {
            return;
        };
        match scope {
            Scope::User => {
                entry.agents.remove(&key);
            }
            Scope::Project => {
                let Some(project) = entry.projects.get_mut(project_key) else {
                    return;
                };
                project.agents.remove(&key);
                if project.agents.is_empty() {
                    entry.projects.remove(project_key);
                }
            }
        }
    }
}

pub(crate) fn load(cap_root: &Path) -> (DigestsFile, Vec<String>) {
    let file = cap_root.join("digests.json");
    match fs::read_to_string(&file) {
        Ok(text) => match serde_json::from_str::<DigestsFile>(&text) {
            Ok(digests) => (digests, Vec::new()),
            Err(e) => (
                DigestsFile::default(),
                vec![format!("digests.json 非法，视为空摘要表：{e}")],
            ),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => (DigestsFile::default(), Vec::new()),
        Err(e) => (
            DigestsFile::default(),
            vec![format!("digests.json 不可读，视为空摘要表：{e}")],
        ),
    }
}

pub(crate) fn store(cap_root: &Path, digests: &DigestsFile) -> Result<(), CapabilityError> {
    let text = serde_json::to_string_pretty(digests).map_err(io::Error::other)?;
    write_atomic(&cap_root.join("digests.json"), &text)?;
    Ok(())
}
