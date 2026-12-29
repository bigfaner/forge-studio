//! 能力视图：一次调用装配页面展示所需全部事实；读盘与渲染失败进 `ViewStatus::Unavailable`，
//! 视图函数零 `Result`。内部只按 `ExpertFormat`/`HooksShape`/`McpFormat` 分臂。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::definition::{Agent, AgentDefinition, FieldKind, HookEntry};
use crate::format::ExpertFormat;
use crate::hooks_config::{Entry, command, entry_preview, event_name, installed_entries};
pub use crate::install::{
    McpManualCommands, McpRegistered, McpRegisteredEntry, McpRegistration, McpTarget,
};
use crate::install::{mcp_registered, mcp_registration};
use crate::layout::Scope;
use crate::render::{
    expert_file, has_disable_model_invocation, is_readonly_expert, parse_expert_frontmatter,
    render_expert, render_skill_files,
};

const SKILL_ENTRY_FILE: &str = "SKILL.md";
const INVOCATION_CONDITION: &str =
    "正本 frontmatter 含 disable-model-invocation: true 时追加（仅 TOML 形态宿主）";
const MCP_TOOL_NOTE: &str = "存在映射为空表的工具：这些 MCP 工具不写入该宿主的产物，由宿主按需发现";

pub const MCP_SERVICE_NAME: &str = crate::install::SERVICE;
pub const MCP_DISPLAY_NAME: &str = "Forge MCP 服务";
pub const MCP_DESCRIPTION: &str = "向宿主暴露 Forge 任务、规格、路线图与工作流工具。";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewStatus {
    Ready,
    Unavailable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillView {
    pub target_dir: PathBuf,
    pub files: Vec<SkillFileView>,
    pub status: ViewStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillFileView {
    pub rel_path: String,
    pub text: String,
    pub condition: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpertView {
    pub artifact_kind: &'static str,
    pub artifact_text: String,
    pub target_file: PathBuf,
    pub extra_fields: &'static [(&'static str, &'static str)],
    pub sandbox_mode: Option<&'static str>,
    pub mcp_tool_note: Option<&'static str>,
    pub status: ViewStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookView {
    pub hooks_file: PathBuf,
    pub entries: Vec<HookEntryView>,
    pub status: ViewStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookEntryView {
    pub entry: HookEntry,
    pub supported: bool,
    pub event_name: &'static str,
    pub matcher: Option<&'static str>,
    pub command: String,
    pub preview: String,
    pub installed: Result<bool, String>,
    pub purpose: &'static str,
    pub fields: Vec<HookFieldDoc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookFieldDoc {
    pub name: &'static str,
    pub display_name: &'static str,
    pub kind: FieldKind,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpView {
    pub service_name: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
    pub scope: Scope,
    pub command: Option<String>,
    pub registration: McpRegistration,
    pub registered: Result<McpRegistered, String>,
    pub status: ViewStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalHook {
    pub event_name: String,
    pub matcher: Option<String>,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalMcp {
    pub name: String,
    pub transport: Option<String>,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub url: Option<String>,
    pub env: BTreeMap<String, String>,
}

#[must_use]
pub fn skill_view(
    definition: &AgentDefinition,
    scope: Scope,
    scope_root: &Path,
    name: &str,
    canonical: &str,
) -> SkillView {
    let target_dir = definition
        .install
        .layout(scope)
        .skill_dir
        .resolve(scope_root)
        .join(name);
    match render_skill_files(definition, canonical) {
        Ok(files) => SkillView {
            target_dir,
            files: skill_file_views(definition, canonical, files),
            status: ViewStatus::Ready,
        },
        Err(e) => SkillView {
            target_dir,
            files: Vec::new(),
            status: ViewStatus::Unavailable(e.to_string()),
        },
    }
}

fn skill_file_views(
    definition: &AgentDefinition,
    canonical: &str,
    files: BTreeMap<PathBuf, String>,
) -> Vec<SkillFileView> {
    files
        .into_iter()
        .map(|(path, text)| {
            let rel_path = path.to_string_lossy().replace('\\', "/");
            let condition = if rel_path == SKILL_ENTRY_FILE {
                None
            } else {
                condition_note(definition, canonical)
            };
            SkillFileView {
                rel_path,
                text,
                condition,
            }
        })
        .collect()
}

fn condition_note(definition: &AgentDefinition, canonical: &str) -> Option<&'static str> {
    matches!(definition.install.expert, ExpertFormat::Toml(_))
        .then(|| has_disable_model_invocation(canonical))
        .filter(|&hit| hit)
        .map(|_| INVOCATION_CONDITION)
}

#[must_use]
pub fn expert_view(
    definition: &AgentDefinition,
    scope: Scope,
    scope_root: &Path,
    name: &str,
    canonical: &str,
) -> ExpertView {
    let (artifact_text, status) = match render_expert(definition, canonical) {
        Ok(text) => (text, ViewStatus::Ready),
        Err(e) => (String::new(), ViewStatus::Unavailable(e.to_string())),
    };
    ExpertView {
        artifact_kind: artifact_kind(definition),
        artifact_text,
        target_file: expert_file(
            definition,
            &definition
                .install
                .layout(scope)
                .agents_dir
                .resolve(scope_root),
            name,
        ),
        extra_fields: extra_fields(definition),
        sandbox_mode: readonly_sandbox_mode(definition, canonical),
        mcp_tool_note: mcp_tool_note(definition),
        status,
    }
}

fn artifact_kind(definition: &AgentDefinition) -> &'static str {
    match definition.install.expert {
        ExpertFormat::Markdown(_) => "markdown",
        ExpertFormat::Toml(_) => "toml",
    }
}

fn extra_fields(definition: &AgentDefinition) -> &'static [(&'static str, &'static str)] {
    match definition.install.expert {
        ExpertFormat::Markdown(rules) => rules.extra_fields,
        ExpertFormat::Toml(_) => &[],
    }
}

fn readonly_sandbox_mode(definition: &AgentDefinition, canonical: &str) -> Option<&'static str> {
    match definition.install.expert {
        ExpertFormat::Toml(rules) => parse_expert_frontmatter(canonical)
            .ok()
            .filter(|(fields, _)| is_readonly_expert(&fields.tools))
            .map(|_| rules.readonly_sandbox_mode),
        ExpertFormat::Markdown(_) => None,
    }
}

fn mcp_tool_note(definition: &AgentDefinition) -> Option<&'static str> {
    definition
        .install
        .expert_tool_map
        .entries
        .iter()
        .any(|(_, names)| names.is_empty())
        .then_some(MCP_TOOL_NOTE)
}

#[must_use]
pub fn hook_view(agent: Agent, hooks_file: &Path, exe: &Path) -> HookView {
    let definition = agent.definition();
    let installed = match installed_entries(definition, hooks_file) {
        Ok(list) => Ok(list),
        Err(e) => Err(e.to_string()),
    };
    let entries = HookEntry::ALL
        .iter()
        .map(|&entry| hook_entry_view(definition, entry, exe, &installed))
        .collect();
    let status = match &installed {
        Ok(_) => ViewStatus::Ready,
        Err(reason) => ViewStatus::Unavailable(reason.clone()),
    };
    HookView {
        hooks_file: hooks_file.to_path_buf(),
        entries,
        status,
    }
}

fn hook_entry_view(
    definition: &AgentDefinition,
    entry: HookEntry,
    exe: &Path,
    installed: &Result<Vec<HookEntry>, String>,
) -> HookEntryView {
    let installed_state = |hit: bool| match installed {
        Ok(list) => Ok(hit && list.contains(&entry)),
        Err(reason) => Err(reason.clone()),
    };
    let Some(&(event, matcher, _)) = definition
        .hook
        .install
        .entries
        .iter()
        .find(|(_, _, listed)| *listed == entry)
    else {
        return HookEntryView {
            entry,
            supported: false,
            event_name: entry.event_name(),
            matcher: entry.matcher(),
            command: String::new(),
            preview: String::new(),
            installed: installed_state(false),
            purpose: entry.description(),
            fields: Vec::new(),
        };
    };
    let item = Entry {
        event: event_name(event),
        matcher,
        cli: entry.key(),
    };
    let purpose = purpose_of(definition, entry);
    HookEntryView {
        entry,
        supported: true,
        event_name: item.event,
        matcher: item.matcher,
        command: command(exe, &item, definition),
        preview: entry_preview(definition, entry, exe),
        installed: installed_state(true),
        purpose: if purpose.is_empty() {
            entry.description()
        } else {
            purpose
        },
        fields: field_docs(definition, entry),
    }
}

fn purpose_of(definition: &AgentDefinition, entry: HookEntry) -> &'static str {
    definition
        .hook
        .purposes
        .iter()
        .find(|(listed, _)| *listed == entry)
        .map_or("", |(_, text)| *text)
}

fn field_docs(definition: &AgentDefinition, entry: HookEntry) -> Vec<HookFieldDoc> {
    let is_required = |name: &str| {
        definition
            .hook
            .input
            .required
            .iter()
            .find(|(for_entry, _)| *for_entry == entry)
            .is_some_and(|(_, names)| names.contains(&name))
    };
    let mut docs: Vec<HookFieldDoc> = definition
        .hook
        .fields
        .iter()
        .map(|spec| HookFieldDoc {
            name: spec.name,
            display_name: spec.display_name,
            kind: spec.kind,
            required: is_required(spec.name),
        })
        .collect();
    docs.sort_by_key(|doc| !doc.required);
    docs
}

#[must_use]
pub fn mcp_view(
    agent: Agent,
    scope: Scope,
    home_root: &Path,
    project_root: &Path,
    exe: Option<&Path>,
    forge_home: &Path,
    eager_tool_names: &[&str],
) -> McpView {
    let root = match scope {
        Scope::User => home_root,
        Scope::Project => project_root,
    };
    let registration = mcp_registration(agent, scope, root, exe, forge_home, eager_tool_names);
    let (registered, status) = match mcp_registered(agent, scope, root, exe, forge_home) {
        Ok(state) => (Ok(state), ViewStatus::Ready),
        Err(e) => (Err(e.to_string()), ViewStatus::Unavailable(e.to_string())),
    };
    McpView {
        service_name: MCP_SERVICE_NAME,
        display_name: MCP_DISPLAY_NAME,
        description: MCP_DESCRIPTION,
        scope,
        command: exe.map(|exe| format!("\"{}\" mcp", exe.display())),
        registration,
        registered,
        status,
    }
}

pub fn external_hooks(
    agent: Agent,
    scope: Scope,
    scope_root: &Path,
) -> Result<Vec<ExternalHook>, String> {
    let definition = agent.definition();
    let hooks_file = definition
        .install
        .layout(scope)
        .hooks_file
        .resolve(scope_root);
    crate::hooks_config::external_entries(definition, &hooks_file).map_err(|e| e.to_string())
}

pub fn external_mcps(
    agent: Agent,
    scope: Scope,
    scope_root: &Path,
) -> Result<Vec<ExternalMcp>, String> {
    crate::install::external_mcps(agent, scope, scope_root).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn external_hooks_exclude_forge_entries_and_parse_groups_and_direct_handlers() {
        let dir = tempdir().expect("tempdir");
        let exe = dir.path().join("forge.exe");
        let agent = Agent::ClaudeCode;
        let def = agent.definition();
        let hooks_file = def
            .install
            .layout(Scope::User)
            .hooks_file
            .resolve(dir.path());
        assert_eq!(
            external_hooks(agent, Scope::User, dir.path()),
            Ok(Vec::new())
        );

        crate::hooks_config::install(def, &hooks_file, &exe).expect("install forge hooks");
        let mut root: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&hooks_file).expect("read hooks"))
                .expect("valid json");
        root["hooks"]["PreToolUse"]
            .as_array_mut()
            .expect("PreToolUse array")
            .push(serde_json::json!({
                "matcher": "Bash",
                "hooks": [{ "type": "command", "command": "echo lint-check" }]
            }));
        root["hooks"]["Notification"] = serde_json::json!([
            { "type": "command", "command": "notify-send done" }
        ]);
        fs::write(
            &hooks_file,
            serde_json::to_string_pretty(&root).expect("serialize"),
        )
        .expect("write hooks");

        let mut found = external_hooks(agent, Scope::User, dir.path()).expect("external hooks");
        found.sort_by(|a, b| a.event_name.cmp(&b.event_name));
        assert_eq!(
            found,
            vec![
                ExternalHook {
                    event_name: "Notification".to_owned(),
                    matcher: None,
                    command: "notify-send done".to_owned(),
                },
                ExternalHook {
                    event_name: "PreToolUse".to_owned(),
                    matcher: Some("Bash".to_owned()),
                    command: "echo lint-check".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn external_hooks_top_level_key_reads_both_own_container_and_hooks_key() {
        let dir = tempdir().expect("tempdir");
        let exe = dir.path().join("forge.exe");
        let agent = Agent::Antigravity;
        let def = agent.definition();
        let hooks_file = def
            .install
            .layout(Scope::Project)
            .hooks_file
            .resolve(dir.path());
        crate::hooks_config::install(def, &hooks_file, &exe).expect("install agy hooks");
        let mut root: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&hooks_file).expect("read hooks"))
                .expect("valid json");
        root["hooks"] = serde_json::json!({
            "Stop": [{ "type": "command", "command": "echo external-stop" }]
        });
        fs::write(
            &hooks_file,
            serde_json::to_string_pretty(&root).expect("serialize"),
        )
        .expect("write hooks");

        let found = external_hooks(agent, Scope::Project, dir.path()).expect("external hooks");
        assert_eq!(
            found,
            vec![ExternalHook {
                event_name: "Stop".to_owned(),
                matcher: None,
                command: "echo external-stop".to_owned(),
            }]
        );
    }

    #[test]
    fn external_mcps_returns_empty_for_registry_and_parses_json_and_toml_files() {
        let dir = tempdir().expect("tempdir");
        assert_eq!(
            external_mcps(Agent::ClaudeCode, Scope::User, dir.path()),
            Ok(Vec::new())
        );

        let proj_mcp = Agent::ClaudeCode
            .definition()
            .install
            .layout(Scope::Project)
            .mcp_file
            .expect("project mcp file")
            .resolve(dir.path());
        fs::write(
            &proj_mcp,
            serde_json::json!({
                "mcpServers": {
                    "forge": { "command": "/bin/forge", "args": ["mcp"] },
                    "context7": { "command": "npx", "args": ["-y", "@upstash/context7-mcp"] },
                    "remote": { "url": "https://mcp.example.com/sse" }
                }
            })
            .to_string(),
        )
        .expect("write project mcp json");
        assert_eq!(
            external_mcps(Agent::ClaudeCode, Scope::Project, dir.path()),
            Ok(vec![
                ExternalMcp {
                    name: "context7".to_owned(),
                    transport: None,
                    command: Some("npx".to_owned()),
                    args: vec!["-y".to_owned(), "@upstash/context7-mcp".to_owned()],
                    url: None,
                    env: BTreeMap::new(),
                },
                ExternalMcp {
                    name: "remote".to_owned(),
                    transport: None,
                    command: None,
                    args: Vec::new(),
                    url: Some("https://mcp.example.com/sse".to_owned()),
                    env: BTreeMap::new(),
                },
            ])
        );

        let codex_mcp = Agent::Codex
            .definition()
            .install
            .layout(Scope::User)
            .mcp_file
            .expect("codex mcp file")
            .resolve(dir.path());
        fs::create_dir_all(codex_mcp.parent().expect("codex dir")).expect("mkdir .codex");
        fs::write(
            &codex_mcp,
            r#"[mcp_servers.forge]
command = "/bin/forge"
args = ["mcp"]

[mcp_servers.github]
command = "gh-mcp"

[mcp_servers.docs]
url = "https://docs.example.com/mcp"
"#,
        )
        .expect("write codex toml");
        assert_eq!(
            external_mcps(Agent::Codex, Scope::User, dir.path()),
            Ok(vec![
                ExternalMcp {
                    name: "github".to_owned(),
                    transport: None,
                    command: Some("gh-mcp".to_owned()),
                    args: Vec::new(),
                    url: None,
                    env: BTreeMap::new(),
                },
                ExternalMcp {
                    name: "docs".to_owned(),
                    transport: None,
                    command: None,
                    args: Vec::new(),
                    url: Some("https://docs.example.com/mcp".to_owned()),
                    env: BTreeMap::new(),
                },
            ])
        );
    }

    #[test]
    fn hook_view_returns_all_four_entries_with_supported_flag() {
        let dir = tempdir().expect("tempdir");
        let exe = dir.path().join("forge");
        for agent in crate::AGENTS {
            let def = agent.definition();
            let file = def
                .install
                .layout(Scope::User)
                .hooks_file
                .resolve(dir.path());
            let view = hook_view(agent, &file, &exe);
            assert_eq!(view.entries.len(), 4);
            for item in &view.entries {
                let expected_supported = def
                    .hook
                    .install
                    .entries
                    .iter()
                    .any(|&(_, _, listed)| listed == item.entry);
                assert_eq!(item.supported, expected_supported);
                if !item.supported {
                    assert_eq!(item.event_name, item.entry.event_name());
                    assert_eq!(item.matcher, item.entry.matcher());
                    assert_eq!(item.command, "");
                    assert_eq!(item.preview, "");
                    assert_eq!(item.installed, Ok(false));
                    assert_eq!(item.purpose, item.entry.description());
                    assert_eq!(item.fields, Vec::new());
                }
            }
        }
    }
}
