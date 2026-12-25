use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    px,
};

use crate::pages::ViewScope;
use crate::project_list::ProjectRow;

use super::tag::{PillVariant, pill};

pub const SCOPE_PROJECT_HINT: &str = "先在项目列表选择项目";
pub const SCOPE_SEGMENT_LABELS: [&str; 3] = ["生效", "用户级", "项目级"];

#[must_use]
pub fn scope_segment_index(scope: ViewScope) -> usize {
    match scope {
        ViewScope::Effective => 0,
        ViewScope::User => 1,
        ViewScope::Project => 2,
    }
}

#[must_use]
pub fn scope_from_segment(index: usize) -> ViewScope {
    match index {
        0 => ViewScope::Effective,
        1 => ViewScope::User,
        _ => ViewScope::Project,
    }
}

/// 三段开关禁用态纯函数：仅「项目级」在无项目时禁用。
#[must_use]
pub fn scope_segment_enabled(scope: ViewScope, has_project: bool) -> bool {
    !matches!(scope, ViewScope::Project) || has_project
}

/// 段下项目名副标签纯函数：停在生效或项目级且有项目名时显示项目名，其余不显示。
#[must_use]
pub fn scope_bar_sublabel(scope: ViewScope, project_name: Option<&str>) -> Option<&str> {
    match scope {
        ViewScope::Effective | ViewScope::Project => project_name.filter(|name| !name.is_empty()),
        ViewScope::User => None,
    }
}

/// 页头三段开关「生效 / 用户级 / 项目级」；无项目时「项目级」段禁用，
/// 悬停整组提示 `SCOPE_PROJECT_HINT`，段下按口径显示项目名小字。
pub fn scope_bar(
    cx: &App,
    selected: ViewScope,
    project_name: Option<&str>,
    on_select: impl Fn(ViewScope, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let on_select = Rc::new(on_select);
    let has_project = project_name.is_some();
    let selected_index = scope_segment_index(selected);
    let bar = TabBar::new("scope-bar")
        .segmented()
        .small()
        .children(
            SCOPE_SEGMENT_LABELS
                .iter()
                .enumerate()
                .map(|(index, label)| {
                    Tab::new()
                        .label(*label)
                        .selected(index == selected_index)
                        .disabled(!scope_segment_enabled(
                            scope_from_segment(index),
                            has_project,
                        ))
                }),
        )
        .on_click(move |index, window, cx| on_select(scope_from_segment(*index), window, cx));
    let sublabel = scope_bar_sublabel(selected, project_name).map(|name| {
        div()
            .id("scope-bar-sublabel")
            .test_support()
            .max_w(px(220.))
            .text_size(px(11.5))
            .text_color(cx.theme().muted_foreground)
            .text_ellipsis()
            .child(name.to_string())
    });
    v_flex()
        .gap(px(2.))
        .child(
            div()
                .id("scope-bar-wrap")
                .test_support()
                .when(!has_project, |wrap| {
                    wrap.tooltip(|window, cx| Tooltip::new(SCOPE_PROJECT_HINT).build(window, cx))
                })
                .child(bar),
        )
        .children(sublabel)
        .into_any_element()
}

/// 落点单选二值（common 自身类型；页面侧与内核 Scope 互转后使用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeChoice {
    User,
    Project,
}

/// 安装对话框落点单选行「用户级 / 项目级」；无项目时项目级禁用并给出提示。
pub fn scope_choice_row(
    cx: &App,
    selected: ScopeChoice,
    has_project: bool,
    on_change: impl Fn(ScopeChoice, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let on_change = Rc::new(on_change);
    h_flex()
        .id("scope-choice-row")
        .test_support()
        .items_center()
        .gap_2()
        .child(
            Radio::new("scope-choice-user")
                .label("用户级")
                .checked(selected == ScopeChoice::User)
                .on_click({
                    let on_change = Rc::clone(&on_change);
                    move |_, window, cx| on_change(ScopeChoice::User, window, cx)
                }),
        )
        .child(
            Radio::new("scope-choice-project")
                .label("项目级")
                .checked(selected == ScopeChoice::Project)
                .disabled(!has_project)
                .on_click({
                    let on_change = Rc::clone(&on_change);
                    move |_, window, cx| on_change(ScopeChoice::Project, window, cx)
                }),
        )
        .when(!has_project, |row| {
            row.child(
                div()
                    .id("scope-choice-hint")
                    .test_support()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(SCOPE_PROJECT_HINT),
            )
        })
        .into_any_element()
}

pub type ProjectSelectState = SelectState<Vec<String>>;

/// 项目下拉选项文案：项目名 + 项目根路径（与顶栏清单同源）。
#[must_use]
pub fn project_option_labels(projects: &[ProjectRow]) -> Vec<String> {
    projects
        .iter()
        .map(|row| format!("{} · {}", row.title, row.path))
        .collect()
}

/// 安装对话框项目下拉（gpui-kit Select 薄包装）：菜单默认 20rem 高只容 ~12 行，
/// 项目清单超出行数时目标行落在过绘视口外不可点——放宽到 34rem 容常规清单全量。
#[must_use]
pub fn project_select(
    state: &Entity<ProjectSelectState>,
    id: &'static str,
) -> impl IntoElement + use<> {
    Select::new(state)
        .id(id)
        .menu_max_h(px(680.))
        .small()
        .w_full()
}

/// 落点路径列表：Agent 名 pill + 等宽逐行路径，边框行形态与删除对话框落点行同款；
/// 路径截断时悬停显示全文。
pub fn target_path_rows(cx: &App, id: &'static str, rows: &[(String, PathBuf)]) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let border = theme.border;
    v_flex()
        .gap_1()
        .children(rows.iter().enumerate().map(|(index, (agent, path))| {
            let path_text = path.display().to_string();
            let full_path = path_text.clone();
            h_flex()
                .id(SharedString::from(format!("{id}-row-{index}")))
                .test_support()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(border)
                .child(pill(cx, PillVariant::Default, agent.as_str()))
                .child({
                    // 路径行文本走 test_text 观察通道（普通 div 文本不进 texts() 录制面，
                    // 落点路径断言的唯一取材口）；test-support 下纯记录，发布构建直通原元素。
                    let observed = full_path.clone();
                    div()
                        .id(SharedString::from(format!("{id}-path-{index}")))
                        .test_support()
                        .min_w_0()
                        .font_family(mono.clone())
                        .text_size(px(11.5))
                        .text_ellipsis()
                        .tooltip(move |window, cx| {
                            Tooltip::new(SharedString::from(full_path.clone())).build(window, cx)
                        })
                        .child(path_text)
                        .test_text(observed)
                })
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        ViewScope, project_option_labels, scope_bar_sublabel, scope_from_segment,
        scope_segment_enabled, scope_segment_index,
    };
    use crate::project_list::ProjectRow;

    #[test]
    fn sublabel_follows_scope_and_project() {
        assert_eq!(
            scope_bar_sublabel(ViewScope::Effective, Some("演示")),
            Some("演示")
        );
        assert_eq!(
            scope_bar_sublabel(ViewScope::Project, Some("演示")),
            Some("演示")
        );
        assert_eq!(scope_bar_sublabel(ViewScope::User, Some("演示")), None);
        assert_eq!(scope_bar_sublabel(ViewScope::Effective, None), None);
        assert_eq!(scope_bar_sublabel(ViewScope::Project, Some("")), None);
    }

    #[test]
    fn project_segment_disabled_only_without_project() {
        assert!(scope_segment_enabled(ViewScope::Project, true));
        assert!(!scope_segment_enabled(ViewScope::Project, false));
        assert!(scope_segment_enabled(ViewScope::Effective, false));
        assert!(scope_segment_enabled(ViewScope::User, false));
    }

    #[test]
    fn segment_index_roundtrip() {
        for (index, scope) in [
            (0, ViewScope::Effective),
            (1, ViewScope::User),
            (2, ViewScope::Project),
        ] {
            assert_eq!(scope_segment_index(scope), index);
            assert_eq!(scope_from_segment(index), scope);
        }
    }

    #[test]
    fn project_options_carry_title_and_path() {
        let projects = vec![ProjectRow {
            key: "k1".to_string(),
            title: "演示".to_string(),
            path: "Z:/demo".to_string(),
            ..ProjectRow::default()
        }];
        assert_eq!(project_option_labels(&projects), vec!["演示 · Z:/demo"]);
    }
}
