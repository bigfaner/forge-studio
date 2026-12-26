use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    px,
};

use crate::project_list::ProjectRow;

use super::tag::{PillVariant, pill};

pub const SCOPE_PROJECT_HINT: &str = "先在项目列表选择项目";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeChoice {
    User,
    Project,
}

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

#[must_use]
pub fn project_option_labels(projects: &[ProjectRow]) -> Vec<String> {
    projects
        .iter()
        .map(|row| format!("{} · {}", row.title, row.path))
        .collect()
}

#[must_use]
pub fn project_select(
    state: &Entity<ProjectSelectState>,
    id: &'static str,
) -> impl IntoElement + use<> {
    Select::new(state).id(id).small().w_full()
}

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
    use super::project_option_labels;
    use crate::project_list::ProjectRow;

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
