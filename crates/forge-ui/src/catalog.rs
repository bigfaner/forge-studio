use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use forge_agents::{
    AGENTS, Agent, AgentDefinition, BuiltinItem, BuiltinKind, BuiltinProbe, BuiltinProbeError,
    CapabilityKind, EXPERTS, EntryStatus, HintScope, McpRegistered, McpTarget, SKILLS, Scope,
    ViewStatus, agents_dir, builtin_status, capabilities, expert_file, external_hooks,
    external_mcps, probe_builtin, validate_name,
};
pub use forge_agents::{EMIT_BACKUP_PREFIX, EMIT_MCP_SKIP_PREFIX};

use forge_infra::forge_home::ForgeCliLocation;

use crate::common::labels::FORGE_CLI_PLACEHOLDER;
use crate::common::widgets;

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
pub fn rescan(forge_home: &Path, scope: Scope, scope_root: &Path) -> Scan {
    Scan {
        skills: scan_kind(CapabilityKind::Skill, SKILLS, forge_home, scope, scope_root).0,
        experts: scan_kind(
            CapabilityKind::Expert,
            EXPERTS,
            forge_home,
            scope,
            scope_root,
        )
        .0,
    }
}

#[derive(Clone, Debug, Default)]
pub struct TwoLevelEntries {
    pub user: Vec<Entry>,
    pub project: Option<Vec<Entry>>,
    pub custom_error: Option<String>,
}

#[derive(Clone, Debug)]
pub enum TwoLevelSnapshot {
    Loading,
    Failed(String),
    Ready(TwoLevelEntries),
}

pub fn scan_two_level(
    kind: CapabilityKind,
    project_root: Option<&Path>,
) -> Result<TwoLevelEntries, String> {
    let home = forge_home();
    let user_root = user_root();
    Ok(scan_two_level_with_home(
        kind,
        &home,
        &user_root,
        project_root,
    ))
}

#[must_use]
pub fn scan_two_level_with_home(
    kind: CapabilityKind,
    forge_home: &Path,
    user_root: &Path,
    project_root: Option<&Path>,
) -> TwoLevelEntries {
    let list = kind_list(kind);
    let (user, user_err) = scan_kind(kind, list, forge_home, Scope::User, user_root);
    let (project, project_err) = match project_root {
        Some(root) => {
            let (entries, err) = scan_kind(kind, list, forge_home, Scope::Project, root);
            (Some(entries), err)
        }
        None => (None, None),
    };
    TwoLevelEntries {
        user,
        project,
        custom_error: user_err.or(project_err),
    }
}

fn kind_list(kind: CapabilityKind) -> &'static [(&'static str, &'static str)] {
    match kind {
        CapabilityKind::Skill => SKILLS,
        CapabilityKind::Expert => EXPERTS,
    }
}

fn scan_kind(
    kind: CapabilityKind,
    list: &[(&'static str, &'static str)],
    forge_home: &Path,
    scope: Scope,
    scope_root: &Path,
) -> (Vec<Entry>, Option<String>) {
    merge(list, kind, forge_home, scope, scope_root)
}

/// 一个口径下某条目在某 Agent 的界面侧合并状态（不改内核 EntryStatus）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergedStatus {
    /// 按对应层级的落点状态如实显示
    Level(EntryStatus),
    /// 项目级未装而用户级已装：徽标显示「用户级」
    UserBadge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeInput {
    Effective,
    UserLevel,
    ProjectLevel,
}

/// 「已装」判定：`Unknown`（读失败）按已装对待——盘上有文件，宁可多显示
/// 状态字也不误报未安装。
#[must_use]
pub fn level_installed(status: &EntryStatus) -> bool {
    !matches!(status, EntryStatus::Missing)
}

/// 两级状态合并纯函数；`project: None` 表示没有项目根（等同用户级）。
#[must_use]
pub fn merge_status(
    input: MergeInput,
    user: EntryStatus,
    project: Option<EntryStatus>,
) -> MergedStatus {
    let project_installed = project.filter(level_installed);
    if input == MergeInput::UserLevel {
        return MergedStatus::Level(user);
    }
    match (project_installed, level_installed(&user)) {
        (Some(installed), _) => MergedStatus::Level(installed),
        (None, _) if input == MergeInput::Effective => MergedStatus::Level(user),
        (None, true) => MergedStatus::UserBadge,
        (None, false) => MergedStatus::Level(EntryStatus::Missing),
    }
}

/// Hook installed 读数 → EntryStatus 薄适配（hooks 页两级合并共用）：
/// 读失败按 Unknown——盘上状态不明，宁可多显示状态字也不误报未装。
#[must_use]
pub fn hook_entry_status(installed: &Result<bool, String>) -> EntryStatus {
    match installed {
        Ok(true) => EntryStatus::Installed,
        Ok(false) => EntryStatus::Missing,
        Err(_) => EntryStatus::Unknown,
    }
}

/// MCP 登记读数 → EntryStatus 薄适配（MCP 页两级合并共用）：注册表登记按
/// 已装，已登记但内容过期为待更新，读失败与解析失败按 Unknown。
#[must_use]
pub fn mcp_entry_status(
    registered: &Result<McpRegistered, String>,
    status: &ViewStatus,
) -> EntryStatus {
    if matches!(status, ViewStatus::Unavailable(_)) {
        return EntryStatus::Unknown;
    }
    match registered {
        Ok(McpRegistered::Registered(_) | McpRegistered::RegistryForm) => EntryStatus::Installed,
        Ok(McpRegistered::Stale(_)) => EntryStatus::Stale,
        Ok(McpRegistered::Absent) => EntryStatus::Missing,
        Ok(McpRegistered::Invalid(_)) | Err(_) => EntryStatus::Unknown,
    }
}

/// 安装对话框落点选择状态（各页对话框内持有一份）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallTargetPick {
    pub scope: Scope,
    pub project_key: Option<String>,
}

/// 落点路径计算纯函数：按（能力种类、Agent、层级、根）得该 Agent 的落点路径
/// ——技能 skill_dir、专家 agents_dir，经 `install.layout(scope).resolve(root)`。
#[must_use]
pub fn install_target_path(
    kind: CapabilityKind,
    agent_ix: usize,
    scope: Scope,
    root: &Path,
) -> PathBuf {
    let agent = AGENTS.get(agent_ix).copied().unwrap_or(AGENTS[0]);
    let layout = agent.definition().install.layout(scope);
    match kind {
        CapabilityKind::Skill => layout.skill_dir.resolve(root),
        CapabilityKind::Expert => layout.agents_dir.resolve(root),
    }
}

/// 全体 Agent 的落点路径行（`widgets::target_path_rows` 的数据入参）。
#[must_use]
pub fn install_target_rows(
    kind: CapabilityKind,
    scope: Scope,
    root: &Path,
) -> Vec<(String, PathBuf)> {
    agent_display_names()
        .into_iter()
        .enumerate()
        .map(|(agent_ix, name)| {
            let path = install_target_path(kind, agent_ix, scope, root);
            (name.to_string(), path)
        })
        .collect()
}

/// 该 Agent 的 emit 流是否出现指定前缀行（备份 / MCP 跳过共用）。
#[must_use]
pub fn emit_has_prefix(lines: &[(bool, String)], prefix: &str) -> bool {
    lines.iter().any(|(_, text)| text.starts_with(prefix))
}

/// 宿主 hints 命中：emit 流出现该 Agent 在此层级生效的 hint 原文行
/// （`HintScope::ProjectOnly` 的行仅项目级安装生效，与内核过滤同规则）。
#[must_use]
pub fn emit_host_hint(
    lines: &[(bool, String)],
    hints: &[(HintScope, &'static str)],
    scope: Scope,
) -> bool {
    hints
        .iter()
        .filter(|(hint_scope, _)| *hint_scope == HintScope::Always || scope == Scope::Project)
        .any(|(_, hint)| lines.iter().any(|(_, line)| line == *hint))
}

/// toast 文案输入。
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "文案表每个开关一一对应一个追加说明位，字段即契约"
)]
pub struct ToastCopy<'a> {
    pub capability: &'a str,
    pub agent: &'a str,
    pub scope: Scope,
    /// 项目级落点时的项目显示名
    pub project_name: Option<&'a str>,
    /// false = 安装，true = 卸载
    pub uninstall: bool,
    /// `Some` = 失败原因
    pub failure: Option<&'a str>,
    pub backed_up: bool,
    pub host_hint: bool,
    pub mcp_skipped: bool,
    /// 落点为项目级且非当前项目：末尾追加「，点击切换到该项目」
    pub switch_hint: bool,
}

/// toast 文案拼装纯函数（技能 / 专家 / 集成页共用）。
#[must_use]
pub fn toast_copy(copy: &ToastCopy) -> String {
    toast_copy_with_output(copy, &[])
}

#[must_use]
pub fn toast_copy_with_output(copy: &ToastCopy, lines: &[(bool, String)]) -> String {
    let project = copy.project_name.unwrap_or_default();
    let mut text = match (copy.uninstall, copy.failure, copy.scope) {
        (true, Some(reason), Scope::Project) => {
            format!("{} 从项目 {project} 卸载失败：{}", copy.capability, reason)
        }
        (true, Some(reason), Scope::User) => {
            format!("{} 从用户目录卸载失败：{}", copy.capability, reason)
        }
        (true, None, Scope::Project) => format!("{} 已从项目 {project} 移除", copy.capability),
        (true, None, Scope::User) => format!("{} 已从用户目录移除", copy.capability),
        (false, Some(reason), Scope::Project) => {
            format!("{} 安装到项目 {project} 失败：{}", copy.capability, reason)
        }
        (false, Some(reason), Scope::User) => {
            format!("{} 安装到用户目录失败：{}", copy.capability, reason)
        }
        (false, None, Scope::Project) => {
            format!(
                "{} 已装到项目 {project}，供 {} 使用",
                copy.capability, copy.agent
            )
        }
        (false, None, Scope::User) => {
            format!(
                "{} 已装到用户目录，供 {} 在所有项目使用",
                copy.capability, copy.agent
            )
        }
    };
    let backups: Vec<_> = lines
        .iter()
        .filter(|(ok, _)| *ok)
        .filter_map(|(_, line)| line.strip_prefix(EMIT_BACKUP_PREFIX))
        .filter(|path| !path.trim().is_empty())
        .collect();
    if !backups.is_empty() {
        text.push_str("，旧版本已备份到 ");
        text.push_str(&backups.join("、"));
    } else if copy.backed_up && lines.is_empty() {
        text.push_str(match copy.scope {
            Scope::User => "，旧版本已备份到用户目录下的 backup",
            Scope::Project => "，旧版本已备份到 .forge/backup",
        });
    }
    if copy.host_hint {
        text.push_str("，需在该项目中放行 MCP");
    }
    if copy.mcp_skipped {
        text.push_str("，MCP 需手工登记");
    }
    if copy.switch_hint {
        text.push_str("，点击切换到该项目");
    }
    text
}

fn merge(
    list: &[(&'static str, &'static str)],
    kind: CapabilityKind,
    forge_home: &Path,
    scope: Scope,
    scope_root: &Path,
) -> (Vec<Entry>, Option<String>) {
    let mut entries = builtin_entries(list, kind, scope, scope_root);
    match custom_entries(forge_home, kind, scope, scope_root) {
        Ok((custom, reports)) => {
            entries.extend(custom);
            let error = (!reports.is_empty()).then(|| reports.join("；"));
            (entries, error)
        }
        Err(err) => (entries, Some(err)),
    }
}

fn builtin_entries(
    list: &[(&'static str, &'static str)],
    kind: CapabilityKind,
    scope: Scope,
    scope_root: &Path,
) -> Vec<Entry> {
    list.iter()
        .map(|(name, source)| Entry {
            statuses: AGENTS
                .iter()
                .map(|agent| builtin_status(*agent, kind, scope, scope_root, name))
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
) -> Result<(Vec<Entry>, Vec<String>), String> {
    let listing = capabilities::list(forge_home).map_err(|err| err.to_string())?;
    let mut entries: Vec<Entry> = listing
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
                    .status
                })
                .collect(),
            name: entry.name,
            description: entry.description,
            origin: Origin::Custom,
            enabled: entry.enabled,
            canonical: entry.canonical,
        })
        .collect();
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    Ok((entries, listing.reports))
}

#[must_use]
pub fn skill_view(
    agent_ix: usize,
    scope: Scope,
    scope_root: &Path,
    name: &str,
    canonical: &str,
) -> forge_agents::SkillView {
    let agent = AGENTS.get(agent_ix).copied().unwrap_or(AGENTS[0]);
    forge_agents::skill_view(agent.definition(), scope, scope_root, name, canonical)
}

#[must_use]
pub fn expert_view(
    agent_ix: usize,
    scope: Scope,
    scope_root: &Path,
    name: &str,
    canonical: &str,
) -> forge_agents::ExpertView {
    let agent = AGENTS.get(agent_ix).copied().unwrap_or(AGENTS[0]);
    forge_agents::expert_view(agent.definition(), scope, scope_root, name, canonical)
}

#[must_use]
pub fn mcp_view(
    agent_ix: usize,
    scope: Scope,
    user_root: &Path,
    project_root: &Path,
    exe: Option<&Path>,
    forge_home: &Path,
) -> forge_agents::McpView {
    let agent = AGENTS.get(agent_ix).copied().unwrap_or(AGENTS[0]);
    forge_agents::mcp_view(
        agent,
        scope,
        user_root,
        project_root,
        exe,
        forge_home,
        &forge_mcp::TOOL_NAMES,
    )
}

#[must_use]
pub fn forge_cli_location(forge_home: &Path) -> Option<ForgeCliLocation> {
    let (settings, _) = forge_infra::forge_home::settings::load(forge_home);
    let studio_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    forge_infra::forge_home::locate_forge_cli(
        settings.forge_cli_path.as_deref(),
        forge_home,
        &forge_infra::ports::SystemProbe,
        studio_dir.as_deref(),
    )
}

#[must_use]
pub fn forge_cli_path_or_placeholder(forge_home: &Path) -> PathBuf {
    forge_cli_location(forge_home).map_or_else(
        || PathBuf::from(FORGE_CLI_PLACEHOLDER),
        |location| location.path,
    )
}

#[must_use]
pub fn user_root() -> PathBuf {
    user_root_from(|name| std::env::var(name).ok())
}

#[must_use]
pub fn user_root_from(env_var: impl Fn(&str) -> Option<String>) -> PathBuf {
    env_var("USERPROFILE")
        .or_else(|| env_var("HOME"))
        .map_or_else(
            || std::env::current_dir().unwrap_or_default(),
            PathBuf::from,
        )
}

#[must_use]
pub fn hook_view(
    agent_ix: usize,
    scope: Scope,
    scope_root: &Path,
    exe: Option<&Path>,
) -> forge_agents::HookView {
    let agent = AGENTS.get(agent_ix).copied().unwrap_or(AGENTS[0]);
    let definition = agent.definition();
    let hooks_file = definition
        .install
        .layout(scope)
        .hooks_file
        .resolve(scope_root);
    let placeholder = PathBuf::from(FORGE_CLI_PLACEHOLDER);
    forge_agents::hook_view(agent, &hooks_file, exe.unwrap_or(&placeholder))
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

#[expect(
    clippy::expect_used,
    reason = "forge 根解析失败即无法定位能力目录，直接中止进程"
)]
#[must_use]
pub fn forge_home() -> PathBuf {
    capabilities::forge_home().expect("forge 根解析失败")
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

const AGENT_PICKER_ORDER: [Agent; 5] = [
    Agent::Antigravity,
    Agent::Codex,
    Agent::ClaudeCode,
    Agent::Pi,
    Agent::OpenCode,
];

#[must_use]
pub fn agent_picker_options() -> Vec<widgets::AgentPickerOption> {
    AGENT_PICKER_ORDER
        .iter()
        .map(|agent| {
            let def = agent.definition();
            let skill_rel = Path::new(def.install.user.skill_dir.0);
            let root_rel = skill_rel
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(skill_rel);
            widgets::AgentPickerOption {
                display_name: def.identity.display_name.to_string(),
                root_hint: format!("~/{}", root_rel.to_string_lossy().replace('\\', "/")),
            }
        })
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalEntry {
    pub kind: CapabilityKind,
    pub name: String,
    pub agent: Agent,
    pub scope: Scope,
    pub path: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TwoLevelExternal {
    pub user: Vec<ExternalEntry>,
    pub project: Option<Vec<ExternalEntry>>,
    pub custom_error: Option<String>,
}

#[must_use]
pub fn external_skills_in_scope(
    definition: &AgentDefinition,
    scope: Scope,
    scope_root: &Path,
    known: &BTreeSet<String>,
) -> Vec<String> {
    let skill_dir = definition
        .install
        .layout(scope)
        .skill_dir
        .resolve(scope_root);
    directory_names(&skill_dir)
        .into_iter()
        .filter(|name| {
            !is_temp_or_backup(name)
                && !known.contains(name)
                && is_file(&skill_dir.join(name).join("SKILL.md"))
        })
        .collect()
}

#[must_use]
pub fn external_experts_in_scope(
    definition: &AgentDefinition,
    scope: Scope,
    scope_root: &Path,
    known: &BTreeSet<String>,
) -> Vec<String> {
    let dir = agents_dir(definition, scope, scope_root);
    expert_names_in(&dir, definition)
        .into_iter()
        .filter(|name| !is_temp_or_backup(name) && !known.contains(name))
        .collect()
}

#[must_use]
pub fn scan_external_two_level(
    forge_home: &Path,
    user_root: &Path,
    project_root: Option<&Path>,
) -> TwoLevelExternal {
    let (known_skills, known_experts, custom_error) = known_capability_names(forge_home);
    let user = scan_external_scope(Scope::User, user_root, &known_skills, &known_experts);
    let project = project_root
        .map(|root| scan_external_scope(Scope::Project, root, &known_skills, &known_experts));
    TwoLevelExternal {
        user,
        project,
        custom_error,
    }
}

fn known_capability_names(
    forge_home: &Path,
) -> (BTreeSet<String>, BTreeSet<String>, Option<String>) {
    let mut skills: BTreeSet<String> = SKILLS.iter().map(|(name, _)| (*name).to_owned()).collect();
    let mut experts: BTreeSet<String> =
        EXPERTS.iter().map(|(name, _)| (*name).to_owned()).collect();
    let custom_error = match capabilities::list(forge_home) {
        Ok(listing) => {
            for entry in listing.entries {
                match entry.kind {
                    CapabilityKind::Skill => {
                        skills.insert(entry.name);
                    }
                    CapabilityKind::Expert => {
                        experts.insert(entry.name);
                    }
                }
            }
            (!listing.reports.is_empty()).then(|| listing.reports.join("；"))
        }
        Err(err) => Some(err.to_string()),
    };
    (skills, experts, custom_error)
}

fn scan_external_scope(
    scope: Scope,
    scope_root: &Path,
    known_skills: &BTreeSet<String>,
    known_experts: &BTreeSet<String>,
) -> Vec<ExternalEntry> {
    let mut entries = Vec::new();
    for agent in AGENTS {
        let definition = agent.definition();
        let skill_dir = definition
            .install
            .layout(scope)
            .skill_dir
            .resolve(scope_root);
        for name in external_skills_in_scope(definition, scope, scope_root, known_skills) {
            let path = skill_dir.join(&name);
            entries.push(ExternalEntry {
                kind: CapabilityKind::Skill,
                name,
                agent,
                scope,
                path,
            });
        }
        let agents_root = agents_dir(definition, scope, scope_root);
        for name in external_experts_in_scope(definition, scope, scope_root, known_experts) {
            let path = expert_file(definition, &agents_root, &name);
            entries.push(ExternalEntry {
                kind: CapabilityKind::Expert,
                name,
                agent,
                scope,
                path,
            });
        }
    }
    entries
}

fn is_temp_or_backup(name: &str) -> bool {
    name.starts_with(".tmp-") || name.starts_with(".bak-")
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
    forge_infra::frontmatter::split(source).map(|(fm, _)| fm)
}

fn skill_names() -> Vec<&'static str> {
    SKILLS.iter().map(|(name, _)| *name).collect()
}

fn expert_names() -> Vec<&'static str> {
    EXPERTS.iter().map(|(name, _)| *name).collect()
}

/// 删除级联的一个已登记落点（一行可卸载目标）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteTarget {
    pub agent_ix: usize,
    pub scope: Scope,
    pub project: Option<ProjectRef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectRef {
    pub key: String,
    pub name: String,
    pub root: PathBuf,
}

/// 扫描结果：按「用户级 / 项目名」分组 + 各组计数 + 单项失败。
/// 首组恒为用户级，其后每个登记项目一组（含无落点的空组，计数为 0）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeleteScan {
    pub groups: Vec<DeleteScanGroup>,
    pub failures: Vec<DeleteScanFailure>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteScanGroup {
    pub project_key: Option<String>,
    pub label: String,
    pub targets: Vec<DeleteTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteScanFailure {
    pub project_key: Option<String>,
    /// `None` = 用户根扫描失败
    pub project: Option<String>,
    pub reason: String,
}

/// 级联卸载的单项失败；失败非空时正本保留未删。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UninstallFailure {
    pub target: DeleteTarget,
    pub reason: String,
}

#[derive(Debug)]
pub struct DeleteCascadeOutcome {
    pub failures: Vec<UninstallFailure>,
    pub canonical_delete_error: Option<String>,
}

impl DeleteCascadeOutcome {
    #[must_use]
    pub fn canonical_deleted(&self) -> bool {
        self.failures.is_empty() && self.canonical_delete_error.is_none()
    }
}

/// 删除级联扫描：用户根一次，其后每个项目一次（项目级 layout 逐 Agent
/// 探测已装）。落点读失败记 `DeleteScanFailure`，不阻塞其余项目。
#[must_use]
pub fn scan_delete_targets(
    kind: CapabilityKind,
    name: &str,
    forge_home: &Path,
    user_root: &Path,
    projects: &[crate::project_list::ProjectRow],
) -> DeleteScan {
    let enabled = capabilities::list(forge_home)
        .ok()
        .and_then(|listing| {
            listing
                .entries
                .into_iter()
                .find(|entry| entry.kind == kind && entry.name == name)
        })
        .is_none_or(|entry| entry.enabled);

    let mut scan = DeleteScan::default();
    match scan_scope(
        kind,
        name,
        forge_home,
        enabled,
        Scope::User,
        user_root,
        None,
    ) {
        Ok(targets) => scan.groups.push(DeleteScanGroup {
            project_key: None,
            label: "用户级".to_string(),
            targets,
        }),
        Err(reason) => {
            scan.failures.push(DeleteScanFailure {
                project_key: None,
                project: None,
                reason,
            });
            scan.groups.push(DeleteScanGroup {
                project_key: None,
                label: "用户级".to_string(),
                targets: Vec::new(),
            });
        }
    }
    for project in projects {
        let project_ref = ProjectRef {
            key: project.key.clone(),
            name: project.title.clone(),
            root: PathBuf::from(&project.path),
        };
        let scope_root = project_ref.root.clone();
        match scan_scope(
            kind,
            name,
            forge_home,
            enabled,
            Scope::Project,
            &scope_root,
            Some(&project_ref),
        ) {
            Ok(targets) => scan.groups.push(DeleteScanGroup {
                project_key: Some(project.key.clone()),
                label: project.title.clone(),
                targets,
            }),
            Err(reason) => {
                scan.failures.push(DeleteScanFailure {
                    project_key: Some(project.key.clone()),
                    project: Some(project.title.clone()),
                    reason,
                });
                scan.groups.push(DeleteScanGroup {
                    project_key: Some(project.key.clone()),
                    label: project.title.clone(),
                    targets: Vec::new(),
                });
            }
        }
    }
    scan
}

/// 单层级逐 Agent 探测；任一 Agent 落点读失败整组报失败。
/// 读失败与摘要缺记的区分以 `note` 为锚：有 note 才是真读失败。
fn scan_scope(
    kind: CapabilityKind,
    name: &str,
    forge_home: &Path,
    enabled: bool,
    scope: Scope,
    scope_root: &Path,
    project: Option<&ProjectRef>,
) -> Result<Vec<DeleteTarget>, String> {
    let mut targets = Vec::new();
    for (agent_ix, agent) in AGENTS.iter().enumerate() {
        let report =
            capabilities::status(forge_home, kind, name, *agent, scope, scope_root, enabled);
        if report.status == EntryStatus::Unknown
            && let Some(reason) = report.note
        {
            return Err(reason);
        }
        if report.status != EntryStatus::Missing {
            targets.push(DeleteTarget {
                agent_ix,
                scope,
                project: project.cloned(),
            });
        }
    }
    Ok(targets)
}

/// 级联卸载编排（页面写径与集成测试共用，页面不得另写一份循环）：
/// 按 `DeleteTarget` 逐项卸载，任一项失败收进失败列表并继续其余；
/// 失败非空不调 `capabilities::delete`，正本保留；全部成功才删正本。
#[must_use]
pub fn delete_cascade(
    forge_home: &Path,
    kind: CapabilityKind,
    name: &str,
    user_root: &Path,
    scan: &DeleteScan,
) -> DeleteCascadeOutcome {
    let mut failures = Vec::new();
    let mut emit = |_: bool, _: &str| {};
    for group in &scan.groups {
        for target in &group.targets {
            if let Err(reason) =
                uninstall_target(forge_home, kind, name, user_root, target, &mut emit)
            {
                failures.push(UninstallFailure {
                    target: target.clone(),
                    reason,
                });
            }
        }
    }
    let canonical_delete_error = if failures.is_empty() {
        capabilities::delete(forge_home, kind, name)
            .err()
            .map(|error| error.to_string())
    } else {
        None
    };
    DeleteCascadeOutcome {
        failures,
        canonical_delete_error,
    }
}

/// 错误链 Display 的逐层包装前缀剥离，只留最内层原因（失败行 / toast 文案
/// 取自 `CapabilityError::to_string`，其 `Io` 包装会叠加两层「…失败：」前缀）。
fn innermost_reason(mut reason: String) -> String {
    const WRAPPERS: [&str; 2] = ["文件写入失败：", "安装写入失败："];
    while let Some(wrapper) = WRAPPERS
        .iter()
        .find(|wrapper| reason.starts_with(**wrapper))
    {
        reason.drain(..wrapper.len());
    }
    reason
}

fn uninstall_target(
    forge_home: &Path,
    kind: CapabilityKind,
    name: &str,
    user_root: &Path,
    target: &DeleteTarget,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), String> {
    let agent = AGENTS.get(target.agent_ix).copied().unwrap_or(AGENTS[0]);
    let project_root = target
        .project
        .as_ref()
        .map_or(user_root, |project| project.root.as_path());
    let env = forge_agents::install::AssetEnv {
        scope: target.scope,
        home_root: user_root,
        project_root,
        now_utc: chrono::Utc::now(),
    };
    let result = match kind {
        CapabilityKind::Skill => {
            capabilities::uninstall_custom_skill(forge_home, agent, &env, name, emit)
        }
        CapabilityKind::Expert => {
            capabilities::uninstall_custom_expert(forge_home, agent, &env, name, emit)
        }
    };
    result.map_err(|error| innermost_reason(error.to_string()))
}

/// 内核条目状态 → 徽标状态薄映射（技能 / 专家两页共用，页面不各自转换）。
#[must_use]
pub fn entry_status(status: EntryStatus) -> widgets::EntryStatus {
    match status {
        EntryStatus::Installed => widgets::EntryStatus::Installed,
        EntryStatus::Missing => widgets::EntryStatus::Missing,
        EntryStatus::Stale => widgets::EntryStatus::Stale,
        EntryStatus::PendingUninstall => widgets::EntryStatus::PendingUninstall,
        EntryStatus::Foreign => widgets::EntryStatus::Foreign,
        EntryStatus::Unknown => widgets::EntryStatus::Unknown,
    }
}

/// 新建能力正本的 frontmatter 模板。
#[must_use]
pub fn draft_template(name: &str) -> String {
    format!("---\nname: {name}\ndescription: \n---\n\n")
}

/// 重写 frontmatter 的 name 行；无合法 frontmatter 时原文返回。
#[must_use]
pub fn with_frontmatter_name(source: &str, name: &str) -> String {
    let Some(parts) = forge_infra::frontmatter::split_parts(source) else {
        return source.to_string();
    };
    let line_ending = if parts.opening.ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let rewritten: String = parts
        .frontmatter
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("name:") {
                format!("name: {name}")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(line_ending);
    format!("{}{rewritten}{}", parts.opening, parts.closing_and_body)
}

/// 能力标识 slug 规则：小写字母、数字与连字符，非空。
#[must_use]
pub fn valid_draft_name(name: &str) -> bool {
    validate_name(name).is_ok()
}

/// 单条目逐 Agent 的合并状态（UserBadge 保留原样供徽标渲染）。
#[must_use]
pub fn merged_statuses(
    entry: &Entry,
    project: Option<&Entry>,
    input: MergeInput,
) -> Vec<MergedStatus> {
    entry
        .statuses
        .iter()
        .enumerate()
        .map(|(ix, &user_status)| {
            merge_status(
                input,
                user_status,
                project
                    .and_then(|project| project.statuses.get(ix))
                    .copied(),
            )
        })
        .collect()
}

/// 两级扫描按条目名对齐合并为当前口径条目；「用户级」徽标位按已装计数。
#[must_use]
pub fn merged_entries(input: MergeInput, user: &[Entry], project: Option<&[Entry]>) -> Vec<Entry> {
    user.iter()
        .map(|entry| {
            let project_entry = project.and_then(|entries| {
                entries
                    .iter()
                    .find(|candidate| candidate.name == entry.name)
            });
            let mut merged = entry.clone();
            merged.statuses = merged_statuses(entry, project_entry, input)
                .into_iter()
                .map(|status| match status {
                    MergedStatus::Level(status) => status,
                    MergedStatus::UserBadge => EntryStatus::Installed,
                })
                .collect();
            merged
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum IntegrationKind {
    Skill,
    Subagent,
    Expert,
    Hook,
    Mcp,
}

impl IntegrationKind {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Skill => "技能",
            Self::Subagent => crate::common::labels::SUBAGENT_KIND_LABEL,
            Self::Expert => "专家",
            Self::Hook => "Hook",
            Self::Mcp => "MCP",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum IntegrationOrigin {
    Builtin,
    Custom,
    External,
    AppBuiltin,
}

impl IntegrationOrigin {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Builtin => crate::common::labels::ORIGIN_BUILTIN_LABEL,
            Self::Custom => "自定义",
            Self::External => "外部",
            Self::AppBuiltin => crate::common::labels::APP_BUILTIN_LABEL,
        }
    }

    #[must_use]
    pub fn source_label(self, app_display: &str) -> String {
        match self {
            Self::AppBuiltin => crate::common::labels::app_builtin_label(app_display),
            origin => origin.label().to_owned(),
        }
    }
}

impl From<Origin> for IntegrationOrigin {
    fn from(origin: Origin) -> Self {
        match origin {
            Origin::Builtin => Self::Builtin,
            Origin::Custom => Self::Custom,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameConflictTarget {
    pub kind: IntegrationKind,
    pub origin: IntegrationOrigin,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameConflictSource {
    label: String,
    pub target: NameConflictTarget,
}

impl fmt::Display for NameConflictSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellState {
    Status(EntryStatus),
    Disabled,
    Unsupported,
    Registry,
    External,
    Absent,
    NoProject,
    AppBuiltin,
    AppBuiltinDisabled,
    NameConflict { source: NameConflictSource },
}

impl CellState {
    #[must_use]
    pub fn is_pending(&self) -> bool {
        matches!(
            self,
            Self::Status(EntryStatus::Stale | EntryStatus::Foreign | EntryStatus::PendingUninstall)
        )
    }

    #[must_use]
    pub fn is_installed(&self) -> bool {
        matches!(self, Self::Status(EntryStatus::Installed))
    }

    #[must_use]
    pub fn is_batch_actionable(&self) -> bool {
        matches!(
            self,
            Self::Status(
                EntryStatus::Missing
                    | EntryStatus::Installed
                    | EntryStatus::Stale
                    | EntryStatus::PendingUninstall
            )
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlacementScope {
    User,
    Project,
    Builtin,
}

impl PlacementScope {
    #[must_use]
    pub fn write_scope(self) -> Option<Scope> {
        match self {
            Self::User => Some(Scope::User),
            Self::Project => Some(Scope::Project),
            Self::Builtin => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntegrationPlacement {
    pub scope: PlacementScope,
    pub cell: ScopeCell,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopeCell {
    pub state: CellState,
    pub path: Option<PathBuf>,
    pub rel_path: Option<String>,
}

impl ScopeCell {
    #[must_use]
    pub fn no_project() -> Self {
        Self {
            state: CellState::NoProject,
            path: None,
            rel_path: None,
        }
    }

    #[must_use]
    pub fn absent() -> Self {
        Self {
            state: CellState::Absent,
            path: None,
            rel_path: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum IntegrationRowDetail {
    #[default]
    Description,
    Hook {
        event_name: String,
        matcher: Option<String>,
        command: String,
    },
    Mcp {
        service_name: String,
        mcp_type: String,
        command: Option<String>,
        args: Vec<String>,
        url: Option<String>,
        env: BTreeMap<String, String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntegrationRow {
    pub kind: IntegrationKind,
    pub origin: IntegrationOrigin,
    pub name: String,
    pub summary: String,
    pub description: String,
    pub source_label: String,
    pub source_detail: String,
    pub detail: IntegrationRowDetail,
    pub hook_entry: Option<forge_agents::HookEntry>,
    pub placements: Vec<IntegrationPlacement>,
}

pub(crate) fn two_scope_placements(
    user: ScopeCell,
    project: ScopeCell,
) -> Vec<IntegrationPlacement> {
    vec![
        IntegrationPlacement {
            scope: PlacementScope::User,
            cell: user,
        },
        IntegrationPlacement {
            scope: PlacementScope::Project,
            cell: project,
        },
    ]
}

impl IntegrationRow {
    #[must_use]
    pub fn cell(&self, scope: PlacementScope) -> Option<&ScopeCell> {
        self.placements
            .iter()
            .find(|placement| placement.scope == scope)
            .map(|placement| &placement.cell)
    }

    pub fn write_scope_cell_mut(&mut self, scope: Scope) -> Option<&mut ScopeCell> {
        self.placements
            .iter_mut()
            .find(|placement| placement.scope.write_scope() == Some(scope))
            .map(|placement| &mut placement.cell)
    }

    #[must_use]
    pub fn write_scope_cell(&self, scope: Scope) -> Option<&ScopeCell> {
        self.placements
            .iter()
            .find(|placement| placement.scope.write_scope() == Some(scope))
            .map(|placement| &placement.cell)
    }

    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.origin != IntegrationOrigin::External
            && self.placements.iter().any(|placement| {
                placement.scope.write_scope().is_some() && placement.cell.state.is_pending()
            })
    }

    #[must_use]
    pub fn is_installed(&self) -> bool {
        self.origin != IntegrationOrigin::External
            && self.placements.iter().any(|placement| {
                placement.scope.write_scope().is_some() && placement.cell.state.is_installed()
            })
    }

    #[must_use]
    pub fn is_batch_selectable(&self) -> bool {
        matches!(
            self.origin,
            IntegrationOrigin::Builtin | IntegrationOrigin::Custom
        ) && self.placements.iter().any(|placement| {
            placement.scope.write_scope().is_some() && placement.cell.state.is_batch_actionable()
        })
    }

    #[must_use]
    pub fn can_open_canonical(&self) -> bool {
        self.origin != IntegrationOrigin::External
            && matches!(self.kind, IntegrationKind::Skill | IntegrationKind::Expert)
    }

    #[must_use]
    pub fn can_open_card(&self) -> bool {
        self.origin != IntegrationOrigin::External
            && matches!(self.kind, IntegrationKind::Hook | IntegrationKind::Mcp)
    }

    #[must_use]
    pub fn can_adopt(&self) -> bool {
        self.origin == IntegrationOrigin::External
            && matches!(self.kind, IntegrationKind::Skill | IntegrationKind::Expert)
    }

    #[must_use]
    pub fn adopt_scope(&self) -> Option<Scope> {
        if !self.can_adopt() {
            return None;
        }
        if self
            .write_scope_cell(Scope::User)
            .is_some_and(|cell| cell.state == CellState::External)
        {
            Some(Scope::User)
        } else if self
            .write_scope_cell(Scope::Project)
            .is_some_and(|cell| cell.state == CellState::External)
        {
            Some(Scope::Project)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusFilter {
    #[default]
    All,
    Pending,
    Installed,
    AppBuiltin,
}

impl StatusFilter {
    pub const BASE_LABELS: [&'static str; 3] = ["全部", "待处理", "已安装"];

    /// 第四筛片仅存在于有内置来源的应用，`app_display` 缺席即隐藏。
    #[must_use]
    pub fn labels(app_display: Option<&str>) -> Vec<String> {
        let mut labels: Vec<_> = Self::BASE_LABELS
            .iter()
            .map(|label| (*label).to_owned())
            .collect();
        if let Some(display) = app_display {
            labels.push(crate::common::labels::app_builtin_label(display));
        }
        labels
    }

    #[must_use]
    pub fn index(self) -> usize {
        match self {
            Self::All => 0,
            Self::Pending => 1,
            Self::Installed => 2,
            Self::AppBuiltin => 3,
        }
    }

    #[must_use]
    pub fn from_index(ix: usize) -> Self {
        match ix {
            1 => Self::Pending,
            2 => Self::Installed,
            3 => Self::AppBuiltin,
            _ => Self::All,
        }
    }

    #[must_use]
    pub fn matches_row(self, row: &IntegrationRow) -> bool {
        match self {
            Self::All => true,
            Self::Pending => row.is_pending(),
            Self::Installed => row.is_installed(),
            Self::AppBuiltin => row.origin == IntegrationOrigin::AppBuiltin,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IntegrationSnapshot {
    pub rows: Vec<IntegrationRow>,
    pub custom_error: Option<String>,
    pub builtin_panel: Option<BuiltinPanel>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltinPanel {
    pub header: Option<String>,
    pub warning: Option<String>,
    pub plugin_versions: BTreeMap<(IntegrationKind, String), String>,
}

#[must_use]
pub fn filter_integration_rows(
    rows: &[IntegrationRow],
    filter: StatusFilter,
    query: &str,
) -> Vec<IntegrationRow> {
    let q = query.trim().to_lowercase();
    rows.iter()
        .filter(|row| filter.matches_row(row))
        .filter(|row| {
            q.is_empty()
                || row.name.to_lowercase().contains(&q)
                || row.summary.to_lowercase().contains(&q)
                || row.kind.label().to_lowercase().contains(&q)
                || row.source_label.to_lowercase().contains(&q)
                || row.source_detail.to_lowercase().contains(&q)
        })
        .cloned()
        .collect()
}

#[must_use]
pub fn scan_integration_rows(
    agent_ix: usize,
    forge_home: &Path,
    user_root: &Path,
    project_root: Option<&Path>,
    exe: Option<&Path>,
) -> IntegrationSnapshot {
    let Some(&agent) = AGENTS.get(agent_ix) else {
        return IntegrationSnapshot::default();
    };
    let definition = agent.definition();
    let mut rows = Vec::new();
    let mut errors = Vec::new();

    collect_capability_rows(
        agent_ix,
        definition,
        CapabilityKind::Skill,
        forge_home,
        user_root,
        project_root,
        &mut rows,
        &mut errors,
    );
    collect_capability_rows(
        agent_ix,
        definition,
        CapabilityKind::Expert,
        forge_home,
        user_root,
        project_root,
        &mut rows,
        &mut errors,
    );
    let exe_for_display = exe.unwrap_or(Path::new(FORGE_CLI_PLACEHOLDER));
    collect_hook_rows(agent, user_root, project_root, exe_for_display, &mut rows);
    let mcp = managed_mcp_row(agent, forge_home, user_root, project_root, exe);
    let files = (
        mcp.write_scope_cell(Scope::User)
            .and_then(|cell| cell.path.clone()),
        mcp.write_scope_cell(Scope::Project)
            .and_then(|cell| cell.path.clone()),
    );
    rows.push(mcp);
    collect_external_capability_rows(
        agent,
        forge_home,
        user_root,
        project_root,
        &mut rows,
        &mut errors,
    );
    let builtin_panel = collect_builtin_rows(definition, user_root, &mut rows);
    collect_external_hook_rows(
        agent,
        definition,
        user_root,
        project_root,
        &mut rows,
        &mut errors,
    );
    collect_external_mcp_rows(
        agent,
        files,
        user_root,
        project_root,
        &mut rows,
        &mut errors,
    );

    let custom_error = (!errors.is_empty()).then(|| errors.join("；"));
    IntegrationSnapshot {
        rows,
        custom_error,
        builtin_panel,
    }
}

fn builtin_placement(item: &BuiltinItem, user_root: &Path) -> ScopeCell {
    let state = if item.disabled {
        CellState::AppBuiltinDisabled
    } else {
        CellState::AppBuiltin
    };
    ScopeCell {
        state,
        path: item.path.clone(),
        rel_path: item
            .path
            .as_deref()
            .map(|path| relative_display(path, user_root)),
    }
}

fn builtin_conflict_cells(
    item: &BuiltinItem,
    rows: &[IntegrationRow],
    app_display: &str,
) -> Vec<IntegrationPlacement> {
    let kind = match item.kind {
        BuiltinKind::Skill => IntegrationKind::Skill,
        BuiltinKind::Subagent => IntegrationKind::Expert,
    };
    [PlacementScope::User, PlacementScope::Project]
        .into_iter()
        .filter_map(|scope| {
            let target = rows.iter().find(|row| {
                row.kind == kind
                    && row.name == item.name
                    && row.origin != IntegrationOrigin::AppBuiltin
                    && row
                        .cell(scope)
                        .is_some_and(|cell| placement_has_existing_file(&cell.state))
            })?;
            let cell = target.cell(scope)?;
            Some(IntegrationPlacement {
                scope,
                cell: ScopeCell {
                    state: CellState::NameConflict {
                        source: NameConflictSource {
                            label: target.origin.source_label(app_display),
                            target: NameConflictTarget {
                                kind: target.kind,
                                origin: target.origin,
                                name: target.name.clone(),
                            },
                        },
                    },
                    path: cell.path.clone(),
                    rel_path: cell.rel_path.clone(),
                },
            })
        })
        .collect()
}

fn placement_has_existing_file(state: &CellState) -> bool {
    matches!(
        state,
        CellState::Status(EntryStatus::Installed) | CellState::External
    )
}

fn builtin_row_kind(kind: BuiltinKind) -> IntegrationKind {
    match kind {
        BuiltinKind::Skill => IntegrationKind::Skill,
        BuiltinKind::Subagent => IntegrationKind::Subagent,
    }
}

fn builtin_row(
    item: &BuiltinItem,
    app_display: &str,
    user_root: &Path,
    conflicts: &[IntegrationPlacement],
) -> IntegrationRow {
    let kind = builtin_row_kind(item.kind);
    let mut placements = vec![IntegrationPlacement {
        scope: PlacementScope::Builtin,
        cell: builtin_placement(item, user_root),
    }];
    placements.extend(conflicts.iter().cloned());
    IntegrationRow {
        kind,
        origin: IntegrationOrigin::AppBuiltin,
        name: item.name.clone(),
        summary: item.summary.clone(),
        description: item.description.clone(),
        source_label: IntegrationOrigin::AppBuiltin.source_label(app_display),
        source_detail: item.source_detail(),
        detail: IntegrationRowDetail::Description,
        hook_entry: None,
        placements,
    }
}

fn collect_builtin_rows(
    definition: &AgentDefinition,
    user_root: &Path,
    rows: &mut Vec<IntegrationRow>,
) -> Option<BuiltinPanel> {
    if definition.builtin.is_empty() {
        return None;
    }
    let app_display = definition.identity.display_name;
    let probe = probe_builtin(definition, user_root);
    let mut builtins = probe
        .items
        .iter()
        .map(|item| {
            let conflicts = builtin_conflict_cells(item, rows, app_display);
            builtin_row(item, app_display, user_root, &conflicts)
        })
        .collect::<Vec<_>>();
    builtins.sort_by(|left, right| {
        left.kind
            .cmp(&right.kind)
            .then_with(|| left.name.cmp(&right.name))
    });
    rows.extend(builtins);
    Some(builtin_panel(app_display, &probe))
}

fn builtin_panel(app_display: &str, probe: &BuiltinProbe) -> BuiltinPanel {
    let header = probe.verified.as_ref().map(|verified| {
        format!(
            "{} · 取证 {} · {}",
            crate::common::labels::app_builtin_label(app_display),
            verified.version,
            verified.date
        )
    });
    let mut failures = BTreeMap::<String, Vec<&'static str>>::new();
    for error in &probe.errors {
        failures
            .entry(error.source_detail())
            .or_default()
            .push(builtin_error_message(error));
    }
    let warning = (!failures.is_empty()).then(|| {
        failures
            .into_iter()
            .map(|(source, messages)| format!("{source}：{}", messages.join("；")))
            .collect::<Vec<_>>()
            .join("；")
    });
    let plugin_versions = probe
        .items
        .iter()
        .filter_map(|item| {
            let version = item.version.clone()?;
            (!version.is_empty())
                .then(|| ((builtin_row_kind(item.kind), item.name.clone()), version))
        })
        .collect();
    BuiltinPanel {
        header,
        warning,
        plugin_versions,
    }
}

fn builtin_error_message(error: &BuiltinProbeError) -> &'static str {
    match error {
        BuiltinProbeError::StaticTable(_) => "静态表解析失败",
        BuiltinProbeError::DirectoryUnreadable { .. } => "目录读取失败",
        BuiltinProbeError::ManifestMissing { .. } => "清单缺失",
        BuiltinProbeError::ManifestCorrupt { .. } => "清单损坏",
        BuiltinProbeError::VersionNotSemVer { .. } => "版本目录不是 SemVer",
        BuiltinProbeError::ConfigCorrupt { .. } => "插件配置损坏",
    }
}

fn relative_display(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn capability_path(
    definition: &AgentDefinition,
    kind: CapabilityKind,
    scope: Scope,
    root: &Path,
    name: &str,
) -> PathBuf {
    match kind {
        CapabilityKind::Skill => definition
            .install
            .layout(scope)
            .skill_dir
            .resolve(root)
            .join(name)
            .join("SKILL.md"),
        CapabilityKind::Expert => {
            let dir = agents_dir(definition, scope, root);
            expert_file(definition, &dir, name)
        }
    }
}

fn capability_cell(enabled: bool, status: EntryStatus, path: PathBuf, root: &Path) -> ScopeCell {
    let state = if !enabled && status == EntryStatus::Missing {
        CellState::Disabled
    } else {
        CellState::Status(status)
    };
    let rel_path = Some(relative_display(&path, root));
    ScopeCell {
        state,
        path: Some(path),
        rel_path,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "两级能力扫描聚合参数逐项传入，保持纯函数无状态"
)]
fn collect_capability_rows(
    agent_ix: usize,
    definition: &AgentDefinition,
    kind: CapabilityKind,
    forge_home: &Path,
    user_root: &Path,
    project_root: Option<&Path>,
    rows: &mut Vec<IntegrationRow>,
    errors: &mut Vec<String>,
) {
    let two_level = scan_two_level_with_home(kind, forge_home, user_root, project_root);
    if let Some(err) = two_level.custom_error {
        errors.push(err);
    }
    let integration_kind = match kind {
        CapabilityKind::Skill => IntegrationKind::Skill,
        CapabilityKind::Expert => IntegrationKind::Expert,
    };
    for entry in &two_level.user {
        let user_status = entry
            .statuses
            .get(agent_ix)
            .copied()
            .unwrap_or(EntryStatus::Unknown);
        let user_path = capability_path(definition, kind, Scope::User, user_root, &entry.name);
        let user = capability_cell(entry.enabled, user_status, user_path, user_root);

        let project = match (project_root, two_level.project.as_ref()) {
            (Some(proj_root), Some(proj_entries)) => {
                let proj_status = proj_entries
                    .iter()
                    .find(|p| p.name == entry.name && p.origin == entry.origin)
                    .and_then(|p| p.statuses.get(agent_ix).copied())
                    .unwrap_or(EntryStatus::Unknown);
                let proj_path =
                    capability_path(definition, kind, Scope::Project, proj_root, &entry.name);
                capability_cell(entry.enabled, proj_status, proj_path, proj_root)
            }
            _ => ScopeCell::no_project(),
        };

        rows.push(IntegrationRow {
            kind: integration_kind,
            origin: entry.origin.into(),
            name: entry.name.clone(),
            summary: entry.description.clone(),
            description: String::new(),
            source_label: IntegrationOrigin::label(IntegrationOrigin::from(entry.origin))
                .to_owned(),
            source_detail: IntegrationOrigin::label(IntegrationOrigin::from(entry.origin))
                .to_owned(),
            placements: two_scope_placements(user, project),
            detail: IntegrationRowDetail::Description,
            hook_entry: None,
        });
    }
}

fn hook_cell_state(entry: &forge_agents::HookEntryView) -> CellState {
    if entry.supported {
        CellState::Status(hook_entry_status(&entry.installed))
    } else {
        CellState::Unsupported
    }
}

fn collect_hook_rows(
    agent: Agent,
    user_root: &Path,
    project_root: Option<&Path>,
    exe: &Path,
    rows: &mut Vec<IntegrationRow>,
) {
    let view = |scope, root: &Path| {
        let file = agent
            .definition()
            .install
            .layout(scope)
            .hooks_file
            .resolve(root);
        forge_agents::hook_view(agent, &file, exe)
    };
    let user_hv = view(Scope::User, user_root);
    let proj_hv = project_root.map(|r| view(Scope::Project, r));
    for u_entry in &user_hv.entries {
        let name = match u_entry.matcher {
            Some(matcher) => format!("{} · {matcher}", u_entry.event_name),
            None => u_entry.event_name.to_owned(),
        };
        let user = ScopeCell {
            state: hook_cell_state(u_entry),
            path: Some(user_hv.hooks_file.clone()),
            rel_path: Some(relative_display(&user_hv.hooks_file, user_root)),
        };
        let project = match (project_root, proj_hv.as_ref()) {
            (Some(pr), Some(phv)) => {
                let state = phv
                    .entries
                    .iter()
                    .find(|p| p.entry == u_entry.entry)
                    .map_or(CellState::Unsupported, hook_cell_state);
                ScopeCell {
                    state,
                    path: Some(phv.hooks_file.clone()),
                    rel_path: Some(relative_display(&phv.hooks_file, pr)),
                }
            }
            _ => ScopeCell::no_project(),
        };
        rows.push(IntegrationRow {
            kind: IntegrationKind::Hook,
            origin: IntegrationOrigin::Builtin,
            name,
            summary: u_entry.command.clone(),
            description: String::new(),
            source_label: (IntegrationOrigin::Builtin).label().to_owned(),
            source_detail: (IntegrationOrigin::Builtin).label().to_owned(),
            placements: two_scope_placements(user, project),
            detail: IntegrationRowDetail::Hook {
                event_name: u_entry.event_name.to_owned(),
                matcher: u_entry.matcher.map(str::to_owned),
                command: u_entry.command.clone(),
            },
            hook_entry: Some(u_entry.entry),
        });
    }
}

fn mcp_scope_cell(view: &forge_agents::McpView, root: &Path) -> ScopeCell {
    if matches!(view.registered, Ok(McpRegistered::RegistryForm)) {
        return ScopeCell {
            state: CellState::Registry,
            path: None,
            rel_path: None,
        };
    }
    let path = match &view.registration.target {
        McpTarget::File(path) => Some(path.clone()),
        McpTarget::Registry(_) => None,
    };
    let rel_path = path.as_deref().map(|p| relative_display(p, root));
    ScopeCell {
        state: CellState::Status(mcp_entry_status(&view.registered, &view.status)),
        path,
        rel_path,
    }
}

fn managed_mcp_row(
    agent: Agent,
    forge_home: &Path,
    user_root: &Path,
    project_root: Option<&Path>,
    exe: Option<&Path>,
) -> IntegrationRow {
    let view = |scope| {
        forge_agents::mcp_view(
            agent,
            scope,
            user_root,
            project_root.unwrap_or(user_root),
            exe,
            forge_home,
            &forge_mcp::TOOL_NAMES,
        )
    };
    let user_mv = view(Scope::User);
    let user = mcp_scope_cell(&user_mv, user_root);
    let project = match project_root {
        Some(pr) => {
            let proj_mv = view(Scope::Project);
            mcp_scope_cell(&proj_mv, pr)
        }
        None => ScopeCell::no_project(),
    };
    let exe_cmd = exe.map_or_else(
        || FORGE_CLI_PLACEHOLDER.to_owned(),
        |path| path.display().to_string(),
    );
    let mut env = BTreeMap::new();
    env.insert("FORGE_HOME".to_owned(), forge_home.display().to_string());
    IntegrationRow {
        kind: IntegrationKind::Mcp,
        origin: IntegrationOrigin::Builtin,
        name: user_mv.service_name.to_owned(),
        summary: user_mv
            .command
            .clone()
            .unwrap_or_else(|| format!("\"{FORGE_CLI_PLACEHOLDER}\" mcp")),
        description: String::new(),
        source_label: (IntegrationOrigin::Builtin).label().to_owned(),
        source_detail: (IntegrationOrigin::Builtin).label().to_owned(),
        placements: two_scope_placements(user, project),
        detail: IntegrationRowDetail::Mcp {
            service_name: user_mv.service_name.to_owned(),
            mcp_type: "stdio".to_owned(),
            command: Some(exe_cmd),
            args: vec!["mcp".to_owned()],
            url: None,
            env,
        },
        hook_entry: None,
    }
}

fn collect_external_capability_rows(
    agent: Agent,
    forge_home: &Path,
    user_root: &Path,
    project_root: Option<&Path>,
    rows: &mut Vec<IntegrationRow>,
    errors: &mut Vec<String>,
) {
    let two_level = scan_external_two_level(forge_home, user_root, project_root);
    if let Some(err) = two_level.custom_error {
        errors.push(err);
    }
    let user_entries: Vec<ExternalEntry> = two_level
        .user
        .into_iter()
        .filter(|e| e.agent == agent)
        .collect();
    let proj_entries: Vec<ExternalEntry> = two_level
        .project
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.agent == agent)
        .collect();

    for u in &user_entries {
        let proj_match = proj_entries
            .iter()
            .find(|p| p.kind == u.kind && p.name == u.name);
        let project = match (project_root, proj_match) {
            (None, _) => ScopeCell::no_project(),
            (Some(pr), Some(p)) => ScopeCell {
                state: CellState::External,
                path: Some(p.path.clone()),
                rel_path: Some(relative_display(&p.path, pr)),
            },
            (Some(_), None) => ScopeCell::absent(),
        };
        rows.push(IntegrationRow {
            kind: match u.kind {
                CapabilityKind::Skill => IntegrationKind::Skill,
                CapabilityKind::Expert => IntegrationKind::Expert,
            },
            origin: IntegrationOrigin::External,
            name: u.name.clone(),
            summary: String::new(),
            description: String::new(),
            source_label: (IntegrationOrigin::External).label().to_owned(),
            source_detail: (IntegrationOrigin::External).label().to_owned(),
            placements: two_scope_placements(
                ScopeCell {
                    state: CellState::External,
                    path: Some(u.path.clone()),
                    rel_path: Some(relative_display(&u.path, user_root)),
                },
                project,
            ),
            detail: IntegrationRowDetail::Description,
            hook_entry: None,
        });
    }

    if let Some(pr) = project_root {
        for p in &proj_entries {
            if user_entries
                .iter()
                .any(|u| u.kind == p.kind && u.name == p.name)
            {
                continue;
            }
            rows.push(IntegrationRow {
                kind: match p.kind {
                    CapabilityKind::Skill => IntegrationKind::Skill,
                    CapabilityKind::Expert => IntegrationKind::Expert,
                },
                origin: IntegrationOrigin::External,
                name: p.name.clone(),
                summary: String::new(),
                description: String::new(),
                source_label: (IntegrationOrigin::External).label().to_owned(),
                source_detail: (IntegrationOrigin::External).label().to_owned(),
                placements: two_scope_placements(
                    ScopeCell::absent(),
                    ScopeCell {
                        state: CellState::External,
                        path: Some(p.path.clone()),
                        rel_path: Some(relative_display(&p.path, pr)),
                    },
                ),
                detail: IntegrationRowDetail::Description,
                hook_entry: None,
            });
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "外部 Hook 用户级/项目级装配保持成对展开"
)]
fn collect_external_hook_rows(
    agent: Agent,
    definition: &AgentDefinition,
    user_root: &Path,
    project_root: Option<&Path>,
    rows: &mut Vec<IntegrationRow>,
    errors: &mut Vec<String>,
) {
    let user_hooks = match external_hooks(agent, Scope::User, user_root) {
        Ok(list) => list,
        Err(err) => {
            errors.push(err);
            Vec::new()
        }
    };
    let proj_hooks = match project_root {
        Some(pr) => match external_hooks(agent, Scope::Project, pr) {
            Ok(list) => list,
            Err(err) => {
                errors.push(err);
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    let user_file = definition
        .install
        .layout(Scope::User)
        .hooks_file
        .resolve(user_root);
    let proj_file = project_root.map(|pr| {
        definition
            .install
            .layout(Scope::Project)
            .hooks_file
            .resolve(pr)
    });

    for u in &user_hooks {
        let name = match &u.matcher {
            Some(matcher) => format!("{} · {matcher}", u.event_name),
            None => u.event_name.clone(),
        };
        let proj_match = proj_hooks.iter().any(|p| p == u);
        let project = match (project_root, proj_file.as_ref()) {
            (Some(pr), Some(pf)) if proj_match => ScopeCell {
                state: CellState::External,
                path: Some(pf.clone()),
                rel_path: Some(relative_display(pf, pr)),
            },
            (Some(_), _) => ScopeCell::absent(),
            (None, _) => ScopeCell::no_project(),
        };
        rows.push(IntegrationRow {
            kind: IntegrationKind::Hook,
            origin: IntegrationOrigin::External,
            name,
            summary: u.command.clone(),
            description: String::new(),
            source_label: (IntegrationOrigin::External).label().to_owned(),
            source_detail: (IntegrationOrigin::External).label().to_owned(),
            placements: two_scope_placements(
                ScopeCell {
                    state: CellState::External,
                    path: Some(user_file.clone()),
                    rel_path: Some(relative_display(&user_file, user_root)),
                },
                project,
            ),
            detail: IntegrationRowDetail::Hook {
                event_name: u.event_name.clone(),
                matcher: u.matcher.clone(),
                command: u.command.clone(),
            },
            hook_entry: None,
        });
    }

    if let (Some(pr), Some(pf)) = (project_root, proj_file.as_ref()) {
        for p in &proj_hooks {
            if user_hooks.iter().any(|u| u == p) {
                continue;
            }
            let name = match &p.matcher {
                Some(matcher) => format!("{} · {matcher}", p.event_name),
                None => p.event_name.clone(),
            };
            rows.push(IntegrationRow {
                kind: IntegrationKind::Hook,
                origin: IntegrationOrigin::External,
                name,
                summary: p.command.clone(),
                description: String::new(),
                source_label: (IntegrationOrigin::External).label().to_owned(),
                source_detail: (IntegrationOrigin::External).label().to_owned(),
                placements: two_scope_placements(
                    ScopeCell::absent(),
                    ScopeCell {
                        state: CellState::External,
                        path: Some(pf.clone()),
                        rel_path: Some(relative_display(pf, pr)),
                    },
                ),
                detail: IntegrationRowDetail::Hook {
                    event_name: p.event_name.clone(),
                    matcher: p.matcher.clone(),
                    command: p.command.clone(),
                },
                hook_entry: None,
            });
        }
    }
}

fn external_mcp_detail(entry: &forge_agents::ExternalMcp) -> IntegrationRowDetail {
    let mcp_type = entry.transport.clone().unwrap_or_else(|| {
        if entry.url.is_some() {
            "streamable-http".to_owned()
        } else {
            "stdio".to_owned()
        }
    });
    IntegrationRowDetail::Mcp {
        service_name: entry.name.clone(),
        mcp_type,
        command: entry.command.clone(),
        args: entry.args.clone(),
        url: entry.url.clone(),
        env: entry.env.clone(),
    }
}

fn collect_external_mcp_rows(
    agent: Agent,
    (user_file, proj_file): (Option<PathBuf>, Option<PathBuf>),
    user_root: &Path,
    project_root: Option<&Path>,
    rows: &mut Vec<IntegrationRow>,
    errors: &mut Vec<String>,
) {
    let user_mcps = match external_mcps(agent, Scope::User, user_root) {
        Ok(list) => list,
        Err(err) => {
            errors.push(err);
            Vec::new()
        }
    };
    let proj_mcps = match project_root {
        Some(pr) => match external_mcps(agent, Scope::Project, pr) {
            Ok(list) => list,
            Err(err) => {
                errors.push(err);
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    for u in &user_mcps {
        let proj_match = proj_mcps.contains(u);
        let project = match (project_root, proj_file.as_ref()) {
            (Some(pr), Some(pf)) if proj_match => ScopeCell {
                state: CellState::External,
                path: Some(pf.clone()),
                rel_path: Some(relative_display(pf, pr)),
            },
            (Some(_), _) => ScopeCell::absent(),
            (None, _) => ScopeCell::no_project(),
        };
        let summary = u
            .command
            .clone()
            .or_else(|| u.url.clone())
            .unwrap_or_default();
        rows.push(IntegrationRow {
            kind: IntegrationKind::Mcp,
            origin: IntegrationOrigin::External,
            name: u.name.clone(),
            summary,
            description: String::new(),
            source_label: (IntegrationOrigin::External).label().to_owned(),
            source_detail: (IntegrationOrigin::External).label().to_owned(),
            placements: two_scope_placements(
                ScopeCell {
                    state: CellState::External,
                    path: user_file.clone(),
                    rel_path: user_file.as_deref().map(|p| relative_display(p, user_root)),
                },
                project,
            ),
            detail: external_mcp_detail(u),
            hook_entry: None,
        });
    }

    if let (Some(pr), Some(pf)) = (project_root, proj_file.as_ref()) {
        for p in &proj_mcps {
            if user_mcps.contains(p) {
                continue;
            }
            let summary = p
                .command
                .clone()
                .or_else(|| p.url.clone())
                .unwrap_or_default();
            rows.push(IntegrationRow {
                kind: IntegrationKind::Mcp,
                origin: IntegrationOrigin::External,
                name: p.name.clone(),
                summary,
                description: String::new(),
                source_label: (IntegrationOrigin::External).label().to_owned(),
                source_detail: (IntegrationOrigin::External).label().to_owned(),
                placements: two_scope_placements(
                    ScopeCell::absent(),
                    ScopeCell {
                        state: CellState::External,
                        path: Some(pf.clone()),
                        rel_path: Some(relative_display(pf, pr)),
                    },
                ),
                detail: external_mcp_detail(p),
                hook_entry: None,
            });
        }
    }
}

/// 导入内核胶水（页面侧共享层）：common 对话框保持内核无关，此处做
/// `ImportSpec` ↔ forge-agents 导入公开面的映射、预览适配、错误文案与
/// 生产装配的阻塞导入。两页（skills/experts）共用，不落 common。
pub mod import {
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::sync::Arc;

    use forge_agents::{
        Agent, ByteSource, CapabilityError, CapabilityKind, ForgeDirsRoot, HttpFetcher,
        ImportError, ImportOutcome, ImportRequest, ImportSource, LocalFileFetcher, Scope,
        SourceShape, SystemTempRoot, adopt_external_expert, adopt_external_skill, capabilities,
        check_component, check_duplicates, entry_exists, import, preview_source, validate_name,
    };

    use crate::common::widgets::{ImportPreviewView, ImportSpec, PreviewAdapter};

    #[must_use]
    pub fn source_of(spec: &ImportSpec) -> ImportSource {
        match spec {
            ImportSpec::Url(url) => ImportSource::Url(url.clone()),
            ImportSpec::File(path) => ImportSource::LocalFile(path.clone()),
            ImportSpec::Dir(path) => ImportSource::LocalDir(path.clone()),
        }
    }

    #[must_use]
    pub fn shape_label(shape: SourceShape) -> &'static str {
        match shape {
            SourceShape::GitRepo => "Git 仓库",
            SourceShape::GitSubdir => "Git 仓库 · 子目录",
            SourceShape::ArchiveLink => "压缩包链接",
            SourceShape::LocalArchive => "本地压缩包",
            SourceShape::LocalMarkdown => "本地 Markdown",
            SourceShape::LocalDir => "本地文件夹",
        }
    }

    /// 预览适配器：经 forge-agents 纯同步 `preview_source`（URL 只解析字符串
    /// 形态不联网），错误就地转文案供对话框错误行。
    #[must_use]
    pub fn preview_adapter(kind: CapabilityKind) -> PreviewAdapter {
        Arc::new(move |spec: &ImportSpec| {
            let view = || -> Result<ImportPreviewView, ImportError> {
                let preview = preview_source(&source_of(spec))?;
                let exists =
                    entry_exists(kind, &preview.name)? || check_duplicates(&preview.name).is_err();
                Ok(ImportPreviewView {
                    exists,
                    name: preview.name,
                    shape_label: shape_label(preview.shape),
                })
            };
            view().map_err(|error| error_message(&error, None))
        })
    }

    type NameCheckAdapter = Arc<dyn Fn(&str) -> Result<bool, String> + 'static>;

    #[must_use]
    pub fn custom_names_in(forge_home: &Path, kind: CapabilityKind) -> BTreeSet<String> {
        let Ok(listing) = capabilities::list(forge_home) else {
            return BTreeSet::new();
        };
        listing
            .entries
            .into_iter()
            .filter(|entry| entry.kind == kind)
            .map(|entry| entry.name)
            .collect()
    }

    pub fn validate_adopt_name(
        existing_custom: &BTreeSet<String>,
        name: &str,
    ) -> Result<(), String> {
        if name.is_empty() {
            return Err("名称不能为空；合法字符为小写字母、数字、连字符。".into());
        }
        if validate_name(name).is_err() || check_component(name).is_err() {
            return Err(crate::common::widgets::name_warning_text(name));
        }
        if check_duplicates(name).is_err() {
            return Err(format!(
                "「{name}」与内置条目重名，无法纳管；请修改为其他名称。"
            ));
        }
        if existing_custom.contains(name) {
            return Err(format!(
                "正本中已存在同名条目「{name}」，无法覆盖；请修改为其他名称。"
            ));
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "纳管入口透传内核函数所需上下文参数，无需额外封装结构"
    )]
    pub fn adopt_external(
        forge_home: &Path,
        agent: Agent,
        scope: Scope,
        scope_root: &Path,
        kind: CapabilityKind,
        source_name: &str,
        target_name: &str,
        sync_install: bool,
    ) -> Result<ImportOutcome, ImportError> {
        match kind {
            CapabilityKind::Skill => adopt_external_skill(
                forge_home,
                agent,
                scope,
                scope_root,
                source_name,
                target_name,
                sync_install,
            ),
            CapabilityKind::Expert => adopt_external_expert(
                forge_home,
                agent,
                scope,
                scope_root,
                source_name,
                target_name,
                sync_install,
            ),
        }
    }

    #[must_use]
    pub fn name_checker(kind: CapabilityKind) -> NameCheckAdapter {
        Arc::new(move |name: &str| {
            if validate_name(name).is_err() {
                return Err(crate::common::widgets::name_warning_text(name));
            }
            if check_duplicates(name).is_err() {
                return Err(format!(
                    "「{name}」与内置条目重名，无法覆盖；请修改为其他名称。"
                ));
            }
            Ok(entry_exists(kind, name).unwrap_or(false))
        })
    }

    /// 错误码 → 可读文案，`ImportError` 每个变体在此有唯一出口。
    #[must_use]
    pub fn error_message(error: &ImportError, attempted_name: Option<&str>) -> String {
        let name = attempted_name.unwrap_or("来源派生名");
        match error {
            ImportError::BadAddress => {
                "地址不合法：请输入 Git 仓库地址或 zip / tar / tar.gz / tgz 下载链接".into()
            }
            ImportError::Unreachable { host } => {
                format!("来源不可达：无法连接 {host}，请检查网络或地址")
            }
            ImportError::NotGitRepo => "该地址不是 Git 仓库，或不是有效的压缩包链接".into(),
            ImportError::SubdirMissing { path } => format!("仓库内不存在子目录 {path}"),
            ImportError::SubdirMdAmbiguous { path } => format!(
                "子目录 {path} 内有多个 .md，无法确定专家档案；请指定只含一个 .md \
                 的子目录，或直指该 .md 的地址"
            ),
            ImportError::LocalUnreadable { display } => {
                format!("本地路径不存在或不可读取：{display}")
            }
            ImportError::BadShape { kind } => match *kind {
                "技能" => "来源不是有效的技能结构（缺 SKILL.md）".into(),
                "专家" => "来源不是有效的专家档案（未找到 .md）".into(),
                other => format!("来源不是有效的{other}结构"),
            },
            ImportError::MultipleEntries => "来源包含多个条目，一次只能导入一个".into(),
            ImportError::DuplicateName => {
                format!("已存在同名条目「{name}」（内置或自定义），请更换来源或先删除旧条目")
            }
            ImportError::LimitExceeded => "来源超出大小或文件数上限，已中止导入".into(),
            ImportError::UnsafeArchive => "压缩包包含不安全的路径或链接，已拒绝导入".into(),
            ImportError::Name(CapabilityError::InvalidName) => {
                format!("名称不合法：{name}；合法字符为小写字母、数字、连字符")
            }
            ImportError::Name(CapabilityError::NameMismatch) => {
                format!("来源内 .md 声明的名称与导入名称「{name}」不一致，请修正后重试")
            }
            ImportError::Name(other) => other.to_string(),
            ImportError::Io(io) => format!("导入失败：{io}"),
        }
    }

    /// 生产装配的阻塞导入：URL 走 HttpFetcher、本地来源走 LocalFileFetcher，
    /// 其余缝取系统装配。在后台线程调用，不触 UI。
    pub fn run_blocking(
        kind: CapabilityKind,
        spec: &ImportSpec,
        target_name: Option<String>,
        overwrite: bool,
    ) -> Result<ImportOutcome, ImportError> {
        dispatch(kind, source_of(spec), target_name, overwrite)
    }

    fn dispatch(
        kind: CapabilityKind,
        source: ImportSource,
        target_name: Option<String>,
        overwrite: bool,
    ) -> Result<ImportOutcome, ImportError> {
        match &source {
            ImportSource::Url(_) => with_bytes(kind, source, target_name, &HttpFetcher, overwrite),
            ImportSource::LocalFile(_) | ImportSource::LocalDir(_) => {
                with_bytes(kind, source, target_name, &LocalFileFetcher, overwrite)
            }
        }
    }

    fn with_bytes(
        kind: CapabilityKind,
        source: ImportSource,
        target_name: Option<String>,
        bytes: &dyn ByteSource,
        overwrite: bool,
    ) -> Result<ImportOutcome, ImportError> {
        let runner = forge_infra::ports::SystemRunner;
        let temp_root = SystemTempRoot;
        let root = ForgeDirsRoot;
        let request = ImportRequest {
            kind,
            source,
            target_name,
            overwrite,
            runner: &runner,
            bytes,
            temp_root: &temp_root,
            root: &root,
        };
        import(&request)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn every_import_error_class_has_a_readable_message() {
            fn keyword(error: &ImportError) -> &'static str {
                match error {
                    ImportError::BadAddress => "地址不合法",
                    ImportError::Unreachable { .. } => "来源不可达",
                    ImportError::NotGitRepo => "不是 Git 仓库",
                    ImportError::SubdirMissing { .. } => "仓库内不存在子目录",
                    ImportError::SubdirMdAmbiguous { .. } => "多个 .md",
                    ImportError::LocalUnreadable { .. } => "本地路径不存在",
                    ImportError::BadShape { kind } if *kind == "技能" => "缺 SKILL.md",
                    ImportError::BadShape { .. } => "未找到 .md",
                    ImportError::MultipleEntries => "多个条目",
                    ImportError::DuplicateName => "同名条目",
                    ImportError::LimitExceeded => "上限",
                    ImportError::UnsafeArchive => "不安全",
                    ImportError::Name(CapabilityError::InvalidName) => "名称不合法",
                    ImportError::Name(CapabilityError::NameMismatch) => "不一致",
                    ImportError::Name(_) => "条目不存在",
                    ImportError::Io(_) => "导入失败",
                }
            }
            let samples: Vec<ImportError> = vec![
                ImportError::BadAddress,
                ImportError::Unreachable {
                    host: "example.com".into(),
                },
                ImportError::NotGitRepo,
                ImportError::SubdirMissing {
                    path: "skills/x".into(),
                },
                ImportError::SubdirMdAmbiguous {
                    path: "skills/x".into(),
                },
                ImportError::LocalUnreadable {
                    display: "C:\\tmp\\a.tar.gz".into(),
                },
                ImportError::BadShape { kind: "技能" },
                ImportError::BadShape { kind: "专家" },
                ImportError::MultipleEntries,
                ImportError::DuplicateName,
                ImportError::LimitExceeded,
                ImportError::UnsafeArchive,
                ImportError::Name(CapabilityError::InvalidName),
                ImportError::Name(CapabilityError::NameMismatch),
                ImportError::Name(CapabilityError::EntryMissing),
                ImportError::Io(std::io::Error::other("boom")),
            ];
            let mut messages = BTreeSet::new();
            for error in &samples {
                let message = error_message(error, Some("my-skill"));
                assert!(
                    message.contains(keyword(error)),
                    "{} message misses keyword `{}`: {message}",
                    error.code(),
                    keyword(error)
                );
                assert!(
                    messages.insert(message.clone()),
                    "duplicate message: {message}"
                );
            }
            assert_eq!(messages.len(), samples.len());
        }

        #[test]
        fn invalid_name_and_mismatch_copies_carry_charset_and_expected_name() {
            let invalid = error_message(
                &ImportError::Name(CapabilityError::InvalidName),
                Some("My_Skill"),
            );
            assert!(invalid.contains("My_Skill"));
            assert!(invalid.contains("小写字母、数字、连字符"));

            let mismatch = error_message(
                &ImportError::Name(CapabilityError::NameMismatch),
                Some("my-skill"),
            );
            assert!(mismatch.contains("my-skill"));
            assert!(mismatch.contains("不一致"));

            let duplicate = error_message(&ImportError::DuplicateName, Some("my-skill"));
            assert!(duplicate.contains("my-skill"));
        }

        #[test]
        fn preview_adapter_maps_spec_to_view_and_readable_error() {
            let adapter = preview_adapter(CapabilityKind::Skill);
            let temp = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
            let archive = temp.path().join("my-skill.tar.gz");
            std::fs::write(&archive, b"pk").unwrap_or_else(|error| panic!("write: {error}"));
            let preview = adapter(&ImportSpec::File(archive))
                .unwrap_or_else(|error| panic!("archive file should preview: {error}"));
            assert_eq!(preview.name, "my-skill");
            assert_eq!(preview.shape_label, "本地压缩包");

            let failure = adapter(&ImportSpec::Url("::not a url".into()))
                .err()
                .unwrap_or_else(|| panic!("malformed url should fail"));
            assert!(failure.contains("地址不合法"));
        }

        #[test]
        fn local_markdown_shape_labels_as_local_markdown() {
            let adapter = preview_adapter(CapabilityKind::Skill);
            let temp = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
            let markdown = temp.path().join("expert.md");
            std::fs::write(&markdown, b"# expert").unwrap_or_else(|error| panic!("write: {error}"));
            let view = adapter(&ImportSpec::File(markdown))
                .unwrap_or_else(|error| panic!("markdown should preview: {error}"));
            assert_eq!(view.name, "expert");
            assert_eq!(view.shape_label, "本地 Markdown");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::Path;

    use forge_agents::{StatusFacts, status_of};
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn innermost_reason_strips_error_chain_wrappers() {
        let chained = "文件写入失败：安装写入失败：技能 my-skill：落点不是目录：C:\\x";
        assert_eq!(
            innermost_reason(chained.to_string()),
            "技能 my-skill：落点不是目录：C:\\x"
        );
        assert_eq!(innermost_reason("占用中".to_string()), "占用中");
    }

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
    fn forge_home_delegates_to_forge_agents_passthrough() {
        let expected = capabilities::forge_home().expect("生产透传应成功");
        assert_eq!(forge_home(), expected);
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
    fn builtin_skills_and_experts_resolve_layout_by_scope() {
        let home = tempdir().expect("home tempdir");
        let root = tempdir().expect("scope root tempdir");
        let skill_name = SKILLS[0].0;
        let expert_name = EXPERTS[0].0;

        let skill_agent_ix = AGENTS
            .iter()
            .position(|agent| {
                let install = &agent.definition().install;
                install
                    .layout(Scope::Project)
                    .skill_dir
                    .resolve(root.path())
                    != install.layout(Scope::User).skill_dir.resolve(root.path())
            })
            .expect("at least one agent has distinct project/user skill_dir");
        let project_env = forge_agents::install::AssetEnv {
            scope: Scope::Project,
            home_root: root.path(),
            project_root: root.path(),
            now_utc: chrono::Utc::now(),
        };
        forge_agents::install::install_skill(
            AGENTS[skill_agent_ix],
            &project_env,
            &forge_agents::install::SkillRef::Builtin { name: skill_name },
            &mut |_, _| {},
        )
        .expect("install project skill");

        let user_scan = rescan(home.path(), Scope::User, root.path());
        let project_scan = rescan(home.path(), Scope::Project, root.path());
        let user_skill = user_scan
            .skills
            .iter()
            .find(|entry| entry.name == skill_name && entry.origin == Origin::Builtin)
            .expect("builtin skill in user scan");
        let project_skill = project_scan
            .skills
            .iter()
            .find(|entry| entry.name == skill_name && entry.origin == Origin::Builtin)
            .expect("builtin skill in project scan");
        assert_eq!(user_skill.statuses[skill_agent_ix], EntryStatus::Missing);
        assert_eq!(
            project_skill.statuses[skill_agent_ix],
            EntryStatus::Installed
        );

        let expert_agent_ix = AGENTS
            .iter()
            .position(|agent| {
                let def = agent.definition();
                agents_dir(def, Scope::Project, root.path())
                    != agents_dir(def, Scope::User, root.path())
            })
            .expect("at least one agent has distinct project/user agents_dir");
        forge_agents::install::install_expert(
            AGENTS[expert_agent_ix],
            &project_env,
            &forge_agents::install::ExpertRef::Builtin { name: expert_name },
            &mut |_, _| {},
        )
        .expect("install project expert");

        let user_scan = rescan(home.path(), Scope::User, root.path());
        let project_scan = rescan(home.path(), Scope::Project, root.path());
        let user_expert = user_scan
            .experts
            .iter()
            .find(|entry| entry.name == expert_name && entry.origin == Origin::Builtin)
            .expect("builtin expert in user scan");
        let project_expert = project_scan
            .experts
            .iter()
            .find(|entry| entry.name == expert_name && entry.origin == Origin::Builtin)
            .expect("builtin expert in project scan");
        assert_eq!(user_expert.statuses[expert_agent_ix], EntryStatus::Missing);
        assert_eq!(
            project_expert.statuses[expert_agent_ix],
            EntryStatus::Installed
        );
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
    fn scan_two_level_with_home_propagates_manifest_report_and_keeps_builtins() {
        let home = tempdir().expect("home tempdir");
        let scope = tempdir().expect("scope tempdir");
        fs::create_dir_all(home.path().join("capabilities")).expect("mkdir cap");
        fs::write(
            home.path().join("capabilities").join("manifest.json"),
            "not json",
        )
        .expect("write invalid manifest");

        let two = scan_two_level_with_home(CapabilityKind::Skill, home.path(), scope.path(), None);
        assert!(
            two.custom_error
                .as_deref()
                .is_some_and(|err| err.contains("manifest.json")),
            "expected manifest error report, got {:?}",
            two.custom_error
        );
        assert_eq!(
            two.user
                .iter()
                .filter(|entry| entry.origin == Origin::Builtin)
                .count(),
            SKILLS.len()
        );
    }

    #[cfg(unix)]
    #[test]
    fn scan_two_level_with_home_propagates_read_dir_error_and_keeps_builtins() {
        use std::os::unix::fs::PermissionsExt as _;

        let home = tempdir().expect("home tempdir");
        let scope = tempdir().expect("scope tempdir");
        let skills_root = home.path().join("capabilities").join("skills");
        fs::create_dir_all(&skills_root).expect("mkdir skills");
        fs::set_permissions(&skills_root, fs::Permissions::from_mode(0o000)).expect("chmod 000");

        let blocked = fs::read_dir(&skills_root).is_err();
        let two = scan_two_level_with_home(CapabilityKind::Skill, home.path(), scope.path(), None);
        fs::set_permissions(&skills_root, fs::Permissions::from_mode(0o755))
            .expect("restore perms");

        if blocked {
            let err = two.custom_error.as_deref().expect("应透传目录读取错误");
            assert!(
                err.contains("Permission denied") || err.contains("denied") || err.contains("权限"),
                "unexpected error: {err}"
            );
            assert_eq!(
                two.user
                    .iter()
                    .filter(|entry| entry.origin == Origin::Builtin)
                    .count(),
                SKILLS.len()
            );
        }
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
            capabilities::record_rendered(
                forge_home,
                CapabilityKind::Skill,
                name,
                agent,
                Scope::User,
                forge_home,
            )
            .expect("record rendered");
        }
    }

    fn install_custom_skill_tree(forge_home: &Path, scope: Scope, scope_root: &Path, name: &str) {
        let env = forge_agents::install::AssetEnv {
            scope,
            home_root: scope_root,
            project_root: scope_root,
            now_utc: chrono::Utc::now(),
        };
        for agent in AGENTS {
            let mut emit = |_: bool, _: &str| {};
            capabilities::install_custom_skill(forge_home, agent, &env, name, &mut emit)
                .expect("install custom skill");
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
        install_custom_skill_tree(home.path(), Scope::User, scope.path(), "my-skill");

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
    fn custom_entries_are_sorted_by_name() {
        let home = tempdir().expect("home tempdir");
        seed_custom_skill(home.path(), "zeta-skill", "v1");
        seed_custom_skill(home.path(), "alpha-skill", "v1");
        seed_custom_skill(home.path(), "mid-skill", "v1");

        let scan = rescan(home.path(), Scope::User, home.path());
        let names: Vec<&str> = scan
            .skills
            .iter()
            .filter(|entry| entry.origin == Origin::Custom)
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, vec!["alpha-skill", "mid-skill", "zeta-skill"]);
    }

    #[test]
    fn scan_delete_targets_attaches_project_key_for_same_title_projects() {
        let home = tempdir().expect("home tempdir");
        let user_root = tempdir().expect("user root");
        let project_a = tempdir().expect("project a");
        let project_b = tempdir().expect("project b");
        capabilities::create_expert(home.path(), "my-expert").expect("create expert");
        capabilities::save_expert(
            home.path(),
            "my-expert",
            "---\nname: my-expert\ndescription: 测试\n---\n\nbody",
        )
        .expect("save expert");
        let def = AGENTS[0].definition();
        let target_b = agents_dir(def, Scope::Project, project_b.path()).join("my-expert.md");
        fs::create_dir_all(&target_b).expect("mkdir fake expert file");

        let projects = vec![
            crate::project_list::ProjectRow {
                key: "key-a".to_string(),
                title: "同名项目".to_string(),
                path: project_a.path().to_string_lossy().into_owned(),
                running: 0,
                pending: 0,
                bugs: 0,
            },
            crate::project_list::ProjectRow {
                key: "key-b".to_string(),
                title: "同名项目".to_string(),
                path: project_b.path().to_string_lossy().into_owned(),
                running: 0,
                pending: 0,
                bugs: 0,
            },
        ];
        let scan = scan_delete_targets(
            CapabilityKind::Expert,
            "my-expert",
            home.path(),
            user_root.path(),
            &projects,
        );
        let group_keys: Vec<Option<&str>> = scan
            .groups
            .iter()
            .map(|group| group.project_key.as_deref())
            .collect();
        assert_eq!(group_keys, vec![None, Some("key-a"), Some("key-b")]);
        let failure_keys: Vec<Option<&str>> = scan
            .failures
            .iter()
            .map(|failure| failure.project_key.as_deref())
            .collect();
        assert_eq!(failure_keys, vec![Some("key-b")]);
    }

    #[test]
    fn rescan_marks_disabled_installed_entry_pending_uninstall() {
        let home = tempdir().expect("home tempdir");
        let scope = tempdir().expect("scope tempdir");
        seed_custom_skill(home.path(), "my-skill", "v1");
        install_custom_skill_tree(home.path(), Scope::User, scope.path(), "my-skill");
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
        install_custom_skill_tree(home.path(), Scope::User, scope.path(), "my-skill");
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
        install_custom_skill_tree(home.path(), Scope::User, scope.path(), "my-skill");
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
        install_custom_skill_tree(home.path(), Scope::Project, scope.path(), "my-skill");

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
        install_custom_skill_tree(home.path(), Scope::User, scope.path(), "my-skill");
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
        install_custom_skill_tree(home.path(), Scope::User, scope.path(), "my-skill");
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
        let unrecorded_broken = StatusFacts {
            installed: true,
            enabled: false,
            recorded: None,
            rendered: None,
            on_disk: Some("ccc".into()),
        };
        assert_eq!(status_of(&unrecorded_broken), EntryStatus::Unknown);
        let unrecorded_preexisting = StatusFacts {
            installed: true,
            enabled: true,
            recorded: None,
            rendered: Some("bbb".into()),
            on_disk: Some("ccc".into()),
        };
        assert_eq!(status_of(&unrecorded_preexisting), EntryStatus::Foreign);
    }

    #[test]
    fn description_is_taken_from_frontmatter() {
        let source = "---\nname: demo\ndescription:  追问到底，产出共识清单  \n---\n\n# 正文";
        assert_eq!(description(source), "追问到底，产出共识清单");
    }

    #[test]
    fn description_is_taken_from_crlf_frontmatter() {
        let source = "---\r\nname: demo\r\ndescription:  研发期架构优化探索  \r\n---\r\n\r\n# 正文";
        assert_eq!(description(source), "研发期架构优化探索");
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
    fn agent_picker_options_places_opencode_last_with_root_hint() {
        let options: Vec<(String, String)> = agent_picker_options()
            .into_iter()
            .map(|opt| (opt.display_name, opt.root_hint))
            .collect();
        assert_eq!(
            options,
            vec![
                ("Antigravity".to_string(), "~/.gemini/config".to_string()),
                ("Codex".to_string(), "~/.codex".to_string()),
                ("Claude Code".to_string(), "~/.claude".to_string()),
                ("Pi".to_string(), "~/.pi/agent".to_string()),
                ("OpenCode".to_string(), "~/.config/opencode".to_string()),
            ]
        );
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

    #[cfg(unix)]
    #[test]
    fn forge_cli_location_prefers_explicit_setting() {
        use std::os::unix::fs::PermissionsExt;

        let home = tempdir().expect("home tempdir");
        let bin = tempdir().expect("bin tempdir");
        let exe = bin.path().join("forge");
        fs::write(
            &exe,
            "#!/bin/sh\nif [ \"$1\" = \"version\" ]; then echo '0.5.0'; exit 0; fi\nexit 1\n",
        )
        .expect("write forge");
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).expect("chmod forge");
        forge_infra::forge_home::settings::store(
            home.path(),
            &forge_infra::forge_home::settings::StudioSettings {
                forge_cli_path: Some(exe.clone()),
            },
        )
        .expect("store settings");

        let located = forge_cli_location(home.path()).expect("explicit 应命中");
        assert_eq!(located.path, exe);
        assert_eq!(
            located.level,
            forge_infra::forge_home::ForgeCliLevel::Explicit
        );
    }
}

#[cfg(test)]
mod merge_tests {
    use forge_agents::EntryStatus::{Installed, Missing, Stale, Unknown};

    use super::{
        EMIT_BACKUP_PREFIX, EMIT_MCP_SKIP_PREFIX, HintScope, MergeInput, MergedStatus, Scope,
        ToastCopy, emit_has_prefix, emit_host_hint, hook_entry_status, mcp_entry_status,
        merge_status, toast_copy,
    };

    fn toast_copy_sample() -> ToastCopy<'static> {
        ToastCopy {
            capability: "my-skill",
            agent: "Claude Code",
            scope: Scope::User,
            project_name: None,
            uninstall: false,
            failure: None,
            backed_up: false,
            host_hint: false,
            mcp_skipped: false,
            switch_hint: false,
        }
    }

    #[test]
    fn toast_copy_follows_usage_wording_table_verbatim() {
        let base = toast_copy_sample();
        assert_eq!(
            toast_copy(&base),
            "my-skill 已装到用户目录，供 Claude Code 在所有项目使用"
        );
        assert_eq!(
            toast_copy(&ToastCopy {
                scope: Scope::Project,
                project_name: Some("演示"),
                ..base
            }),
            "my-skill 已装到项目 演示，供 Claude Code 使用"
        );
        assert_eq!(
            toast_copy(&ToastCopy {
                failure: Some("磁盘已满"),
                ..toast_copy_sample()
            }),
            "my-skill 安装到用户目录失败：磁盘已满"
        );
        assert_eq!(
            toast_copy(&ToastCopy {
                scope: Scope::Project,
                project_name: Some("演示"),
                failure: Some("只读"),
                ..toast_copy_sample()
            }),
            "my-skill 安装到项目 演示 失败：只读"
        );
        assert_eq!(
            toast_copy(&ToastCopy {
                uninstall: true,
                ..toast_copy_sample()
            }),
            "my-skill 已从用户目录移除"
        );
        assert_eq!(
            toast_copy(&ToastCopy {
                uninstall: true,
                scope: Scope::Project,
                project_name: Some("演示"),
                ..toast_copy_sample()
            }),
            "my-skill 已从项目 演示 移除"
        );
        assert_eq!(
            toast_copy(&ToastCopy {
                uninstall: true,
                failure: Some("占用中"),
                ..toast_copy_sample()
            }),
            "my-skill 从用户目录卸载失败：占用中"
        );
        assert_eq!(
            toast_copy(&ToastCopy {
                uninstall: true,
                scope: Scope::Project,
                project_name: Some("演示"),
                failure: Some("占用中"),
                ..toast_copy_sample()
            }),
            "my-skill 从项目 演示 卸载失败：占用中"
        );
    }

    #[test]
    fn overall_toast_uses_only_emitted_backup_directories() {
        let lines = vec![
            (
                true,
                format!("{EMIT_BACKUP_PREFIX}/user dir/backup/codex/one"),
            ),
            (false, format!("{EMIT_BACKUP_PREFIX}invalid")),
            (
                true,
                format!("{EMIT_BACKUP_PREFIX}/user dir/backup/codex/two"),
            ),
        ];
        let copy = toast_copy_sample();
        assert_eq!(
            super::toast_copy_with_output(&copy, &lines),
            format!(
                "{}，旧版本已备份到 /user dir/backup/codex/one、/user dir/backup/codex/two",
                toast_copy(&copy)
            )
        );
        assert_eq!(super::toast_copy_with_output(&copy, &[]), toast_copy(&copy));
        let project = ToastCopy {
            scope: Scope::Project,
            project_name: Some("P"),
            switch_hint: true,
            ..toast_copy_sample()
        };
        let emitted = [(
            true,
            format!("{EMIT_BACKUP_PREFIX}/project/.forge/backup/agy/batch"),
        )];
        assert!(
            super::toast_copy_with_output(&project, &emitted)
                .ends_with("，旧版本已备份到 /project/.forge/backup/agy/batch，点击切换到该项目")
        );
    }

    #[test]
    fn toast_copy_appends_details_then_switch_hint() {
        let base = toast_copy_sample();
        assert_eq!(
            toast_copy(&ToastCopy {
                backed_up: true,
                host_hint: true,
                mcp_skipped: true,
                ..toast_copy_sample()
            }),
            format!(
                "{}，旧版本已备份到用户目录下的 backup，需在该项目中放行 MCP，MCP 需手工登记",
                toast_copy(&base)
            )
        );
        let project_toast = toast_copy(&ToastCopy {
            scope: Scope::Project,
            project_name: Some("其他项目"),
            ..toast_copy_sample()
        });
        assert_eq!(
            toast_copy(&ToastCopy {
                scope: Scope::Project,
                project_name: Some("其他项目"),
                switch_hint: true,
                ..toast_copy_sample()
            }),
            format!("{project_toast}，点击切换到该项目")
        );
    }

    #[test]
    fn emit_prefix_and_host_hint_derive_from_emit_stream() {
        let lines = vec![
            (true, format!("{EMIT_BACKUP_PREFIX}C:/backup")),
            (true, "需在该项目中放行 MCP".to_string()),
            (false, "MCP 登记跳过：无写权限".to_string()),
        ];
        assert!(emit_has_prefix(&lines, EMIT_BACKUP_PREFIX));
        assert!(emit_has_prefix(&lines, EMIT_MCP_SKIP_PREFIX));
        assert!(!emit_has_prefix(&[], EMIT_BACKUP_PREFIX));
        let hints = [
            (HintScope::Always, "提示甲"),
            (HintScope::ProjectOnly, "提示乙"),
        ];
        assert!(emit_host_hint(
            &[(true, "提示甲".to_string())],
            &hints,
            Scope::User
        ));
        assert!(!emit_host_hint(
            &[(true, "提示乙".to_string())],
            &hints,
            Scope::User
        ));
        assert!(emit_host_hint(
            &[(true, "提示乙".to_string())],
            &hints,
            Scope::Project
        ));
        assert!(!emit_host_hint(
            &[(true, "写入完成".to_string())],
            &hints,
            Scope::Project
        ));
    }

    #[test]
    fn hook_entry_status_maps_read_results() {
        assert_eq!(hook_entry_status(&Ok(true)), Installed);
        assert_eq!(hook_entry_status(&Ok(false)), Missing);
        assert_eq!(hook_entry_status(&Err("读盘失败".to_string())), Unknown);
    }

    #[test]
    fn mcp_entry_status_maps_registration_reads() {
        use forge_agents::{McpRegistered, McpRegisteredEntry, ViewStatus};
        let entry = || McpRegisteredEntry {
            command: Some("forge".to_string()),
            forge_home: None,
        };
        let read = |registered| mcp_entry_status(&registered, &ViewStatus::Ready);
        assert_eq!(read(Ok(McpRegistered::Registered(entry()))), Installed);
        assert_eq!(read(Ok(McpRegistered::Stale(entry()))), Stale);
        assert!(super::level_installed(&Stale));
        assert_eq!(read(Ok(McpRegistered::RegistryForm)), Installed);
        assert_eq!(read(Ok(McpRegistered::Absent)), Missing);
        assert_eq!(
            read(Ok(McpRegistered::Invalid("无法解析".to_string()))),
            Unknown
        );
        assert_eq!(read(Err("无法读取".to_string())), Unknown);
        let unavailable = mcp_entry_status(
            &Ok(McpRegistered::Registered(entry())),
            &ViewStatus::Unavailable("读盘失败".to_string()),
        );
        assert_eq!(unavailable, Unknown);
    }

    #[test]
    fn effective_prefers_installed_project_level() {
        assert_eq!(
            merge_status(MergeInput::Effective, Missing, Some(Installed)),
            MergedStatus::Level(Installed)
        );
        assert_eq!(
            merge_status(MergeInput::Effective, Missing, Some(Stale)),
            MergedStatus::Level(Stale)
        );
        assert_eq!(
            merge_status(MergeInput::Effective, Missing, Some(Unknown)),
            MergedStatus::Level(Unknown)
        );
    }

    #[test]
    fn effective_falls_back_to_user_level_when_project_not_installed() {
        assert_eq!(
            merge_status(MergeInput::Effective, Installed, Some(Missing)),
            MergedStatus::Level(Installed)
        );
        assert_eq!(
            merge_status(MergeInput::Effective, Installed, None),
            MergedStatus::Level(Installed)
        );
    }

    #[test]
    fn effective_reports_missing_when_neither_level_installed() {
        assert_eq!(
            merge_status(MergeInput::Effective, Missing, Some(Missing)),
            MergedStatus::Level(Missing)
        );
        assert_eq!(
            merge_status(MergeInput::Effective, Missing, None),
            MergedStatus::Level(Missing)
        );
    }

    #[test]
    fn effective_without_project_root_shows_user_level() {
        assert_eq!(
            merge_status(MergeInput::Effective, Installed, None),
            MergedStatus::Level(Installed)
        );
    }

    #[test]
    fn user_level_ignores_project_level() {
        assert_eq!(
            merge_status(MergeInput::UserLevel, Missing, Some(Installed)),
            MergedStatus::Level(Missing)
        );
    }

    #[test]
    fn project_level_shows_user_badge_when_user_installed_project_missing() {
        assert_eq!(
            merge_status(MergeInput::ProjectLevel, Installed, Some(Missing)),
            MergedStatus::UserBadge
        );
    }

    #[test]
    fn project_level_reports_missing_when_both_levels_missing() {
        assert_eq!(
            merge_status(MergeInput::ProjectLevel, Missing, Some(Missing)),
            MergedStatus::Level(Missing)
        );
        assert_eq!(
            merge_status(MergeInput::ProjectLevel, Missing, None),
            MergedStatus::Level(Missing)
        );
    }

    #[test]
    fn target_path_resolves_under_given_root() {
        use super::{CapabilityKind, install_target_path, install_target_rows};
        use forge_agents::{AGENTS, Scope};
        use std::path::Path;
        let root = Path::new("R");
        let skill = install_target_path(CapabilityKind::Skill, 0, Scope::User, root);
        let expert = install_target_path(CapabilityKind::Expert, 0, Scope::User, root);
        assert!(skill.starts_with(root));
        assert!(expert.starts_with(root));
        assert_ne!(skill, expert, "技能 skill_dir 与专家 agents_dir 是不同落点");
        let project = install_target_path(CapabilityKind::Skill, 0, Scope::Project, root);
        assert!(project.starts_with(root));
        let project_differs_from_user = (0..AGENTS.len()).any(|agent_ix| {
            install_target_path(CapabilityKind::Skill, agent_ix, Scope::Project, root)
                != install_target_path(CapabilityKind::Skill, agent_ix, Scope::User, root)
        });
        assert!(
            project_differs_from_user,
            "至少一个 Agent 的项目级 skill_dir 与用户级不同"
        );
        let rows = install_target_rows(CapabilityKind::Skill, Scope::User, root);
        assert_eq!(rows.len(), AGENTS.len());
        assert!(
            rows.iter()
                .all(|(name, path)| !name.is_empty() && path.starts_with(root))
        );
    }

    #[test]
    fn scan_external_two_level_separates_scopes_excludes_custom_and_filters_empty_or_tmp() {
        use super::{ExternalEntry, scan_external_two_level};
        use forge_agents::{AGENTS, CapabilityKind, SKILLS, Scope, agents_dir, expert_file};
        use std::fs;
        use std::path::Path;
        use tempfile::tempdir;

        fn write_skill(root: &Path, name: &str) {
            let dir = root.join(name);
            fs::create_dir_all(&dir).expect("mkdir skill");
            fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\n---\n"))
                .expect("write SKILL.md");
        }

        let home = tempdir().expect("forge_home");
        let user_root = tempdir().expect("user_root");
        let project_root = tempdir().expect("project_root");

        write_skill(
            &home.path().join("capabilities").join("skills"),
            "my-custom-skill",
        );
        let custom_expert = home
            .path()
            .join("capabilities")
            .join("experts")
            .join("my-custom-expert.md");
        fs::create_dir_all(custom_expert.parent().expect("experts dir")).expect("mkdir experts");
        fs::write(&custom_expert, "---\nname: my-custom-expert\n---\n").expect("write custom");

        let agent = AGENTS[0];
        let def = agent.definition();
        let user_skill_dir = def
            .install
            .layout(Scope::User)
            .skill_dir
            .resolve(user_root.path());
        write_skill(&user_skill_dir, "ext-user-skill");
        fs::create_dir_all(user_skill_dir.join("empty-skill")).expect("mkdir empty skill");
        write_skill(&user_skill_dir, ".tmp-skill");
        write_skill(&user_skill_dir, ".bak-skill");
        write_skill(&user_skill_dir, "my-custom-skill");
        write_skill(&user_skill_dir, SKILLS[0].0);

        let proj_skill_dir = def
            .install
            .layout(Scope::Project)
            .skill_dir
            .resolve(project_root.path());
        write_skill(&proj_skill_dir, "ext-proj-skill");

        let user_agents = agents_dir(def, Scope::User, user_root.path());
        fs::create_dir_all(&user_agents).expect("mkdir user agents");
        let ext = def.install.expert_file.extension;
        for name in [
            "ext-user-expert",
            ".tmp-expert",
            ".bak-expert",
            "my-custom-expert",
        ] {
            fs::write(user_agents.join(format!("{name}.{ext}")), "# expert").expect("write expert");
        }

        let scan =
            scan_external_two_level(home.path(), user_root.path(), Some(project_root.path()));
        assert_eq!(scan.custom_error, None);
        assert_eq!(
            scan.user,
            vec![
                ExternalEntry {
                    kind: CapabilityKind::Skill,
                    name: "ext-user-skill".to_owned(),
                    agent,
                    scope: Scope::User,
                    path: user_skill_dir.join("ext-user-skill"),
                },
                ExternalEntry {
                    kind: CapabilityKind::Expert,
                    name: "ext-user-expert".to_owned(),
                    agent,
                    scope: Scope::User,
                    path: expert_file(def, &user_agents, "ext-user-expert"),
                },
            ]
        );
        assert_eq!(
            scan.project,
            Some(vec![ExternalEntry {
                kind: CapabilityKind::Skill,
                name: "ext-proj-skill".to_owned(),
                agent,
                scope: Scope::Project,
                path: proj_skill_dir.join("ext-proj-skill"),
            }])
        );

        let no_proj = scan_external_two_level(home.path(), user_root.path(), None);
        assert_eq!(no_proj.project, None);
    }
}

#[cfg(test)]
mod integration_scan_tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use forge_agents::{AGENTS, Agent};
    use tempfile::tempdir;

    use super::{
        CellState, IntegrationKind, IntegrationOrigin, StatusFilter, filter_integration_rows,
        scan_integration_rows, two_scope_placements,
    };

    fn seed_codex_externals(user_root: &Path, proj_root: &Path) {
        let codex_def = Agent::Codex.definition();
        let ext_skill = codex_def
            .install
            .user
            .skill_dir
            .resolve(user_root)
            .join("ext-skill");
        fs::create_dir_all(&ext_skill).expect("ext skill dir");
        fs::write(ext_skill.join("SKILL.md"), "---\nname: ext-skill\n---\n").expect("ext skill");

        let user_hooks = codex_def.install.user.hooks_file.resolve(user_root);
        fs::create_dir_all(user_hooks.parent().expect("parent")).expect("hooks parent");
        fs::write(
            &user_hooks,
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo ext-hook"}]}]}}"#,
        )
        .expect("ext hook");

        let proj_mcp = proj_root.join(".codex").join("config.toml");
        fs::create_dir_all(proj_mcp.parent().expect("parent")).expect("mcp parent");
        fs::write(
            &proj_mcp,
            "[mcp_servers.ext_srv]\ncommand = \"npx\"\nargs = [\"-y\", \"srv\"]\n",
        )
        .expect("ext mcp");
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "集成扫描用例同时锚定四类来源、筛选与无项目落点"
    )]
    fn integration_rows_include_all_four_kinds_and_filter_pending_excludes_external() {
        let home = tempdir().expect("home");
        let user_root = tempdir().expect("user");
        let proj_root = tempdir().expect("project");
        let codex_ix = AGENTS
            .iter()
            .position(|a| *a == Agent::Codex)
            .expect("codex");
        let codex_def = Agent::Codex.definition();
        seed_codex_externals(user_root.path(), proj_root.path());

        forge_agents::capabilities::create_skill(home.path(), "my-custom").expect("create skill");
        forge_agents::capabilities::save_skill(
            home.path(),
            "my-custom",
            &std::collections::BTreeMap::from([(
                PathBuf::from("SKILL.md"),
                b"---\nname: my-custom\ndescription: custom\n---\nbody\n".to_vec(),
            )]),
        )
        .expect("save skill");
        forge_agents::capabilities::record_rendered(
            home.path(),
            forge_agents::CapabilityKind::Skill,
            "my-custom",
            Agent::Codex,
            forge_agents::Scope::User,
            user_root.path(),
        )
        .expect("record rendered");
        forge_agents::capabilities::set_enabled(
            home.path(),
            forge_agents::CapabilityKind::Skill,
            "my-custom",
            false,
        )
        .expect("disable skill");
        let foreign_skill = codex_def
            .install
            .user
            .skill_dir
            .resolve(user_root.path())
            .join("my-custom");
        fs::create_dir_all(&foreign_skill).expect("foreign skill dir");
        fs::write(foreign_skill.join("SKILL.md"), "modified by user").expect("foreign skill");

        let snap = scan_integration_rows(
            codex_ix,
            home.path(),
            user_root.path(),
            Some(proj_root.path()),
            None,
        );
        assert!(
            snap.rows
                .iter()
                .any(|r| r.kind == IntegrationKind::Skill && r.origin == IntegrationOrigin::Builtin)
        );
        assert!(
            snap.rows.iter().any(
                |r| r.kind == IntegrationKind::Expert && r.origin == IntegrationOrigin::Builtin
            )
        );
        assert!(
            snap.rows
                .iter()
                .any(|r| r.kind == IntegrationKind::Hook && r.origin == IntegrationOrigin::Builtin)
        );
        assert!(
            snap.rows
                .iter()
                .any(|r| r.kind == IntegrationKind::Mcp && r.origin == IntegrationOrigin::Builtin)
        );
        assert!(snap.rows.iter().any(|r| r.kind == IntegrationKind::Skill
            && r.origin == IntegrationOrigin::External
            && r.name == "ext-skill"));
        assert!(
            snap.rows.iter().any(|r| r.kind == IntegrationKind::Hook
                && r.origin == IntegrationOrigin::External)
        );
        assert!(snap.rows.iter().any(|r| r.kind == IntegrationKind::Mcp
            && r.origin == IntegrationOrigin::External
            && r.name == "ext_srv"));

        let pending = filter_integration_rows(&snap.rows, StatusFilter::Pending, "");
        assert!(pending.iter().any(|r| r.name == "my-custom"));
        assert!(
            pending
                .iter()
                .all(|r| r.origin != IntegrationOrigin::External)
        );
        let installed = filter_integration_rows(&snap.rows, StatusFilter::Installed, "");
        assert!(
            installed
                .iter()
                .all(|r| r.origin != IntegrationOrigin::External)
        );

        let no_proj = scan_integration_rows(codex_ix, home.path(), user_root.path(), None, None);
        assert!(
            no_proj
                .rows
                .iter()
                .filter(|r| r.origin != IntegrationOrigin::AppBuiltin)
                .all(|r| {
                    r.write_scope_cell(forge_agents::Scope::Project)
                        .is_some_and(|cell| cell.state == CellState::NoProject)
                })
        );
    }

    #[test]
    fn can_adopt_only_matches_external_skills_and_experts() {
        use crate::catalog::{IntegrationRow, ScopeCell};
        let row = |kind, origin| IntegrationRow {
            kind,
            origin,
            name: "x".to_owned(),
            summary: String::new(),
            description: String::new(),
            source_label: (origin).label().to_owned(),
            source_detail: (origin).label().to_owned(),
            placements: two_scope_placements(
                ScopeCell {
                    state: CellState::External,
                    path: None,
                    rel_path: None,
                },
                ScopeCell::absent(),
            ),
            detail: crate::catalog::IntegrationRowDetail::Description,
            hook_entry: None,
        };
        assert!(row(IntegrationKind::Skill, IntegrationOrigin::External).can_adopt());
        assert!(row(IntegrationKind::Expert, IntegrationOrigin::External).can_adopt());
        assert!(!row(IntegrationKind::Hook, IntegrationOrigin::External).can_adopt());
        assert!(!row(IntegrationKind::Mcp, IntegrationOrigin::External).can_adopt());
        assert!(!row(IntegrationKind::Skill, IntegrationOrigin::Builtin).can_adopt());
        assert!(!row(IntegrationKind::Expert, IntegrationOrigin::Custom).can_adopt());
    }

    #[test]
    fn validate_adopt_name_rejects_empty_invalid_builtin_and_custom_duplicates() {
        use crate::catalog::import;
        let mut custom = std::collections::BTreeSet::new();
        custom.insert("existing-custom".to_owned());

        assert_eq!(import::validate_adopt_name(&custom, "valid-name-1"), Ok(()));
        assert!(
            import::validate_adopt_name(&custom, "")
                .unwrap_err()
                .contains("不能为空")
        );
        assert!(
            import::validate_adopt_name(&custom, "Bad_Name")
                .unwrap_err()
                .contains("小写字母")
        );
        assert!(
            import::validate_adopt_name(&custom, "existing-custom")
                .unwrap_err()
                .contains("正本中已存在同名")
        );
        if let Some((builtin_name, _)) = forge_agents::SKILLS.first() {
            assert!(
                import::validate_adopt_name(&custom, builtin_name)
                    .unwrap_err()
                    .contains("内置条目重名")
            );
        }
    }
    use forge_agents::{BuiltinItem, BuiltinKind, BuiltinOrigin};

    use super::{
        IntegrationPlacement, IntegrationRow, NameConflictSource, NameConflictTarget,
        PlacementScope, ScopeCell, probe_builtin,
    };

    fn builtin_item(name: &str, kind: BuiltinKind, path: Option<&Path>) -> BuiltinItem {
        BuiltinItem {
            kind,
            origin: if path.is_some() {
                BuiltinOrigin::System
            } else {
                BuiltinOrigin::Compiled
            },
            name: name.to_owned(),
            summary: "首句简介".to_owned(),
            description: "首句简介。完整描述".to_owned(),
            path: path.map(Path::to_path_buf),
            plugin: None,
            version: None,
            disabled: false,
        }
    }

    fn write_row(origin: IntegrationOrigin, user: ScopeCell, project: ScopeCell) -> IntegrationRow {
        IntegrationRow {
            kind: IntegrationKind::Skill,
            origin,
            name: "demo".to_owned(),
            summary: "demo".to_owned(),
            description: String::new(),
            source_label: origin.source_label("Codex"),
            source_detail: origin.source_label("Codex"),
            detail: crate::catalog::IntegrationRowDetail::Description,
            hook_entry: None,
            placements: vec![
                IntegrationPlacement {
                    scope: PlacementScope::User,
                    cell: user,
                },
                IntegrationPlacement {
                    scope: PlacementScope::Project,
                    cell: project,
                },
            ],
        }
    }

    fn builtin_row_fixture(path: Option<&Path>) -> IntegrationRow {
        let user_root = tempdir().expect("user root");
        let row = super::builtin_row(
            &builtin_item("worker", BuiltinKind::Subagent, path),
            "Codex",
            user_root.path(),
            &[],
        );
        drop(user_root);
        row
    }

    #[test]
    fn placement_scope_separates_readonly_builtin_from_write_scopes() {
        assert_eq!(
            PlacementScope::User.write_scope(),
            Some(forge_agents::Scope::User)
        );
        assert_eq!(
            PlacementScope::Project.write_scope(),
            Some(forge_agents::Scope::Project)
        );
        assert_eq!(PlacementScope::Builtin.write_scope(), None);
    }

    #[test]
    fn write_rows_carry_user_then_project_cells() {
        let row = write_row(
            IntegrationOrigin::Custom,
            ScopeCell::absent(),
            ScopeCell::no_project(),
        );
        assert_eq!(
            row.write_scope_cell(forge_agents::Scope::User),
            Some(&ScopeCell::absent())
        );
        assert_eq!(
            row.write_scope_cell(forge_agents::Scope::Project),
            Some(&ScopeCell::no_project())
        );
        assert_eq!(row.cell(PlacementScope::Builtin), None);
        assert_eq!(
            row.placements
                .iter()
                .map(|placement| placement.scope)
                .collect::<Vec<_>>(),
            vec![PlacementScope::User, PlacementScope::Project]
        );
    }

    #[test]
    fn app_builtin_rows_carry_readonly_placement_summary_and_source_words() {
        let row = builtin_row_fixture(None);
        assert_eq!(row.origin, IntegrationOrigin::AppBuiltin);
        assert_eq!(row.kind, IntegrationKind::Subagent);
        assert_eq!(row.kind.label(), "子代理");
        assert_eq!(row.source_label, "Codex内置");
        assert_eq!(row.source_detail, "编译内置");
        assert_eq!(row.summary, "首句简介");
        assert_eq!(row.description, "首句简介。完整描述");
        assert_eq!(
            row.cell(PlacementScope::Builtin).map(|cell| &cell.state),
            Some(&CellState::AppBuiltin)
        );
        let cell = row.cell(PlacementScope::Builtin).expect("builtin cell");
        assert_eq!(cell.path, None);
        assert_eq!(cell.rel_path, None);
        assert_eq!(row.write_scope_cell(forge_agents::Scope::User), None);
        assert_eq!(row.write_scope_cell(forge_agents::Scope::Project), None);
    }

    fn seed_builtin_conflict_fixture(
        user_root: &Path,
        project_root: &Path,
    ) -> (PathBuf, PathBuf, PathBuf) {
        let def = Agent::Codex.definition();
        let system_skill = user_root
            .join(".codex")
            .join("skills")
            .join(".system")
            .join("conflict-skill");
        fs::create_dir_all(&system_skill).expect("system skill dir");
        fs::write(
            system_skill.join("SKILL.md"),
            "---\ndescription: system\n---\n",
        )
        .expect("system skill");

        let project_system_skill = user_root
            .join(".codex")
            .join("skills")
            .join(".system")
            .join("project-conflict-skill");
        fs::create_dir_all(&project_system_skill).expect("project system skill dir");
        fs::write(
            project_system_skill.join("SKILL.md"),
            "---\ndescription: system\n---\n",
        )
        .expect("project system skill");

        let user_skill = def
            .install
            .user
            .skill_dir
            .resolve(user_root)
            .join("conflict-skill");
        fs::create_dir_all(&user_skill).expect("user skill dir");
        fs::write(
            user_skill.join("SKILL.md"),
            "---\nname: conflict-skill\n---\n",
        )
        .expect("user external skill");

        let project_skill = def
            .install
            .project
            .skill_dir
            .resolve(project_root)
            .join("project-conflict-skill");
        fs::create_dir_all(&project_skill).expect("project skill dir");
        fs::write(
            project_skill.join("SKILL.md"),
            "---\nname: project-conflict-skill\n---\n",
        )
        .expect("project external skill");

        let user_agents = forge_agents::agents_dir(def, forge_agents::Scope::User, user_root);
        let expert_path = forge_agents::expert_file(def, &user_agents, "worker");
        fs::create_dir_all(expert_path.parent().expect("expert parent")).expect("expert dir");
        fs::write(&expert_path, "---\nname: worker\n---\n").expect("external expert");
        (user_skill, project_skill, expert_path)
    }

    #[test]
    fn builtin_rows_conflict_only_with_existing_same_kind_rows() {
        let home = tempdir().expect("home");
        let user_root = tempdir().expect("user");
        let proj_root = tempdir().expect("project");
        let codex_ix = AGENTS
            .iter()
            .position(|agent| *agent == Agent::Codex)
            .expect("codex");
        let (user_skill, project_skill, expert_path) =
            seed_builtin_conflict_fixture(user_root.path(), proj_root.path());

        let snap = scan_integration_rows(
            codex_ix,
            home.path(),
            user_root.path(),
            Some(proj_root.path()),
            None,
        );

        let skill_row = snap
            .rows
            .iter()
            .find(|row| {
                row.origin == IntegrationOrigin::AppBuiltin
                    && row.kind == IntegrationKind::Skill
                    && row.name == "conflict-skill"
            })
            .expect("system skill row");
        let user_cell = skill_row
            .cell(PlacementScope::User)
            .expect("user conflict cell");
        let CellState::NameConflict { source } = &user_cell.state else {
            panic!("user placement must report a name conflict");
        };
        assert_eq!(source.to_string(), "外部");
        assert_eq!(source.target.kind, IntegrationKind::Skill);
        assert_eq!(source.target.origin, IntegrationOrigin::External);
        assert_eq!(source.target.name, "conflict-skill");
        assert_eq!(user_cell.path, Some(user_skill));

        let project_skill_row = snap
            .rows
            .iter()
            .find(|row| {
                row.origin == IntegrationOrigin::AppBuiltin
                    && row.kind == IntegrationKind::Skill
                    && row.name == "project-conflict-skill"
            })
            .expect("project system skill row");
        let project_cell = project_skill_row
            .cell(PlacementScope::Project)
            .expect("project skill row must have a conflict placement");
        let CellState::NameConflict { source } = &project_cell.state else {
            panic!("project placement must report a name conflict");
        };
        assert_eq!(source.to_string(), "外部");
        assert_eq!(source.target.kind, IntegrationKind::Skill);
        assert_eq!(source.target.origin, IntegrationOrigin::External);
        assert_eq!(source.target.name, "project-conflict-skill");
        assert_eq!(project_cell.path, Some(project_skill));

        let worker_row = snap
            .rows
            .iter()
            .find(|row| {
                row.origin == IntegrationOrigin::AppBuiltin
                    && row.kind == IntegrationKind::Subagent
                    && row.name == "worker"
            })
            .expect("static subagent row");
        let expert_cell = worker_row
            .cell(PlacementScope::User)
            .expect("expert conflict cell");
        let CellState::NameConflict { source } = &expert_cell.state else {
            panic!("expert placement must report a name conflict");
        };
        assert_eq!(source.to_string(), "外部");
        assert_eq!(source.target.kind, IntegrationKind::Expert);
        assert_eq!(source.target.origin, IntegrationOrigin::External);
        assert_eq!(source.target.name, "worker");
        assert_eq!(expert_cell.path, Some(expert_path));
    }

    #[test]
    fn builtin_rows_ignore_missing_managed_targets() {
        let user_root = tempdir().expect("user root");
        let system_skill = user_root
            .path()
            .join(".codex")
            .join("skills")
            .join(".system")
            .join("demo");
        fs::create_dir_all(&system_skill).expect("system skill dir");
        fs::write(
            system_skill.join("SKILL.md"),
            "---\ndescription: system\n---\n",
        )
        .expect("system skill");
        let mut rows = vec![write_row(
            IntegrationOrigin::Builtin,
            ScopeCell {
                state: CellState::Status(forge_agents::EntryStatus::Missing),
                path: Some(user_root.path().join("missing").join("SKILL.md")),
                rel_path: Some("missing/SKILL.md".to_owned()),
            },
            ScopeCell::absent(),
        )];
        super::collect_builtin_rows(Agent::Codex.definition(), user_root.path(), &mut rows);

        let row = rows
            .iter()
            .find(|row| {
                row.origin == IntegrationOrigin::AppBuiltin
                    && row.kind == IntegrationKind::Skill
                    && row.name == "demo"
            })
            .expect("system skill row");
        assert_eq!(row.placements.len(), 1);
        assert_eq!(
            row.cell(PlacementScope::User),
            None,
            "a missing managed row must not add a conflict placement"
        );
    }

    #[test]
    fn builtin_conflict_targets_carry_managed_identity() {
        let user_root = tempdir().expect("user root");
        let system_skill = user_root
            .path()
            .join(".codex")
            .join("skills")
            .join(".system")
            .join("demo");
        fs::create_dir_all(&system_skill).expect("system skill dir");
        fs::write(
            system_skill.join("SKILL.md"),
            "---\ndescription: system\n---\n",
        )
        .expect("system skill");
        let managed_path = user_root.path().join("managed").join("SKILL.md");
        fs::create_dir_all(managed_path.parent().expect("managed parent")).expect("managed dir");
        fs::write(&managed_path, "---\ndescription: managed\n---\n").expect("managed skill");
        let mut rows = vec![write_row(
            IntegrationOrigin::Builtin,
            ScopeCell {
                state: CellState::Status(forge_agents::EntryStatus::Installed),
                path: Some(managed_path.clone()),
                rel_path: Some("managed/SKILL.md".to_owned()),
            },
            ScopeCell::absent(),
        )];
        super::collect_builtin_rows(Agent::Codex.definition(), user_root.path(), &mut rows);

        let row = rows
            .iter()
            .find(|row| {
                row.origin == IntegrationOrigin::AppBuiltin
                    && row.kind == IntegrationKind::Skill
                    && row.name == "demo"
            })
            .expect("system skill row");
        let cell = row.cell(PlacementScope::User).expect("user conflict cell");
        let CellState::NameConflict { source } = &cell.state else {
            panic!("installed managed row must report a name conflict");
        };
        assert_eq!(source.to_string(), "Forge 内置");
        assert_eq!(source.target.kind, IntegrationKind::Skill);
        assert_eq!(source.target.origin, IntegrationOrigin::Builtin);
        assert_eq!(source.target.name, "demo");
        assert_eq!(cell.path, Some(managed_path));
    }

    #[test]
    fn builtin_placement_puts_conflict_cells_immediately_after() {
        let user_root = tempdir().expect("user root");
        let conflicts = vec![
            IntegrationPlacement {
                scope: PlacementScope::User,
                cell: ScopeCell {
                    state: CellState::NameConflict {
                        source: NameConflictSource {
                            label: "外部专家".to_owned(),
                            target: NameConflictTarget {
                                kind: IntegrationKind::Expert,
                                origin: IntegrationOrigin::External,
                                name: "worker".to_owned(),
                            },
                        },
                    },
                    path: None,
                    rel_path: None,
                },
            },
            IntegrationPlacement {
                scope: PlacementScope::Project,
                cell: ScopeCell {
                    state: CellState::NameConflict {
                        source: NameConflictSource {
                            label: "外部专家".to_owned(),
                            target: NameConflictTarget {
                                kind: IntegrationKind::Expert,
                                origin: IntegrationOrigin::External,
                                name: "worker".to_owned(),
                            },
                        },
                    },
                    path: None,
                    rel_path: None,
                },
            },
        ];
        let row = super::builtin_row(
            &builtin_item("worker", BuiltinKind::Subagent, None),
            "Codex",
            user_root.path(),
            &conflicts,
        );
        assert_eq!(
            row.placements
                .iter()
                .map(|placement| placement.scope)
                .collect::<Vec<_>>(),
            vec![
                PlacementScope::Builtin,
                PlacementScope::User,
                PlacementScope::Project
            ]
        );
        assert!(matches!(
            row.placements[1].cell.state,
            CellState::NameConflict { .. }
        ));
        assert!(matches!(
            row.placements[2].cell.state,
            CellState::NameConflict { .. }
        ));
    }

    #[test]
    fn status_and_search_filter_app_builtin_by_source_detail() {
        let row = builtin_row_fixture(None);
        assert!(!StatusFilter::Pending.matches_row(&row));
        assert!(!StatusFilter::Installed.matches_row(&row));
        assert!(StatusFilter::AppBuiltin.matches_row(&row));
        assert_eq!(
            filter_integration_rows(&[row], StatusFilter::All, "编译内置").len(),
            1
        );
    }

    #[test]
    fn status_filter_labels_hide_app_builtin_without_builtin_source() {
        assert_eq!(
            StatusFilter::labels(None),
            vec!["全部".to_owned(), "待处理".to_owned(), "已安装".to_owned()]
        );
        assert_eq!(
            StatusFilter::labels(Some("Codex")),
            vec![
                "全部".to_owned(),
                "待处理".to_owned(),
                "已安装".to_owned(),
                "Codex内置".to_owned()
            ]
        );
    }

    #[test]
    fn app_builtin_rows_are_not_batch_selectable() {
        let row = builtin_row_fixture(None);
        assert!(!row.is_batch_selectable());
        let write = write_row(
            IntegrationOrigin::Custom,
            ScopeCell {
                state: CellState::Status(forge_agents::EntryStatus::Missing),
                path: None,
                rel_path: None,
            },
            ScopeCell::no_project(),
        );
        assert!(write.is_batch_selectable());
    }

    #[test]
    fn file_backed_builtin_cells_have_absolute_and_user_relative_paths() {
        let root = tempdir().expect("root");
        let dir = root.path().join("system");
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("SKILL.md");
        fs::write(&path, "").expect("manifest");
        let row = super::builtin_row(
            &builtin_item("worker", BuiltinKind::Subagent, Some(&path)),
            "Codex",
            root.path(),
            &[],
        );
        let cell = row.cell(PlacementScope::Builtin).expect("builtin cell");
        assert_eq!(cell.path.as_deref(), Some(path.as_path()));
        assert_eq!(
            cell.rel_path.as_deref(),
            path.strip_prefix(root.path())
                .expect("relative")
                .to_str()
                .map(str::to_owned)
                .as_deref()
        );
    }

    #[test]
    fn builtin_groups_order_after_external_capabilities_and_before_external_hooks() {
        let home = tempdir().expect("home");
        let user_root = tempdir().expect("user");
        let proj_root = tempdir().expect("project");
        let codex_ix = AGENTS
            .iter()
            .position(|agent| *agent == Agent::Codex)
            .expect("codex");
        seed_codex_externals(user_root.path(), proj_root.path());
        let snap = scan_integration_rows(
            codex_ix,
            home.path(),
            user_root.path(),
            Some(proj_root.path()),
            None,
        );
        let last_external_capability = snap
            .rows
            .iter()
            .rposition(|row| {
                row.origin == IntegrationOrigin::External
                    && matches!(row.kind, IntegrationKind::Skill | IntegrationKind::Expert)
            })
            .expect("external capability");
        let first_builtin = snap
            .rows
            .iter()
            .position(|row| row.origin == IntegrationOrigin::AppBuiltin)
            .expect("app builtin");
        let first_external_hook = snap
            .rows
            .iter()
            .position(|row| {
                row.kind == IntegrationKind::Hook && row.origin == IntegrationOrigin::External
            })
            .expect("external hook");
        let first_external_mcp = snap
            .rows
            .iter()
            .position(|row| {
                row.kind == IntegrationKind::Mcp && row.origin == IntegrationOrigin::External
            })
            .expect("external mcp");
        assert!(last_external_capability < first_builtin);
        assert!(first_builtin < first_external_hook);
        assert!(first_builtin < first_external_mcp);
        let builtins = snap
            .rows
            .iter()
            .filter(|row| row.origin == IntegrationOrigin::AppBuiltin)
            .map(|row| (row.kind, row.name.clone()))
            .collect::<Vec<_>>();
        let first_subagent = builtins
            .iter()
            .position(|(kind, _)| *kind == IntegrationKind::Subagent)
            .expect("subagent");
        assert!(
            builtins[..first_subagent]
                .iter()
                .all(|(kind, _)| *kind == IntegrationKind::Skill)
        );
        let mut sorted = builtins.clone();
        sorted.sort();
        assert_eq!(builtins, sorted);
    }

    #[test]
    fn empty_builtin_sources_produce_no_app_builtin_rows() {
        let home = tempdir().expect("home");
        let user_root = tempdir().expect("user");
        let claude_ix = AGENTS
            .iter()
            .position(|agent| *agent == Agent::ClaudeCode)
            .expect("claude");
        let snap = scan_integration_rows(claude_ix, home.path(), user_root.path(), None, None);
        assert!(
            snap.rows
                .iter()
                .all(|row| row.origin != IntegrationOrigin::AppBuiltin)
        );
        assert_eq!(snap.builtin_panel, None);
    }

    #[test]
    fn disabled_plugin_builtin_rows_keep_their_path() {
        let root = tempdir().expect("root");
        let manifest = root
            .path()
            .join("plugin")
            .join("skills")
            .join("demo")
            .join("SKILL.md");
        fs::create_dir_all(manifest.parent().expect("skill dir")).expect("dir");
        fs::write(&manifest, "").expect("manifest");
        let row = super::builtin_row(
            &BuiltinItem {
                kind: BuiltinKind::Skill,
                origin: BuiltinOrigin::Plugin,
                name: "demo".to_owned(),
                summary: "首句简介".to_owned(),
                description: "首句简介。完整描述".to_owned(),
                path: Some(manifest.clone()),
                plugin: Some("fixture".to_owned()),
                version: None,
                disabled: true,
            },
            "Codex",
            root.path(),
            &[],
        );
        let cell = row.cell(PlacementScope::Builtin).expect("builtin cell");
        assert_eq!(cell.state, CellState::AppBuiltinDisabled);
        assert_eq!(cell.path.as_deref(), Some(manifest.as_path()));
        assert_eq!(
            cell.rel_path.as_deref(),
            manifest
                .strip_prefix(root.path())
                .expect("relative")
                .to_str()
        );
        assert!(!row.is_batch_selectable());
    }

    #[test]
    fn builtin_panel_names_each_failure_after_its_source() {
        let home = tempdir().expect("home");
        let user_root = tempdir().expect("user");
        let codex = user_root.path().join(".codex");
        fs::create_dir_all(codex.join("skills")).expect("skills dir");
        fs::write(codex.join("skills").join(".system"), "").expect("system dir as file");
        let broken = codex
            .join("plugins")
            .join("cache")
            .join("market")
            .join("broken")
            .join("1.0.0")
            .join(".codex-plugin");
        fs::create_dir_all(&broken).expect("broken plugin dir");
        fs::write(broken.join("plugin.json"), "{\"skills\": ").expect("corrupt manifest");
        let codex_ix = AGENTS
            .iter()
            .position(|agent| *agent == Agent::Codex)
            .expect("codex");
        let snap = scan_integration_rows(codex_ix, home.path(), user_root.path(), None, None);
        let panel = snap.builtin_panel.expect("builtin panel");
        assert_eq!(
            panel.header.as_deref(),
            Some("Codex内置 · 取证 0.180.0 · 2026-12-29")
        );
        assert_eq!(
            panel.warning.as_deref(),
            Some("插件 · broken：清单损坏；系统：目录读取失败")
        );
    }

    #[test]
    fn static_table_failure_is_attributed_to_compiled_source() {
        let root = tempdir().expect("root");
        let mut agent = *Agent::Codex.definition();
        agent.builtin.static_table = Some("[verified\n");
        let probe = probe_builtin(&agent, root.path());
        let panel = super::builtin_panel("Codex", &probe);
        assert_eq!(panel.header, None);
        assert_eq!(panel.warning.as_deref(), Some("编译内置：静态表解析失败"));
        assert_eq!(panel.plugin_versions, std::collections::BTreeMap::new());
    }
}
