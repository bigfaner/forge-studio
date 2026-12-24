use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _,
    Window, div, px,
};

use super::tag::{
    EntryStatus, InstallBadge, PillVariant, install_badges, pill, status_pill_variant,
    status_pills, status_word,
};
use super::text::{mono_text_block, mono_text_lines};
use crate::catalog::{Entry, Origin};

pub type DetailAction = dyn Fn(&Entry, &mut Window, &mut App);

#[must_use]
pub fn detail_badges(
    cx: &App,
    builtin: bool,
    install: impl FnOnce() -> Vec<InstallBadge>,
    statuses: &[EntryStatus],
) -> AnyElement {
    if builtin {
        install_badges(cx, &install()).into_any_element()
    } else {
        status_pills(cx, &crate::catalog::agent_display_names(), statuses)
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "详情头签名按 studio-ui-kit-reuse architecture §2 固定，参数均为渲染所需上下文"
)]
#[expect(
    clippy::too_many_lines,
    reason = "详情头两行结构（标题行 + 次行状态）一体成形，拆分会割裂布局上下文"
)]
pub fn detail_head(
    cx: &App,
    id_prefix: &'static str,
    entry: &Entry,
    busy: bool,
    uninstalling: bool,
    badges: AnyElement,
    on_edit: Option<Rc<DetailAction>>,
    on_delete: Option<Rc<DetailAction>>,
    on_install: Rc<DetailAction>,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let popover = theme.popover;
    let border = theme.border;
    let builtin = entry.origin == Origin::Builtin;
    let install_id = SharedString::from(format!("{id_prefix}-install-{}", entry.name));
    let delete_id = SharedString::from(format!("{id_prefix}-delete-{}", entry.name));
    let edit_id = SharedString::from(format!("{id_prefix}-edit-{}", entry.name));
    let install_disabled = busy || (!builtin && !entry.enabled && !uninstalling);
    let entry = entry.clone();
    let entry_for_delete = entry.clone();
    let entry_for_edit = entry.clone();
    let digest_row = h_flex()
        .gap_2()
        .when_some(entry.canonical.as_deref(), |row, digest| {
            let prefix: String = digest.chars().take(8).collect();
            row.child(
                div()
                    .font_family(mono.clone())
                    .text_size(px(10.5))
                    .text_color(muted)
                    .child(format!("sha {prefix}")),
            )
        })
        // 状态文案用启用词表值（与列表开关、toast 同源同词）；
        // 独占次行且不与行尾动作按钮同排（bounds 不相交）。
        .when(!builtin, |row| {
            let (variant, word) = if entry.enabled {
                (PillVariant::Green, "已启用")
            } else {
                (PillVariant::Default, "已禁用")
            };
            row.child(
                div()
                    .id(SharedString::from(format!("{id_prefix}-status-{}", entry.name)))
                    .test_support()
                    .aria_label(word)
                    .gap_2()
                    .child(pill(cx, variant, word))
                    .when(!entry.enabled, |cell| {
                        cell.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(muted)
                                .child("已禁用，启用后可安装"),
                        )
                    }),
            )
        });
    // 头部两行：首行 = 标题 + 徽标 + 行尾动作按钮，次行 = sha/状态文案，
    // 状态文案与按钮不同排，bounds 恒不相交。
    v_flex()
        .flex_shrink_0()
        .px(px(16.))
        .py(px(12.))
        .gap_2()
        .bg(popover)
        .border_b_1()
        .border_color(border)
        .child(
            h_flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id(SharedString::from(format!("{id_prefix}-title")))
                        .test_support()
                        .font_family(mono)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(15.))
                        .child(entry.name.clone()),
                )
                .child(badges)
                .child(
                    h_flex()
                        .ml_auto()
                        .items_center()
                        .gap_2()
                        .when(!builtin, |row| match on_edit {
                            Some(on_edit) => row.child(
                                Button::new(edit_id)
                                    .small()
                                    .ghost()
                                    .label("编辑")
                                    .disabled(busy)
                                    .on_click(move |_, window, cx| {
                                        on_edit(&entry_for_edit, window, cx);
                                    }),
                            ),
                            None => row,
                        })
                        .child(
                            Button::new(install_id)
                                .small()
                                .primary()
                                .label(if uninstalling {
                                    "从 Agent 卸载"
                                } else {
                                    "安装到 Agent"
                                })
                                .disabled(install_disabled)
                                .on_click({
                                    let entry = entry.clone();
                                    move |_, window, cx| on_install(&entry, window, cx)
                                }),
                        )
                        .when(!builtin, |row| match on_delete {
                            Some(on_delete) => row.child(
                                Button::new(delete_id)
                                    .small()
                                    .danger()
                                    .label("删除")
                                    .disabled(busy)
                                    .on_click(move |_, window, cx| {
                                        on_delete(&entry_for_delete, window, cx);
                                    }),
                            ),
                            None => row,
                        }),
                ),
        )
        .child(digest_row)
        .into_any_element()
}

pub fn agent_render_block(
    cx: &App,
    unavailable: Option<String>,
    files: &[(String, String)],
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    if let Some(reason) = unavailable {
        return mono_text_block(cx, &reason).into_any_element();
    }
    v_flex()
        .children(files.iter().map(|(path, text)| {
            v_flex()
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_size(px(11.5))
                        .text_color(muted)
                        .px(px(16.))
                        .py(px(6.))
                        .child(path.clone()),
                )
                .child(mono_text_lines(cx, text))
        }))
        .into_any_element()
}

pub fn entry_toggle(
    id: impl Into<ElementId>,
    enabled: bool,
    on_toggle: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    Switch::new(id.into())
        .small()
        .checked(enabled)
        .tooltip("启用/禁用")
        .on_click(move |checked: &bool, window, cx: &mut App| on_toggle(checked, window, cx))
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "对话框行是纯渲染函数，参数均为渲染所需上下文"
)]
pub fn install_pick_row(
    id_prefix: &'static str,
    ix: usize,
    agent: &'static str,
    enabled: bool,
    checked: bool,
    status: Option<EntryStatus>,
    border: Hsla,
    on_pick: impl Fn(&ClickEvent, &mut Window, &mut App) + Clone + 'static,
    cx: &mut App,
) -> AnyElement {
    let mut row = h_flex()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap_2()
        .px(px(10.))
        .py(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(border)
        .id(SharedString::from(format!("{id_prefix}-install-row-{ix}")))
        .test_support();
    if enabled {
        row = row.cursor_pointer().on_click(on_pick.clone());
    }
    if enabled {
        row = row.child(
            Checkbox::new(SharedString::from(format!("{id_prefix}-install-opt-{ix}")))
                .small()
                .label(agent)
                .checked(checked),
        );
    } else {
        row = row.child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(agent),
        );
    }
    if let Some(status) = status {
        row = row.child(pill(cx, status_pill_variant(status), status_word(status)));
    }
    row.into_any_element()
}
