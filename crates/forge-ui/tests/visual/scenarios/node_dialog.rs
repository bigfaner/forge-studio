//! 节点详情弹窗两型（ui-usage §3.4）与修订记录卡（§3.3）走查；
//! 里程碑摘要弹窗（ui-usage §5，标识 M{seq} / brief / 模块 AC / 承接产品 AC /
//! 挂接 Spec 直挂并集与空态入口）经透视页真实夹具驱动。

use super::support::{
    assert_no_uuid, assert_right_of, assert_same_row, click, find_last, scenario, scenario_at,
    WALKTHROUGH_SIZE,
};

use super::xray::{
    RM_B_SLUG, XRAY_SIZE, anchor, click_card_head, full_text, open_xray,
    select_roadmap_steps, settle_dialog, settle_dialog_closed,
};
use forge_ui::pages::NavTarget;
use gpui_kit::AppContext as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    App, Context, ElementId, IntoElement, Render, Size, Window, px,
};

use forge_ui::common::dialogs::{
    DIALOG_HEAD_GAP, DetailAction, DetailDialogData, DetailDialogKind, DetailRow, detail_dialog,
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
                status: None,
                headline: None,
                copy_value: None,
                sections: Vec::new(),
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
                    status: Some((PillVariant::Green, "进行中".into())),
                    headline: None,
                    copy_value: None,
                    sections: Vec::new(),
                },
            ),
            settle_detail("stacked 弹窗入场就绪"),
            settle_body_stable("stacked 弹窗入场收敛"),
            expect_layout("stacked", true, (685., 695.)),
            Step::ExpectState(Box::new(|_: &forge_ui::Studio, window, _: &App| {
                // ui-usage §5：状态 chip 与标题同行且在其右方，
                // 与右上角关闭 × 间距 ≥ DIALOG_HEAD_GAP。
                let title = find_last(window, "detail-title").expect("标题元素应在场");
                let chip = find_last(window, "detail-status").expect("状态 chip 应在场");
                let close = find_last(window, "close").expect("关闭 × 应在场");
                assert_same_row(chip, title, "状态 chip 与标题");
                assert_right_of(chip, title, "状态 chip 与标题");
                let gap = close.origin.x - (chip.origin.x + chip.size.width);
                assert!(
                    gap >= px(DIALOG_HEAD_GAP),
                    "状态 chip 与关闭 × 间距应 ≥ {DIALOG_HEAD_GAP}px，实测 {gap:?}"
                );
            })),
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
                    status: None,
                    headline: None,
                    copy_value: None,
                    sections: Vec::new(),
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
                                crate::harness::probe!(
                                    present(format!("history-row-{ix}")),
                                    "修订行 {ix} 应在场"
                                );
                                crate::harness::probe!(
                                    present(format!("history-time-{ix}")),
                                    "时间 {ix} 应在场"
                                );
                                crate::harness::probe!(
                                    present(format!("history-actor-{ix}")),
                                    "操作者 {ix} 应在场"
                                );
                            }
                            crate::harness::probe!(present("history-count".into()), "条数计数应在场");
                            crate::harness::probe!(present("history-from-0".into()), "from pill 应在场");
                            crate::harness::probe!(present("history-to-0".into()), "to pill 应在场");
                            crate::harness::probe!(
                                present("history-verdict-1".into()),
                                "复核 passed pill 应在场"
                            );
                            crate::harness::probe!(
                                present("history-verdict-2".into()),
                                "复核 failed pill 应在场"
                            );
                            crate::harness::probe!(present("history-note-0".into()), "备注行应在场");
                            crate::harness::probe!(present("history-note-2".into()), "复核退回备注应在场");
                            crate::harness::probe!(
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

/// 分段正区块观察文本（`detail-section-{ix}` 上的 test_text 观察缝）。
fn section_text(window: &Window, ix: usize) -> String {
    gpui_kit::base::test_support::texts(window)
        .into_iter()
        .filter(gpui_kit::base::test_support::TextSnapshot::visible)
        .filter(|text| {
            text.path()
                .iter()
                .any(|id| id.to_string() == format!("detail-section-{ix}"))
        })
        .map(|text| text.text().to_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

/// 里程碑摘要弹窗（ui-usage §5）：标识 M{seq}（与树序同源）、
/// brief 段、模块 AC 列表段（序号 + 文本 + 达标点）、承接产品 AC 段（序号 +
/// 文本）、挂接 Spec pill；切路线图乙后空挂接显示「尚未挂接」+「进入里程碑」
/// 操作入口并真实导航。
#[expect(clippy::too_many_lines, reason = "有挂接 / 空挂接两态编排与导航断言同场景")]
fn milestone_dialog_identity_scenario() -> Scenario {
    let mut steps = open_xray("生产写径构造透视夹具（幂等）");
    steps.extend(vec![
        click_card_head("里程碑甲卡头（→ 里程碑摘要弹窗）", "xr-node-1000000"),
        settle_dialog("里程碑摘要弹窗入场"),
        Step::ExpectState(Box::new(|_, window, _| {
            let text = full_text(window);
            assert!(
                text.contains("M1"),
                "标识行应显示树序同源的 M{{seq}}（M1），快照文本：{text}"
            );
            assert!(
                text.contains("透视走查里程碑甲简报"),
                "brief 段应显示里程碑简报，快照文本：{text}"
            );
            assert!(
                text.contains("1. 透视模块判据 · 待达标"),
                "模块 AC 列表段应含序号 + 文本 + 达标点，快照文本：{text}"
            );
            assert!(
                section_text(window, 1).contains("1. 透视模块判据"),
                "承接产品 AC 段应为 address 解析出的产品 AC（序号 + 文本），实测 {:?}",
                section_text(window, 1)
            );
            assert!(
                find_last(window, "xr-dlg-spec-xr-spec-00").is_some(),
                "挂接 Spec pill（模块 AC 推导）应在场"
            );
            assert!(
                !text.contains("尚未挂接"),
                "有挂接时不应出现空态文案，快照文本：{text}"
            );
            assert_no_uuid(&text);
        })),
        Step::Snapshot("milestone-dialog-identity"),
        Step::Act {
            describe: "关闭里程碑摘要弹窗",
            action: Box::new(|_, window, cx| window.close_all_dialogs(cx)),
        },
        settle_dialog_closed("里程碑摘要弹窗关闭收敛"),
    ]);
    steps.extend(select_roadmap_steps(
        RM_B_SLUG,
        "页顶 Select 切到路线图乙（空挂接里程碑所在）",
        |studio, _, cx| {
            let view = super::support::page_of(studio, forge_ui::pages::PageId::RoadmapXray);
            view.downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
                .expect("透视页视图类型不符")
                .read(cx)
                .xray()
                .active_roadmap
                == RM_B_SLUG
        },
    ));
    steps.extend(vec![
        settle_when("切换后路线图乙读面收敛（active + 图均已换）", |studio, _, cx| {
            let view = super::support::page_of(studio, forge_ui::pages::PageId::RoadmapXray);
            view.downcast::<forge_ui::pages::project::roadmap_xray::RoadmapXrayPage>()
                .is_ok_and(|page| {
                    let state = page.read(cx);
                    state.xray().active_roadmap == RM_B_SLUG
                        && state
                            .xray()
                            .graph
                            .as_ref()
                            .is_some_and(|graph| graph.data.milestones.len() == 1)
                })
        }),
        click_card_head("路线图乙里程碑卡头（→ 摘要弹窗）", "xr-node-1000000"),
        settle_dialog("路线图乙里程碑摘要弹窗入场"),
        Step::ExpectState(Box::new(|_, window, _| {
            let text = full_text(window);
            assert!(
                text.contains("M1"),
                "路线图乙首里程碑标识应为 M1，快照文本：{text}"
            );
            assert!(
                text.contains("尚未挂接"),
                "空挂接应显示「尚未挂接」，快照文本：{text}"
            );
            assert!(
                section_text(window, 0).contains("本里程碑暂无模块 AC"),
                "空模块 AC 列表段应显示中性空态文案，实测 {:?}",
                section_text(window, 0)
            );
            let entry = find_last(window, "xr-dlg-hook-enter")
                .expect("空挂接应给「进入里程碑」操作入口");
            assert!(entry.size.width > px(0.), "操作入口应可见");
            assert!(
                find_last(window, "xr-dlg-spec-xr-spec-00").is_none(),
                "空挂接不应渲染任何 Spec pill"
            );
            assert_no_uuid(&text);
        })),
        Step::Snapshot("milestone-dialog-empty-hook"),
        click("空挂接操作入口「进入里程碑」", anchor("xr-dlg-hook-enter")),
        Step::Settle {
            describe: "操作入口导航切到里程碑视图",
            until: Box::new(|studio, _, _| {
                studio.nav_stack().last().is_some_and(|top| {
                    matches!(top, NavTarget::Milestone { roadmap, .. } if roadmap == RM_B_SLUG)
                })
            }),
        },
        Step::ExpectState(Box::new(|studio, _, _| {
            let top = studio.nav_stack().last().expect("导航栈应非空");
            assert!(
                matches!(top, NavTarget::Milestone { roadmap, .. } if roadmap == RM_B_SLUG),
                "空挂接入口应发 NavTarget::Milestone{{roadmap: {RM_B_SLUG}}}，栈顶 {top:?}"
            );
        })),
    ]);
    scenario_at(XRAY_SIZE, "milestone-dialog-identity", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        detail_dialog_scenario(),
        milestone_dialog_identity_scenario(),
        history_card_scenario(),
    ]
}
