//! 状态流转弹窗（ui-usage §3.2）走查：三态——无选中禁用 / 须填理由 / 禁用边阻断原因。

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Entity, Pixels, Window, px, size};

use forge_ui::common::dialogs::{
    TransitionCheck, TransitionDialogData, TransitionDialogState, TransitionEdge,
    TransitionEdgeVerdict, transition_dialog,
};
use forge_ui::common::widgets::{PillVariant, dialog::DIALOG_MIN_WIDTH};
use gpui_kit::component::WindowExt as _;

use super::support::{click, expect_viewport, scenario_at};
use crate::harness::{Anchor, Scenario, Step, settle_when};

type StateCell = Rc<RefCell<Option<Entity<TransitionDialogState>>>>;
type ConfirmedCell = Rc<RefCell<Option<(String, String)>>>;
type DocsCell = Rc<RefCell<bool>>;

fn make_data(confirmed: &ConfirmedCell, docs: &DocsCell) -> TransitionDialogData {
    let confirmed = Rc::clone(confirmed);
    let docs = Rc::clone(docs);
    TransitionDialogData {
        title: "状态流转 · spec guard-spec".into(),
        status_variant: PillVariant::Amber,
        status_label: "待评审".into(),
        checks: vec![
            TransitionCheck {
                label: "验收证据齐备".into(),
                passed: true,
            },
            TransitionCheck {
                label: "质量门全绿".into(),
                passed: false,
            },
        ],
        docs: vec!["spec.md".into(), "design.md".into()],
        edges: vec![
            TransitionEdge {
                id: "e-approve".into(),
                from_label: "待评审".into(),
                from_variant: PillVariant::Amber,
                to_label: "已批准".into(),
                to_variant: PillVariant::Green,
                verdict: TransitionEdgeVerdict::Switchable,
                description: "评审通过后进入实现，理由记入审计台账。".into(),
                blocked_reason: None,
            },
            TransitionEdge {
                id: "e-reject".into(),
                from_label: "待评审".into(),
                from_variant: PillVariant::Amber,
                to_label: "草稿".into(),
                to_variant: PillVariant::Gray,
                verdict: TransitionEdgeVerdict::NoteRequired,
                description: "驳回退回草稿必须附理由。".into(),
                blocked_reason: None,
            },
            TransitionEdge {
                id: "e-discard".into(),
                from_label: "待评审".into(),
                from_variant: PillVariant::Amber,
                to_label: "已废弃".into(),
                to_variant: PillVariant::Red,
                verdict: TransitionEdgeVerdict::PreconditionsUnmet,
                description: "废弃前须完成前置目标收口。".into(),
                blocked_reason: Some("仍有 2 个目标未完成，先收口再废弃".into()),
            },
        ],
        on_confirm: Some(Rc::new(move |edge, note, _window, _cx| {
            *confirmed.borrow_mut() = Some((edge.id.to_string(), note.to_owned()));
        })),
        on_docs: Some(Rc::new(move |_window, _cx| {
            *docs.borrow_mut() = true;
        })),
    }
}

fn open_transition(describe: &'static str, cell: StateCell, confirmed: ConfirmedCell, docs: DocsCell) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            window.close_dialog(cx);
            let state = TransitionDialogState::new(
                make_data(&confirmed, &docs),
                window,
                cx,
            );
            let open_state = state.clone();
            window.open_dialog(cx, move |_, window, cx| {
                transition_dialog(&open_state, window, cx)
            });
            *cell.borrow_mut() = Some(state);
        }),
    }
}

fn find_last(window: &Window, name: &str) -> Option<gpui_kit::Bounds<Pixels>> {
    window
        .find_all(ElementId::Name(name.to_string().into()))
        .into_iter()
        .filter(gpui_kit::test::ElementSnapshot::visible)
        .map(|el| el.bounds())
        .next_back()
}

fn settle_open(describe: &'static str) -> Step {
    settle_when(describe, |_, window, _| {
        find_last(window, "tr-body").is_some()
    })
}

fn expect_confirm(describe: &'static str, cell: StateCell, enabled: bool) -> Step {
    Step::ExpectState(Box::new(move |_, window, cx| {
        let state = cell
            .borrow()
            .as_ref()
            .expect("弹窗状态应在开窗时构造")
            .clone();
        let can = state.read(cx).can_confirm(cx);
        assert_eq!(
            can, enabled,
            "{describe}：确认按钮可用性应为 {enabled}，实测 {can}"
        );
        let confirm = find_last(window, "tr-confirm").expect("确认按钮应在场");
        assert!(confirm.size.height > px(0.), "{describe}：确认按钮应可见");
    }))
}

fn anchor(name: &'static str) -> Anchor {
    Anchor::By(ElementId::Name(name.to_string().into()))
}

fn select_edge(describe: &'static str, index: usize) -> Step {
    let name = match index {
        0 => "tr-edge-0",
        1 => "tr-edge-1",
        _ => "tr-edge-2",
    };
    click(describe, anchor(name))
}

fn transition_dialog_scenario() -> Scenario {
    let state_cell: StateCell = Rc::default();
    let confirmed: ConfirmedCell = Rc::default();
    let docs: DocsCell = Rc::default();

    scenario_at(
        size(px(1280.), px(840.)),
        "transition-dialog",
        vec![
            open_transition(
                "打开状态流转弹窗（最小宽度档，无选中）",
                Rc::clone(&state_cell),
                Rc::clone(&confirmed),
                Rc::clone(&docs),
            ),
            settle_open("状态流转弹窗入场就绪"),
            Step::ExpectState(expect_viewport(size(px(1280.), px(840.)))),
            Step::ExpectState(Box::new(|_, window, _| {
                let surface = window
                    .try_find(ElementId::from("surface"))
                    .expect("弹窗 surface 应在场");
                let width = surface.bounds().size.width.as_f32();
                assert!(
                    (width - DIALOG_MIN_WIDTH).abs() <= 5.0,
                    "弹窗宽应为 {DIALOG_MIN_WIDTH}，实测 {width}"
                );
                for name in [
                    "tr-check-0",
                    "tr-check-1",
                    "tr-doc-chip-0",
                    "tr-edge-0",
                    "tr-edge-1",
                    "tr-edge-2",
                    "tr-block-2",
                ] {
                    assert!(find_last(window, name).is_some(), "元素 {name} 应在场");
                }
            })),
            expect_confirm("无选中", Rc::clone(&state_cell), false),
            Step::Snapshot("shell-transition-disabled"),
            click("点击参考文档 chip", anchor("tr-doc-chip-0")),
            Step::ExpectState(Box::new(move |_, _, _| {
                assert!(
                    *docs.borrow(),
                    "点击参考文档 chip 应发出文档序列弹窗请求"
                );
            })),
            select_edge("点击禁用边单选", 2),
            expect_confirm("选中禁用边为空转", Rc::clone(&state_cell), false),
            select_edge("点击须填理由边单选", 1),
            expect_confirm("选中须填理由边、理由为空", Rc::clone(&state_cell), false),
            Step::ExpectState({
                let state_cell = Rc::clone(&state_cell);
                Box::new(move |_, _, cx| {
                    let state = state_cell.borrow().as_ref().expect("弹窗已开").clone();
                    assert!(
                        state.read(cx).selected_note_required(),
                        "选中边 1 应为须填理由边"
                    );
                })
            }),
            Step::Snapshot("shell-transition-note"),
            Step::Act {
                describe: "填入流转理由",
                action: {
                    let state_cell = Rc::clone(&state_cell);
                    Box::new(move |_, window, cx| {
                        let state = state_cell.borrow().as_ref().expect("弹窗已开").clone();
                        state.update(cx, |dialog, cx| {
                            dialog.set_note_value("评审证据不齐，退回补齐", window, cx);
                        });
                    })
                },
            },
            expect_confirm("理由已填", Rc::clone(&state_cell), true),
            Step::Snapshot("shell-transition-ready"),
            click("点击确认切换", anchor("tr-confirm")),
            Step::ExpectState(Box::new(move |_, _, _| {
                let confirmed = confirmed.borrow().clone();
                let got = confirmed.expect("确认回调应触发");
                assert_eq!(got.0, "e-reject", "确认应携带选中边 id");
                assert_eq!(got.1, "评审证据不齐，退回补齐", "确认应携带理由");
            })),
        ],
    )
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![transition_dialog_scenario()]
}
