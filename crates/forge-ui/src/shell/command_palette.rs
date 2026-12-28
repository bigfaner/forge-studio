//! ⌘K 快速跳转：条目索引、模糊排序与面板装配。面板复用 gpui-kit `Command`，
//! 排序用本模块纯函数 `rank`（宿主侧过滤），导航经 `Studio` 历史栈出口落笔。

use std::rc::Rc;

use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::{
    App, AppContext as _, Entity, IntoElement, Keystroke, SharedString, WeakEntity, Window,
};

use crate::common::wire::TreeRailModel;
use crate::pages::{NavTarget, SelectionKind, SpecView};
use crate::shell::shortcuts::{self, Action, Modifiers};
use crate::{Studio, project_list::ProjectRow};

/// 1.1 键位表的修饰位 → gpui keystroke 语法片段。
const KEYSTROKE_MODIFIERS: [(Modifiers, &str); 4] = [
    (Modifiers::CONTROL, "ctrl"),
    (Modifiers::ALT, "alt"),
    (Modifiers::SHIFT, "shift"),
    (Modifiers::COMMAND, "cmd"),
];

/// ⌘K 键位源：取 1.1 表的 `CommandPalette` 行，按宿主平台落成 gpui 语法。
#[must_use]
pub fn keystroke_source() -> String {
    let platform = shortcuts::Platform::current();
    let binding = shortcuts::bindings(platform)
        .into_iter()
        .find(|binding| binding.action == Action::CommandPalette)
        .unwrap_or_else(|| unreachable!("1.1 键位表含 CommandPalette 行"));
    let mut parts: Vec<&str> = KEYSTROKE_MODIFIERS
        .iter()
        .filter(|(flag, _)| binding.modifiers.contains(*flag))
        .map(|(_, token)| *token)
        .collect();
    parts.push(binding.key);
    parts.join("-")
}

/// ⌘K 键帽：顶栏按钮显示，与绑定同源。
#[must_use]
pub fn shortcut_kbd(os: gpui_kit::OperatingSystem) -> Kbd {
    Kbd::new(
        Keystroke::parse_with_os(&keystroke_source(), os)
            .unwrap_or_else(|_| unreachable!("1.1 键位表只含合法修饰位与键名")),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandEntry {
    pub id: String,
    pub label: String,
    pub keywords: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandMatch {
    pub index: usize,
    pub score: u32,
}

/// 面板可直达的目标：条目索引的唯一载荷，回车经此分派。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteTarget {
    Project(String),
    Nav(NavTarget),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteEntry {
    pub target: PaletteTarget,
    pub command: CommandEntry,
}

const FIXED_PAGES: [(NavTarget, &str, &str); 8] = [
    (NavTarget::Overview, "项目概览", "overview project"),
    (NavTarget::Ledger, "Bug 台账", "bug ledger"),
    (
        NavTarget::AgentIntegration { highlight: None },
        "Agent · 集成总览",
        "agent integration",
    ),
    (
        NavTarget::Selection(SelectionKind::Skill),
        "Agent · 技能",
        "agent skill",
    ),
    (
        NavTarget::Selection(SelectionKind::Expert),
        "Agent · 专家",
        "agent expert",
    ),
    (
        NavTarget::AgentMcp { expand: None },
        "Agent · MCP",
        "agent mcp",
    ),
    (
        NavTarget::AgentHooks { expand: None },
        "Agent · Hooks",
        "agent hooks",
    ),
    (NavTarget::Settings, "设置", "settings"),
];

fn entry(
    target: PaletteTarget,
    id: String,
    label: String,
    keywords: impl Into<String>,
) -> PaletteEntry {
    PaletteEntry {
        target,
        command: CommandEntry {
            id,
            label,
            keywords: keywords.into(),
        },
    }
}

/// 壳状态 → 条目索引：已登记项目切换、当前项目路线图/里程碑/规格、固定页。
#[must_use]
pub fn index(
    projects: &[ProjectRow],
    current_project: Option<&str>,
    rail: Option<&TreeRailModel>,
) -> Vec<PaletteEntry> {
    let mut entries: Vec<PaletteEntry> = projects
        .iter()
        .map(|project| {
            let label = if Some(project.key.as_str()) == current_project {
                project.title.clone()
            } else {
                format!("切换到 {}", project.title)
            };
            entry(
                PaletteTarget::Project(project.key.clone()),
                format!("project:{}", project.key),
                label,
                "project switch",
            )
        })
        .collect();
    if let Some(rail) = rail {
        for roadmap in &rail.roadmaps {
            entries.push(entry(
                PaletteTarget::Nav(NavTarget::Roadmap {
                    slug: roadmap.slug.clone(),
                }),
                format!("roadmap:{}", roadmap.slug),
                format!("路线图 · {}", roadmap.title),
                format!("roadmap {}", roadmap.slug),
            ));
            for milestone in &roadmap.milestones {
                entries.push(entry(
                    PaletteTarget::Nav(NavTarget::Milestone {
                        roadmap: roadmap.slug.clone(),
                        id: milestone.id.clone(),
                    }),
                    format!("milestone:{}:{}", roadmap.slug, milestone.id),
                    format!("M{} {} · {}", milestone.seq, milestone.title, roadmap.title),
                    format!("milestone {} {}", roadmap.slug, milestone.id),
                ));
                for spec in &milestone.specs {
                    entries.push(spec_entry(spec, Some(&roadmap.title)));
                }
            }
        }
        for spec in &rail.standalone {
            entries.push(spec_entry(spec, None));
        }
    }
    entries.extend(FIXED_PAGES.iter().map(|(target, label, keywords)| {
        entry(
            PaletteTarget::Nav(target.clone()),
            (*label).to_owned(),
            (*label).to_owned(),
            *keywords,
        )
    }));
    entries
}

fn spec_entry(spec: &crate::common::wire::SpecNode, roadmap: Option<&str>) -> PaletteEntry {
    let label = match roadmap {
        Some(roadmap) => format!("规格 {} · {}", spec.title, roadmap),
        None => format!("规格 {}", spec.title),
    };
    entry(
        PaletteTarget::Nav(NavTarget::SpecDetail {
            slug: spec.slug.clone(),
            view: SpecView::AcLink,
        }),
        format!("spec:{}", spec.slug),
        label,
        format!("spec {}", spec.slug),
    )
}

const PREFIX_BONUS: u32 = 8;
const WORD_START_BONUS: u32 = 4;
const CONSECUTIVE_BONUS: u32 = 2;
const SHORT_LABEL_BONUS_CAP: u32 = 4;

fn is_word_boundary(previous: Option<char>, current: char) -> bool {
    previous.is_none_or(|previous| !previous.is_alphanumeric()) && current.is_alphanumeric()
}

fn subsequence_score(query: &[char], text: &str) -> Option<u32> {
    let haystack: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let mut score = 0;
    let mut text_index = 0;
    let mut previous_hit: Option<usize> = None;
    for &query_char in query {
        let hit = (text_index..haystack.len()).find(|&i| haystack[i] == query_char)?;
        let previous_char = hit.checked_sub(1).map(|i| haystack[i]);
        if hit == 0 {
            score += PREFIX_BONUS;
        }
        if hit > 0 && previous_hit == Some(hit - 1) {
            score += CONSECUTIVE_BONUS;
        }
        if is_word_boundary(previous_char, haystack[hit]) {
            score += WORD_START_BONUS;
        }
        previous_hit = Some(hit);
        text_index = hit + 1;
    }
    Some(score)
}

#[must_use]
pub fn rank(query: &str, entries: &[CommandEntry]) -> Vec<CommandMatch> {
    let query: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if query.is_empty() {
        return (0..entries.len())
            .map(|index| CommandMatch { index, score: 0 })
            .collect();
    }
    let mut matches: Vec<CommandMatch> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let label = subsequence_score(&query, &entry.label);
            let keywords = subsequence_score(&query, &entry.keywords);
            let score = label
                .zip(keywords)
                .map_or_else(|| label.or(keywords), |(l, k)| Some(l.max(k)))?;
            let short_label_bonus = SHORT_LABEL_BONUS_CAP
                .min(u32::try_from(entry.label.chars().count() / 4).unwrap_or(u32::MAX));
            Some(CommandMatch {
                index,
                score: score + short_label_bonus,
            })
        })
        .collect();
    matches.sort_by(|a, b| b.score.cmp(&a.score).then(a.index.cmp(&b.index)));
    matches
}

/// 当前查询下的可见目标，顺序即面板行序；回车按行号反查。
#[must_use]
pub fn visible_targets(query: &str, entries: &[PaletteEntry]) -> Vec<PaletteTarget> {
    let commands: Vec<CommandEntry> = entries.iter().map(|e| e.command.clone()).collect();
    rank(query, &commands)
        .into_iter()
        .filter_map(|matched| entries.get(matched.index).map(|e| e.target.clone()))
        .collect()
}

/// 面板壳自持的会话：输入态实体 + 本轮打开时的条目快照。
pub struct PaletteSession {
    pub state: Entity<CommandState>,
    pub entries: Rc<Vec<PaletteEntry>>,
}

impl PaletteSession {
    pub fn new(window: &mut Window, cx: &mut App, entries: Vec<PaletteEntry>) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        Self {
            state,
            entries: Rc::new(entries),
        }
    }

    #[must_use]
    pub fn query(&self, cx: &App) -> SharedString {
        self.state.read(cx).query(cx)
    }

    /// 面板当前第 `row` 行对应的跳转目标。
    #[must_use]
    pub fn target_at(&self, row: usize, cx: &App) -> Option<PaletteTarget> {
        visible_targets(&self.query(cx), &self.entries)
            .into_iter()
            .nth(row)
    }
}

impl std::fmt::Debug for PaletteSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaletteSession")
            .field("entries", &self.entries.len())
            .finish_non_exhaustive()
    }
}

/// 面板内容：按当前查询重排后的行，行号即 `visible_targets` 位次；
/// 回车 / Esc / 查询变化都上抛宿主收口。每次对话框层重建都重新装配
/// （`Command` 的模型随渲染安装）。
pub fn command(
    state: &Entity<CommandState>,
    entries: &Rc<Vec<PaletteEntry>>,
    studio: &WeakEntity<Studio>,
    cx: &mut App,
) -> impl IntoElement {
    let query = state.read(cx).query(cx).to_string();
    let labels = visible_targets(&query, entries)
        .iter()
        .filter_map(|target| label_of(entries, target))
        .collect::<Vec<_>>();
    let confirm_studio = studio.clone();
    let cancel_studio = studio.clone();
    let query_studio = studio.clone();
    Command::new(state)
        .items(
            labels
                .into_iter()
                .map(|label| CommandItem::new().label(label)),
        )
        .searchable(true)
        .filterable(false)
        .placeholder("跳转到…")
        .aria_label("快速跳转")
        .on_confirm(move |index, window, cx| {
            let _ = confirm_studio.update(cx, |studio, cx| {
                studio.confirm_palette(index.row, window, cx);
            });
        })
        .on_cancel(move |window, cx| {
            let _ = cancel_studio.update(cx, |studio, cx| studio.close_palette(window, cx));
        })
        .on_query(move |_, _, cx| {
            let _ = query_studio.update(cx, |_, cx| cx.notify());
        })
}

fn label_of(entries: &[PaletteEntry], target: &PaletteTarget) -> Option<SharedString> {
    entries
        .iter()
        .find(|entry| &entry.target == target)
        .map(|entry| entry.command.label.clone().into())
}

#[cfg(test)]
mod tests {
    use super::{CommandEntry, PaletteTarget, index, rank, visible_targets};
    use crate::common::wire::{MilestoneNode, RoadmapNode, SpecNode, TreeRailModel, TreeStatus};
    use crate::pages::NavTarget;
    use crate::project_list::ProjectRow;

    fn entries() -> Vec<CommandEntry> {
        [
            ("roadmap", "路线图", "roadmap milestone"),
            ("bugs", "Bug 台账", "bug ledger"),
            ("settings", "设置", "settings preferences"),
            ("switch-alpha", "切换到 alpha", "switch project"),
        ]
        .into_iter()
        .map(|(id, label, keywords)| CommandEntry {
            id: id.into(),
            label: label.into(),
            keywords: keywords.into(),
        })
        .collect()
    }

    #[test]
    fn empty_query_keeps_every_entry_in_original_order() {
        let ranked = rank("", &entries());
        assert_eq!(
            ranked.iter().map(|m| m.index).collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
    }

    #[test]
    fn non_matching_query_returns_nothing() {
        assert_eq!(rank("zzz", &entries()).len(), 0);
    }

    #[test]
    fn match_is_case_insensitive_subsequence() {
        let ranked = rank("bg", &entries());
        assert_eq!(ranked.iter().map(|m| m.index).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn prefix_match_outranks_scattered_subsequence() {
        let ranked = rank("se", &entries());
        assert_eq!(ranked[0].index, 2, "设置 via keywords prefix");
        assert_eq!(
            ranked.iter().map(|m| m.index).collect::<Vec<_>>(),
            [2, 3, 0],
            "milestone also contains s then e, but ranks below the prefix hit"
        );
    }

    #[test]
    fn consecutive_and_word_start_hits_outrank_plain_subsequence() {
        let ranked = rank("sw", &entries());
        assert_eq!(ranked[0].index, 3);
    }

    #[test]
    fn equal_scores_keep_original_order() {
        let entries = [
            CommandEntry {
                id: "a".into(),
                label: "ab".into(),
                keywords: String::new(),
            },
            CommandEntry {
                id: "b".into(),
                label: "ab".into(),
                keywords: String::new(),
            },
        ];
        let ranked = rank("ab", &entries);
        assert_eq!(ranked[0].score, ranked[1].score);
        assert_eq!(ranked.iter().map(|m| m.index).collect::<Vec<_>>(), [0, 1]);
    }

    fn project(key: &str, title: &str) -> ProjectRow {
        ProjectRow {
            key: key.into(),
            title: title.into(),
            path: String::new(),
            pending: 0,
            bugs: 0,
            running: 0,
        }
    }

    fn rail() -> TreeRailModel {
        TreeRailModel {
            read_failed: false,
            overview_pending: 0,
            overview_specs: 1,
            ledger_open: 0,
            ledger_total: 0,
            roadmaps: vec![RoadmapNode {
                slug: "kb".into(),
                title: "键盘".into(),
                status: TreeStatus::Waiting,
                milestones: vec![MilestoneNode {
                    id: "m1".into(),
                    seq: 3,
                    title: "面板".into(),
                    status: TreeStatus::Waiting,
                    specs: vec![SpecNode {
                        slug: "spec-k".into(),
                        title: "命令面板".into(),
                        status: TreeStatus::Waiting,
                        ac_done: 0,
                        ac_total: 0,
                    }],
                }],
            }],
            standalone: Vec::new(),
        }
    }

    #[test]
    fn index_lists_projects_then_rail_then_fixed_pages() {
        let projects = vec![project("a", "Alpha"), project("b", "Beta")];
        let entries = index(&projects, Some("a"), Some(&rail()));
        let targets: Vec<PaletteTarget> = entries.iter().map(|e| e.target.clone()).collect();
        assert_eq!(
            targets[..3],
            [
                PaletteTarget::Project("a".into()),
                PaletteTarget::Project("b".into()),
                PaletteTarget::Nav(NavTarget::Roadmap { slug: "kb".into() }),
            ]
        );
        assert!(
            matches!(
                &targets[3],
                PaletteTarget::Nav(NavTarget::Milestone { roadmap, id })
                    if roadmap == "kb" && id == "m1"
            ),
            "{targets:?}"
        );
        assert!(
            matches!(
                &targets[4],
                PaletteTarget::Nav(NavTarget::SpecDetail { slug, .. }) if slug == "spec-k"
            ),
            "{targets:?}"
        );
        assert_eq!(entries[0].command.label, "Alpha", "当前项目不冠「切换到」");
        assert_eq!(entries[1].command.label, "切换到 Beta");
        assert_eq!(entries[3].command.label, "M3 面板 · 键盘");
        assert!(entries[4].command.label.contains("命令面板"));
        assert_eq!(
            targets.len(),
            3 + 2 + FIXED_PAGE_COUNT,
            "项目 + 路线图/里程碑/规格 + 固定页"
        );
    }

    const FIXED_PAGE_COUNT: usize = 8;

    #[test]
    fn visible_targets_follow_rank_order() {
        let entries = index(&[], None, Some(&rail()));
        let visible = visible_targets("kb", &entries);
        assert_eq!(
            visible[..2],
            [
                PaletteTarget::Nav(NavTarget::Roadmap { slug: "kb".into() }),
                PaletteTarget::Nav(NavTarget::Milestone {
                    roadmap: "kb".into(),
                    id: "m1".into()
                }),
            ],
            "{visible:?}"
        );
    }
}
