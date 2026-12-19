use std::path::{Path, PathBuf};

use forge_agents::{
    AGENTS, AgentDefinition, CapabilityKind, EXPERTS, EntryStatus, SKILLS, Scope, agents_dir,
    capabilities, is_expert_file_installed,
};

use crate::widgets;

const FORGE_EXE_PLACEHOLDER: &str = "<forge 可执行文件路径>";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Builtin,
    Custom,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub description: String,
    pub origin: Origin,
    pub enabled: bool,
    pub canonical: Option<String>,
    pub statuses: Vec<EntryStatus>,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub skills: Vec<Entry>,
    pub experts: Vec<Entry>,
}

#[must_use]
pub fn digest_prefix(digest: Option<&str>) -> String {
    digest.unwrap_or_default().chars().take(8).collect()
}

#[must_use]
pub fn rescan(forge_home: &Path, scope: Scope, scope_root: &Path) -> Scan {
    Scan {
        skills: merge(SKILLS, CapabilityKind::Skill, forge_home, scope, scope_root),
        experts: merge(
            EXPERTS,
            CapabilityKind::Expert,
            forge_home,
            scope,
            scope_root,
        ),
    }
}

fn merge(
    list: &[(&'static str, &'static str)],
    kind: CapabilityKind,
    forge_home: &Path,
    scope: Scope,
    scope_root: &Path,
) -> Vec<Entry> {
    builtin_entries(list, kind, scope_root)
        .into_iter()
        .chain(custom_entries(forge_home, kind, scope, scope_root))
        .collect()
}

fn builtin_entries(
    list: &[(&'static str, &'static str)],
    kind: CapabilityKind,
    scope_root: &Path,
) -> Vec<Entry> {
    list.iter()
        .map(|(name, source)| Entry {
            statuses: AGENTS
                .iter()
                .map(|agent| {
                    let installed = match kind {
                        CapabilityKind::Skill => {
                            skill_installed(agent.definition(), scope_root, name)
                        }
                        CapabilityKind::Expert => {
                            expert_installed(agent.definition(), scope_root, name)
                        }
                    };
                    if installed {
                        EntryStatus::Installed
                    } else {
                        EntryStatus::Missing
                    }
                })
                .collect(),
            name: (*name).to_string(),
            description: description(source).to_string(),
            origin: Origin::Builtin,
            enabled: true,
            canonical: None,
        })
        .collect()
}

fn custom_entries(
    forge_home: &Path,
    kind: CapabilityKind,
    scope: Scope,
    scope_root: &Path,
) -> Vec<Entry> {
    let Ok(listing) = capabilities::list(forge_home) else {
        return Vec::new();
    };
    listing
        .entries
        .into_iter()
        .filter(|entry| entry.kind == kind)
        .map(|entry| Entry {
            statuses: AGENTS
                .iter()
                .map(|agent| {
                    capabilities::status(
                        forge_home,
                        kind,
                        &entry.name,
                        *agent,
                        scope,
                        scope_root,
                        entry.enabled,
                    )
                })
                .collect(),
            name: entry.name,
            description: entry.description,
            origin: Origin::Custom,
            enabled: entry.enabled,
            canonical: entry.canonical,
        })
        .collect()
}

#[must_use]
pub fn skill_view(agent_ix: usize, root: &Path, name: &str) -> forge_agents::SkillView {
    let agent = AGENTS.get(agent_ix).copied().unwrap_or(AGENTS[0]);
    forge_agents::skill_view(
        agent.definition(),
        root,
        name,
        skill_source(name).unwrap_or(""),
    )
}

#[must_use]
pub fn expert_view(agent_ix: usize, root: &Path, name: &str) -> forge_agents::ExpertView {
    let agent = AGENTS.get(agent_ix).copied().unwrap_or(AGENTS[0]);
    forge_agents::expert_view(
        agent.definition(),
        root,
        name,
        expert_source(name).unwrap_or(""),
    )
}

#[must_use]
pub fn mcp_view(agent_ix: usize, root: &Path) -> forge_agents::McpView {
    let agent = AGENTS.get(agent_ix).copied().unwrap_or(AGENTS[0]);
    forge_agents::mcp_view(
        agent,
        Scope::User,
        root,
        root,
        &forge_exe(),
        &forge_mcp::tools::TOOL_NAMES,
    )
}

#[must_use]
pub fn forge_exe_located() -> bool {
    forge_exe().as_path() != Path::new(FORGE_EXE_PLACEHOLDER)
}

#[must_use]
pub fn user_root() -> PathBuf {
    crate::integration_page::user_root(|name| std::env::var(name).ok())
}

#[must_use]
pub fn hook_view(agent_ix: usize, root: &Path) -> forge_agents::HookView {
    let agent = AGENTS.get(agent_ix).copied().unwrap_or(AGENTS[0]);
    let definition = agent.definition();
    let hooks_file = user_layout(definition).hooks_file.resolve(root);
    forge_agents::hook_view(definition, &hooks_file, &forge_exe())
}

fn forge_exe() -> PathBuf {
    let base_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    let path_entries: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    locate_forge(&base_dir, &path_entries).unwrap_or_else(|| PathBuf::from(FORGE_EXE_PLACEHOLDER))
}

#[must_use]
pub fn skill_note_fields(view: &forge_agents::SkillView) -> Vec<widgets::NoteField> {
    view.files
        .iter()
        .filter_map(|file| {
            file.condition.map(|text| widgets::NoteField {
                name: file.rel_path.clone(),
                text: text.to_string(),
            })
        })
        .collect()
}

#[must_use]
pub fn expert_note_fields(view: &forge_agents::ExpertView) -> Vec<widgets::NoteField> {
    let mut fields: Vec<widgets::NoteField> = view
        .extra_fields
        .iter()
        .map(|(name, text)| widgets::NoteField {
            name: (*name).to_string(),
            text: format!("{text}（触发条件：始终）"),
        })
        .collect();
    fields.push(widgets::NoteField {
        name: "sandbox_mode".to_string(),
        text: match view.sandbox_mode {
            Some(mode) => format!("只读专家时追加 sandbox_mode: {mode}"),
            None => "非只读专家不追加 sandbox_mode".to_string(),
        },
    });
    if let Some(note) = view.mcp_tool_note {
        fields.push(widgets::NoteField {
            name: "MCP 工具".to_string(),
            text: note.to_string(),
        });
    }
    fields
}

fn skill_source(name: &str) -> Option<&'static str> {
    SKILLS
        .iter()
        .find(|(skill, _)| *skill == name)
        .map(|(_, source)| *source)
}

fn expert_source(name: &str) -> Option<&'static str> {
    EXPERTS
        .iter()
        .find(|(expert, _)| *expert == name)
        .map(|(_, source)| *source)
}

#[must_use]
pub fn forge_home() -> PathBuf {
    let env = |name: &str| {
        std::env::var(name)
            .ok()
            .filter(|value| !value.trim().is_empty())
    };
    if let Some(home) = env("FORGE_HOME") {
        return PathBuf::from(home);
    }
    if let Some(dsh) = env("DSH_HOME") {
        return PathBuf::from(dsh).join("forge");
    }
    if let Some(appdata) = env("APPDATA") {
        return PathBuf::from(appdata)
            .join("dsh-desktop")
            .join("harness")
            .join("forge");
    }
    user_root().join(".dsh").join("forge")
}

#[must_use]
pub fn skills() -> Vec<Entry> {
    rescan(&forge_home(), Scope::User, &user_root()).skills
}

#[must_use]
pub fn experts() -> Vec<Entry> {
    rescan(&forge_home(), Scope::User, &user_root()).experts
}

#[must_use]
pub fn agent_display_names() -> Vec<&'static str> {
    AGENTS
        .iter()
        .map(|agent| agent.definition().identity.display_name)
        .collect()
}

#[must_use]
pub fn description(source: &str) -> &str {
    frontmatter(source)
        .and_then(|body| body.lines().find(|line| line.starts_with("description:")))
        .map_or("", |line| line["description:".len()..].trim())
}

#[must_use]
pub fn matches(query: &str, name: &str, entry_description: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || name.to_lowercase().contains(&query)
        || entry_description.to_lowercase().contains(&query)
}

#[must_use]
pub fn skill_installed(definition: &AgentDefinition, root: &Path, name: &str) -> bool {
    let skill_file = user_layout(definition)
        .skill_dir
        .resolve(root)
        .join(name)
        .join("SKILL.md");
    is_file(&skill_file)
}

#[must_use]
pub fn expert_installed(definition: &AgentDefinition, root: &Path, name: &str) -> bool {
    is_expert_file_installed(definition, &user_agents_dir(definition, root), name)
}

#[must_use]
pub fn external_skills(definition: &AgentDefinition, root: &Path) -> Vec<String> {
    let known = skill_names();
    directory_names(&user_layout(definition).skill_dir.resolve(root))
        .into_iter()
        .filter(|name| !known.contains(&name.as_str()))
        .collect()
}

#[must_use]
pub fn external_experts(definition: &AgentDefinition, root: &Path) -> Vec<String> {
    let known = expert_names();
    let agents_dir = user_agents_dir(definition, root);
    expert_names_in(&agents_dir, definition)
        .into_iter()
        .filter(|name| !known.contains(&name.as_str()))
        .collect()
}

#[must_use]
pub fn locate_forge(base_dir: &Path, path_entries: &[PathBuf]) -> Option<PathBuf> {
    let executable = forge_executable_name();
    std::iter::once(base_dir)
        .chain(path_entries.iter().map(PathBuf::as_path))
        .map(|dir| dir.join(&executable))
        .find(|candidate| is_file(candidate))
}

fn user_layout(definition: &AgentDefinition) -> forge_agents::Layout {
    definition.install.layout(Scope::User)
}

fn user_agents_dir(definition: &AgentDefinition, root: &Path) -> PathBuf {
    agents_dir(definition, Scope::User, root)
}

fn expert_names_in(agents_dir: &Path, definition: &AgentDefinition) -> Vec<String> {
    let shape = definition.install.expert_file;
    match shape.nested_file {
        Some(nested_file) => directory_names(agents_dir)
            .into_iter()
            .filter(|name| is_file(&agents_dir.join(name).join(nested_file)))
            .collect(),
        None => file_names(agents_dir)
            .into_iter()
            .filter(|name| {
                Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case(shape.extension))
            })
            .map(|name| name[..name.len() - shape.extension.len() - 1].to_string())
            .collect(),
    }
}

fn forge_executable_name() -> String {
    format!("forge{}", std::env::consts::EXE_SUFFIX)
}

fn directory_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = read_dir_names(dir)
        .filter(|name| dir.join(name).is_dir())
        .collect();
    names.sort();
    names
}

fn file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = read_dir_names(dir)
        .filter(|name| is_file(&dir.join(name)))
        .collect();
    names.sort();
    names
}

fn read_dir_names(dir: &Path) -> impl Iterator<Item = String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
}

fn is_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

fn frontmatter(source: &str) -> Option<&str> {
    let body = source.strip_prefix("---\n")?;
    let delimiter = body.find("\n---")?;
    let after_delimiter = &body[delimiter + 4..];
    if after_delimiter.starts_with('\n') || after_delimiter.is_empty() {
        Some(&body[..delimiter])
    } else {
        None
    }
}

fn skill_names() -> Vec<&'static str> {
    SKILLS.iter().map(|(name, _)| *name).collect()
}

fn expert_names() -> Vec<&'static str> {
    EXPERTS.iter().map(|(name, _)| *name).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use forge_agents::StatusFacts;
    use forge_agents::capabilities::status_of;
    use tempfile::tempdir;

    use super::*;

    fn builtin(scan: &Scan) -> (Vec<Entry>, Vec<Entry>) {
        let builtin_only = |entries: &[Entry]| -> Vec<Entry> {
            entries
                .iter()
                .filter(|entry| entry.origin == Origin::Builtin)
                .cloned()
                .collect()
        };
        (builtin_only(&scan.skills), builtin_only(&scan.experts))
    }

    #[test]
    fn builtin_skill_count_matches_embedded_list() {
        let dir = tempdir().expect("home tempdir");
        let scan = rescan(dir.path(), Scope::User, dir.path());
        let (skills, experts) = builtin(&scan);
        assert_eq!(skills.len(), SKILLS.len());
        assert_eq!(experts.len(), EXPERTS.len());
    }

    #[test]
    fn builtin_entries_keep_list_order_and_names() {
        let dir = tempdir().expect("home tempdir");
        let scan = rescan(dir.path(), Scope::User, dir.path());
        let (skills, experts) = builtin(&scan);
        let skill_names: Vec<&str> = skills.iter().map(|entry| entry.name.as_str()).collect();
        let expected: Vec<&str> = SKILLS.iter().map(|(name, _)| *name).collect();
        assert_eq!(skill_names, expected);
        let expert_names: Vec<&str> = experts.iter().map(|entry| entry.name.as_str()).collect();
        let expected: Vec<&str> = EXPERTS.iter().map(|(name, _)| *name).collect();
        assert_eq!(expert_names, expected);
    }

    #[test]
    fn builtin_entries_are_enabled_with_per_agent_presence() {
        let dir = tempdir().expect("home tempdir");
        let scan = rescan(dir.path(), Scope::User, dir.path());
        for entry in &scan.skills {
            assert_eq!(entry.origin, Origin::Builtin);
            assert!(entry.enabled);
            assert_eq!(entry.statuses, vec![EntryStatus::Missing; AGENTS.len()]);
        }
    }

    #[test]
    fn description_of_every_embedded_skill_is_non_empty() {
        let dir = tempdir().expect("home tempdir");
        let scan = rescan(dir.path(), Scope::User, dir.path());
        for entry in builtin(&scan).0 {
            assert_ne!(entry.description, "", "技能 {} 缺描述", entry.name);
        }
    }

    #[test]
    fn description_of_every_embedded_expert_is_non_empty() {
        let dir = tempdir().expect("home tempdir");
        let scan = rescan(dir.path(), Scope::User, dir.path());
        for entry in builtin(&scan).1 {
            assert_ne!(entry.description, "", "专家 {} 缺描述", entry.name);
        }
    }

    #[test]
    fn digest_prefix_takes_first_eight_chars() {
        let digest = "0123456789abcdef";
        assert_eq!(digest_prefix(Some(digest)), "01234567");
        assert_eq!(digest_prefix(Some("abc")), "abc");
        assert_eq!(digest_prefix(None), "");
    }

    fn skill_files(name: &str, body: &str) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        files.insert(
            PathBuf::from("SKILL.md"),
            format!("---\nname: {name}\ndescription: 测试\n---\n\n{body}").into_bytes(),
        );
        files
    }

    fn seed_custom_skill(forge_home: &Path, name: &str, body: &str) {
        capabilities::create_skill(forge_home, name).expect("create skill");
        capabilities::save_skill(forge_home, name, &skill_files(name, body)).expect("save skill");
        for agent in AGENTS {
            capabilities::record_rendered(forge_home, CapabilityKind::Skill, name, agent)
                .expect("record rendered");
        }
    }

    fn install_custom_skill_tree(scope_root: &Path, name: &str, body: &str) {
        for agent in AGENTS {
            let dir = agent
                .definition()
                .install
                .layout(Scope::User)
                .skill_dir
                .resolve(scope_root)
                .join(name);
            fs::create_dir_all(&dir).expect("mkdir skill dir");
            fs::write(
                dir.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: 测试\n---\n\n{body}"),
            )
            .expect("write SKILL.md");
        }
    }

    fn custom_entry<'a>(scan: &'a Scan, name: &str) -> &'a Entry {
        scan.skills
            .iter()
            .find(|entry| entry.name == name && entry.origin == Origin::Custom)
            .expect("custom skill entry")
    }

    #[test]
    fn rescan_merges_builtin_and_custom_with_origin_and_enabled() {
        let home = tempdir().expect("home tempdir");
        let scope = tempdir().expect("scope tempdir");
        seed_custom_skill(home.path(), "my-skill", "v1");
        install_custom_skill_tree(scope.path(), "my-skill", "v1");

        let scan = rescan(home.path(), Scope::User, scope.path());
        assert_eq!(
            scan.skills
                .iter()
                .filter(|entry| entry.origin == Origin::Custom)
                .count(),
            1
        );
        let entry = custom_entry(&scan, "my-skill");
        assert_eq!(entry.origin, Origin::Custom);
        assert!(entry.enabled);
        assert_eq!(entry.statuses, vec![EntryStatus::Installed; AGENTS.len()]);
        assert!(entry.canonical.as_deref().is_some_and(|d| d.len() == 64));
        assert_eq!(builtin(&scan).0.len(), SKILLS.len(), "内置清单照常列出");
    }

    #[test]
    fn rescan_without_capabilities_dir_has_no_custom_entries() {
        let home = tempdir().expect("home tempdir");
        let scan = rescan(home.path(), Scope::User, home.path());
        assert!(
            scan.skills
                .iter()
                .all(|entry| entry.origin == Origin::Builtin)
        );
    }

    #[test]
    fn rescan_marks_disabled_installed_entry_pending_uninstall() {
        let home = tempdir().expect("home tempdir");
        let scope = tempdir().expect("scope tempdir");
        seed_custom_skill(home.path(), "my-skill", "v1");
        install_custom_skill_tree(scope.path(), "my-skill", "v1");
        capabilities::set_enabled(home.path(), CapabilityKind::Skill, "my-skill", false)
            .expect("disable");

        let scan = rescan(home.path(), Scope::User, scope.path());
        let entry = custom_entry(&scan, "my-skill");
        assert!(!entry.enabled);
        assert_eq!(
            entry.statuses,
            vec![EntryStatus::PendingUninstall; AGENTS.len()]
        );
    }

    #[test]
    fn rescan_flags_stale_when_rendered_digest_differs_from_recorded() {
        let home = tempdir().expect("home tempdir");
        let scope = tempdir().expect("scope tempdir");
        seed_custom_skill(home.path(), "my-skill", "v1");
        install_custom_skill_tree(scope.path(), "my-skill", "v1");
        capabilities::save_skill(home.path(), "my-skill", &skill_files("my-skill", "v2"))
            .expect("save v2");

        let scan = rescan(home.path(), Scope::User, scope.path());
        assert_eq!(
            custom_entry(&scan, "my-skill").statuses,
            vec![EntryStatus::Stale; AGENTS.len()]
        );
    }

    #[test]
    fn rescan_flags_foreign_when_on_disk_digest_differs_from_recorded() {
        let home = tempdir().expect("home tempdir");
        let scope = tempdir().expect("scope tempdir");
        seed_custom_skill(home.path(), "my-skill", "v1");
        install_custom_skill_tree(scope.path(), "my-skill", "v1");
        let dir = AGENTS[0]
            .definition()
            .install
            .layout(Scope::User)
            .skill_dir
            .resolve(scope.path())
            .join("my-skill");
        fs::write(dir.join("SKILL.md"), "手改内容").expect("mutate on-disk");

        let scan = rescan(home.path(), Scope::User, scope.path());
        let statuses = &custom_entry(&scan, "my-skill").statuses;
        assert_eq!(statuses[0], EntryStatus::Foreign);
        assert_eq!(statuses[1], EntryStatus::Installed);
    }

    #[test]
    fn rescan_evaluates_custom_entries_under_project_scope() {
        let home = tempdir().expect("home tempdir");
        let scope = tempdir().expect("scope tempdir");
        seed_custom_skill(home.path(), "my-skill", "v1");
        for agent in AGENTS {
            let dir = agent
                .definition()
                .install
                .layout(Scope::Project)
                .skill_dir
                .resolve(scope.path())
                .join("my-skill");
            fs::create_dir_all(&dir).expect("mkdir skill dir");
            fs::write(
                dir.join("SKILL.md"),
                skill_files("my-skill", "v1")[&PathBuf::from("SKILL.md")].as_slice(),
            )
            .expect("write SKILL.md");
        }

        let scan = rescan(home.path(), Scope::Project, scope.path());
        assert_eq!(
            custom_entry(&scan, "my-skill").statuses,
            vec![EntryStatus::Installed; AGENTS.len()]
        );
    }

    #[test]
    fn rescan_flags_missing_when_installed_tree_is_gone() {
        let home = tempdir().expect("home tempdir");
        seed_custom_skill(home.path(), "my-skill", "v1");

        let scan = rescan(home.path(), Scope::User, home.path());
        assert_eq!(
            custom_entry(&scan, "my-skill").statuses,
            vec![EntryStatus::Missing; AGENTS.len()]
        );
    }

    #[test]
    fn rescan_flags_unknown_when_digest_record_is_missing() {
        let home = tempdir().expect("home tempdir");
        let scope = tempdir().expect("scope tempdir");
        seed_custom_skill(home.path(), "my-skill", "v1");
        install_custom_skill_tree(scope.path(), "my-skill", "v1");
        fs::remove_file(home.path().join("capabilities").join("digests.json"))
            .expect("remove digests");

        let scan = rescan(home.path(), Scope::User, scope.path());
        assert_eq!(
            custom_entry(&scan, "my-skill").statuses,
            vec![EntryStatus::Unknown; AGENTS.len()]
        );
    }

    #[test]
    fn rescan_survives_illegal_manifest_and_keeps_builtin() {
        let home = tempdir().expect("home tempdir");
        let scope = tempdir().expect("scope tempdir");
        seed_custom_skill(home.path(), "my-skill", "v1");
        install_custom_skill_tree(scope.path(), "my-skill", "v1");
        fs::write(
            home.path().join("capabilities").join("manifest.json"),
            "不是 JSON",
        )
        .expect("write illegal manifest");

        let scan = rescan(home.path(), Scope::User, scope.path());
        let entry = custom_entry(&scan, "my-skill");
        assert!(entry.enabled, "非法 manifest 视为空名单");
        assert_eq!(entry.statuses, vec![EntryStatus::Installed; AGENTS.len()]);
        assert_eq!(builtin(&scan).0.len(), SKILLS.len());
    }

    #[test]
    fn status_of_maps_digest_table_inputs_to_exact_words() {
        let recorded = Some("aaa".to_string());
        let cases: &[(&StatusFacts, EntryStatus)] = &[
            (
                &StatusFacts {
                    installed: false,
                    enabled: true,
                    recorded: recorded.clone(),
                    rendered: recorded.clone(),
                    on_disk: Some("aaa".into()),
                },
                EntryStatus::Missing,
            ),
            (
                &StatusFacts {
                    installed: true,
                    enabled: true,
                    recorded: None,
                    rendered: recorded.clone(),
                    on_disk: Some("aaa".into()),
                },
                EntryStatus::Unknown,
            ),
            (
                &StatusFacts {
                    installed: true,
                    enabled: false,
                    recorded: recorded.clone(),
                    rendered: recorded.clone(),
                    on_disk: Some("aaa".into()),
                },
                EntryStatus::PendingUninstall,
            ),
            (
                &StatusFacts {
                    installed: true,
                    enabled: true,
                    recorded: recorded.clone(),
                    rendered: Some("bbb".into()),
                    on_disk: Some("aaa".into()),
                },
                EntryStatus::Stale,
            ),
            (
                &StatusFacts {
                    installed: true,
                    enabled: true,
                    recorded: recorded.clone(),
                    rendered: recorded.clone(),
                    on_disk: Some("ccc".into()),
                },
                EntryStatus::Foreign,
            ),
            (
                &StatusFacts {
                    installed: true,
                    enabled: true,
                    recorded: recorded.clone(),
                    rendered: recorded.clone(),
                    on_disk: Some("aaa".into()),
                },
                EntryStatus::Installed,
            ),
        ];
        for (facts, expected) in cases {
            assert_eq!(status_of(facts), *expected, "facts = {facts:?}");
        }
    }

    #[test]
    fn status_of_prefers_missing_then_unknown_over_stale() {
        let absent = StatusFacts {
            installed: false,
            enabled: false,
            recorded: None,
            rendered: None,
            on_disk: None,
        };
        assert_eq!(status_of(&absent), EntryStatus::Missing);
        let unrecorded = StatusFacts {
            installed: true,
            enabled: false,
            recorded: None,
            rendered: Some("bbb".into()),
            on_disk: Some("ccc".into()),
        };
        assert_eq!(status_of(&unrecorded), EntryStatus::Unknown);
    }

    #[test]
    fn description_is_taken_from_frontmatter() {
        let source = "---\nname: demo\ndescription:  追问到底，产出共识清单  \n---\n\n# 正文";
        assert_eq!(description(source), "追问到底，产出共识清单");
    }

    #[test]
    fn description_without_frontmatter_is_empty() {
        assert_eq!(description("# 正文\n没有 frontmatter"), "");
    }

    #[test]
    fn description_missing_field_is_empty() {
        assert_eq!(description("---\nname: demo\n---\n正文"), "");
    }

    #[test]
    fn description_unclosed_frontmatter_is_empty() {
        assert_eq!(description("---\nname: demo\n正文"), "");
    }

    #[test]
    fn empty_query_matches_everything() {
        assert!(matches("", "grilling", "任意描述"));
        assert!(matches("   ", "grilling", "任意描述"));
    }

    #[test]
    fn query_matches_name_case_insensitively() {
        assert!(matches("GRILL", "grilling", "其它"));
        assert!(matches("to-spec", "To-Spec", "其它"));
    }

    #[test]
    fn query_matches_description_case_insensitively() {
        assert!(matches("共识", "grilling", "产出共识清单"));
        assert!(matches("SPEC", "grilling", "落成 Spec 文档"));
    }

    #[test]
    fn query_matching_neither_is_rejected() {
        assert!(!matches("不存在", "grilling", "共识清单"));
    }

    #[test]
    fn display_names_walk_agent_definitions_in_order() {
        let expected: Vec<&str> = AGENTS
            .iter()
            .map(|agent| agent.definition().identity.display_name)
            .collect();
        assert_eq!(agent_display_names(), expected);
        assert_eq!(agent_display_names().len(), AGENTS.len());
    }

    #[test]
    fn skill_installed_follows_user_skill_dir_layout() {
        let dir = tempdir().expect("home tempdir");
        let skill_name = SKILLS[0].0;
        for agent in AGENTS {
            let def = agent.definition();
            assert!(!skill_installed(def, dir.path(), skill_name));
            let skill_dir = def
                .install
                .layout(Scope::User)
                .skill_dir
                .resolve(dir.path());
            fs::create_dir_all(skill_dir.join(skill_name)).expect("mkdir skill");
            fs::write(skill_dir.join(skill_name).join("SKILL.md"), "# 技能").expect("write skill");
        }
        for agent in AGENTS {
            assert!(skill_installed(agent.definition(), dir.path(), SKILLS[0].0));
        }
    }

    #[test]
    fn skill_without_skill_md_is_not_installed() {
        let dir = tempdir().expect("home tempdir");
        let def = AGENTS[0].definition();
        let skill_dir = def
            .install
            .layout(Scope::User)
            .skill_dir
            .resolve(dir.path());
        fs::create_dir_all(skill_dir.join(SKILLS[0].0)).expect("mkdir skill");
        assert!(!skill_installed(def, dir.path(), SKILLS[0].0));
    }

    #[test]
    fn expert_installed_follows_agent_expert_file_shape() {
        let dir = tempdir().expect("home tempdir");
        let claude = AGENTS
            .iter()
            .find(|a| a.definition().install.expert_file.nested_file.is_none())
            .expect("flat agent")
            .definition();
        let nested = AGENTS
            .iter()
            .find(|a| a.definition().install.expert_file.nested_file.is_some())
            .expect("nested agent")
            .definition();
        let expert_name = EXPERTS[0].0;

        let claude_agents = user_agents_dir(claude, dir.path());
        fs::create_dir_all(&claude_agents).expect("mkdir claude agents");
        fs::write(claude_agents.join(format!("{expert_name}.md")), "md").expect("write flat");
        assert!(expert_installed(claude, dir.path(), expert_name));

        let nested_agents = user_agents_dir(nested, dir.path());
        fs::create_dir_all(nested_agents.join(expert_name)).expect("mkdir nested");
        fs::write(nested_agents.join(expert_name).join("agent.md"), "md").expect("write nested");
        assert!(expert_installed(nested, dir.path(), expert_name));
    }

    #[test]
    fn external_skills_are_subdirectories_outside_the_embedded_list() {
        let dir = tempdir().expect("home tempdir");
        let def = AGENTS[0].definition();
        let skill_dir = def
            .install
            .layout(Scope::User)
            .skill_dir
            .resolve(dir.path());
        assert_eq!(external_skills(def, dir.path()), Vec::<String>::new());

        fs::create_dir_all(skill_dir.join("my-own-skill")).expect("mkdir external");
        fs::create_dir_all(skill_dir.join(SKILLS[0].0)).expect("mkdir known");
        fs::write(skill_dir.join("stray-file.md"), "").expect("write file");

        assert_eq!(external_skills(def, dir.path()), vec!["my-own-skill"]);
    }

    #[test]
    fn external_experts_are_flat_files_matching_the_agent_extension() {
        let dir = tempdir().expect("home tempdir");
        let flat = AGENTS
            .iter()
            .map(|agent| agent.definition())
            .find(|def| def.install.expert_file.nested_file.is_none())
            .expect("flat agent");
        let agents_dir = user_agents_dir(flat, dir.path());
        fs::create_dir_all(&agents_dir).expect("mkdir agents");

        assert_eq!(external_experts(flat, dir.path()), Vec::<String>::new());

        fs::write(agents_dir.join("outsider.md"), "").expect("write external");
        fs::write(agents_dir.join("wrong.txt"), "").expect("write stray");
        fs::create_dir_all(agents_dir.join("some-dir")).expect("mkdir dir");

        assert_eq!(external_experts(flat, dir.path()), vec!["outsider"]);
    }

    #[test]
    fn external_experts_are_nested_dirs_containing_the_nested_file() {
        let dir = tempdir().expect("home tempdir");
        let nested = AGENTS
            .iter()
            .map(|agent| agent.definition())
            .find(|def| def.install.expert_file.nested_file.is_some())
            .expect("nested agent");
        let nested_file = nested.install.expert_file.nested_file.expect("nested file");
        let agents_dir = user_agents_dir(nested, dir.path());
        fs::create_dir_all(agents_dir.join("custom")).expect("mkdir custom");
        fs::write(agents_dir.join("custom").join(nested_file), "").expect("write nested file");
        fs::create_dir_all(agents_dir.join("hollow")).expect("mkdir hollow dir");

        assert_eq!(external_experts(nested, dir.path()), vec!["custom"]);
    }

    #[test]
    fn embedded_entries_are_never_external() {
        let dir = tempdir().expect("home tempdir");
        for agent in AGENTS {
            let def = agent.definition();
            let layout = def.install.layout(Scope::User);
            let skill_dir = layout.skill_dir.resolve(dir.path());
            let agents_dir = user_agents_dir(def, dir.path());
            fs::create_dir_all(&agents_dir).expect("mkdir agents dir");
            for (skill, _) in SKILLS {
                fs::create_dir_all(skill_dir.join(skill)).expect("mkdir skill");
            }
            if let Some(nested) = def.install.expert_file.nested_file {
                for (expert, _) in EXPERTS {
                    fs::create_dir_all(agents_dir.join(expert)).expect("mkdir expert");
                    fs::write(agents_dir.join(expert).join(nested), "").expect("write expert");
                }
            } else {
                let extension = def.install.expert_file.extension;
                for (expert, _) in EXPERTS {
                    fs::write(agents_dir.join(format!("{expert}.{extension}")), "")
                        .expect("write expert");
                }
            }
            assert_eq!(external_skills(def, dir.path()), Vec::<String>::new());
            assert_eq!(external_experts(def, dir.path()), Vec::<String>::new());
        }
    }

    #[test]
    fn locate_forge_prefers_sibling_of_base_dir() {
        let base = tempdir().expect("base tempdir");
        let first = tempdir().expect("first path tempdir");
        let second = tempdir().expect("second path tempdir");
        fs::write(base.path().join(forge_executable_name()), "").expect("write base forge");
        fs::write(first.path().join(forge_executable_name()), "").expect("write path forge");

        let located = locate_forge(
            base.path(),
            &[first.path().to_path_buf(), second.path().to_path_buf()],
        );
        assert_eq!(located, Some(base.path().join(forge_executable_name())));
    }

    #[test]
    fn locate_forge_falls_back_to_path_in_order() {
        let base = tempdir().expect("base tempdir");
        let first = tempdir().expect("first path tempdir");
        let second = tempdir().expect("second path tempdir");
        fs::write(second.path().join(forge_executable_name()), "").expect("write forge");

        let located = locate_forge(
            base.path(),
            &[first.path().to_path_buf(), second.path().to_path_buf()],
        );
        assert_eq!(located, Some(second.path().join(forge_executable_name())));
    }

    #[test]
    fn locate_forge_without_any_hit_is_none() {
        let base = tempdir().expect("base tempdir");
        let path_entry = tempdir().expect("path tempdir");
        assert_eq!(
            locate_forge(base.path(), &[path_entry.path().to_path_buf()]),
            None
        );
    }

    #[test]
    fn locate_forge_ignores_directories_named_like_the_executable() {
        let base = tempdir().expect("base tempdir");
        fs::create_dir_all(base.path().join(forge_executable_name())).expect("mkdir fake forge");
        assert_eq!(locate_forge(base.path(), &[]), None);
    }
}
