use std::path::{Path, PathBuf};

use forge_agents::{AGENTS, AgentDefinition, EXPERTS, SKILLS, Scope, agents_dir, expert_file};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, WeakEntity, Window, div, px,
};

use crate::Studio;
use crate::catalog;
use crate::pages::{NavEvent, PageSeed, SelectionKind};
use crate::widgets;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntegrationState {
    pub selected_agent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntegrationEvent {
    SelectAgent(Option<String>),
}

impl IntegrationState {
    #[must_use]
    pub fn initial(agent_names: &[&str]) -> Self {
        Self {
            selected_agent: agent_names.first().map(|name| (*name).to_string()),
        }
    }

    #[must_use]
    pub fn apply(self, event: IntegrationEvent) -> Self {
        let mut state = self;
        match event {
            IntegrationEvent::SelectAgent(agent) => state.selected_agent = agent,
        }
        state
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Skill,
    Expert,
}

impl RowKind {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            RowKind::Skill => "技能",
            RowKind::Expert => "专家",
        }
    }

    #[must_use]
    pub fn selection(self) -> SelectionKind {
        match self {
            RowKind::Skill => SelectionKind::Skill,
            RowKind::Expert => SelectionKind::Expert,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    pub name: String,
    pub external: bool,
    pub installed: bool,
    pub path: PathBuf,
}

impl Row {
    #[must_use]
    pub fn nav_event(&self) -> NavEvent {
        NavEvent {
            selection: self.kind.selection(),
            name: self.name.clone(),
        }
    }
}

#[must_use]
pub fn agent_definition(display_name: &str) -> Option<&'static AgentDefinition> {
    AGENTS
        .iter()
        .map(|agent| agent.definition())
        .find(|definition| definition.identity.display_name == display_name)
}

#[must_use]
pub fn user_base_dir(definition: &AgentDefinition, root: &Path) -> PathBuf {
    let top_dir = definition
        .install
        .user
        .skill_dir
        .0
        .split('/')
        .next()
        .unwrap_or_default();
    root.join(top_dir)
}

#[must_use]
pub fn user_root(env_var: impl Fn(&str) -> Option<String>) -> PathBuf {
    env_var("USERPROFILE")
        .or_else(|| env_var("HOME"))
        .map_or_else(
            || std::env::current_dir().unwrap_or_default(),
            PathBuf::from,
        )
}

#[must_use]
pub fn canonical_rows(definition: &AgentDefinition, root: &Path) -> Vec<Row> {
    let mut all = Vec::new();
    let skill_root = definition.install.user.skill_dir.resolve(root);
    for (name, _) in SKILLS {
        let path = skill_root.join(name).join("SKILL.md");
        all.push(Row {
            kind: RowKind::Skill,
            name: (*name).to_string(),
            external: false,
            installed: catalog::skill_installed(definition, root, name),
            path,
        });
    }
    let agents = agents_dir(definition, Scope::User, root);
    for (name, _) in EXPERTS {
        all.push(Row {
            kind: RowKind::Expert,
            name: (*name).to_string(),
            external: false,
            installed: catalog::expert_installed(definition, root, name),
            path: expert_file(definition, &agents, name),
        });
    }
    all
}

#[must_use]
pub fn external_rows(definition: &AgentDefinition, root: &Path) -> Vec<Row> {
    let mut all = Vec::new();
    let skill_root = definition.install.user.skill_dir.resolve(root);
    for name in catalog::external_skills(definition, root) {
        all.push(Row {
            kind: RowKind::Skill,
            name: name.clone(),
            external: true,
            installed: false,
            path: skill_root.join(&name),
        });
    }
    let agents = agents_dir(definition, Scope::User, root);
    for name in catalog::external_experts(definition, root) {
        all.push(Row {
            kind: RowKind::Expert,
            name: name.clone(),
            external: true,
            installed: false,
            path: expert_file(definition, &agents, &name),
        });
    }
    all
}

#[must_use]
pub fn rows(definition: &AgentDefinition, root: &Path) -> Vec<Row> {
    let mut all = canonical_rows(definition, root);
    all.extend(external_rows(definition, root));
    all
}

#[must_use]
pub fn missing_count(rows: &[Row]) -> usize {
    rows.iter()
        .filter(|row| !row.external && !row.installed)
        .count()
}

#[derive(Clone, Debug)]
pub struct AgentCard {
    pub display_name: &'static str,
    pub base_dir: PathBuf,
    pub missing: usize,
}

#[must_use]
pub fn agent_cards(root: &Path) -> Vec<AgentCard> {
    AGENTS
        .iter()
        .map(|agent| {
            let definition = agent.definition();
            AgentCard {
                display_name: definition.identity.display_name,
                base_dir: user_base_dir(definition, root),
                missing: missing_count(&rows(definition, root)),
            }
        })
        .collect()
}

struct IntegrationDelegate {
    rows: Vec<Row>,
    page: WeakEntity<IntegrationPage>,
}

impl TableDelegate for IntegrationDelegate {
    fn columns_count(&self, _: &gpui_kit::App) -> usize {
        6
    }

    fn rows_count(&self, _: &gpui_kit::App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &gpui_kit::App) -> Column {
        match col_ix {
            0 => Column::new("kind", "类型").width(px(64.)),
            1 => Column::new("name", "名称").width(px(150.)),
            2 => Column::new("source", "来源").width(px(100.)),
            3 => Column::new("path", "磁盘落点")
                .width(px(340.))
                .resizable(true)
                .min_width(px(200.)),
            4 => Column::new("status", "状态").width(px(72.)),
            _ => Column::new("action", "操作").width(px(88.)),
        }
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "row_ix / col_ix 由 TableState 以 rows_count / columns_count 约束"
    )]
    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let row = self.rows[row_ix].clone();
        let mono = theme.mono_font_family.clone();
        let muted = theme.muted_foreground;
        match col_ix {
            0 => div().child(Tag::secondary().small().child(row.kind.label())),
            1 => div()
                .font_family(mono)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(12.))
                .child(row.name),
            2 => div().child(Tag::secondary().small().child(if row.external {
                "外部自建"
            } else {
                "Forge 托管"
            })),
            3 => div()
                .font_family(mono)
                .text_size(px(11.5))
                .text_color(muted)
                .text_ellipsis()
                .child(row.path.display().to_string()),
            4 => div().child(if row.external {
                Tag::secondary().small().child("外部")
            } else if row.installed {
                Tag::success().small().child("已装")
            } else {
                Tag::secondary().small().child("未装")
            }),
            _ => div().when_some(
                (!row.external).then(|| {
                    let page = self.page.clone();
                    let event = row.nav_event();
                    Button::new(SharedString::from(format!("goto-{row_ix}")))
                        .ghost()
                        .small()
                        .label("正本 ↗")
                        .on_click(move |_, _, cx| {
                            let _ = page.update(cx, |_, cx: &mut Context<IntegrationPage>| {
                                cx.emit(event.clone());
                            });
                        })
                }),
                gpui_kit::ParentElement::child,
            ),
        }
    }
}

pub struct IntegrationPage {
    state: IntegrationState,
    root: PathBuf,
    rows_agent: Option<String>,
    table: Entity<TableState<IntegrationDelegate>>,
}

impl std::fmt::Debug for IntegrationPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IntegrationPage")
            .field("state", &self.state)
            .field("root", &self.root)
            .field("rows_agent", &self.rows_agent)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<NavEvent> for IntegrationPage {}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

pub fn build(
    window: &mut Window,
    cx: &mut Context<Studio>,
    seed: &PageSeed,
) -> Entity<IntegrationPage> {
    let agent_names: Vec<&str> = AGENTS
        .iter()
        .map(|agent| agent.definition().identity.display_name)
        .collect();
    let mut state = IntegrationState::initial(&agent_names);
    if let Some(agent) = &seed.selection {
        state = state.apply(IntegrationEvent::SelectAgent(Some(agent.clone())));
    }
    let root = user_root(env_var);
    let rows_agent = state.selected_agent.clone();
    let initial_rows = rows_agent
        .as_deref()
        .and_then(agent_definition)
        .map_or_default(|definition| rows(definition, &root));
    cx.new(|cx| {
        let page = cx.entity();
        let delegate = IntegrationDelegate {
            rows: initial_rows,
            page: page.downgrade(),
        };
        let table = cx.new(|cx| TableState::new(delegate, window, cx));
        IntegrationPage {
            state,
            root,
            rows_agent,
            table,
        }
    })
}

impl IntegrationPage {
    fn sync_rows(&mut self, cx: &mut Context<Self>) {
        let Some(agent) = self.state.selected_agent.clone() else {
            return;
        };
        if self.rows_agent.as_deref() == Some(agent.as_str()) {
            return;
        }
        let Some(definition) = agent_definition(&agent) else {
            return;
        };
        let computed = rows(definition, &self.root);
        self.rows_agent = Some(agent);
        self.table.update(cx, |table, cx| {
            table.delegate_mut().rows = computed;
            table.refresh(cx);
        });
    }

    fn render_agent_cards(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mono = theme.mono_font_family.clone();
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary_hover;
        let active_bg = theme.secondary_active;
        let selected = self.state.selected_agent.clone();
        let cards = agent_cards(&self.root);
        v_flex()
            .w(px(285.))
            .flex_shrink_0()
            .id("agent-list")
            .overflow_y_scroll()
            .py(px(6.))
            .px(px(6.))
            .children(cards.into_iter().enumerate().map(move |(ix, card)| {
                let display_name = card.display_name;
                let is_active = selected.as_deref() == Some(display_name);
                let badge = if card.missing == 0 {
                    Tag::success().small().child("全部已装")
                } else {
                    Tag::secondary()
                        .small()
                        .child(format!("未装 {} 项", card.missing))
                };
                let base_dir = card.base_dir.display().to_string();
                div()
                    .id(SharedString::from(format!("agent-card-{ix}")))
                    .flex_shrink_0()
                    .px(px(12.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(theme.border)
                    .when(is_active, |card| card.bg(active_bg))
                    .when(!is_active, |card| card.hover(|card| card.bg(hover_bg)))
                    .on_click(cx.listener(move |page, _, _, cx| {
                        page.state = page.state.clone().apply(IntegrationEvent::SelectAgent(Some(
                            display_name.to_string(),
                        )));
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(display_name),
                    )
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_size(px(11.5))
                            .text_color(muted)
                            .text_ellipsis()
                            .child(base_dir),
                    )
                    .child(badge)
            }))
    }
}

impl Render for IntegrationPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_rows(cx);
        let theme = cx.theme().clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(widgets::page_header(
                cx,
                "Agent 集成",
                "查看各 Agent 实际安装了什么",
                div().into_any_element(),
            ))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_agent_cards(cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .border_l_1()
                            .border_color(theme.border)
                            .child(DataTable::new(&self.table).small()),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use forge_agents::EXPERTS;
    use tempfile::tempdir;

    use super::*;

    fn flat_agent() -> &'static AgentDefinition {
        AGENTS
            .iter()
            .map(|agent| agent.definition())
            .find(|definition| definition.install.expert_file.nested_file.is_none())
            .expect("flat expert agent")
    }

    #[test]
    fn initial_state_selects_first_agent() {
        let state = IntegrationState::initial(&["Claude Code", "Codex"]);
        assert_eq!(state.selected_agent.as_deref(), Some("Claude Code"));
    }

    #[test]
    fn select_agent_records_selection() {
        let state = IntegrationState::initial(&["A"])
            .apply(IntegrationEvent::SelectAgent(Some("B".into())));
        assert_eq!(state.selected_agent.as_deref(), Some("B"));
    }

    #[test]
    fn selection_can_be_cleared() {
        let state = IntegrationState::initial(&["A"])
            .apply(IntegrationEvent::SelectAgent(Some("B".into())))
            .apply(IntegrationEvent::SelectAgent(None));
        assert_eq!(state.selected_agent, None);
    }

    #[test]
    fn user_base_dir_takes_the_layout_top_directory() {
        let dir = tempdir().expect("home tempdir");
        let claude = AGENTS
            .iter()
            .map(|agent| agent.definition())
            .find(|definition| definition.install.user.skill_dir.0.starts_with(".claude/"))
            .expect("claude definition");
        assert_eq!(
            user_base_dir(claude, dir.path()),
            dir.path().join(".claude")
        );
    }

    #[test]
    fn user_root_prefers_userprofile_over_home() {
        let root = user_root(|name| match name {
            "USERPROFILE" => Some("C:\\Users\\demo".into()),
            "HOME" => Some("/home/demo".into()),
            _ => None,
        });
        assert_eq!(root, PathBuf::from("C:\\Users\\demo"));
    }

    #[test]
    fn user_root_falls_back_to_home() {
        let root = user_root(|name| (name == "HOME").then(|| "/home/demo".into()));
        assert_eq!(root, PathBuf::from("/home/demo"));
    }

    #[test]
    fn canonical_rows_cover_skills_and_experts_with_user_paths() {
        let dir = tempdir().expect("home tempdir");
        let definition = flat_agent();
        let rows = canonical_rows(definition, dir.path());
        assert_eq!(rows.len(), SKILLS.len() + EXPERTS.len());
        assert_eq!(rows[0].kind, RowKind::Skill);
        assert!(!rows[0].installed);
        let skill_path = definition
            .install
            .user
            .skill_dir
            .resolve(dir.path())
            .join(SKILLS[0].0)
            .join("SKILL.md");
        assert_eq!(rows[0].path, skill_path);
        let expert_row = &rows[SKILLS.len()];
        assert_eq!(expert_row.kind, RowKind::Expert);
        assert_eq!(
            expert_row.path,
            expert_file(
                definition,
                &agents_dir(definition, Scope::User, dir.path()),
                EXPERTS[0].0
            )
        );
    }

    #[test]
    fn canonical_rows_report_installed_entries() {
        let dir = tempdir().expect("home tempdir");
        let definition = flat_agent();
        let skill_dir = definition
            .install
            .user
            .skill_dir
            .resolve(dir.path())
            .join(SKILLS[0].0);
        fs::create_dir_all(&skill_dir).expect("mkdir skill");
        fs::write(skill_dir.join("SKILL.md"), "# 技能").expect("write skill");
        let agents = agents_dir(definition, Scope::User, dir.path());
        fs::create_dir_all(&agents).expect("mkdir agents");
        let extension = definition.install.expert_file.extension;
        fs::write(agents.join(format!("{}.{}", EXPERTS[0].0, extension)), "")
            .expect("write expert");

        let rows = canonical_rows(definition, dir.path());
        assert!(rows[0].installed);
        assert!(rows[SKILLS.len()].installed);
        assert_eq!(missing_count(&rows), SKILLS.len() + EXPERTS.len() - 2);
    }

    #[test]
    fn rows_append_external_entries_after_canonical_ones() {
        let dir = tempdir().expect("home tempdir");
        let definition = flat_agent();
        let skill_dir = definition.install.user.skill_dir.resolve(dir.path());
        fs::create_dir_all(skill_dir.join("my-own-skill")).expect("mkdir external skill");
        let agents = agents_dir(definition, Scope::User, dir.path());
        fs::create_dir_all(&agents).expect("mkdir agents");
        let extension = definition.install.expert_file.extension;
        fs::write(agents.join(format!("outsider.{extension}")), "").expect("write external expert");

        let rows = rows(definition, dir.path());
        assert_eq!(rows.len(), SKILLS.len() + EXPERTS.len() + 2);
        for row in &rows[..SKILLS.len() + EXPERTS.len()] {
            assert!(!row.external);
        }
        let external_skill = &rows[SKILLS.len() + EXPERTS.len()];
        assert!(external_skill.external && !external_skill.installed);
        assert_eq!(external_skill.kind, RowKind::Skill);
        assert_eq!(external_skill.path, skill_dir.join("my-own-skill"));
        let external_expert = &rows[SKILLS.len() + EXPERTS.len() + 1];
        assert!(external_expert.external && !external_expert.installed);
        assert_eq!(external_expert.kind, RowKind::Expert);
        assert_eq!(
            external_expert.path,
            expert_file(definition, &agents, "outsider")
        );
    }

    #[test]
    fn missing_count_ignores_external_rows() {
        let rows = vec![
            Row {
                kind: RowKind::Skill,
                name: "a".into(),
                external: false,
                installed: false,
                path: PathBuf::from("a"),
            },
            Row {
                kind: RowKind::Skill,
                name: "own".into(),
                external: true,
                installed: false,
                path: PathBuf::from("own"),
            },
            Row {
                kind: RowKind::Expert,
                name: "b".into(),
                external: false,
                installed: true,
                path: PathBuf::from("b"),
            },
        ];
        assert_eq!(missing_count(&rows), 1);
    }

    #[test]
    fn nav_event_routes_each_kind_to_its_page() {
        let skill = Row {
            kind: RowKind::Skill,
            name: "to-spec".into(),
            external: false,
            installed: true,
            path: PathBuf::from("p"),
        };
        let expert = Row {
            kind: RowKind::Expert,
            name: "grilling".into(),
            external: false,
            installed: false,
            path: PathBuf::from("p"),
        };
        assert_eq!(
            skill.nav_event(),
            NavEvent {
                selection: SelectionKind::Skill,
                name: "to-spec".into(),
            }
        );
        assert_eq!(
            expert.nav_event(),
            NavEvent {
                selection: SelectionKind::Expert,
                name: "grilling".into(),
            }
        );
    }

    #[test]
    fn agent_definition_resolves_by_display_name_only() {
        let names: Vec<&str> = AGENTS
            .iter()
            .map(|agent| agent.definition().identity.display_name)
            .collect();
        for name in &names {
            assert_eq!(
                agent_definition(name).map(|d| d.identity.display_name),
                Some(*name)
            );
        }
        assert!(agent_definition("不存在的 Agent").is_none());
    }

    #[test]
    fn agent_cards_walk_agents_with_missing_counts() {
        let dir = tempdir().expect("home tempdir");
        let cards = agent_cards(dir.path());
        assert_eq!(cards.len(), AGENTS.len());
        for card in &cards {
            assert_eq!(
                card.missing,
                SKILLS.len() + EXPERTS.len(),
                "空目录下全部正本条目都未装"
            );
        }
    }
}
