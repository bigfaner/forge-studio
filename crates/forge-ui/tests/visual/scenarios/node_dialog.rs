//! 节点详情弹窗两型（ui-usage §3.4）与修订记录卡（§3.3）走查。

use super::support::{click, scenario, scenario_at, WALKTHROUGH_SIZE};

use gpui_kit::AppContext as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    App, Context, ElementId, IntoElement, Pixels, Render, SharedString, Size, Window, px,
};

use forge_ui::common::dialogs::{
    DetailAction, DetailDialogData, DetailDialogKind, DetailRow, detail_dialog,
};
use forge_ui::common::widgets::{
    HistoryEntry, HistoryLine, HistoryPill, HistoryVerdict, PillVariant, history_card,
};
use gpui_kit::component::WindowExt as _;

use crate::harness::{Scenario, Step, id, settle_when};

type ActionCell = std::rc::Rc<std::cell::Cell<bool>>;

fn pill(label: &'static str, variant: PillVariant) -> DetailRow {
    DetailRow::pill("状态", variant, label)
}

fn open_detail(describe: &'static str, data: DetailDialogData) -> Step {
    let data = std::rc::Rc::new(data);
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            window.close_dialog(cx);
            let data = std::rc::Rc::clone(&data);
            window.open_dialog(cx, move |_, window, cx| detail_dialog(&data, window, cx));
        }),
    }
}

/// 前一弹窗实例关闭动画期间仍在元素树里，同名 id 会双实例并存在：
/// 不用 try_find（歧义即 panic），`find_all` 取最后一个可见匹配。
fn find_last(window: &Window, name: &str) -> Option<gpui_kit::Bounds<Pixels>> {
    window
        .find_all(ElementId::Name(SharedString::from(name.to_string())))
        .into_iter()
        .filter(gpui_kit::test::ElementSnapshot::visible)
        .map(|el| el.bounds())
        .next_back()
}

fn settle_detail(describe: &'static str) -> Step {
    settle_when(describe, |_, window, _| {
        find_last(window, "detail-body").is_some()
    })
}

fn settle_body_stable(describe: &'static str) -> Step {
    let last = std::cell::RefCell::new(None);
    settle_when(describe, move |_, window, _| {
        let bounds = find_last(window, "detail-body");
        let stable = bounds.is_some() && *last.borrow() == bounds;
        *last.borrow_mut() = bounds;
        stable
    })
}

#[expect(clippy::too_many_lines, reason = "三型弹窗编排：布局断言与动作链在同一场景")]
fn detail_dialog_scenario() -> Scenario {
    let long_text = "长摘要文本验证值不折行——这一段足够长以超过弹窗键值行的可用宽度，\
        如果值折行则行高翻倍、断言立即失败，覆盖 stacked 型值不折行的验收口径。";
    let stacked_rows = vec![
        pill("进行中", PillVariant::Green),
        DetailRow::text("类型", "Spec 修订"),
        DetailRow::text("负责人", "worker-4"),
        DetailRow::text("分支", "plugins"),
        DetailRow::text("更新", "2026-12-20 21:00"),
        DetailRow::text("摘要", long_text),
    ];
    let wide_rows = vec![
        DetailRow::text("任务", "4.3 节点详情弹窗"),
        DetailRow::text("状态", "进行中"),
        DetailRow::text("负责人", "worker-4"),
        DetailRow::text("前置", "4.2 状态流转弹窗"),
        DetailRow::text("优先级", "P1"),
        DetailRow::text("错误类型", "布局偏差"),
        DetailRow::text("更新", "2026-12-20 21:00"),
        DetailRow::text("耗时", "1h 24m"),
    ];

    let expect_layout = |describe: &'static str, stacked: bool, width_range: (f32, f32)| -> Step {
        Step::ExpectState(Box::new(move |_: &forge_ui::Studio, window, cx| {
            let _ = cx;
            let surface = find_last(window, "surface")
                .expect("弹窗 surface 应在场且可见");
            assert!(
                surface.size.width.as_f32() >= width_range.0
                    && surface.size.width.as_f32() <= width_range.1,
                "{describe}：弹窗宽应在 {width_range:?}，实测 {surface:?}"
            );
            let key0 = find_last(window, "detail-key-0").expect("键列元素 detail-key-0 应在场");
            let key1 = find_last(window, "detail-key-1").expect("键列元素 detail-key-1 应在场");
            // DescriptionList 标签格自带 8px 内边距：锚点测的是内容盒（52px），
            // 键列 68px 用「值格左缘 − 键锚左缘」整列跨度断言。
            let value0 = find_last(window, "detail-value-0").expect("值元素 detail-value-0 应在场");
            let column = value0.left().as_f32() - key0.left().as_f32();
            assert!(
                (67.0..=69.0).contains(&column),
                "{describe}：键列跨度应为 68px，实测 {column}"
            );
            if stacked {
                assert!(
                    key1.top() > key0.bottom(),
                    "{describe}：stacked 应为单列，键 0 与键 1 不同行"
                );
                for ix in [0, 5] {
                    let value = find_last(window, &format!("detail-value-{ix}"))
                        .expect("值元素应在场");
                    assert!(
                        value.size.height <= px(24.),
                        "{describe}：值 {ix} 不折行应单行，高度 {value:?}"
                    );
                }
            } else {
                assert_eq!(
                    key0.top(),
                    key1.top(),
                    "{describe}：wide 应两列，键 0 与键 1 同行"
                );
                let key2 = find_last(window, "detail-key-2").expect("键列元素 detail-key-2 应在场");
                assert!(
                    key2.top() > key0.bottom(),
                    "{describe}：wide 两列键 2 应换行到第二行"
                );
            }
        }))
    };

    let entered: ActionCell = std::rc::Rc::default();
    let open_action = {
        let entered = std::rc::Rc::clone(&entered);
        open_detail(
            "关闭前序弹窗并打开带「进入…」动作的节点详情弹窗",
            DetailDialogData {
                title: "Spec 节点 · studio-shell-common/4.3".into(),
                badge: None,
                desc: Some("stacked 型详情 + 进入动作".into()),
                kind: DetailDialogKind::Stacked,
                rows: vec![pill("待评审", PillVariant::Amber), DetailRow::text("类型", "Spec")],
                markdown: None,
                action: Some(DetailAction {
                    id: "detail-action",
                    label: "进入 Spec 详情".into(),
                    on_click: std::rc::Rc::new(move |_, _, _| {
                        entered.set(true);
                    }),
                }),
            },
        )
    };

    scenario_at(
        WALKTHROUGH_SIZE,
        "detail-dialog",
        vec![
            open_detail(
                "打开 stacked 型节点详情弹窗（宽 690 单列键列 68）",
                DetailDialogData {
                    title: "Spec 节点 · studio-shell-common".into(),
                    badge: None,
                    desc: Some("节点摘要描述：修订 Spec 详情弹窗与修订记录卡。".into()),
                    kind: DetailDialogKind::Stacked,
                    rows: stacked_rows,
                    markdown: None,
                    action: None,
                },
            ),
            settle_detail("stacked 弹窗入场就绪"),
            settle_body_stable("stacked 弹窗入场收敛"),
            expect_layout("stacked", true, (685., 695.)),
            Step::Snapshot("node-stacked"),
            open_detail(
                "关闭并打开 wide 型节点详情弹窗（宽 800 两列）",
                DetailDialogData {
                    title: "任务详情 · 4.3".into(),
                    badge: None,
                    desc: None,
                    kind: DetailDialogKind::Wide,
                    rows: wide_rows,
                    markdown: None,
                    action: None,
                },
            ),
            settle_detail("wide 弹窗入场就绪"),
            settle_body_stable("wide 弹窗入场收敛"),
            expect_layout("wide", false, (795., 805.)),
            Step::Snapshot("node-wide"),
            open_action,
            settle_detail("动作弹窗入场就绪"),
            settle_body_stable("动作弹窗入场收敛"),
            Step::ExpectState(Box::new(|_: &forge_ui::Studio, window, _: &App| {
                let action = find_last(window, "detail-action")
                    .expect("footer 应有「进入…」动作按钮");
                assert!(action.size.height > px(0.), "进入动作按钮应可见");
                assert!(
                    window.try_find(ElementId::from("detail-cancel")).is_none(),
                    "只读/动作弹窗不应附带取消按钮"
                );
            })),
            click("点击「进入 Spec 详情」", id("detail-action")),
            Step::ExpectState(Box::new(move |_: &forge_ui::Studio, _: &Window, _: &App| {
                assert!(
                    entered.get(),
                    "点击进入动作应触发 on_click 回调"
                );
            })),
            Step::Snapshot("node-action"),
        ],
    )
}

struct HistoryShowcase;

impl Render for HistoryShowcase {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::ParentElement as _;
        use gpui_kit::Styled as _;
        let entries = vec![
            HistoryEntry {
                line: HistoryLine::Transition {
                    from: HistoryPill {
                        variant: PillVariant::Amber,
                        label: "待评审".into(),
                    },
                    to: HistoryPill {
                        variant: PillVariant::Green,
                        label: "进行中".into(),
                    },
                },
                note: Some("拆解已确认，进入实现。".into()),
                actor: "worker-4".into(),
                time: "2026-12-20 21:04".into(),
            },
            HistoryEntry {
                line: HistoryLine::Review {
                    verdict: HistoryVerdict::Passed,
                },
                note: None,
                actor: "reviewer-2".into(),
                time: "2026-12-20 21:40".into(),
            },
            HistoryEntry {
                line: HistoryLine::Review {
                    verdict: HistoryVerdict::Failed,
                },
                note: Some("键列宽度不符，退回修复。".into()),
                actor: "reviewer-2".into(),
                time: "2026-12-20 22:02".into(),
            },
            HistoryEntry {
                line: HistoryLine::Transition {
                    from: HistoryPill {
                        variant: PillVariant::Amber,
                        label: "待修复".into(),
                    },
                    to: HistoryPill {
                        variant: PillVariant::Green,
                        label: "已修复".into(),
                    },
                },
                note: None,
                actor: "worker-4".into(),
                time: "2026-12-20 22:40".into(),
            },
        ];
        gpui_kit::component::v_flex()
            .p(px(24.))
            .bg(gpui_kit::rgb(0xf6_f7_f9))
            .child(history_card(cx, &entries))
    }
}

fn history_card_scenario() -> Scenario {
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let run_showcase = {
        let done = std::rc::Rc::clone(&done);
        Step::Act {
            describe: "开窗渲染修订记录卡并断言行结构",
            action: Box::new(move |_, _, cx| {
                let done = std::rc::Rc::clone(&done);
                cx.spawn(async move |cx| {
                    let opening = cx.update(|cx| {
                        gpui_kit::open_window(
                            forge_ui::studio_window_options(Size {
                                width: px(900.),
                                height: px(520.),
                            }),
                            cx,
                            |window, cx| {
                                let view = cx.new(|_| HistoryShowcase);
                                cx.new(|cx| gpui_kit::component::Root::new(view, window, cx))
                            },
                        )
                    });
                    let (handle, _) = opening.await.expect("修订记录卡走查窗口未打开");
                    handle
                        .update(cx, |_, window, cx| {
                            crate::harness::frame(window, cx);
                            let present = |id: String| {
                                find_last(window, &id).is_some()
                            };
                            for ix in 0..4 {
                                assert!(
                                    present(format!("history-row-{ix}")),
                                    "修订行 {ix} 应在场"
                                );
                                assert!(
                                    present(format!("history-time-{ix}")),
                                    "时间 {ix} 应在场"
                                );
                                assert!(
                                    present(format!("history-actor-{ix}")),
                                    "操作者 {ix} 应在场"
                                );
                            }
                            assert!(present("history-count".into()), "条数计数应在场");
                            assert!(present("history-from-0".into()), "from pill 应在场");
                            assert!(present("history-to-0".into()), "to pill 应在场");
                            assert!(
                                present("history-verdict-1".into()),
                                "复核 passed pill 应在场"
                            );
                            assert!(
                                present("history-verdict-2".into()),
                                "复核 failed pill 应在场"
                            );
                            assert!(present("history-note-0".into()), "备注行应在场");
                            assert!(present("history-note-2".into()), "复核退回备注应在场");
                            assert!(
                                window
                                    .try_find(ElementId::from("history-note-1"))
                                    .is_none(),
                                "无备注条目不应渲染备注行"
                            );
                        })
                        .expect("修订记录卡断言失败");
                    handle
                        .update(cx, |_, window, cx| {
                            crate::harness::snapshot(
                                window,
                                cx,
                                &crate::harness::output_dir(),
                                "history-card",
                                "history-card",
                            );
                        })
                        .expect("修订记录卡截图失败");
                    handle
                        .update(cx, |_, window, _| window.remove_window())
                        .expect("关闭修订记录卡走查窗口失败");
                    done.set(true);
                })
                .detach();
            }),
        }
    };
    scenario(
        "history-card",
        vec![
            run_showcase,
            settle_when("修订记录卡断言收敛", move |_, _, _| done.get()),
        ],
    )
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![detail_dialog_scenario(), history_card_scenario()]
}
