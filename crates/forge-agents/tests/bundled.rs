use std::path::Path;

use forge_agents::{
    AGY_BUILTIN_TABLE, Agent, AgentDefinition, BuiltinEntry, BuiltinField, BuiltinFieldIssue,
    BuiltinGroup, BuiltinItem, BuiltinKind, BuiltinOrigin, BuiltinProbe, BuiltinProbeError,
    BuiltinSourceDefinition, BuiltinTable, BuiltinTableError, CODEX_BUILTIN_TABLE,
    PluginLayoutDefinition, parse_builtin_table, probe_builtin,
};

fn names(entries: &[BuiltinEntry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.name.as_str()).collect()
}

fn descriptions(entries: &[BuiltinEntry]) -> Vec<&str> {
    entries
        .iter()
        .map(|entry| entry.description.as_str())
        .collect()
}

fn replace(text: &str, from: &str, to: &str) -> String {
    text.replacen(from, to, 1)
}

fn removed(text: &str, line: &str) -> String {
    replace(text, line, "")
}

fn malformed(table: &str, from: &str, to: &str) -> String {
    replace(table, from, to)
}

fn assert_error(agent: &AgentDefinition, text: &str, expected: BuiltinTableError) {
    assert_eq!(parse_builtin_table(agent, text), Err(expected));
}

fn field(field: BuiltinField, issue: BuiltinFieldIssue) -> BuiltinTableError {
    BuiltinTableError::Field { field, issue }
}

#[test]
fn embedded_codex_table_has_verified_source_and_subagents() {
    let agent = Agent::Codex.definition();
    assert_eq!(agent.identity.cli_name, "codex");
    assert_eq!(
        agent.builtin.system_skills_dir,
        Some(".codex/skills/.system")
    );
    let parsed: BuiltinTable = parse_builtin_table(agent, CODEX_BUILTIN_TABLE).unwrap();
    assert_eq!(parsed.app, "codex");
    assert_eq!(parsed.verified.version, "0.180.0");
    assert_eq!(parsed.verified.date, "2026-12-29");
    assert_eq!(
        parsed.verified.source,
        "https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/agent/role.rs"
    );
    assert_eq!(parsed.skills, Vec::new());
    assert_eq!(
        names(&parsed.subagents),
        vec!["default", "explorer", "worker"]
    );
    assert_eq!(
        descriptions(&parsed.subagents),
        vec![
            "General-purpose fallback agent.",
            "Read-heavy codebase exploration agent.",
            "Execution-focused agent for implementation and fixes.",
        ]
    );
}

#[test]
fn embedded_agy_table_has_verified_source_skills_and_subagents() {
    let agent = Agent::Antigravity.definition();
    assert_eq!(agent.identity.cli_name, "agy");
    let parsed: BuiltinTable = parse_builtin_table(agent, AGY_BUILTIN_TABLE).unwrap();
    assert_eq!(parsed.app, "agy");
    assert_eq!(parsed.verified.version, "agy 1.6.5 / App 44.9.1");
    assert_eq!(parsed.verified.date, "2026-12-29");
    assert_eq!(
        parsed.verified.source,
        "https://antigravity.google/docs/skills"
    );
    assert_eq!(
        names(&parsed.skills),
        vec![
            "agy-customizations",
            "antigravity-guide",
            "migrate-workflows",
            "migrate-agent-settings",
            "env-setup",
        ]
    );
    assert_eq!(
        names(&parsed.subagents),
        vec!["research", "browser", "image-generator", "self"]
    );
    assert_eq!(
        descriptions(&parsed.skills),
        vec![
            "Loads the Antigravity customization reference so requests about rules, skills, plugins, hooks, and MCP servers use the documented types, locations, precedence, and formats.",
            "Loads official Antigravity product documentation, quick references, and a sitemap to answer how-to questions about the App, CLI, IDE, and SDK.",
            "Discovers legacy Antigravity workflows and converts them to standard Agent Skills directory bundles.",
            "Imports MCP servers, skills, slash commands, subagents, and instruction files from another coding agent into an Antigravity plugin.",
            "Automatically configures a project's packages, runtimes, and dependencies before development work starts.",
        ]
    );
    assert_eq!(
        parsed.subagents[2].note.as_deref(),
        Some(
            "The official subagents page omits this built-in entry; the shipped CLI surface names it separately."
        )
    );
}

#[test]
fn builtin_definitions_are_declared() {
    let codex = Agent::Codex.definition();
    let agy = Agent::Antigravity.definition();
    let claude = Agent::ClaudeCode.definition();
    assert_eq!(
        codex.builtin.plugins,
        Some(PluginLayoutDefinition {
            root: ".codex/plugins/cache",
            manifest: ".codex-plugin/plugin.json",
            marketplace_versioned: true,
            skills: &[],
            agents: "agents",
        })
    );
    assert_eq!(
        agy.builtin.plugins,
        Some(PluginLayoutDefinition {
            root: ".gemini/config/plugins",
            manifest: "plugin.json",
            marketplace_versioned: false,
            skills: &["skills"],
            agents: "agents",
        })
    );
    assert_eq!(codex.builtin.static_table, Some(CODEX_BUILTIN_TABLE));
    assert_eq!(agy.builtin.static_table, Some(AGY_BUILTIN_TABLE));
    assert_eq!(claude.builtin, BuiltinSourceDefinition::EMPTY);
}

#[test]
fn malformed_table_without_required_fields_is_rejected() {
    let codex = Agent::Codex.definition();
    assert_error(
        codex,
        &removed(CODEX_BUILTIN_TABLE, "app = \"codex\"\n"),
        field(BuiltinField::App, BuiltinFieldIssue::Missing),
    );
    assert_error(
        codex,
        &removed(CODEX_BUILTIN_TABLE, "version = \"0.180.0\"\n"),
        field(BuiltinField::Version, BuiltinFieldIssue::Missing),
    );
    assert_error(
        codex,
        &removed(CODEX_BUILTIN_TABLE, "date = \"2026-12-29\"\n"),
        field(BuiltinField::Date, BuiltinFieldIssue::Missing),
    );
    assert_error(
        codex,
        &removed(
            CODEX_BUILTIN_TABLE,
            "source = \"https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/agent/role.rs\"\n",
        ),
        field(BuiltinField::Source, BuiltinFieldIssue::Missing),
    );
}

#[test]
fn mismatched_app_is_rejected() {
    assert_error(
        Agent::Codex.definition(),
        &malformed(CODEX_BUILTIN_TABLE, "app = \"codex\"", "app = \"agy\""),
        BuiltinTableError::AppMismatch {
            actual: "agy".to_string(),
        },
    );
}

#[test]
fn invalid_and_impossible_dates_are_rejected() {
    assert_error(
        Agent::Codex.definition(),
        &malformed(CODEX_BUILTIN_TABLE, "2026-12-29", "2026/12/29"),
        BuiltinTableError::Date("2026/12/29".to_string()),
    );
    assert_error(
        Agent::Codex.definition(),
        &malformed(CODEX_BUILTIN_TABLE, "2026-12-29", "2026-02-30"),
        BuiltinTableError::Date("2026-02-30".to_string()),
    );
}

#[test]
fn invalid_source_values_are_rejected() {
    let codex = Agent::Codex.definition();
    assert_error(
        codex,
        &malformed(
            CODEX_BUILTIN_TABLE,
            "source = \"https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/agent/role.rs\"",
            "source = \"\"",
        ),
        field(BuiltinField::Source, BuiltinFieldIssue::Empty),
    );
    assert_error(
        codex,
        &malformed(
            CODEX_BUILTIN_TABLE,
            "source = \"https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/agent/role.rs\"",
            "source = \"not-a-url\"",
        ),
        BuiltinTableError::SourceUrl("not-a-url".to_string()),
    );
}

#[test]
fn empty_version_and_entry_fields_are_rejected() {
    let codex = Agent::Codex.definition();
    assert_error(
        codex,
        &malformed(
            CODEX_BUILTIN_TABLE,
            "version = \"0.180.0\"",
            "version = \"\"",
        ),
        field(BuiltinField::Version, BuiltinFieldIssue::Empty),
    );
    assert_error(
        codex,
        &malformed(CODEX_BUILTIN_TABLE, "name = \"default\"", "name = \"\""),
        field(BuiltinField::Name, BuiltinFieldIssue::Empty),
    );
    assert_error(
        codex,
        &malformed(
            CODEX_BUILTIN_TABLE,
            "description = \"General-purpose fallback agent.\"",
            "description = \"\"",
        ),
        field(BuiltinField::Description, BuiltinFieldIssue::Empty),
    );
}

#[test]
fn malformed_toml_is_rejected() {
    let error = parse_builtin_table(Agent::Codex.definition(), "[verified\n").unwrap_err();
    assert!(matches!(error, BuiltinTableError::Toml(_)));
}

#[test]
fn duplicate_group_names_are_rejected() {
    let duplicated = format!(
        "{CODEX_BUILTIN_TABLE}\n[[subagents]]\nname = \"default\"\ndescription = \"duplicate\"\n"
    );
    assert_error(
        Agent::Codex.definition(),
        &duplicated,
        BuiltinTableError::DuplicateName {
            group: BuiltinGroup::Subagents,
            name: "default".to_string(),
        },
    );
}

#[cfg(test)]
fn copy_dir(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).expect("create fixture target");
    for entry in std::fs::read_dir(source).expect("read fixture source") {
        let entry = entry.expect("fixture entry");
        let target = target.join(entry.file_name());
        if entry.file_type().expect("fixture type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy fixture file");
        }
    }
}

#[cfg(test)]
fn error_kind(error: &BuiltinProbeError) -> &'static str {
    match error {
        BuiltinProbeError::StaticTable(_) => "static-table",
        BuiltinProbeError::DirectoryUnreadable { .. } => "directory-unreadable",
        BuiltinProbeError::ManifestMissing { .. } => "manifest-missing",
        BuiltinProbeError::ManifestCorrupt { .. } => "manifest-corrupt",
        BuiltinProbeError::VersionNotSemVer { .. } => "version-not-semver",
        BuiltinProbeError::ConfigCorrupt { .. } => "config-corrupt",
    }
}

#[cfg(test)]
fn named<'a>(probe: &'a BuiltinProbe, name: &str) -> &'a BuiltinItem {
    probe
        .items
        .iter()
        .find(|entry| entry.name == name)
        .unwrap_or_else(|| panic!("missing builtin item {name}"))
}

#[cfg(test)]
fn plugin_items<'a>(probe: &'a BuiltinProbe, plugin: &str) -> Vec<&'a BuiltinItem> {
    probe
        .items
        .iter()
        .filter(|entry| entry.plugin.as_deref() == Some(plugin))
        .collect()
}

#[test]
fn empty_builtin_definition_probes_to_nothing() {
    let probe = probe_builtin(Agent::ClaudeCode.definition(), Path::new("missing-root"));
    assert_eq!(probe.items, Vec::<BuiltinItem>::new());
    assert_eq!(probe.errors, Vec::<BuiltinProbeError>::new());
}

#[test]
fn codex_system_skills_are_discovered_from_frontmatter() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/plugins/codex-cache");
    let root = tempfile::tempdir().expect("temp root");
    copy_dir(&fixture, root.path());

    let probe = probe_builtin(Agent::Codex.definition(), root.path());
    let alpha = named(&probe, "system-alpha");
    assert_eq!(alpha.kind, BuiltinKind::Skill);
    assert_eq!(alpha.origin, BuiltinOrigin::System);
    assert_eq!(alpha.summary, "Alpha system");
    assert_eq!(alpha.description, "Alpha system. Details continue。More");
    assert_eq!(alpha.plugin, None);
    assert_eq!(alpha.version, None);
    assert!(!alpha.disabled);
    assert!(
        alpha
            .path
            .as_ref()
            .is_some_and(|path| path.ends_with("SKILL.md"))
    );

    let beta = named(&probe, "system-beta");
    assert_eq!(beta.summary, "中文第一句");
    assert_eq!(beta.description, "中文第一句。中文第二句");
}

#[test]
fn crlf_skill_md_yields_summary_and_full_description() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/plugins/codex-cache");
    let root = tempfile::tempdir().expect("temp root");
    copy_dir(&fixture, root.path());
    for relative in [
        ".codex/skills/.system/system-alpha/SKILL.md",
        ".codex/plugins/cache/main/valid/1.10.0/custom/custom-skill/SKILL.md",
    ] {
        let path = root.path().join(relative);
        let lf = std::fs::read_to_string(&path).expect("fixture skill");
        std::fs::write(&path, lf.replace('\n', "\r\n")).expect("crlf skill");
    }

    let probe = probe_builtin(Agent::Codex.definition(), root.path());
    let alpha = named(&probe, "system-alpha");
    assert_eq!(alpha.summary, "Alpha system");
    assert_eq!(alpha.description, "Alpha system. Details continue。More");
    let custom = named(&probe, "custom-skill");
    assert_eq!(custom.summary, "First sentence");
    assert_eq!(custom.description, "First sentence. Second sentence.");
}

#[test]
fn codex_plugins_select_highest_semver_and_report_broken_plugins() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/plugins/codex-cache");
    let root = tempfile::tempdir().expect("temp root");
    copy_dir(&fixture, root.path());

    let probe = probe_builtin(Agent::Codex.definition(), root.path());
    let valid = plugin_items(&probe, "valid");
    assert_eq!(valid.len(), 1);
    let valid = valid[0];
    assert_eq!(valid.name, "custom-skill");
    assert_eq!(valid.version.as_deref(), Some("1.10.0"));
    assert_eq!(valid.summary, "First sentence");
    assert_eq!(valid.description, "First sentence. Second sentence.");
    assert!(
        valid
            .path
            .as_ref()
            .is_some_and(|path| path.ends_with(Path::new("custom-skill").join("SKILL.md")))
    );

    assert_eq!(
        names(
            &plugin_items(&probe, "array")
                .into_iter()
                .map(|entry| BuiltinEntry {
                    name: entry.name.clone(),
                    description: entry.description.clone(),
                    note: None,
                })
                .collect::<Vec<_>>()
        ),
        vec!["array-one", "array-two"]
    );
    assert_eq!(plugin_items(&probe, "dedupe").len(), 1);
    assert_eq!(
        plugin_items(&probe, "plain")[0].summary,
        "Plain description without sentence"
    );

    let disabled = plugin_items(&probe, "disabled");
    assert_eq!(disabled.len(), 1);
    assert!(disabled[0].disabled);
    assert_eq!(disabled[0].version.as_deref(), Some("2.0.0"));
    assert_eq!(
        plugin_items(&probe, "non-semver"),
        Vec::<&BuiltinItem>::new()
    );

    let mut kinds: Vec<_> = probe.errors.iter().map(error_kind).collect();
    kinds.sort_unstable();
    assert_eq!(
        kinds,
        vec!["manifest-corrupt", "manifest-missing", "version-not-semver"]
    );
}

#[test]
fn agy_plugins_scan_default_and_custom_directories_with_agents() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/plugins/agy-config");
    let root = tempfile::tempdir().expect("temp root");
    copy_dir(&fixture, root.path());

    let probe = probe_builtin(Agent::Antigravity.definition(), root.path());
    let valid = plugin_items(&probe, "valid");
    assert_eq!(
        names(
            &valid
                .iter()
                .filter(|entry| entry.kind == BuiltinKind::Skill)
                .map(|entry| BuiltinEntry {
                    name: entry.name.clone(),
                    description: entry.description.clone(),
                    note: None,
                })
                .collect::<Vec<_>>()
        ),
        vec!["custom-plugin", "default-plugin"]
    );

    let custom_plugin = named(&probe, "custom-plugin");
    assert_eq!(custom_plugin.summary, "Extra directory skill");
    assert_eq!(custom_plugin.description, "Extra directory skill.");

    let flat = named(&probe, "flat");
    assert_eq!(flat.kind, BuiltinKind::Subagent);
    assert_eq!(flat.plugin.as_deref(), Some("valid"));
    assert_eq!(flat.summary, "Flat agent file");
    assert!(
        flat.path
            .as_ref()
            .is_some_and(|path| path.ends_with(Path::new("agents").join("flat.md")))
    );

    let nested = named(&probe, "nested");
    assert!(
        nested
            .path
            .as_ref()
            .is_some_and(|path| path.ends_with(Path::new("agents").join("nested").join("agent.md")))
    );
    assert!(probe.items.iter().all(|entry| entry.name != "missing"));
    assert_eq!(
        valid
            .iter()
            .filter(|entry| entry.kind == BuiltinKind::Subagent)
            .count(),
        2
    );

    let disabled = plugin_items(&probe, "disabled");
    assert_eq!(disabled.len(), 1);
    assert!(disabled[0].disabled);
    assert_eq!(disabled[0].version, None);

    let mut kinds: Vec<_> = probe.errors.iter().map(error_kind).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, vec!["manifest-corrupt", "manifest-missing"]);
}

#[test]
fn missing_plugin_roots_return_no_plugin_items_or_errors() {
    let root = tempfile::tempdir().expect("temp root");
    let codex = probe_builtin(Agent::Codex.definition(), root.path());
    assert_eq!(plugin_items(&codex, "anything"), Vec::<&BuiltinItem>::new());
    assert_eq!(codex.errors, Vec::<BuiltinProbeError>::new());

    let agy = probe_builtin(Agent::Antigravity.definition(), root.path());
    assert_eq!(plugin_items(&agy, "anything"), Vec::<&BuiltinItem>::new());
    assert_eq!(agy.errors, Vec::<BuiltinProbeError>::new());
}

#[test]
fn static_table_parse_failure_is_a_typed_probe_error() {
    let root = tempfile::tempdir().expect("temp root");
    let mut agent = *Agent::Codex.definition();
    agent.builtin.static_table = Some("[verified\n");
    let probe = probe_builtin(&agent, root.path());
    assert_eq!(probe.items, Vec::<BuiltinItem>::new());
    assert_eq!(probe.errors.len(), 1);
    assert!(matches!(
        &probe.errors[0],
        BuiltinProbeError::StaticTable(BuiltinTableError::Toml(_))
    ));
}

#[test]
#[ignore = "真机 ~/.codex 只读比对，FORGE_REAL_CODEX_USER_ROOT 手工指定"]
fn gated_real_codex_user_root_probe_is_read_only() {
    let Some(root) = std::env::var_os("FORGE_REAL_CODEX_USER_ROOT") else {
        return;
    };
    let probe = probe_builtin(Agent::Codex.definition(), Path::new(&root));
    let system: Vec<_> = probe
        .items
        .iter()
        .filter(|entry| entry.origin == BuiltinOrigin::System)
        .collect();
    assert_ne!(system, Vec::<&BuiltinItem>::new());
    for entry in &system {
        assert_eq!(entry.kind, BuiltinKind::Skill);
        assert_ne!(entry.summary, "");
        assert_ne!(entry.description, "");
        assert!(
            entry
                .path
                .as_ref()
                .is_some_and(|path| path.starts_with(Path::new(&root)))
        );
    }
}
