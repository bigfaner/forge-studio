use std::path::Path;

use forge_agents::{
    AGY_BUILTIN_TABLE, Agent, AgentDefinition, BuiltinEntry, BuiltinField, BuiltinFieldIssue,
    BuiltinGroup, BuiltinItem, BuiltinKind, BuiltinOrigin, BuiltinProbe, BuiltinProbeError,
    BuiltinSourceDefinition, BuiltinTable, BuiltinTableError, CODEX_BUILTIN_TABLE,
    OPENCODE_BUILTIN_TABLE, PluginLayoutDefinition, parse_builtin_table, probe_builtin,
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
fn embedded_opencode_table_has_verified_source_skills_and_subagents() {
    const SKILL_NOTE: &str = "Registered by packages/core/src/plugin/skill.ts as a skill:// source that never lands on disk.";
    let agent = Agent::OpenCode.definition();
    assert_eq!(agent.identity.cli_name, "opencode");
    let parsed: BuiltinTable = parse_builtin_table(agent, OPENCODE_BUILTIN_TABLE).unwrap();
    assert_eq!(parsed.app, "opencode");
    assert_eq!(parsed.verified.version, "2.7.0");
    assert_eq!(parsed.verified.date, "2027-01-01");
    assert_eq!(
        parsed.verified.source,
        "https://github.com/anomalyco/opencode/blob/v2.7.0/packages/core/src/plugin/agent.ts"
    );
    assert_eq!(names(&parsed.skills), vec!["opencode", "report"]);
    assert_eq!(
        names(&parsed.subagents),
        vec!["build", "plan", "general", "explore"]
    );
    assert_eq!(
        descriptions(&parsed.skills),
        vec![
            "Use this skill for any question about OpenCode itself, including how OpenCode works, using or configuring it, migrating from V1 to V2, troubleshooting it, developing plugins or integrations, using the OpenCode SDK, clients, server, or API, and contributing to the OpenCode codebase. Also use it for OpenCode agents, commands, skills, tools, permissions, MCP servers, providers, models, themes, keybinds, formatters, the CLI, TUI, desktop app, and web app.",
            "Use when the user wants to report an opencode issue or bug. Collect standard diagnostics, add user-specific reproduction context, and publish the issue with GitHub CLI.",
        ]
    );
    assert_eq!(
        descriptions(&parsed.subagents),
        vec![
            "The default agent. Executes tools based on configured permissions.",
            "Read-only agent for exploring the codebase and planning work before implementation.",
            "General-purpose agent for researching complex questions and executing multi-step tasks. Use this agent to execute multiple units of work in parallel.",
            "Read-only search agent for broad searches, when an answer means looking across many files, directories, or naming conventions and you only need the conclusion, not the file contents. It works from excerpts rather than whole files, so it finds code but doesn't review or audit it.",
        ]
    );
    let notes: Vec<(&str, Option<&str>)> = parsed
        .skills
        .iter()
        .chain(&parsed.subagents)
        .map(|entry| (entry.name.as_str(), entry.note.as_deref()))
        .collect();
    assert_eq!(
        notes,
        vec![
            ("opencode", Some(SKILL_NOTE)),
            ("report", Some(SKILL_NOTE)),
            ("build", None),
            (
                "plan",
                Some("Defined in packages/core/src/plugin/plan.ts rather than agent.ts.")
            ),
            ("general", None),
            ("explore", None),
        ]
    );
}

#[test]
fn builtin_definitions_are_declared() {
    let codex = Agent::Codex.definition();
    let agy = Agent::Antigravity.definition();
    let claude = Agent::ClaudeCode.definition();
    let pi = Agent::Pi.definition();
    let opencode = Agent::OpenCode.definition();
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
    assert_eq!(
        opencode.builtin,
        BuiltinSourceDefinition {
            system_skills_dir: None,
            plugins: None,
            static_table: Some(OPENCODE_BUILTIN_TABLE),
        }
    );
    assert_eq!(claude.builtin, BuiltinSourceDefinition::EMPTY);
    assert_eq!(pi.builtin, BuiltinSourceDefinition::EMPTY);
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
fn error_plugin(error: &BuiltinProbeError) -> Option<&str> {
    match error {
        BuiltinProbeError::StaticTable(_) => None,
        BuiltinProbeError::DirectoryUnreadable { plugin, .. }
        | BuiltinProbeError::ConfigCorrupt { plugin, .. } => plugin.as_deref(),
        BuiltinProbeError::ManifestMissing { plugin, .. }
        | BuiltinProbeError::ManifestCorrupt { plugin, .. }
        | BuiltinProbeError::VersionNotSemVer { plugin, .. } => Some(plugin),
    }
}

#[cfg(test)]
fn plugin_errors<'a>(probe: &'a BuiltinProbe, plugin: &str) -> Vec<&'a BuiltinProbeError> {
    probe
        .errors
        .iter()
        .filter(|error| error_plugin(error) == Some(plugin))
        .collect()
}

#[cfg(test)]
fn only_plugin_error<'a>(probe: &'a BuiltinProbe, plugin: &str) -> &'a BuiltinProbeError {
    let errors = plugin_errors(probe, plugin);
    assert_eq!(errors.len(), 1, "expected exactly one error for {plugin}");
    errors[0]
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

#[cfg(test)]
fn origin_items(probe: &BuiltinProbe, origin: BuiltinOrigin) -> Vec<&BuiltinItem> {
    probe
        .items
        .iter()
        .filter(|entry| entry.origin == origin)
        .collect()
}

#[cfg(test)]
fn kind_names<'a>(probe: &'a BuiltinProbe, plugin: &str, kind: BuiltinKind) -> Vec<&'a str> {
    plugin_items(probe, plugin)
        .into_iter()
        .filter(|entry| entry.kind == kind)
        .map(|entry| entry.name.as_str())
        .collect()
}

#[cfg(test)]
fn skill_names<'a>(probe: &'a BuiltinProbe, plugin: &str) -> Vec<&'a str> {
    kind_names(probe, plugin, BuiltinKind::Skill)
}

#[cfg(test)]
fn subagent_names<'a>(probe: &'a BuiltinProbe, plugin: &str) -> Vec<&'a str> {
    kind_names(probe, plugin, BuiltinKind::Subagent)
}

#[cfg(test)]
fn fixture_root(relative: &str) -> tempfile::TempDir {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    let root = tempfile::tempdir().expect("temp root");
    copy_dir(&fixture, root.path());
    root
}

#[cfg(test)]
fn codex_fixture_root() -> tempfile::TempDir {
    fixture_root("tests/fixture/plugins/codex-cache")
}

#[cfg(test)]
fn agy_fixture_root() -> tempfile::TempDir {
    fixture_root("tests/fixture/plugins/agy-config")
}

#[test]
fn empty_builtin_definition_probes_to_nothing() {
    let probe = probe_builtin(Agent::ClaudeCode.definition(), Path::new("missing-root"));
    assert_eq!(probe.items, Vec::<BuiltinItem>::new());
    assert_eq!(probe.errors, Vec::<BuiltinProbeError>::new());
}

#[test]
fn codex_system_skills_are_discovered_from_frontmatter() {
    let root = codex_fixture_root();
    let probe = probe_builtin(Agent::Codex.definition(), root.path());
    let system = origin_items(&probe, BuiltinOrigin::System);
    assert_eq!(system.len(), 2);

    let alpha = named(&probe, "system-alpha");
    assert_eq!(alpha.kind, BuiltinKind::Skill);
    assert_eq!(alpha.origin, BuiltinOrigin::System);
    assert_eq!(alpha.source_detail(), "系统");
    assert_eq!(alpha.summary, "Alpha system");
    assert_eq!(alpha.description, "Alpha system. Details continue。More");
    assert_eq!(alpha.plugin, None);
    assert_eq!(alpha.version, None);
    assert!(!alpha.disabled);
    assert!(alpha.path.as_ref().is_some_and(|path| {
        path.ends_with(Path::new(".system").join("system-alpha").join("SKILL.md"))
    }));

    let beta = named(&probe, "system-beta");
    assert_eq!(beta.kind, BuiltinKind::Skill);
    assert_eq!(beta.origin, BuiltinOrigin::System);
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
fn codex_plugin_string_skills_field_scans_directory_at_highest_semver() {
    let root = codex_fixture_root();
    let probe = probe_builtin(Agent::Codex.definition(), root.path());

    let valid = plugin_items(&probe, "valid");
    assert_eq!(valid.len(), 1);
    let valid = valid[0];
    assert_eq!(valid.kind, BuiltinKind::Skill);
    assert_eq!(valid.origin, BuiltinOrigin::Plugin);
    assert_eq!(valid.name, "custom-skill");
    assert_eq!(valid.source_detail(), "插件 · valid");
    assert_eq!(valid.version.as_deref(), Some("1.10.0"));
    assert_eq!(valid.summary, "First sentence");
    assert_eq!(valid.description, "First sentence. Second sentence.");
    assert!(!valid.disabled);
    assert!(valid.path.as_ref().is_some_and(|path| {
        path.ends_with(
            Path::new("1.10.0")
                .join("custom")
                .join("custom-skill")
                .join("SKILL.md"),
        )
    }));
}

#[test]
fn codex_plugin_array_skills_field_scans_every_deduped_directory() {
    let root = codex_fixture_root();
    let probe = probe_builtin(Agent::Codex.definition(), root.path());

    assert_eq!(skill_names(&probe, "array"), vec!["array-one", "array-two"]);
    assert_eq!(skill_names(&probe, "dedupe"), vec!["again-skill"]);

    let plain = plugin_items(&probe, "plain")[0];
    assert_eq!(plain.summary, "Plain description without sentence");
    assert_eq!(plain.description, "Plain description without sentence");
}

#[test]
fn codex_plugin_disabled_in_config_marks_its_items_disabled() {
    let root = codex_fixture_root();
    let probe = probe_builtin(Agent::Codex.definition(), root.path());

    let disabled = plugin_items(&probe, "disabled");
    assert_eq!(disabled.len(), 1);
    assert!(disabled[0].disabled);
    assert_eq!(disabled[0].version.as_deref(), Some("2.0.0"));
    assert_eq!(disabled[0].source_detail(), "插件 · disabled");
}

#[test]
fn codex_broken_plugins_record_typed_errors_and_keep_other_results() {
    let root = codex_fixture_root();
    let probe = probe_builtin(Agent::Codex.definition(), root.path());

    assert_eq!(
        plugin_items(&probe, "non-semver"),
        Vec::<&BuiltinItem>::new()
    );
    let non_semver = only_plugin_error(&probe, "non-semver");
    assert!(matches!(
        non_semver,
        BuiltinProbeError::VersionNotSemVer { path, .. }
            if path.ends_with(Path::new("non-semver").join("not-a-version"))
    ));
    let corrupt = only_plugin_error(&probe, "corrupt");
    assert!(matches!(
        corrupt,
        BuiltinProbeError::ManifestCorrupt { path, .. }
            if path.ends_with(
                Path::new("corrupt")
                    .join("0.1.0")
                    .join(".codex-plugin")
                    .join("plugin.json")
            )
    ));
    let missing = only_plugin_error(&probe, "missing");
    assert!(matches!(
        missing,
        BuiltinProbeError::ManifestMissing { path, .. }
            if path.ends_with(
                Path::new("missing")
                    .join("1.0.0")
                    .join(".codex-plugin")
                    .join("plugin.json")
            )
    ));
    assert_eq!(probe.errors.len(), 3);
    assert_eq!(origin_items(&probe, BuiltinOrigin::System).len(), 2);
    assert_eq!(origin_items(&probe, BuiltinOrigin::Compiled).len(), 3);
    assert_eq!(skill_names(&probe, "valid"), vec!["custom-skill"]);
}

#[test]
fn agy_plugin_skills_scan_default_and_field_directories() {
    let root = agy_fixture_root();
    let probe = probe_builtin(Agent::Antigravity.definition(), root.path());

    assert_eq!(
        skill_names(&probe, "valid"),
        vec!["custom-plugin", "default-plugin"]
    );
    let custom_plugin = named(&probe, "custom-plugin");
    assert_eq!(custom_plugin.kind, BuiltinKind::Skill);
    assert_eq!(custom_plugin.origin, BuiltinOrigin::Plugin);
    assert_eq!(custom_plugin.source_detail(), "插件 · valid");
    assert_eq!(custom_plugin.summary, "Extra directory skill");
    assert_eq!(
        custom_plugin.description,
        "Extra directory skill. Extra detail."
    );
    assert_eq!(custom_plugin.version, None);
    assert!(!custom_plugin.disabled);
    assert!(custom_plugin.path.as_ref().is_some_and(|path| {
        path.ends_with(Path::new("skills").join("custom-plugin").join("SKILL.md"))
    }));

    let default_plugin = named(&probe, "default-plugin");
    assert_eq!(default_plugin.summary, "Default directory skill");
    assert_eq!(
        default_plugin.description,
        "Default directory skill. Extra detail."
    );
}

#[test]
fn agy_plugin_agents_read_frontmatter_from_flat_files() {
    let root = agy_fixture_root();
    let probe = probe_builtin(Agent::Antigravity.definition(), root.path());

    let flat = named(&probe, "flat");
    assert_eq!(flat.kind, BuiltinKind::Subagent);
    assert_eq!(flat.origin, BuiltinOrigin::Plugin);
    assert_eq!(flat.source_detail(), "插件 · valid");
    assert_eq!(flat.summary, "Flat agent file");
    assert_eq!(flat.description, "Flat agent file. Extra detail.");
    assert_eq!(flat.version, None);
    assert!(!flat.disabled);
    assert!(
        flat.path
            .as_ref()
            .is_some_and(|path| path.ends_with(Path::new("agents").join("flat.md")))
    );
}

#[test]
fn agy_plugin_agent_prefers_nested_path_and_skips_absent_names() {
    let root = agy_fixture_root();
    let probe = probe_builtin(Agent::Antigravity.definition(), root.path());

    assert_eq!(subagent_names(&probe, "valid"), vec!["flat", "nested"]);
    let nested = named(&probe, "nested");
    assert_eq!(nested.kind, BuiltinKind::Subagent);
    assert_eq!(nested.summary, "Nested directory wins");
    assert_eq!(nested.description, "Nested directory wins. Extra detail.");
    assert!(nested.path.as_ref().is_some_and(|path| {
        path.ends_with(Path::new("agents").join("nested").join("agent.md"))
    }));
    assert_eq!(plugin_items(&probe, "valid").len(), 4);
}

#[test]
fn agy_plugin_disabled_flag_marks_its_items_disabled() {
    let root = agy_fixture_root();
    let probe = probe_builtin(Agent::Antigravity.definition(), root.path());

    let disabled = plugin_items(&probe, "disabled");
    assert_eq!(disabled.len(), 1);
    assert!(disabled[0].disabled);
    assert_eq!(disabled[0].version, None);
    assert_eq!(disabled[0].source_detail(), "插件 · disabled");
}

#[test]
fn agy_broken_plugins_record_typed_errors_and_keep_other_results() {
    let root = agy_fixture_root();
    let probe = probe_builtin(Agent::Antigravity.definition(), root.path());

    let broken = only_plugin_error(&probe, "broken");
    assert!(matches!(
        broken,
        BuiltinProbeError::ManifestCorrupt { path, .. }
            if path.ends_with(Path::new("broken").join("plugin.json"))
    ));
    let missing = only_plugin_error(&probe, "missing");
    assert!(matches!(
        missing,
        BuiltinProbeError::ManifestMissing { path, .. }
            if path.ends_with(Path::new("missing").join("plugin.json"))
    ));
    assert_eq!(probe.errors.len(), 2);
    assert_eq!(
        skill_names(&probe, "valid"),
        vec!["custom-plugin", "default-plugin"]
    );
    assert_eq!(subagent_names(&probe, "valid"), vec!["flat", "nested"]);
}

#[test]
fn agy_agent_absent_from_both_paths_is_skipped_without_error() {
    let root = tempfile::tempdir().expect("temp root");
    let plugin = root.path().join(".gemini/config/plugins/lonely");
    std::fs::create_dir_all(&plugin).expect("create plugin dir");
    std::fs::write(plugin.join("plugin.json"), r#"{ "agents": ["ghost"] }"#)
        .expect("write manifest");

    let probe = probe_builtin(Agent::Antigravity.definition(), root.path());
    assert_eq!(plugin_items(&probe, "lonely"), Vec::<&BuiltinItem>::new());
    assert_eq!(probe.errors, Vec::<BuiltinProbeError>::new());
}

#[test]
fn opencode_static_table_probes_to_compiled_rows_without_disk() {
    let root = tempfile::tempdir().expect("temp root");
    let probe = probe_builtin(Agent::OpenCode.definition(), root.path());

    assert_eq!(probe.errors, Vec::<BuiltinProbeError>::new());
    assert_eq!(
        probe
            .verified
            .as_ref()
            .map(|verified| verified.version.as_str()),
        Some("2.7.0")
    );
    let rendered: Vec<(&str, BuiltinKind)> = probe
        .items
        .iter()
        .map(|entry| (entry.name.as_str(), entry.kind))
        .collect();
    assert_eq!(
        rendered,
        vec![
            ("opencode", BuiltinKind::Skill),
            ("report", BuiltinKind::Skill),
            ("build", BuiltinKind::Subagent),
            ("explore", BuiltinKind::Subagent),
            ("general", BuiltinKind::Subagent),
            ("plan", BuiltinKind::Subagent),
        ]
    );
    assert!(probe.items.iter().all(|entry| {
        entry.origin == BuiltinOrigin::Compiled
            && entry.path.is_none()
            && entry.plugin.is_none()
            && !entry.disabled
    }));
    let build = named(&probe, "build");
    assert_eq!(build.summary, "The default agent");
    assert_eq!(
        build.description,
        "The default agent. Executes tools based on configured permissions."
    );
    assert_eq!(build.source_detail(), "编译内置");
}

#[test]
fn compiled_entries_split_summary_from_full_description() {
    let root = tempfile::tempdir().expect("temp root");
    let probe = probe_builtin(Agent::Codex.definition(), root.path());

    let default = named(&probe, "default");
    assert_eq!(default.kind, BuiltinKind::Subagent);
    assert_eq!(default.origin, BuiltinOrigin::Compiled);
    assert_eq!(default.source_detail(), "编译内置");
    assert_eq!(default.summary, "General-purpose fallback agent");
    assert_eq!(default.description, "General-purpose fallback agent.");
    assert_eq!(default.path, None);
    assert_eq!(default.plugin, None);
    assert_eq!(default.version, None);
    assert!(!default.disabled);
    assert_eq!(origin_items(&probe, BuiltinOrigin::Compiled).len(), 3);
    assert_eq!(
        origin_items(&probe, BuiltinOrigin::System),
        Vec::<&BuiltinItem>::new()
    );
    assert_eq!(probe.errors, Vec::<BuiltinProbeError>::new());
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
