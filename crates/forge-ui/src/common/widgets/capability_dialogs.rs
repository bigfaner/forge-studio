use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, TestSupportExt as _, Window, div, px,
};

use super::dialog::dialog_footer_buttons;
use super::tag::{PillVariant, pill};

pub type DialogCallback = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteTargetItem {
    pub agent_label: &'static str,
    pub scope_label: String,
    pub path_display: String,
    pub failed_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteGroupFailure {
    pub id: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteTargetGroup {
    pub label: String,
    pub targets: Vec<DeleteTargetItem>,
    pub failures: Vec<DeleteGroupFailure>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteDialogSpec {
    pub title: String,
    pub lead_text: &'static str,
    pub confirm_label: String,
    pub cancel_id: &'static str,
    pub confirm_id: &'static str,
    pub groups: Vec<DeleteTargetGroup>,
}

#[must_use]
pub fn delete_target_row(
    cx: &App,
    item: &DeleteTargetItem,
    border: Hsla,
    mono: SharedString,
) -> AnyElement {
    let row = h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .px(px(10.))
        .py(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(border)
        .child(pill(cx, PillVariant::Default, item.agent_label));
    let Some(reason) = item.failed_reason.clone() else {
        return row
            .child(
                div()
                    .min_w_0()
                    .font_family(mono)
                    .text_size(px(11.5))
                    .text_ellipsis()
                    .child(item.path_display.clone()),
            )
            .into_any_element();
    };
    row.items_start()
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(cx.theme().muted_foreground)
                .child(item.scope_label.clone()),
        )
        .child(pill(cx, PillVariant::Amber, "卸载失败"))
        .child(
            div()
                .id(SharedString::from(reason.clone()))
                .test_support()
                .flex_1()
                .min_w_0()
                .text_size(px(11.5))
                .child(reason),
        )
        .into_any_element()
}

fn render_delete_group(
    cx: &App,
    group: &DeleteTargetGroup,
    border: Hsla,
    mono: &SharedString,
    muted: Hsla,
) -> Vec<AnyElement> {
    let mut rows: Vec<AnyElement> = Vec::new();
    rows.push(
        h_flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(group.label.clone()),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(format!("{} 条", group.targets.len())),
            )
            .into_any_element(),
    );
    for target in &group.targets {
        rows.push(delete_target_row(cx, target, border, mono.clone()));
    }
    for failure in &group.failures {
        rows.push(
            div()
                .id(SharedString::from(failure.id.clone()))
                .test_support()
                .flex_1()
                .min_w_0()
                .text_size(px(11.5))
                .text_color(muted)
                .child(format!("扫描失败：{}", failure.reason))
                .into_any_element(),
        );
    }
    rows
}

pub fn open_delete_cascade_dialog(
    window: &mut Window,
    cx: &mut App,
    spec: DeleteDialogSpec,
    on_confirm: DialogCallback,
    on_cancel: DialogCallback,
) {
    let border = cx.theme().border;
    let mono = cx.theme().mono_font_family.clone();
    let muted = cx.theme().muted_foreground;
    window.open_dialog(cx, move |dialog, _, cx: &mut App| {
        let mut rows: Vec<AnyElement> = Vec::new();
        for group in &spec.groups {
            rows.extend(render_delete_group(cx, group, border, &mono, muted));
        }
        let has_groups = !spec.groups.is_empty();
        let on_click_confirm = {
            let on_confirm = Rc::clone(&on_confirm);
            move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                on_confirm(window, cx);
            }
        };
        let on_ok_confirm = Rc::clone(&on_confirm);
        let on_cancel_action = Rc::clone(&on_cancel);
        dialog
            .w(px(560.))
            .title(spec.title.clone())
            .child(
                v_flex()
                    .p_4()
                    .gap_2()
                    .child(div().text_size(px(12.)).child(spec.lead_text))
                    .when(has_groups, |block| {
                        block
                            .child(div().text_size(px(12.)).child(
                                "将从以下 Agent 级联卸载（只卸技能/专家资产，不动 MCP、hooks、托管块）：",
                            ))
                            .children(rows)
                    })
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(
                                "删除后正本与各 Agent 落点一并移除，不可撤销；落点删除前不做备份。",
                            ),
                    ),
            )
            .footer(dialog_footer_buttons(
                spec.cancel_id,
                spec.confirm_id,
                spec.confirm_label.clone(),
                Button::danger,
                on_click_confirm,
            ))
            .on_ok(move |_, window, cx| {
                on_ok_confirm(window, cx);
                true
            })
            .on_cancel(move |_, window, cx| {
                on_cancel_action(window, cx);
                true
            })
    });
}

pub fn open_unsaved_guard_dialog(window: &mut Window, cx: &mut App, on_discard: DialogCallback) {
    let muted = cx.theme().muted_foreground;
    window.open_dialog(cx, move |dialog, _, _cx: &mut App| {
        let on_click_discard = {
            let on_discard = Rc::clone(&on_discard);
            move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                on_discard(window, cx);
            }
        };
        let on_ok_discard = Rc::clone(&on_discard);
        dialog
            .w(px(480.))
            .title("放弃未保存的修改？")
            .child(
                div()
                    .p_4()
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child("当前编辑内容尚未保存，离开后将丢失这些修改。"),
            )
            .footer(dialog_footer_buttons(
                "unsaved-guard-cancel",
                "unsaved-guard-discard",
                "放弃修改",
                Button::danger,
                on_click_discard,
            ))
            .on_ok(move |_, window, cx| {
                on_ok_discard(window, cx);
                true
            })
    });
}
