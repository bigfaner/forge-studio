//! 能力视图：一次调用装配页面展示所需全部事实；读盘与渲染失败进 `ViewStatus::Unavailable`，
//! 视图函数零 `Result`。内部只按 `ExpertFormat`/`HooksShape`/`McpFormat` 分臂。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::definition::{Agent, AgentDefinition, FieldKind, HookEntry, HookEvent};
use crate::format::ExpertFormat;
use crate::hooks_config::{
    Entry, command, entry_cli, entry_preview, event_name, installed_entries,
};
pub use crate::install::{McpManualCommands, McpRegistered, McpRegistration, McpTarget};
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
    pub registration: McpRegistration,
    pub registered: Result<McpRegistered, String>,
    pub status: ViewStatus,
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
pub fn hook_view(definition: &AgentDefinition, hooks_file: &Path, exe: &Path) -> HookView {
    let installed = match installed_entries(definition, hooks_file) {
        Ok(list) => Ok(list),
        Err(e) => Err(e.to_string()),
    };
    let entries = definition
        .hook
        .install
        .entries
        .iter()
        .map(|&(event, matcher, entry)| {
            hook_entry_view(definition, event, matcher, entry, exe, &installed)
        })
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
    event: HookEvent,
    matcher: Option<&'static str>,
    entry: HookEntry,
    exe: &Path,
    installed: &Result<Vec<HookEntry>, String>,
) -> HookEntryView {
    let item = Entry {
        event: event_name(event),
        matcher,
        cli: entry_cli(entry),
    };
    HookEntryView {
        entry,
        event_name: item.event,
        matcher: item.matcher,
        command: command(exe, &item, definition),
        preview: entry_preview(definition, entry, exe),
        installed: match installed {
            Ok(list) => Ok(list.contains(&entry)),
            Err(reason) => Err(reason.clone()),
        },
        purpose: purpose_of(definition, entry),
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
    exe: &Path,
    eager_tool_names: &[&str],
) -> McpView {
    let root = match scope {
        Scope::User => home_root,
        Scope::Project => project_root,
    };
    let registration = mcp_registration(agent, scope, root, exe, eager_tool_names);
    let (registered, status) = match mcp_registered(agent, scope, root) {
        Ok(state) => (Ok(state), ViewStatus::Ready),
        Err(e) => (Err(e.to_string()), ViewStatus::Unavailable(e.to_string())),
    };
    McpView {
        registration,
        registered,
        status,
    }
}
