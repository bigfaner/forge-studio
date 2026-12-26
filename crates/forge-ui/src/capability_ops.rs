use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use forge_agents::Scope;
use forge_agents::capabilities::{self, CapabilityKind};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, EventEmitter, SharedString, WeakEntity, Window};

use crate::catalog;
use crate::common::widgets;
use crate::pages::{NavEvent, NavTarget};

pub type SourceFilesMap = BTreeMap<PathBuf, String>;
pub type SkillSourceCache = BTreeMap<String, Result<SourceFilesMap, String>>;
pub type ExpertSourceCache = BTreeMap<String, Result<String, String>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapabilityEnv {
    pub forge_home: PathBuf,
    pub user_root: PathBuf,
}

impl CapabilityEnv {
    #[must_use]
    pub fn from_system() -> Self {
        Self {
            forge_home: catalog::forge_home(),
            user_root: catalog::user_root(),
        }
    }

    #[must_use]
    pub fn with_roots(forge_home: PathBuf, user_root: PathBuf) -> Self {
        Self {
            forge_home,
            user_root,
        }
    }
}

#[derive(Clone, Debug)]
pub enum WriteJob {
    SaveSkill {
        name: String,
        files: BTreeMap<PathBuf, Vec<u8>>,
        is_new: bool,
    },
    SaveExpert {
        name: String,
        source: String,
        is_new: bool,
    },
    SetEnabled {
        kind: CapabilityKind,
        name: String,
        enabled: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    Saved { name: String },
    SaveFailed { name: String, reason: String },
    Toggled { name: String, enabled: bool },
    ToggleFailed { reason: String },
}

#[must_use]
pub fn perform_write(job: &WriteJob, home: &Path) -> WriteOutcome {
    match job {
        WriteJob::SaveSkill {
            name,
            files,
            is_new,
        } => perform_save_skill(home, name, files, *is_new),
        WriteJob::SaveExpert {
            name,
            source,
            is_new,
        } => perform_save_expert(home, name, source, *is_new),
        WriteJob::SetEnabled {
            kind,
            name,
            enabled,
        } => perform_set_enabled(home, *kind, name, *enabled),
    }
}

#[must_use]
pub fn perform_write_in(env: &CapabilityEnv, job: &WriteJob) -> WriteOutcome {
    perform_write(job, &env.forge_home)
}

#[must_use]
pub fn perform_save_skill(
    home: &Path,
    name: &str,
    files: &BTreeMap<PathBuf, Vec<u8>>,
    is_new: bool,
) -> WriteOutcome {
    let outcome = (|| {
        if is_new {
            capabilities::create_skill(home, name)?;
        }
        capabilities::save_skill(home, name, files)
    })();
    match outcome {
        Ok(()) => WriteOutcome::Saved {
            name: name.to_owned(),
        },
        Err(error) => WriteOutcome::SaveFailed {
            name: name.to_owned(),
            reason: error.to_string(),
        },
    }
}

#[must_use]
pub fn perform_save_expert(home: &Path, name: &str, source: &str, is_new: bool) -> WriteOutcome {
    let outcome = (|| {
        if is_new {
            capabilities::create_expert(home, name)?;
        }
        capabilities::save_expert(home, name, source)
    })();
    match outcome {
        Ok(()) => WriteOutcome::Saved {
            name: name.to_owned(),
        },
        Err(error) => WriteOutcome::SaveFailed {
            name: name.to_owned(),
            reason: error.to_string(),
        },
    }
}

#[must_use]
pub fn perform_set_enabled(
    home: &Path,
    kind: CapabilityKind,
    name: &str,
    enabled: bool,
) -> WriteOutcome {
    match capabilities::set_enabled(home, kind, name, enabled) {
        Ok(()) => WriteOutcome::Toggled {
            name: name.to_owned(),
            enabled,
        },
        Err(error) => WriteOutcome::ToggleFailed {
            reason: error.to_string(),
        },
    }
}

pub fn scan_skills_with_sources(
    env: &CapabilityEnv,
    project_root: Option<&Path>,
    read_skill_files: impl Fn(&catalog::Entry, &Path) -> Result<SourceFilesMap, String>,
) -> (Result<catalog::TwoLevelEntries, String>, SkillSourceCache) {
    let entries = catalog::scan_two_level_with_home(
        CapabilityKind::Skill,
        &env.forge_home,
        &env.user_root,
        project_root,
    );
    let mut sources = BTreeMap::new();
    for entry in entries.user.iter().chain(entries.project.iter().flatten()) {
        if entry.origin == catalog::Origin::Custom && !sources.contains_key(&entry.name) {
            sources.insert(entry.name.clone(), read_skill_files(entry, &env.forge_home));
        }
    }
    (Ok(entries), sources)
}

pub fn scan_experts_with_sources(
    env: &CapabilityEnv,
    project_root: Option<&Path>,
) -> (Result<catalog::TwoLevelEntries, String>, ExpertSourceCache) {
    let entries = catalog::scan_two_level_with_home(
        CapabilityKind::Expert,
        &env.forge_home,
        &env.user_root,
        project_root,
    );
    let mut sources = BTreeMap::new();
    for entry in entries.user.iter().chain(entries.project.iter().flatten()) {
        if entry.origin == catalog::Origin::Custom && !sources.contains_key(&entry.name) {
            let text = capabilities::read_expert(&env.forge_home, &entry.name)
                .map_err(|error| error.to_string());
            sources.insert(entry.name.clone(), text);
        }
    }
    (Ok(entries), sources)
}

#[must_use]
pub fn scan_delete_targets(
    env: &CapabilityEnv,
    kind: CapabilityKind,
    name: &str,
    projects: &[crate::project_list::ProjectRow],
) -> catalog::DeleteScan {
    catalog::scan_delete_targets(kind, name, &env.forge_home, &env.user_root, projects)
}

#[must_use]
pub fn delete_cascade(
    env: &CapabilityEnv,
    kind: CapabilityKind,
    name: &str,
    scan: &catalog::DeleteScan,
) -> catalog::DeleteCascadeOutcome {
    catalog::delete_cascade(&env.forge_home, kind, name, &env.user_root, scan)
}

#[must_use]
pub fn build_delete_dialog_spec(
    kind: CapabilityKind,
    id_prefix: &'static str,
    name: &str,
    lead_text: &'static str,
    scan: &catalog::DeleteScan,
    failures: &[catalog::UninstallFailure],
    user_root: &Path,
) -> widgets::DeleteDialogSpec {
    let total: usize = scan.groups.iter().map(|group| group.targets.len()).sum();
    let confirm_label = if total > 0 {
        format!("删除并卸载 ({total})")
    } else {
        "删除".to_string()
    };
    let agents = catalog::agent_display_names();
    let groups = scan
        .groups
        .iter()
        .map(|group| {
            let targets = group
                .targets
                .iter()
                .map(|target| {
                    let root = target
                        .project
                        .as_ref()
                        .map_or(user_root, |project| project.root.as_path());
                    let path =
                        catalog::install_target_path(kind, target.agent_ix, target.scope, root);
                    let failed_reason = failures
                        .iter()
                        .find(|failure| &failure.target == target)
                        .map(|failure| failure.reason.clone());
                    widgets::DeleteTargetItem {
                        agent_label: agents[target.agent_ix],
                        scope_label: group.label.clone(),
                        path_display: path.display().to_string(),
                        failed_reason,
                    }
                })
                .collect();
            let group_failures = scan
                .failures
                .iter()
                .filter(|failure| failure.project_key == group.project_key)
                .enumerate()
                .map(|(failure_ix, failure)| {
                    let id = match &group.project_key {
                        Some(key) => format!("{id_prefix}-delete-scan-fail-{key}-{failure_ix}"),
                        None => format!("{id_prefix}-delete-scan-fail-user-{failure_ix}"),
                    };
                    widgets::DeleteGroupFailure {
                        id,
                        reason: failure.reason.clone(),
                    }
                })
                .collect();
            widgets::DeleteTargetGroup {
                label: group.label.clone(),
                targets,
                failures: group_failures,
            }
        })
        .collect();
    let (cancel_id, confirm_id) = match kind {
        CapabilityKind::Skill => ("skill-delete-cancel", "skill-delete-confirm"),
        CapabilityKind::Expert => ("expert-delete-cancel", "expert-delete-confirm"),
    };
    widgets::DeleteDialogSpec {
        title: format!("删除「{name}」"),
        lead_text,
        confirm_label,
        cancel_id,
        confirm_id,
        groups,
    }
}

pub fn push_install_toast<T: EventEmitter<NavEvent> + 'static>(
    page: WeakEntity<T>,
    message: impl Into<SharedString>,
    target_name: String,
    window: &mut Window,
    cx: &mut App,
) {
    window.push_notification(
        Notification::success(message)
            .action(move |_, _, cx| {
                let page = page.clone();
                let target_name = target_name.clone();
                let notification = cx.entity();
                Button::new("toast-goto-install")
                    .label("去安装 →")
                    .on_click(move |_, window, cx| {
                        let _ = page.update(cx, |_, cx| {
                            cx.emit(NavEvent {
                                target: NavTarget::AgentIntegration {
                                    highlight: Some(target_name.clone()),
                                },
                                selection: None,
                            });
                        });
                        notification.update(cx, |n, cx| n.dismiss(window, cx));
                    })
            })
            .autohide(true),
        cx,
    );
}

#[must_use]
pub fn effective_view_root(
    project_root: Option<&Path>,
    project_installed: bool,
    user_root: &Path,
) -> (Scope, PathBuf) {
    if project_installed && let Some(root) = project_root {
        return (Scope::Project, root.to_path_buf());
    }
    (Scope::User, user_root.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_env_injects_roots_for_write_scan_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("forge-home");
        let user_root = dir.path().join("user-root");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&user_root).unwrap();
        let env = CapabilityEnv::with_roots(home.clone(), user_root.clone());

        let mut files = BTreeMap::new();
        files.insert(
            PathBuf::from("SKILL.md"),
            catalog::draft_template("ops-skill").into_bytes(),
        );
        let save_outcome = perform_write_in(
            &env,
            &WriteJob::SaveSkill {
                name: "ops-skill".to_string(),
                files,
                is_new: true,
            },
        );
        assert_eq!(
            save_outcome,
            WriteOutcome::Saved {
                name: "ops-skill".to_string()
            }
        );

        let toggle_outcome = perform_write_in(
            &env,
            &WriteJob::SetEnabled {
                kind: CapabilityKind::Skill,
                name: "ops-skill".to_string(),
                enabled: false,
            },
        );
        assert_eq!(
            toggle_outcome,
            WriteOutcome::Toggled {
                name: "ops-skill".to_string(),
                enabled: false
            }
        );

        let (scan_res, sources) = scan_skills_with_sources(&env, None, |entry, root| {
            capabilities::read_skill(root, &entry.name)
                .map(|raw| {
                    raw.into_iter()
                        .map(|(p, b)| (p, String::from_utf8_lossy(&b).into_owned()))
                        .collect()
                })
                .map_err(|err| err.to_string())
        });
        let entries = scan_res.unwrap();
        assert!(
            entries
                .user
                .iter()
                .any(|e| e.name == "ops-skill" && !e.enabled)
        );
        assert!(sources.contains_key("ops-skill"));

        let del_scan = scan_delete_targets(&env, CapabilityKind::Skill, "ops-skill", &[]);
        let del_outcome = delete_cascade(&env, CapabilityKind::Skill, "ops-skill", &del_scan);
        assert!(del_outcome.canonical_deleted());
    }

    #[test]
    fn capability_env_injects_roots_for_expert_write_and_scan() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("forge-home");
        let user_root = dir.path().join("user-root");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&user_root).unwrap();
        let env = CapabilityEnv::with_roots(home, user_root);

        let save_outcome = perform_write_in(
            &env,
            &WriteJob::SaveExpert {
                name: "ops-expert".to_string(),
                source: catalog::draft_template("ops-expert"),
                is_new: true,
            },
        );
        assert_eq!(
            save_outcome,
            WriteOutcome::Saved {
                name: "ops-expert".to_string()
            }
        );

        let (scan_res, sources) = scan_experts_with_sources(&env, None);
        let entries = scan_res.unwrap();
        assert!(entries.user.iter().any(|e| e.name == "ops-expert"));
        let expert_source = sources
            .get("ops-expert")
            .and_then(|res| res.as_ref().ok())
            .map(String::as_str);
        assert_eq!(
            expert_source,
            Some(catalog::draft_template("ops-expert").as_str())
        );
    }
}
