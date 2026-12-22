//! 右栏默认态：项目配置五卡 L4（ui-usage §1.3）。产物目录经 `forge_dirs` 注册表解析；
//! MCP / Hook 条目经 `forge_agents::views` 单源取得（注册态与安装态由 views 判定），
//! 专家 / 技能条目为宿主目录枚举 + `catalog::description` frontmatter 读面。
//! 宿主按项目目录下宿主根目录存在性识别，只支持三宿主。只读装配，视图函数零 `Result`。

use std::fs;
use std::path::{Path, PathBuf};

use forge_agents::{
    AGENTS, Agent, AgentDefinition, HookEntryView, McpRegistered, McpTarget, McpView, Scope, views,
};
use forge_infra::forge_dirs::{DirParams, DirSources, registry, resolve};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, WeakEntity, div, px,
};

use crate::pages::project::overview::{OverviewEvent, OverviewPage};
use crate::theme::{KPI_HOVER_SURFACE, head_surface};

/// 产物目录展示的注册表键与短标签（architecture §2：注册表键逐项取 ResolvedDir）；
/// 带 localId 参数的键无法在无任务上下文解析，不入列。
const DIR_KEYS: &[(&str, &str)] = &[
    ("forge.home", "forge 根"),
    ("capabilities.home", "能力正本"),
    ("project.runtime_dir", "运行时数据"),
    ("project.docs_dir", "文档根"),
    ("project.probes_dir", "探针"),
    ("project.spikes_dir", "Spike"),
    ("project.tmp_dir", "临时区"),
    ("project.worktrees_dir", "Worktree"),
    ("spec.dir", "规格"),
    ("task_loop.runtime_dir", "任务循环"),
];

/// 路径列最宽 170px，超出省略（原型 `.cfg-path`）。
const CFG_PATH_MAX_WIDTH: f32 = 170.;

/// 无宿主产物空态（AC：项目无三宿主产物时四卡统一文案）。
const NO_HOST_TEXT: &str = "未识别到支持的宿主应用";

/// forge MCP 服务键名：与 forge-agents mcpjson::SERVICE 同源，该常量 pub(crate) 未导出，在此钉住。
const MCP_SERVICE: &str = "forge";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostKind {
    Expert,
    Skill,
    Mcp,
    Hook,
}

impl HostKind {
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Expert => "项目专家",
            Self::Skill => "项目技能",
            Self::Mcp => "MCP 服务",
            Self::Hook => "Hook",
        }
    }

    #[must_use]
    pub const fn empty_text(self) -> &'static str {
        match self {
            Self::Expert => "暂无项目专家",
            Self::Skill => "暂无项目技能",
            Self::Mcp => "未配置 MCP",
            Self::Hook => "未托管 Hook",
        }
    }

    #[must_use]
    pub const fn category(self) -> &'static str {
        match self {
            Self::Expert => "专家",
            Self::Skill => "技能",
            Self::Mcp => "MCP 服务",
            Self::Hook => "Hook",
        }
    }

    #[must_use]
    pub const fn id_stem(self) -> &'static str {
        match self {
            Self::Expert => "expert",
            Self::Skill => "skill",
            Self::Mcp => "mcp",
            Self::Hook => "hook",
        }
    }
}

/// 条目行 + 弹窗共用视图模型：`row_label` 为行首列（Hook 行为事件类型，其余为名称）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostItem {
    pub id: String,
    pub kind: HostKind,
    pub host: &'static str,
    pub row_label: String,
    pub name: String,
    pub desc: String,
    pub file: String,
    pub detail: String,
}

impl HostItem {
    #[must_use]
    pub fn dialog_title(&self) -> String {
        if self.kind == HostKind::Hook {
            format!("{} · {}", self.row_label, self.name)
        } else {
            self.name.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirRow {
    pub key: &'static str,
    pub label: &'static str,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigCard {
    pub kind: HostKind,
    pub source: String,
    pub items: Vec<HostItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectConfig {
    pub project_name: String,
    pub dirs: Vec<DirRow>,
    pub hosts_present: bool,
    pub cards: Vec<ConfigCard>,
}

impl ProjectConfig {
    #[must_use]
    pub fn find_item(&self, id: &str) -> Option<&HostItem> {
        self.cards
            .iter()
            .flat_map(|card| card.items.iter())
            .find(|item| item.id == id)
    }
}

/// 项目根（与决策文档根同一落点）：宿主产物与 forge_dirs project 侧均锚在此。
#[must_use]
pub fn project_root() -> PathBuf {
    crate::catalog::forge_home().join("project")
}

#[must_use]
pub fn load_project_config(
    forge_home: &Path,
    root: &Path,
    project_key: &str,
    project_name: &str,
) -> ProjectConfig {
    let kinds = [
        HostKind::Expert,
        HostKind::Skill,
        HostKind::Mcp,
        HostKind::Hook,
    ];
    let cards: Vec<ConfigCard> = kinds
        .iter()
        .map(|&kind| ConfigCard {
            kind,
            source: card_source(kind, root),
            items: match kind {
                HostKind::Expert => expert_items(root),
                HostKind::Skill => skill_items(root),
                HostKind::Mcp => mcp_items(root),
                HostKind::Hook => hook_items(root),
            },
        })
        .collect();
    ProjectConfig {
        project_name: project_name.to_owned(),
        dirs: load_dirs(forge_home, root, project_key),
        hosts_present: AGENTS
            .iter()
            .any(|agent| host_present(agent.definition(), root)),
        cards,
    }
}

#[must_use]
fn card_source(kind: HostKind, root: &Path) -> String {
    let sources: Vec<&str> = AGENTS
        .iter()
        .filter(|agent| host_present(agent.definition(), root))
        .map(|agent| {
            let layout = &agent.definition().install.project;
            match kind {
                HostKind::Expert => layout.agents_dir.0,
                HostKind::Skill => layout.skill_dir.0,
                HostKind::Mcp => layout.mcp_file.map_or("—", |rel| rel.0),
                HostKind::Hook => layout.hooks_file.0,
            }
        })
        .collect();
    if sources.is_empty() {
        "—".to_owned()
    } else {
        sources.join(" · ")
    }
}

fn load_dirs(forge_home: &Path, root: &Path, project_key: &str) -> Vec<DirRow> {
    let sources = DirSources {
        forge_home: forge_home.to_path_buf(),
        workspace_root: root.to_path_buf(),
        project_root: root.to_path_buf(),
    };
    let mut params = DirParams::new();
    params.insert("slug".to_owned(), project_key.to_owned());
    let Ok(resolved) = resolve(&registry(), &sources, &params) else {
        return Vec::new();
    };
    DIR_KEYS
        .iter()
        .filter_map(|(key, label)| {
            let dir = resolved.get(key)?.dir.as_ref()?;
            Some(DirRow {
                key,
                label,
                path: display_path(dir, root, forge_home),
            })
        })
        .collect()
}

#[must_use]
fn display_path(dir: &Path, root: &Path, forge_home: &Path) -> String {
    match dir
        .strip_prefix(root)
        .or_else(|_| dir.strip_prefix(forge_home))
    {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.to_string_lossy().replace('\\', "/"),
        Ok(_) => ".".to_owned(),
        Err(_) => dir.to_string_lossy().into_owned(),
    }
}

#[must_use]
fn host_present(definition: &AgentDefinition, root: &Path) -> bool {
    host_marker(definition).is_some_and(|marker| root.join(marker).exists())
}

/// 宿主根目录（`.claude` / `.agents` / `.codex`）：取项目级落点表 agents_dir 首段，
/// 不在 UI 侧硬编码路径。
#[must_use]
fn host_marker(definition: &AgentDefinition) -> Option<&str> {
    definition.install.project.agents_dir.0.split('/').next()
}

fn expert_items(root: &Path) -> Vec<HostItem> {
    per_host(root, |agent, definition, host_root| {
        let agents_dir = definition.install.project.agents_dir.resolve(host_root);
        let shape = &definition.install.expert_file;
        match shape.nested_file {
            Some(nested) => subdirs_with(&agents_dir, nested),
            None => files_with_extension(&agents_dir, shape.extension),
        }
        .into_iter()
        .map(|(name, file)| {
            let text = read_text(&file);
            let desc = description_of(&text).to_owned();
            host_item(agent, HostKind::Expert, &name, &desc, &file, text)
        })
        .collect()
    })
}

fn skill_items(root: &Path) -> Vec<HostItem> {
    per_host(root, |agent, definition, host_root| {
        let skill_dir = definition.install.project.skill_dir.resolve(host_root);
        subdirs_with(&skill_dir, "SKILL.md")
            .into_iter()
            .map(|(name, file)| {
                let text = read_text(&file);
                let desc = description_of(&text).to_owned();
                host_item(agent, HostKind::Skill, &name, &desc, &file, text)
            })
            .collect()
    })
}

fn mcp_items(root: &Path) -> Vec<HostItem> {
    let exe = running_exe();
    per_host(root, |agent, _, host_root| {
        let view = views::mcp_view(
            agent,
            Scope::Project,
            host_root,
            root,
            &exe,
            &forge_mcp::tools::TOOL_NAMES,
        );
        mcp_item(agent, &view)
    })
}

fn hook_items(root: &Path) -> Vec<HostItem> {
    let exe = running_exe();
    per_host(root, |agent, definition, host_root| {
        let hooks_file = definition
            .install
            .layout(Scope::Project)
            .hooks_file
            .resolve(host_root);
        let view = views::hook_view(definition, &hooks_file, &exe);
        view.entries
            .iter()
            .filter_map(|entry| hook_item(agent, entry, &view.hooks_file))
            .collect()
    })
}

fn per_host<T>(root: &Path, collect: impl Fn(Agent, &AgentDefinition, &Path) -> Vec<T>) -> Vec<T> {
    AGENTS
        .iter()
        .filter(|agent| host_present(agent.definition(), root))
        .flat_map(|agent| {
            let definition = agent.definition();
            collect(*agent, definition, root)
        })
        .collect()
}

fn host_item(
    agent: Agent,
    kind: HostKind,
    name: &str,
    desc: &str,
    file: &Path,
    detail: String,
) -> HostItem {
    let cli = agent.definition().identity.cli_name;
    HostItem {
        id: format!("{}:{cli}:{name}", kind.id_stem()),
        kind,
        host: agent.definition().identity.display_name,
        row_label: name.to_owned(),
        name: name.to_owned(),
        desc: desc.to_owned(),
        file: file.to_string_lossy().into_owned(),
        detail,
    }
}

fn mcp_item(agent: Agent, view: &McpView) -> Vec<HostItem> {
    if !matches!(&view.registered, Ok(McpRegistered::Registered)) {
        return Vec::new();
    }
    let cli = agent.definition().identity.cli_name;
    vec![HostItem {
        id: format!("mcp:{cli}:{MCP_SERVICE}"),
        kind: HostKind::Mcp,
        host: agent.definition().identity.display_name,
        row_label: MCP_SERVICE.to_owned(),
        name: MCP_SERVICE.to_owned(),
        desc: "已登记".to_owned(),
        file: file_path_of(&view.registration.target),
        detail: view.registration.entry_text.clone().unwrap_or_default(),
    }]
}

fn file_path_of(target: &McpTarget) -> String {
    match target {
        McpTarget::File(path) => path.to_string_lossy().into_owned(),
        McpTarget::Registry(text) => text.clone(),
    }
}

fn hook_item(agent: Agent, entry: &HookEntryView, hooks_file: &Path) -> Option<HostItem> {
    if !matches!(entry.installed, Ok(true)) {
        return None;
    }
    let cli = agent.definition().identity.cli_name;
    let name = entry.matcher.unwrap_or("forge");
    Some(HostItem {
        id: format!("hook:{cli}:{}:{name}", entry.event_name),
        kind: HostKind::Hook,
        host: agent.definition().identity.display_name,
        row_label: entry.event_name.to_owned(),
        name: name.to_owned(),
        desc: name.to_owned(),
        file: hooks_file.to_string_lossy().into_owned(),
        detail: entry.command.clone(),
    })
}

fn running_exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("forge"))
}

#[must_use]
fn description_of(text: &str) -> &str {
    crate::catalog::description(text)
}

fn read_text(file: &Path) -> String {
    fs::read_to_string(file).unwrap_or_default()
}

fn subdirs_with(dir: &Path, marker: &str) -> Vec<(String, PathBuf)> {
    let mut entries: Vec<(String, PathBuf)> = read_dir_names(dir)
        .into_iter()
        .filter(|name| dir.join(name).join(marker).is_file())
        .map(|name| (name.clone(), dir.join(&name).join(marker)))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

fn files_with_extension(dir: &Path, extension: &str) -> Vec<(String, PathBuf)> {
    let mut entries: Vec<(String, PathBuf)> = read_dir_names(dir)
        .into_iter()
        .filter(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        })
        .map(|name| {
            let stem = name[..name.len() - extension.len() - 1].to_owned();
            (stem.clone(), dir.join(&name))
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

fn read_dir_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// 右栏头（工人态与默认态共用，原型 `.ins-head`）。
pub(crate) fn ins_head(cx: &App, title: impl Into<SharedString>) -> AnyElement {
    div()
        .w_full()
        .pb(px(9.))
        .mb(px(10.))
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_ellipsis()
                .whitespace_nowrap()
                .child(title.into()),
        )
        .into_any_element()
}

/// 配置盒（原型 `.ins-box`）：圆角中框、浅底、内标题行 + 右缀来源。
pub(crate) fn ins_box(
    cx: &App,
    id: &'static str,
    title: &'static str,
    head_right: Option<AnyElement>,
    body: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .id(id)
        .test_support()
        .w_full()
        .flex_col()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.border)
        .bg(gpui_kit::rgb(KPI_HOVER_SURFACE))
        .py(px(9.))
        .px(px(11.))
        .mb(px(10.))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .mb(px(6.))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child(title),
                )
                .children(head_right),
        )
        .children(body)
        .into_any_element()
}

fn kv_row(cx: &App, id: String, key: &str, value: impl Into<SharedString>) -> AnyElement {
    let theme = cx.theme();
    let text: SharedString = value.into();
    let tooltip = text.clone();
    div()
        .id(ElementId::Name(id.into()))
        .test_support()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .py(px(4.))
        .border_b_1()
        .border_color(theme.border)
        .text_size(px(12.))
        .child(
            div()
                .text_color(theme.muted_foreground)
                .child(key.to_owned()),
        )
        .child(
            div()
                .min_w_0()
                .max_w(px(CFG_PATH_MAX_WIDTH))
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.5))
                .text_ellipsis()
                .whitespace_nowrap()
                .child(text),
        )
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .into_any_element()
}

fn cfg_row(
    cx: &App,
    id: SharedString,
    primary: SharedString,
    desc: &str,
    page: &WeakEntity<OverviewPage>,
    item_id: &str,
) -> AnyElement {
    let theme = cx.theme();
    let page = page.clone();
    let tooltip = desc.to_owned();
    let desc = desc.to_owned();
    let item_id = item_id.to_owned();
    div()
        .id(ElementId::Name(id))
        .test_support()
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.))
        .py(px(4.))
        .border_b_1()
        .border_color(theme.border)
        .text_size(px(12.))
        .cursor_pointer()
        .hover(|style| style.bg(head_surface()))
        .child(
            div()
                .flex_shrink_0()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(primary),
        )
        .child(div().flex_1())
        .child(
            div()
                .min_w_0()
                .flex_shrink_0()
                .max_w_full()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(11.5))
                .text_color(theme.muted_foreground)
                .child(desc),
        )
        .tooltip(move |window, cx| {
            Tooltip::new(SharedString::from(tooltip.clone())).build(window, cx)
        })
        .on_click({
            let page = page.clone();
            let item_id = item_id.clone();
            move |_: &ClickEvent, window, cx: &mut App| {
                page.update(cx, |page, cx| {
                    page.handle_event(
                        &OverviewEvent::OpenHostItem {
                            item: item_id.clone(),
                        },
                        window,
                        cx,
                    );
                })
                .ok();
            }
        })
        .into_any_element()
}

fn empty_text_row(cx: &App, id: &'static str, text: &str) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .w_full()
        .py(px(2.))
        .text_size(px(11.5))
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
        .into_any_element()
}

fn source_head(cx: &App, id: &'static str, source: &str) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .min_w_0()
        .max_w(px(CFG_PATH_MAX_WIDTH))
        .text_size(px(11.))
        .text_ellipsis()
        .whitespace_nowrap()
        .text_color(cx.theme().muted_foreground)
        .child(source.to_owned())
        .tooltip({
            let tooltip = source.to_owned();
            move |window, cx| Tooltip::new(SharedString::from(tooltip.clone())).build(window, cx)
        })
        .into_any_element()
}

/// 默认态整列（ins-head + 五卡）；config 未就绪时只渲染头部。
pub fn project_config_panel(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    project_key: &str,
    config: Option<&ProjectConfig>,
) -> AnyElement {
    let head_title = config
        .and_then(|config| (!config.project_name.is_empty()).then(|| config.project_name.clone()))
        .or_else(|| (!project_key.is_empty()).then(|| project_key.to_owned()))
        .unwrap_or_else(|| "项目配置".to_owned());
    let Some(config) = config else {
        return div()
            .id("ov-cfg")
            .test_support()
            .w_full()
            .flex_col()
            .child(ins_head(cx, head_title))
            .into_any_element();
    };
    let dirs_rows: Vec<AnyElement> = config
        .dirs
        .iter()
        .map(|dir| {
            kv_row(
                cx,
                format!("ov-cfg-dir-{}", dir.key),
                dir.label,
                dir.path.clone(),
            )
        })
        .collect();
    let dir_head = ins_box(cx, "ov-cfg-dirs", "产物目录", None, dirs_rows);
    let cards: Vec<AnyElement> = config
        .cards
        .iter()
        .map(|card| {
            let (id, src_id) = match card.kind {
                HostKind::Expert => ("ov-cfg-experts", "ov-cfg-src-experts"),
                HostKind::Skill => ("ov-cfg-skills", "ov-cfg-src-skills"),
                HostKind::Mcp => ("ov-cfg-mcp", "ov-cfg-src-mcp"),
                HostKind::Hook => ("ov-cfg-hooks", "ov-cfg-src-hooks"),
            };
            let body: Vec<AnyElement> = if card.items.is_empty() {
                let empty_id = match card.kind {
                    HostKind::Expert => "ov-cfg-experts-empty",
                    HostKind::Skill => "ov-cfg-skills-empty",
                    HostKind::Mcp => "ov-cfg-mcp-empty",
                    HostKind::Hook => "ov-cfg-hooks-empty",
                };
                vec![empty_text_row(
                    cx,
                    empty_id,
                    if config.hosts_present {
                        card.kind.empty_text()
                    } else {
                        NO_HOST_TEXT
                    },
                )]
            } else {
                card.items
                    .iter()
                    .map(|item| {
                        cfg_row(
                            cx,
                            SharedString::from(format!("ov-cfg-row-{}", item.id)),
                            SharedString::from(item.row_label.clone()),
                            &item.desc,
                            page,
                            item.id.as_str(),
                        )
                    })
                    .collect()
            };
            ins_box(
                cx,
                id,
                card.kind.title(),
                Some(source_head(cx, src_id, &card.source)),
                body,
            )
        })
        .collect();
    div()
        .id("ov-cfg")
        .test_support()
        .w_full()
        .flex_col()
        .child(ins_head(cx, head_title))
        .child(dir_head)
        .children(cards)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;

    fn temp_forge_home() -> PathBuf {
        let dir = tempdir().expect("forge home tempdir");
        let home = dir.path().join("home");
        fs::create_dir_all(&home).expect("mkdir forge home");
        home
    }

    #[test]
    fn no_host_artifacts_show_no_host_empty_text() {
        let home = temp_forge_home();
        let root = home.join("project");
        fs::create_dir_all(&root).expect("mkdir project root");
        let config = load_project_config(&home, &root, "p", "项目名");
        assert!(!config.hosts_present);
        for card in &config.cards {
            assert!(
                card.items.is_empty(),
                "{} 在无宿主产物时不应有条目",
                card.kind.title()
            );
        }
    }

    #[test]
    fn claude_host_artifacts_are_listed_with_desc_and_file() {
        let home = temp_forge_home();
        let root = home.join("project");
        let agents = root.join(".claude").join("agents");
        fs::create_dir_all(&agents).expect("mkdir agents");
        fs::write(
            agents.join("walk-expert.md"),
            "---\nname: walk-expert\ndescription: 走查专家\n---\n\n# 正文\n",
        )
        .expect("write expert");
        let config = load_project_config(&home, &root, "p", "项目名");
        assert!(config.hosts_present);
        let experts = &config.cards[0];
        assert_eq!(experts.items.len(), 1, "应识别 .claude 专家条目");
        let item = &experts.items[0];
        assert_eq!(item.name, "walk-expert");
        assert_eq!(item.desc, "走查专家");
        assert_eq!(item.host, "Claude Code");
        assert!(
            item.file.ends_with(".claude\\agents\\walk-expert.md")
                || item.file.ends_with(".claude/agents/walk-expert.md"),
            "专家条目 file 应为完整路径，实际 {}",
            item.file
        );
        let skills = &config.cards[1];
        assert!(
            skills.items.is_empty() && config.hosts_present,
            "无技能目录应落「暂无项目技能」空态"
        );
    }

    #[test]
    fn dirs_come_from_forge_dirs_registry() {
        let home = temp_forge_home();
        let root = home.join("project");
        fs::create_dir_all(&root).expect("mkdir project root");
        let config = load_project_config(&home, &root, "slug-a", "");
        assert_eq!(config.dirs.len(), DIR_KEYS.len(), "注册表十条目逐项");
        assert!(config.dirs.iter().all(|row| !row.path.is_empty()));
    }

    #[test]
    fn mcp_and_hook_cards_match_views() {
        let home = temp_forge_home();
        let root = home.join("project");
        fs::create_dir_all(root.join(".claude").join("agents")).expect("mkdir .claude");
        fs::write(
            root.join(".mcp.json"),
            r#"{"mcpServers":{"forge":{"command":"forge"}}}"#,
        )
        .expect("write .mcp.json");
        let config = load_project_config(&home, &root, "p", "项目名");
        let agent = AGENTS
            .iter()
            .copied()
            .find(|agent| agent.definition().identity.cli_name == "claude")
            .expect("claude agent");
        let exe = running_exe();
        let view = views::mcp_view(agent, Scope::Project, &root, &root, &exe, &[]);
        assert!(
            matches!(view.registered, Ok(McpRegistered::Registered)),
            "夹具 forge 服务应被 views 判为已登记"
        );
        let mcp = &config.cards[2];
        assert_eq!(mcp.items.len(), 1, "views 已登记 → 右栏恰一条 forge 条目");
        assert_eq!(mcp.items[0].id, format!("mcp:claude:{MCP_SERVICE}"));
        assert_eq!(mcp.items[0].name, MCP_SERVICE);
        assert_eq!(
            mcp.items[0].file,
            file_path_of(&view.registration.target),
            "右栏 file 应与 views 落点一致"
        );
        let hooks_file = agent
            .definition()
            .install
            .layout(Scope::Project)
            .hooks_file
            .resolve(&root);
        let hook_view = views::hook_view(agent.definition(), &hooks_file, &exe);
        let any_installed = hook_view
            .entries
            .iter()
            .any(|entry| matches!(entry.installed, Ok(true)));
        assert_eq!(
            config.cards[3].items.is_empty(),
            !any_installed,
            "Hook 卡空态应与 views 安装态一致"
        );
    }
}
