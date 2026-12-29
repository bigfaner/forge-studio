use std::fmt::Write as _;

use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, div, px,
};

use super::clipboard::copy_button_with_tooltip;
use super::tag::{PillVariant, branch_pill, chip, commit_pill, pill, pill_preset};
use crate::common::labels::{actor_label, bug_status_pill, short_id, time_label};

pub type BugRowAction = Box<dyn Fn(&mut Window, &mut App) + 'static>;

#[derive(Clone, Copy, Debug)]
pub struct BugCopyInput<'a> {
    pub id: &'a str,
    pub summary: &'a str,
    pub status: &'a str,
    pub error_type: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub commit_hash: Option<&'a str>,
    pub recurrence_of: Option<&'a str>,
    pub suspected: Option<&'a str>,
    pub bug_desc: Option<&'a str>,
    pub trigger_desc: Option<&'a str>,
    pub expected: Option<&'a str>,
    pub actual: Option<&'a str>,
    pub fix_approach: Option<&'a str>,
    pub unresolved_reason: Option<&'a str>,
    pub close_reason: Option<&'a str>,
}

#[must_use]
pub fn format_bug_row_copy_text(row: &forge_project::BugRow) -> String {
    format_bug_copy_text(&BugCopyInput {
        id: &row.id,
        summary: &row.summary,
        status: row.bug_status.as_str(),
        error_type: row.error_type.as_deref(),
        branch: row.branch.as_deref(),
        commit_hash: row.commit_hash.as_deref(),
        recurrence_of: row.recurrence_of.as_deref(),
        suspected: row.suspected.as_deref(),
        bug_desc: Some(&row.bug_desc),
        trigger_desc: Some(&row.trigger_desc),
        expected: Some(&row.expected),
        actual: Some(&row.actual),
        fix_approach: row.fix_approach.as_deref(),
        unresolved_reason: row.unresolved_reason.as_deref(),
        close_reason: row.close_reason.as_deref(),
    })
}

#[must_use]
pub fn format_bug_card_copy_text(bug: &forge_dispatch::studio_read::BugCard) -> String {
    format_bug_copy_text(&BugCopyInput {
        id: &bug.id,
        summary: &bug.summary,
        status: &bug.bug_status,
        error_type: bug.error_type.as_deref(),
        branch: bug.branch.as_deref(),
        commit_hash: bug.commit_hash.as_deref(),
        recurrence_of: bug.recurrence_of.as_deref(),
        suspected: bug.suspected.as_deref(),
        bug_desc: Some(&bug.bug_desc),
        trigger_desc: Some(&bug.trigger_desc),
        expected: Some(&bug.expected),
        actual: Some(&bug.actual),
        fix_approach: bug.fix_approach.as_deref(),
        unresolved_reason: bug.unresolved_reason.as_deref(),
        close_reason: bug.close_reason.as_deref(),
    })
}

#[must_use]
pub fn format_bug_copy_text(input: &BugCopyInput<'_>) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Bug: {}\n", input.summary.trim());
    let _ = writeln!(out, "- ID: `{}`", input.id.trim());
    let _ = writeln!(out, "- 状态: {}", bug_status_pill(input.status).label);
    push_opt_meta(&mut out, "错误类型", input.error_type, false);
    push_opt_meta(&mut out, "分支", input.branch, true);
    push_opt_meta(&mut out, "提交", input.commit_hash, true);
    push_opt_meta(&mut out, "复发自", input.recurrence_of, true);
    push_opt_meta(&mut out, "疑似位置", input.suspected, true);
    push_opt_section(&mut out, "缺陷描述", input.bug_desc);
    push_opt_section(&mut out, "触发 / 复现", input.trigger_desc);
    push_opt_section(&mut out, "期望行为", input.expected);
    push_opt_section(&mut out, "实际行为", input.actual);
    push_opt_section(&mut out, "修复方案", input.fix_approach);
    push_opt_section(&mut out, "未解决原因", input.unresolved_reason);
    push_opt_section(&mut out, "关闭原因", input.close_reason);
    out.trim_end().to_owned()
}

fn push_opt_meta(out: &mut String, label: &str, value: Option<&str>, code: bool) {
    let Some(val) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return;
    };
    if code {
        let _ = writeln!(out, "- {label}: `{val}`");
    } else {
        let _ = writeln!(out, "- {label}: {val}");
    }
}

fn push_opt_section(out: &mut String, heading: &str, value: Option<&str>) {
    let Some(val) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return;
    };
    let _ = writeln!(out, "\n## {heading}\n{val}");
}

#[derive(Clone, Copy, Debug)]
pub struct BugPredecessorView<'a> {
    pub id: &'a str,
    pub status: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub summary: Option<&'a str>,
}

pub struct BugRowView<'a> {
    pub row_id: SharedString,
    pub project_key: &'a str,
    pub id: &'a str,
    pub summary: &'a str,
    pub status: &'a str,
    pub error_type: Option<&'a str>,
    pub error_type_id: Option<SharedString>,
    pub status_id: Option<SharedString>,
    pub branch: Option<&'a str>,
    pub commit_hash: Option<&'a str>,
    pub commit_pill_id: SharedString,
    pub created_at: &'a str,
    pub reporter: &'a str,
    pub predecessor: Option<BugPredecessorView<'a>>,
    pub copy_text: Option<String>,
    pub last: bool,
    pub on_click: Option<BugRowAction>,
    pub on_predecessor_click: Option<BugRowAction>,
    pub on_commit_click: Option<BugRowAction>,
    pub on_status_click: Option<BugRowAction>,
}

impl std::fmt::Debug for BugRowView<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BugRowView")
            .field("row_id", &self.row_id)
            .field("id", &self.id)
            .field("summary", &self.summary)
            .field("status", &self.status)
            .field("error_type", &self.error_type)
            .field("branch", &self.branch)
            .field("commit_hash", &self.commit_hash)
            .field("last", &self.last)
            .finish_non_exhaustive()
    }
}

#[must_use]
pub fn bug_row(cx: &App, view: BugRowView<'_>) -> AnyElement {
    let theme = cx.theme().clone();
    let copy_payload = view
        .copy_text
        .clone()
        .unwrap_or_else(|| fallback_bug_copy_text(&view));
    let BugRowView {
        row_id,
        project_key,
        id,
        summary,
        status,
        error_type,
        error_type_id,
        status_id,
        branch,
        commit_hash,
        commit_pill_id,
        created_at,
        reporter,
        predecessor,
        copy_text: _,
        last,
        on_click,
        on_predecessor_click,
        on_commit_click,
        on_status_click,
    } = view;

    let mut row = h_flex()
        .id(ElementId::Name(row_id.clone()))
        .test_support()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .py(px(9.))
        .px(px(14.));

    if !last {
        row = row.border_b_1().border_color(theme.border);
    }

    if let Some(on_click) = on_click {
        let hover_bg = theme.list_hover;
        row = row
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .on_click(move |_, window, cx| on_click(window, cx));
    }

    let first_line = h_flex()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{row_id}-summary"
                ))))
                .test_support()
                .test_text(SharedString::from(summary.to_owned()))
                .min_w_0()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(summary.to_owned()),
        )
        .child(bug_copy_slot(&row_id, copy_payload))
        .children(predecessor.map(|pred| recurrence_badge(&row_id, pred, on_predecessor_click)));

    let second_line = meta_line(
        cx,
        &row_id,
        project_key,
        id,
        branch,
        commit_hash,
        commit_pill_id,
        created_at,
        reporter,
        on_commit_click,
    );

    let left = v_flex()
        .flex_1()
        .min_w_0()
        .gap(px(3.))
        .child(first_line)
        .child(second_line);

    let trailing = trailing_pills(
        cx,
        &row_id,
        status,
        error_type,
        error_type_id,
        status_id,
        on_status_click,
    );

    row.child(left).child(trailing).into_any_element()
}

fn fallback_bug_copy_text(view: &BugRowView<'_>) -> String {
    format_bug_copy_text(&BugCopyInput {
        id: view.id,
        summary: view.summary,
        status: view.status,
        error_type: view.error_type,
        branch: view.branch,
        commit_hash: view.commit_hash,
        recurrence_of: view.predecessor.map(|p| p.id),
        suspected: None,
        bug_desc: None,
        trigger_desc: None,
        expected: None,
        actual: None,
        fix_approach: None,
        unresolved_reason: None,
        close_reason: None,
    })
}

fn bug_copy_slot(row_id: &SharedString, copy_payload: String) -> AnyElement {
    div()
        .id(ElementId::Name(SharedString::from(format!(
            "{row_id}-copy-slot"
        ))))
        .flex_shrink_0()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(copy_button_with_tooltip(
            SharedString::from(format!("{row_id}-copy")),
            copy_payload,
            "复制 Bug 信息",
        ))
        .into_any_element()
}

fn recurrence_badge(
    row_id: &SharedString,
    pred: BugPredecessorView<'_>,
    on_click: Option<BugRowAction>,
) -> AnyElement {
    let pred_id = pred.id.to_owned();
    let pred_status = pred.status.map(str::to_owned);
    let pred_branch = pred
        .branch
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map(str::to_owned);
    let pred_summary = pred
        .summary
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let slot_id = ElementId::Name(SharedString::from(format!("{row_id}-recurrence-slot")));
    let btn_id = SharedString::from(format!("{row_id}-recurrence"));
    let mut btn = Button::new(btn_id).xsmall().ghost().child(chip(
        "{row_id}-recurrence-chip",
        pill_preset(PillVariant::Amber),
        "复发",
    ));

    if let Some(on_click) = on_click {
        btn = btn.on_click(move |_, window, cx| on_click(window, cx));
    }

    div()
        .id(slot_id)
        .flex_shrink_0()
        .on_click(|_, _, cx| cx.stop_propagation())
        .tooltip(move |window, cx| {
            let pred_id = pred_id.clone();
            let pred_status = pred_status.clone();
            let pred_branch = pred_branch.clone();
            let pred_summary = pred_summary.clone();
            Tooltip::element(move |_, cx| {
                recurrence_tooltip_body(
                    cx,
                    &pred_id,
                    pred_status.as_deref(),
                    pred_branch.as_deref(),
                    pred_summary.as_deref(),
                )
            })
            .build(window, cx)
        })
        .child(btn)
        .into_any_element()
}

fn recurrence_tooltip_body(
    cx: &App,
    pred_id: &str,
    pred_status: Option<&str>,
    pred_branch: Option<&str>,
    pred_summary: Option<&str>,
) -> AnyElement {
    let theme = cx.theme();
    let short = format!("Bug {}", short_id(pred_id));
    let mut header = h_flex().items_center().gap(px(6.)).child(
        div()
            .font_family(theme.mono_font_family.clone())
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.foreground)
            .child(short),
    );
    if let Some(status) = pred_status.filter(|s| !s.is_empty()) {
        let displayed = bug_status_pill(status);
        header = header.child(pill(cx, displayed.variant, displayed.label));
    }

    let mut body = v_flex().max_w(px(320.)).gap(px(4.)).child(header);
    if let Some(branch) = pred_branch {
        body = body.child(
            div()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .child(branch.to_owned()),
        );
    }
    if let Some(summary) = pred_summary {
        body = body.child(
            div()
                .text_size(px(12.))
                .text_color(theme.secondary_foreground)
                .child(summary.to_owned()),
        );
    }
    body.into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "元信息行拼接 5 项独立显示字段与 commit 回调，拆结构体无必要"
)]
fn meta_line(
    cx: &App,
    row_id: &SharedString,
    project_key: &str,
    id: &str,
    branch: Option<&str>,
    commit_hash: Option<&str>,
    commit_pill_id: SharedString,
    created_at: &str,
    reporter: &str,
    on_commit_click: Option<BugRowAction>,
) -> AnyElement {
    let theme = cx.theme();
    let short_label = format!("Bug {}", short_id(id));
    let mut line = h_flex()
        .min_w_0()
        .items_center()
        .gap(px(5.))
        .overflow_hidden()
        .text_size(px(11.))
        .text_color(theme.muted_foreground)
        .child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{row_id}-short"
                ))))
                .test_support()
                .test_text(SharedString::from(short_label.clone()))
                .flex_shrink_0()
                .font_family(theme.mono_font_family.clone())
                .child(short_label),
        );

    if let Some(branch) = branch.map(str::trim).filter(|b| !b.is_empty()) {
        line = line.child(meta_sep()).child(branch_pill(branch));
    }

    if let Some(hash) = commit_hash.map(str::trim).filter(|h| !h.is_empty()) {
        let slot_id = ElementId::Name(SharedString::from(format!("{commit_pill_id}-slot")));
        let project_key = SharedString::from(project_key.to_owned());
        let pill_el = commit_pill(
            commit_pill_id,
            cx,
            move |_| project_key.clone(),
            hash.to_owned(),
            move |window, cx| {
                if let Some(on_commit) = on_commit_click.as_ref() {
                    on_commit(window, cx);
                }
            },
        );
        line = line.child(meta_sep()).child(
            div()
                .id(slot_id)
                .flex_shrink_0()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(pill_el),
        );
    }

    let time = time_label(created_at);
    if !time.is_empty() {
        line = line
            .child(meta_sep())
            .child(div().flex_shrink_0().child(time));
    }

    let actor = actor_label(Some(reporter));
    if !actor.is_empty() {
        line = line.child(meta_sep()).child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(actor),
        );
    }

    line.into_any_element()
}

fn meta_sep() -> AnyElement {
    div().flex_shrink_0().child("·").into_any_element()
}

fn trailing_pills(
    cx: &App,
    row_id: &SharedString,
    status: &str,
    error_type: Option<&str>,
    error_type_id: Option<SharedString>,
    status_id: Option<SharedString>,
    on_status_click: Option<BugRowAction>,
) -> AnyElement {
    let theme = cx.theme();
    let mut trailing = h_flex().flex_shrink_0().items_center().gap(px(6.));

    if let Some(error_type) = error_type.map(str::trim).filter(|ty| !ty.is_empty()) {
        let tag = chip(
            error_type_id.clone().map_or_else(
                || SharedString::from(format!("tag-{error_type}")),
                |id| SharedString::from(format!("{id}-chip")),
            ),
            pill_preset(PillVariant::Gray),
            div()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.))
                .child(error_type.to_owned()),
        );
        let el = match error_type_id {
            Some(id) => div()
                .id(ElementId::Name(id))
                .test_support()
                .flex_shrink_0()
                .child(tag)
                .into_any_element(),
            None => div().flex_shrink_0().child(tag).into_any_element(),
        };
        trailing = trailing.child(el);
    }

    let displayed = bug_status_pill(status);
    let status_el = match (status == "open", on_status_click) {
        (true, Some(on_click)) => {
            let label = format!("{} ▾", displayed.label);
            let pill_inner = pill(cx, displayed.variant, label);
            let pill_node = match status_id {
                Some(id) => div()
                    .id(ElementId::Name(id))
                    .test_support()
                    .test_text(SharedString::from(displayed.label))
                    .child(pill_inner)
                    .into_any_element(),
                None => pill_inner,
            };
            let btn = Button::new(SharedString::from(format!("{row_id}-status-btn")))
                .xsmall()
                .ghost()
                .child(pill_node)
                .on_click(move |_, window, cx| on_click(window, cx));
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{row_id}-status-slot"
                ))))
                .flex_shrink_0()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(btn)
                .into_any_element()
        }
        _ => match status_id {
            Some(id) => div()
                .id(ElementId::Name(id))
                .test_support()
                .test_text(SharedString::from(displayed.label))
                .flex_shrink_0()
                .child(pill(cx, displayed.variant, displayed.label))
                .into_any_element(),
            None => pill(cx, displayed.variant, displayed.label),
        },
    };
    trailing.child(status_el).into_any_element()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        ElementId, Render, SharedString, TestAppContext, VisualTestContext, Window, px,
    };

    use super::{BugPredecessorView, BugRowView, bug_row};

    struct Host {
        row: Rc<Cell<u32>>,
        pred: Rc<Cell<u32>>,
        commit: Rc<Cell<u32>>,
    }

    impl Render for Host {
        fn render(
            &mut self,
            _window: &mut Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            let row = Rc::clone(&self.row);
            let pred = Rc::clone(&self.pred);
            let commit = Rc::clone(&self.commit);
            bug_row(
                cx,
                BugRowView {
                    row_id: SharedString::from("test-bug-row"),
                    project_key: "proj-test",
                    id: "b1a2c3d4-0000-0000-0000-000000000001",
                    summary: "列表刷新后选中状态丢失",
                    status: "open",
                    error_type: Some("state-drift"),
                    error_type_id: Some(SharedString::from("test-bug-type")),
                    status_id: Some(SharedString::from("test-bug-status")),
                    branch: Some("feat/bug-row"),
                    commit_hash: Some("deadbeef12345678"),
                    commit_pill_id: SharedString::from("test-bug-commit"),
                    created_at: "2026-12-21T07:01:42.619Z",
                    reporter: "claude",
                    predecessor: Some(BugPredecessorView {
                        id: "a9b8c7d6-0000-0000-0000-000000000000",
                        status: Some("fixed"),
                        branch: Some("main"),
                        summary: Some("前序同源状态缺陷"),
                    }),
                    copy_text: None,
                    last: false,
                    on_click: Some(Box::new(move |_, _| {
                        row.set(row.get() + 1);
                    })),
                    on_predecessor_click: Some(Box::new(move |_, _| {
                        pred.set(pred.get() + 1);
                    })),
                    on_commit_click: Some(Box::new(move |_, _| {
                        commit.set(commit.get() + 1);
                    })),
                    on_status_click: None,
                },
            )
        }
    }

    #[gpui_kit::test]
    fn bug_row_renders_fields_and_stops_badge_propagation(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            crate::theme::apply_studio_theme(cx);
        });
        let row_clicks = Rc::new(Cell::new(0));
        let pred_clicks = Rc::new(Cell::new(0));
        let commit_clicks = Rc::new(Cell::new(0));

        let row_c = Rc::clone(&row_clicks);
        let pred_c = Rc::clone(&pred_clicks);
        let commit_c = Rc::clone(&commit_clicks);

        let window = cx.add_window(|_, _| Host {
            row: row_c,
            pred: pred_c,
            commit: commit_c,
        });
        let mut vcx = VisualTestContext::from_window(*window, cx);
        vcx.run_until_parked();

        vcx.update(|window, cx| {
            window.render_frame(cx);
            let row = window
                .try_find(ElementId::from("test-bug-row"))
                .expect("bug_row should exist");
            assert!(row.bounds().size.width > px(0.));

            let pred_btn = window
                .try_find(ElementId::from("test-bug-row-recurrence"))
                .expect("recurrence badge should exist");
            assert!(pred_btn.bounds().size.width > px(0.));

            let commit_pill = window
                .try_find(ElementId::from("test-bug-commit"))
                .expect("commit pill should exist");
            assert!(commit_pill.bounds().size.width > px(0.));

            let branch_chip = window
                .try_find(ElementId::from("tag-feat/bug-row"))
                .expect("branch chip should exist");
            assert!(branch_chip.bounds().size.width > px(0.));

            let error_type = window
                .try_find(ElementId::from("test-bug-type"))
                .expect("error type pill should exist");
            assert!(error_type.bounds().size.width > px(0.));

            let status = window
                .try_find(ElementId::from("test-bug-status"))
                .expect("status pill should exist");
            assert!(status.bounds().size.width > px(0.));
        });

        let pred_center = vcx.update(|window, _| {
            window
                .find(ElementId::from("test-bug-row-recurrence"))
                .bounds()
                .center()
        });
        vcx.simulate_click(pred_center, gpui_kit::Modifiers::default());
        assert_eq!(pred_clicks.get(), 1);
        assert_eq!(row_clicks.get(), 0);

        let commit_center = vcx.update(|window, _| {
            window
                .find(ElementId::from("test-bug-commit"))
                .bounds()
                .center()
        });
        vcx.simulate_click(commit_center, gpui_kit::Modifiers::default());
        assert_eq!(commit_clicks.get(), 1);
        assert_eq!(row_clicks.get(), 0);

        let row_center = vcx.update(|window, _| {
            window
                .find(ElementId::from("test-bug-row"))
                .bounds()
                .center()
        });
        vcx.simulate_click(row_center, gpui_kit::Modifiers::default());
        assert_eq!(row_clicks.get(), 1);
    }
}
