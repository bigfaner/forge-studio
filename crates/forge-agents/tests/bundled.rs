use forge_agents::{
    AGY_BUILTIN_TABLE, Agent, AgentDefinition, BuiltinEntry, BuiltinField, BuiltinFieldIssue,
    BuiltinGroup, BuiltinSourceDefinition, BuiltinTable, BuiltinTableError, CODEX_BUILTIN_TABLE,
    PluginLayoutDefinition, parse_builtin_table,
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
        "https://github.com/openai/codex/tree/rust-v0.180.0/codex-rs/skills"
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
            "source = \"https://github.com/openai/codex/tree/rust-v0.180.0/codex-rs/skills\"\n",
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
            "source = \"https://github.com/openai/codex/tree/rust-v0.180.0/codex-rs/skills\"",
            "source = \"\"",
        ),
        field(BuiltinField::Source, BuiltinFieldIssue::Empty),
    );
    assert_error(
        codex,
        &malformed(
            CODEX_BUILTIN_TABLE,
            "source = \"https://github.com/openai/codex/tree/rust-v0.180.0/codex-rs/skills\"",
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
