use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::NaiveDate;
use thiserror::Error;
use toml_edit::{DocumentMut, Table};

use crate::capabilities::frontmatter_field;
use crate::definition::{AGENTS, AgentDefinition};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinTable {
    pub app: String,
    pub verified: BuiltinVerification,
    pub skills: Vec<BuiltinEntry>,
    pub subagents: Vec<BuiltinEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinVerification {
    pub version: String,
    pub date: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinEntry {
    pub name: String,
    pub description: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinSourceDefinition {
    pub system_skills_dir: Option<&'static str>,
    pub plugins: Option<PluginLayoutDefinition>,
    pub static_table: Option<&'static str>,
}

impl BuiltinSourceDefinition {
    pub const EMPTY: Self = Self {
        system_skills_dir: None,
        plugins: None,
        static_table: None,
    };

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.system_skills_dir.is_none() && self.plugins.is_none() && self.static_table.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PluginLayoutDefinition {
    pub root: &'static str,
    pub manifest: &'static str,
    pub marketplace_versioned: bool,
    pub skills: &'static [&'static str],
    pub agents: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum BuiltinField {
    #[error("app")]
    App,
    #[error("verified")]
    Verified,
    #[error("version")]
    Version,
    #[error("date")]
    Date,
    #[error("source")]
    Source,
    #[error("name")]
    Name,
    #[error("description")]
    Description,
    #[error("note")]
    Note,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum BuiltinFieldIssue {
    #[error("missing")]
    Missing,
    #[error("empty")]
    Empty,
    #[error("wrong type")]
    WrongType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum BuiltinGroup {
    #[error("skills")]
    Skills,
    #[error("subagents")]
    Subagents,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BuiltinTableError {
    #[error("builtin table is not valid TOML: {0}")]
    Toml(String),
    #[error("builtin table field {field} is {issue}")]
    Field {
        field: BuiltinField,
        issue: BuiltinFieldIssue,
    },
    #[error("builtin table app is {actual}")]
    AppMismatch { actual: String },
    #[error("builtin table date is not a real YYYY-MM-DD date: {0}")]
    Date(String),
    #[error("builtin table source is not a valid URL: {0}")]
    SourceUrl(String),
    #[error("builtin table {0} is not an array of tables")]
    Group(BuiltinGroup),
    #[error("builtin table has duplicate {group} name {name:?}")]
    DuplicateName { group: BuiltinGroup, name: String },
}

pub fn parse_builtin_table(
    agent: &AgentDefinition,
    text: &str,
) -> Result<BuiltinTable, BuiltinTableError> {
    let document = text
        .parse::<DocumentMut>()
        .map_err(|error| BuiltinTableError::Toml(error.to_string()))?;
    let root = document.as_table();

    let app = required_string(root, "app", BuiltinField::App)?;
    if app != agent.identity.cli_name {
        return Err(BuiltinTableError::AppMismatch {
            actual: app.to_owned(),
        });
    }

    let verified = verified_table(root)?;
    let version = required_string(verified, "version", BuiltinField::Version)?;
    let date = required_string(verified, "date", BuiltinField::Date)?;
    validate_date(date)?;
    let source = required_string(verified, "source", BuiltinField::Source)?;
    validate_source_url(source)?;

    Ok(BuiltinTable {
        app: app.to_owned(),
        verified: BuiltinVerification {
            version: version.to_owned(),
            date: date.to_owned(),
            source: source.to_owned(),
        },
        skills: parse_entries(root, "skills", BuiltinGroup::Skills)?,
        subagents: parse_entries(root, "subagents", BuiltinGroup::Subagents)?,
    })
}

fn required_string<'a>(
    table: &'a Table,
    key: &'static str,
    field: BuiltinField,
) -> Result<&'a str, BuiltinTableError> {
    let value = table
        .get(key)
        .ok_or(missing(field))?
        .as_str()
        .ok_or(field_issue(field, BuiltinFieldIssue::WrongType))?;
    if value.is_empty() {
        return Err(field_issue(field, BuiltinFieldIssue::Empty));
    }
    Ok(value)
}

fn optional_string(
    table: &Table,
    field: BuiltinField,
) -> Result<Option<String>, BuiltinTableError> {
    table
        .get("note")
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or(field_issue(field, BuiltinFieldIssue::WrongType))
        })
        .transpose()
}

fn verified_table(root: &Table) -> Result<&Table, BuiltinTableError> {
    root.get("verified")
        .ok_or(missing(BuiltinField::Verified))?
        .as_table()
        .ok_or(field_issue(
            BuiltinField::Verified,
            BuiltinFieldIssue::WrongType,
        ))
}

fn parse_entries(
    root: &Table,
    key: &'static str,
    group: BuiltinGroup,
) -> Result<Vec<BuiltinEntry>, BuiltinTableError> {
    let Some(rows) = root.get(key) else {
        return Ok(Vec::new());
    };
    let rows = rows
        .as_array_of_tables()
        .ok_or(BuiltinTableError::Group(group))?;

    let mut entries = Vec::with_capacity(rows.len());
    let mut names = HashSet::with_capacity(rows.len());
    for row in rows {
        let name = required_string(row, "name", BuiltinField::Name)?.to_owned();
        if !names.insert(name.clone()) {
            return Err(BuiltinTableError::DuplicateName { group, name });
        }
        entries.push(BuiltinEntry {
            name,
            description: required_string(row, "description", BuiltinField::Description)?.to_owned(),
            note: optional_string(row, BuiltinField::Note)?,
        });
    }
    Ok(entries)
}

const fn missing(field: BuiltinField) -> BuiltinTableError {
    field_issue(field, BuiltinFieldIssue::Missing)
}

const fn field_issue(field: BuiltinField, issue: BuiltinFieldIssue) -> BuiltinTableError {
    BuiltinTableError::Field { field, issue }
}

fn validate_date(actual: &str) -> Result<(), BuiltinTableError> {
    let bytes = actual.as_bytes();
    let valid_shape = bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    if valid_shape && NaiveDate::parse_from_str(actual, "%Y-%m-%d").is_ok() {
        Ok(())
    } else {
        Err(BuiltinTableError::Date(actual.to_owned()))
    }
}

fn validate_source_url(actual: &str) -> Result<(), BuiltinTableError> {
    let invalid = || BuiltinTableError::SourceUrl(actual.to_owned());
    let Some((scheme, rest)) = actual.split_once("://") else {
        return Err(invalid());
    };
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return Err(invalid());
    }

    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty()
        || actual.chars().any(|character| {
            character.is_whitespace() || character.is_control() || character == '\\'
        })
    {
        return Err(invalid());
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BuiltinKind {
    Skill,
    Subagent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BuiltinOrigin {
    System,
    Compiled,
    Plugin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinItem {
    pub kind: BuiltinKind,
    pub origin: BuiltinOrigin,
    pub name: String,
    pub summary: String,
    pub description: String,
    pub path: Option<PathBuf>,
    pub plugin: Option<String>,
    pub version: Option<String>,
    pub disabled: bool,
}

impl BuiltinItem {
    #[must_use]
    pub fn source_detail(&self) -> String {
        source_detail(self.origin, self.plugin.as_deref())
    }
}

fn source_detail(origin: BuiltinOrigin, plugin: Option<&str>) -> String {
    match (origin, plugin) {
        (BuiltinOrigin::System, _) => "系统".to_owned(),
        (BuiltinOrigin::Compiled, _) => "编译内置".to_owned(),
        (BuiltinOrigin::Plugin, Some(plugin)) => format!("插件 · {plugin}"),
        (BuiltinOrigin::Plugin, None) => "插件".to_owned(),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuiltinProbe {
    pub items: Vec<BuiltinItem>,
    pub errors: Vec<BuiltinProbeError>,
    pub verified: Option<BuiltinVerification>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BuiltinProbeError {
    #[error("builtin static table is invalid: {0}")]
    StaticTable(#[from] BuiltinTableError),
    #[error("builtin directory is unreadable: {path}")]
    DirectoryUnreadable {
        origin: BuiltinOrigin,
        plugin: Option<String>,
        path: PathBuf,
    },
    #[error("builtin manifest is missing: {path}")]
    ManifestMissing { plugin: String, path: PathBuf },
    #[error("builtin manifest is corrupt: {path}")]
    ManifestCorrupt { plugin: String, path: PathBuf },
    #[error("builtin plugin version is not SemVer: {path}")]
    VersionNotSemVer { plugin: String, path: PathBuf },
    #[error("builtin plugin config is corrupt: {path}")]
    ConfigCorrupt {
        plugin: Option<String>,
        path: PathBuf,
    },
}

impl BuiltinProbeError {
    #[must_use]
    pub fn source_detail(&self) -> String {
        let (origin, plugin) = match self {
            Self::StaticTable(_) => (BuiltinOrigin::Compiled, None),
            Self::DirectoryUnreadable { origin, plugin, .. } => (*origin, plugin.as_deref()),
            Self::ConfigCorrupt { plugin, .. } => (BuiltinOrigin::Plugin, plugin.as_deref()),
            Self::ManifestMissing { plugin, .. }
            | Self::ManifestCorrupt { plugin, .. }
            | Self::VersionNotSemVer { plugin, .. } => {
                (BuiltinOrigin::Plugin, Some(plugin.as_str()))
            }
        };
        source_detail(origin, plugin)
    }
}

#[must_use]
pub fn probe_builtin(agent: &AgentDefinition, user_root: &Path) -> BuiltinProbe {
    let mut probe = BuiltinProbe::default();
    add_static_entries(agent, &mut probe);
    scan_system_skills(agent, user_root, &mut probe);
    if let Some(plugins) = agent.builtin.plugins {
        if plugins.marketplace_versioned {
            scan_marketplace_plugins(agent, user_root, plugins, &mut probe);
        } else {
            scan_flat_plugins(user_root, plugins, &mut probe);
        }
    }
    probe.items.sort_by(|left, right| {
        left.kind
            .cmp(&right.kind)
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.origin.cmp(&right.origin))
            .then_with(|| left.plugin.cmp(&right.plugin))
            .then_with(|| left.version.cmp(&right.version))
            .then_with(|| left.path.cmp(&right.path))
    });
    probe
}

type StaticTableKey = (&'static str, &'static str);
type StaticTables = HashMap<StaticTableKey, Result<BuiltinTable, BuiltinTableError>>;

fn embedded_static_tables() -> &'static StaticTables {
    static TABLES: OnceLock<StaticTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        AGENTS
            .iter()
            .filter_map(|agent| {
                let definition = agent.definition();
                let text = definition.builtin.static_table?;
                Some((
                    (text, definition.identity.cli_name),
                    parse_builtin_table(definition, text),
                ))
            })
            .collect()
    })
}

fn parse_static_table(
    agent: &AgentDefinition,
    text: &'static str,
) -> Result<BuiltinTable, BuiltinTableError> {
    embedded_static_tables()
        .get(&(text, agent.identity.cli_name))
        .cloned()
        .unwrap_or_else(|| parse_builtin_table(agent, text))
}

fn add_static_entries(agent: &AgentDefinition, probe: &mut BuiltinProbe) {
    let Some(text) = agent.builtin.static_table else {
        return;
    };
    let table = match parse_static_table(agent, text) {
        Ok(table) => table,
        Err(error) => {
            probe.errors.push(BuiltinProbeError::StaticTable(error));
            return;
        }
    };
    probe.verified = Some(table.verified.clone());
    for (kind, entries) in [
        (BuiltinKind::Skill, table.skills),
        (BuiltinKind::Subagent, table.subagents),
    ] {
        for entry in entries {
            probe.items.push(BuiltinItem {
                kind,
                origin: BuiltinOrigin::Compiled,
                name: entry.name,
                summary: first_sentence(&entry.description).to_owned(),
                description: entry.description,
                path: None,
                plugin: None,
                version: None,
                disabled: false,
            });
        }
    }
}

fn scan_system_skills(agent: &AgentDefinition, user_root: &Path, probe: &mut BuiltinProbe) {
    let Some(relative) = agent.builtin.system_skills_dir else {
        return;
    };
    let root = join_relative(user_root, relative);
    let Some(children) = read_child_dirs(&root, BuiltinOrigin::System, None, probe) else {
        return;
    };
    for (name, path) in children {
        let manifest = path.join("SKILL.md");
        if !manifest.is_file() {
            continue;
        }
        let description = read_description(&manifest);
        probe.items.push(BuiltinItem {
            kind: BuiltinKind::Skill,
            origin: BuiltinOrigin::System,
            summary: first_sentence(&description).to_owned(),
            description,
            name,
            path: Some(manifest),
            plugin: None,
            version: None,
            disabled: false,
        });
    }
}

fn scan_marketplace_plugins(
    agent: &AgentDefinition,
    user_root: &Path,
    layout: PluginLayoutDefinition,
    probe: &mut BuiltinProbe,
) {
    let root = join_relative(user_root, layout.root);
    let Some(marketplaces) = read_child_dirs(&root, BuiltinOrigin::Plugin, None, probe) else {
        return;
    };
    for (marketplace, marketplace_path) in marketplaces {
        let Some(plugins) = read_child_dirs(&marketplace_path, BuiltinOrigin::Plugin, None, probe)
        else {
            continue;
        };
        for (plugin, plugin_path) in plugins {
            let Some((version, version_path)) = highest_semver(&plugin_path, &plugin, probe) else {
                continue;
            };
            let manifest_path =
                version_path.join(layout.manifest.replace('/', std::path::MAIN_SEPARATOR_STR));
            let Ok(manifest) = read_manifest(&manifest_path, &plugin, probe) else {
                continue;
            };
            let skill_dirs = manifest_skill_dirs(manifest.get("skills"), &[]);
            let Ok(skill_dirs) = skill_dirs else {
                probe.errors.push(BuiltinProbeError::ManifestCorrupt {
                    plugin: plugin.clone(),
                    path: manifest_path.clone(),
                });
                continue;
            };
            let enabled = plugin_enabled_in_config(agent, user_root, &plugin, &marketplace, probe);
            add_plugin_skills(
                probe,
                &version_path,
                &skill_dirs,
                &plugin,
                Some(version.as_str()),
                !enabled,
            );
        }
    }
}

fn scan_flat_plugins(user_root: &Path, layout: PluginLayoutDefinition, probe: &mut BuiltinProbe) {
    let root = join_relative(user_root, layout.root);
    let Some(plugins) = read_child_dirs(&root, BuiltinOrigin::Plugin, None, probe) else {
        return;
    };
    for (plugin, plugin_path) in plugins {
        let manifest_path =
            plugin_path.join(layout.manifest.replace('/', std::path::MAIN_SEPARATOR_STR));
        let Ok(manifest) = read_manifest(&manifest_path, &plugin, probe) else {
            continue;
        };
        let Ok(skill_dirs) = manifest_skill_dirs(manifest.get("skills"), layout.skills) else {
            probe.errors.push(BuiltinProbeError::ManifestCorrupt {
                plugin: plugin.clone(),
                path: manifest_path.clone(),
            });
            continue;
        };
        let Ok(agent_names) = manifest_agents(manifest.get("agents")) else {
            probe.errors.push(BuiltinProbeError::ManifestCorrupt {
                plugin: plugin.clone(),
                path: manifest_path.clone(),
            });
            continue;
        };
        let disabled = manifest
            .get("disabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        add_plugin_skills(probe, &plugin_path, &skill_dirs, &plugin, None, disabled);
        add_plugin_agents(
            probe,
            &plugin_path,
            layout.agents,
            &agent_names,
            &plugin,
            disabled,
        );
    }
}

fn read_child_dirs(
    root: &Path,
    origin: BuiltinOrigin,
    plugin: Option<&str>,
    probe: &mut BuiltinProbe,
) -> Option<Vec<(String, PathBuf)>> {
    let unreadable = |path: PathBuf| BuiltinProbeError::DirectoryUnreadable {
        origin,
        plugin: plugin.map(str::to_owned),
        path,
    };
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => {
            probe.errors.push(unreadable(root.to_path_buf()));
            return None;
        }
    };

    let mut children = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            probe.errors.push(unreadable(root.to_path_buf()));
            continue;
        };
        let Ok(file_type) = entry.file_type() else {
            probe.errors.push(unreadable(entry.path()));
            continue;
        };
        if file_type.is_dir() {
            children.push((
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
            ));
        }
    }
    children.sort_by(|left, right| left.0.cmp(&right.0));
    Some(children)
}

fn highest_semver(
    plugin_path: &Path,
    plugin: &str,
    probe: &mut BuiltinProbe,
) -> Option<(String, PathBuf)> {
    let versions = read_child_dirs(plugin_path, BuiltinOrigin::Plugin, Some(plugin), probe)?;
    let mut selected: Option<(SemVer, PathBuf, String)> = None;
    for (name, path) in versions {
        let Some(version) = parse_semver(&name) else {
            probe.errors.push(BuiltinProbeError::VersionNotSemVer {
                plugin: plugin.to_owned(),
                path,
            });
            continue;
        };
        let newer = selected
            .as_ref()
            .is_none_or(|(current, _, _)| version > *current);
        if newer {
            selected = Some((version, path, name));
        }
    }
    selected.map(|(_, path, version)| (version, path))
}

fn read_manifest(
    path: &Path,
    plugin: &str,
    probe: &mut BuiltinProbe,
) -> Result<serde_json::Value, ()> {
    let unreadable = |probe: &mut BuiltinProbe| {
        probe.errors.push(BuiltinProbeError::DirectoryUnreadable {
            origin: BuiltinOrigin::Plugin,
            plugin: Some(plugin.to_owned()),
            path: path.to_path_buf(),
        });
    };
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            probe.errors.push(BuiltinProbeError::ManifestMissing {
                plugin: plugin.to_owned(),
                path: path.to_path_buf(),
            });
            return Err(());
        }
        Err(_) => {
            unreadable(probe);
            return Err(());
        }
    };
    if !metadata.is_file() {
        probe.errors.push(BuiltinProbeError::ManifestMissing {
            plugin: plugin.to_owned(),
            path: path.to_path_buf(),
        });
        return Err(());
    }
    let Ok(text) = fs::read_to_string(path) else {
        unreadable(probe);
        return Err(());
    };
    serde_json::from_str(&text).map_err(|_| {
        probe.errors.push(BuiltinProbeError::ManifestCorrupt {
            plugin: plugin.to_owned(),
            path: path.to_path_buf(),
        });
    })
}

fn manifest_skill_dirs(
    value: Option<&serde_json::Value>,
    defaults: &[&str],
) -> Result<Vec<PathBuf>, ()> {
    let mut raw_values = defaults
        .iter()
        .map(|value| (*value).to_owned())
        .collect::<Vec<_>>();
    match value {
        None => {}
        Some(serde_json::Value::String(value)) => raw_values.push(value.clone()),
        Some(serde_json::Value::Array(values)) => {
            for value in values {
                let Some(value) = value.as_str() else {
                    return Err(());
                };
                raw_values.push(value.to_owned());
            }
        }
        Some(_) => return Err(()),
    }
    let mut directories = Vec::new();
    let mut seen = HashSet::new();
    for raw in raw_values {
        let Some(components) = relative_components(&raw) else {
            return Err(());
        };
        if seen.insert(components.join("/")) {
            directories.push(components.into_iter().collect::<PathBuf>());
        }
    }
    Ok(directories)
}

fn manifest_agents(value: Option<&serde_json::Value>) -> Result<Vec<String>, ()> {
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    let Some(value) = value else {
        return Ok(names);
    };
    let serde_json::Value::Array(values) = value else {
        return Err(());
    };
    for value in values {
        let Some(name) = value.as_str() else {
            return Err(());
        };
        if !valid_entry_name(name) {
            return Err(());
        }
        if seen.insert(name.to_owned()) {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

fn valid_entry_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':'])
}

fn relative_components(raw: &str) -> Option<Vec<String>> {
    if raw.is_empty() || raw.starts_with('/') || raw.starts_with('\\') || raw.contains(':') {
        return None;
    }
    let mut components = Vec::new();
    for component in raw.split(['/', '\\']) {
        match component {
            "" | "." => {}
            ".." => return None,
            _ => components.push(component.to_owned()),
        }
    }
    if components.is_empty() {
        None
    } else {
        Some(components)
    }
}

fn add_plugin_skills(
    probe: &mut BuiltinProbe,
    plugin_path: &Path,
    directories: &[PathBuf],
    plugin: &str,
    version: Option<&str>,
    disabled: bool,
) {
    for directory in directories {
        let root = plugin_path.join(directory);
        let Some(children) = read_child_dirs(&root, BuiltinOrigin::Plugin, Some(plugin), probe)
        else {
            continue;
        };
        for (name, path) in children {
            let manifest = path.join("SKILL.md");
            if !manifest.is_file() {
                continue;
            }
            let description = read_description(&manifest);
            probe.items.push(BuiltinItem {
                kind: BuiltinKind::Skill,
                origin: BuiltinOrigin::Plugin,
                summary: first_sentence(&description).to_owned(),
                description,
                name,
                path: Some(manifest),
                plugin: Some(plugin.to_owned()),
                version: version.map(str::to_owned),
                disabled,
            });
        }
    }
}

fn add_plugin_agents(
    probe: &mut BuiltinProbe,
    plugin_path: &Path,
    agents_dir: &str,
    names: &[String],
    plugin: &str,
    disabled: bool,
) {
    let agents_root = plugin_path.join(agents_dir.replace('/', std::path::MAIN_SEPARATOR_STR));
    for name in names {
        let nested = agents_root.join(name).join("agent.md");
        let flat = agents_root.join(format!("{name}.md"));
        let path = if nested.is_file() {
            nested
        } else if flat.is_file() {
            flat
        } else {
            continue;
        };
        let description = read_description(&path);
        probe.items.push(BuiltinItem {
            kind: BuiltinKind::Subagent,
            origin: BuiltinOrigin::Plugin,
            summary: first_sentence(&description).to_owned(),
            description,
            name: name.clone(),
            path: Some(path),
            plugin: Some(plugin.to_owned()),
            version: None,
            disabled,
        });
    }
}

fn plugin_enabled_in_config(
    agent: &AgentDefinition,
    user_root: &Path,
    plugin: &str,
    marketplace: &str,
    probe: &mut BuiltinProbe,
) -> bool {
    let Some(config_path) = agent
        .install
        .user
        .mcp_file
        .map(|path| path.resolve(user_root))
    else {
        return true;
    };
    let text = match fs::read_to_string(&config_path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
        Err(_) => {
            probe.errors.push(BuiltinProbeError::DirectoryUnreadable {
                origin: BuiltinOrigin::Plugin,
                plugin: None,
                path: config_path,
            });
            return true;
        }
    };
    let Ok(document) = text.parse::<DocumentMut>() else {
        probe.errors.push(BuiltinProbeError::ConfigCorrupt {
            plugin: None,
            path: config_path,
        });
        return true;
    };
    let Some(plugins) = document.as_table().get("plugins") else {
        return true;
    };
    let Some(plugins) = plugins.as_table() else {
        probe.errors.push(BuiltinProbeError::ConfigCorrupt {
            plugin: None,
            path: config_path,
        });
        return true;
    };
    let Some(entry) = plugins.get(&format!("{plugin}@{marketplace}")) else {
        return true;
    };
    if let Some(enabled) = entry.get("enabled").and_then(toml_edit::Item::as_bool) {
        enabled
    } else {
        probe.errors.push(BuiltinProbeError::ConfigCorrupt {
            plugin: Some(plugin.to_owned()),
            path: config_path,
        });
        true
    }
}

fn read_description(path: &Path) -> String {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| frontmatter_field(&text, "description").map(str::to_owned))
        .unwrap_or_default()
}

fn first_sentence(description: &str) -> &str {
    let end = description
        .find(['.', '。', '\n'])
        .unwrap_or(description.len());
    &description[..end]
}

fn join_relative(root: &Path, relative: &str) -> PathBuf {
    root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR))
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    stable: bool,
    prerelease: Option<Vec<PrereleaseIdentifier>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PrereleaseIdentifier {
    Alphanumeric(String),
    Numeric(u64),
}

impl PartialOrd for PrereleaseIdentifier {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PrereleaseIdentifier {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(left), Self::Numeric(right)) => left.cmp(right),
            (Self::Numeric(_), Self::Alphanumeric(_)) => Ordering::Less,
            (Self::Alphanumeric(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::Alphanumeric(left), Self::Alphanumeric(right)) => left.cmp(right),
        }
    }
}

fn parse_semver(value: &str) -> Option<SemVer> {
    let value = match value.split_once('+') {
        Some((version, build)) if !build.is_empty() => version,
        Some(_) => return None,
        None => value,
    };
    let (core, prerelease) = value.split_once('-').unwrap_or((value, ""));
    if prerelease.is_empty() && value.contains('-') {
        return None;
    }
    let mut numbers = core.split('.');
    let major = numeric_component(numbers.next()?)?;
    let minor = numeric_component(numbers.next()?)?;
    let patch = numeric_component(numbers.next()?)?;
    if numbers.next().is_some() {
        return None;
    }
    let prerelease = if prerelease.is_empty() {
        None
    } else {
        Some(
            prerelease
                .split('.')
                .map(prerelease_identifier)
                .collect::<Option<_>>()?,
        )
    };
    Some(SemVer {
        major,
        minor,
        patch,
        stable: prerelease.is_none(),
        prerelease,
    })
}

fn numeric_component(value: &str) -> Option<u64> {
    if value.is_empty() || (value.len() > 1 && value.starts_with('0')) {
        return None;
    }
    value.parse().ok()
}

fn prerelease_identifier(value: &str) -> Option<PrereleaseIdentifier> {
    if value.is_empty() || !value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    if value.chars().all(|c| c.is_ascii_digit()) {
        return Some(PrereleaseIdentifier::Numeric(numeric_component(value)?));
    }
    Some(PrereleaseIdentifier::Alphanumeric(value.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::{SemVer, first_sentence, parse_semver};

    fn version(value: &str) -> SemVer {
        parse_semver(value).unwrap_or_else(|| panic!("{value} is not SemVer"))
    }

    #[test]
    fn prerelease_identifiers_follow_semver_precedence() {
        let ascending = [
            "1.0.0-1",
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
        ];
        for pair in ascending.windows(2) {
            assert!(
                version(pair[0]) < version(pair[1]),
                "{} < {}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn empty_build_metadata_is_rejected_and_build_is_ignored() {
        assert_eq!(parse_semver("1.0.0+"), None);
        assert_eq!(version("1.0.0+build.1"), version("1.0.0"));
    }

    #[test]
    fn first_sentence_cuts_at_ascii_period() {
        assert_eq!(first_sentence("One. Two"), "One");
    }

    #[test]
    fn first_sentence_cuts_at_ideographic_period() {
        assert_eq!(first_sentence("一。二"), "一");
    }

    #[test]
    fn first_sentence_without_separator_is_whole_text() {
        assert_eq!(first_sentence("Only text"), "Only text");
    }

    #[test]
    fn first_sentence_cuts_at_line_break() {
        assert_eq!(first_sentence("第一行\n第二行"), "第一行");
    }
}
