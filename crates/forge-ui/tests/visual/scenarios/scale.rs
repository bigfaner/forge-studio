//! scale 渲染取证：造数器真实规模 + DAG 连线画布与台账全表，
//! `#[ignore]` 档位，FORGE_VISUAL_ONLY 点名 release 跑。
//! 取证口径：首帧时长、帧耗时、首帧渲染节点数 ≤ 列窗口上限。

use crate::scenarios::wire::fixtures;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use fixtures::FIX_PROJECT_KEY;
use forge_project::filter::BugCard;
use forge_task::list::TaskCard;
use forge_ui::common::wire::{NODE_BATCH, WireModel};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::{ActiveTheme as _, Root, Sizable as _, v_flex};
use gpui_kit::{
    AppContext as _, AsyncApp, Context, Entity, IntoElement, ParentElement as _, Pixels, Render,
    Size, Styled as _, Window, div, px, rgb,
};

use crate::harness::{Step, frame, output_dir, settle_when, snapshot, track_bg_task};
use crate::scenarios::wire::{open_wire_window, scale_wire_model};

const SCALE_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(1000.),
};

fn dag_scale_scenario() -> crate::harness::Scenario {
    let result: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
    let run_scale = {
        let result = Rc::clone(&result);
        Step::Act {
            describe: "多容器 DAG：首帧节点数 ≤ 20 与首帧 / 帧耗时取证",
            action: Box::new(move |_, _, cx| {
                let result = Rc::clone(&result);
                let task = cx.spawn(async move |cx| {
                    let outcome: Result<(), String> = async {
                        let env = fixtures::FixtureEnv::create();
                        fixtures::scale::fx_scale_real(&env);
                        let cards: Vec<TaskCard> = (0..4)
                            .map(|seq| fixtures::tasks_of(&env, &format!("scale-tasks-{seq}")))
                            .collect::<Vec<_>>()
                            .into_iter()
                            .flatten()
                            .collect();
                        if cards.len() <= NODE_BATCH {
                            return Err(format!(
                                "DAG scale 节点数应超出列窗口上限：{} ≤ {NODE_BATCH}",
                                cards.len()
                            ));
                        }
                        let model: WireModel = scale_wire_model(&cards);

                        let frame_started = Instant::now();
                        let window = open_wire_window(model, cx).await?;
                        let first_frame = window.render_count(cx)?;
                        let first_frame_elapsed = frame_started.elapsed();
                        if first_frame > NODE_BATCH {
                            let _ = window.close(cx);
                            return Err(format!(
                                "首帧渲染节点数应 ≤ 列窗口上限：{first_frame} > {NODE_BATCH}"
                            ));
                        }
                        window.snap(cx, "dag-scale", "dag-scale-first-frame")?;
                        let frame_elapsed = measure_frame(&window, cx)?;

                        println!(
                            "dag-scale 取证：节点总量 {}（4 容器合并）；\
                             首帧 {first_frame} 节点（上限 {NODE_BATCH}）首帧时长 {first_frame_elapsed:?}；帧 {frame_elapsed:?}",
                            cards.len(),
                        );
                        window.close(cx)
                    }
                    .await;
                    *result.borrow_mut() = Some(outcome);
                });
                track_bg_task(task);
            }),
        }
    };
    let wait_done = settle_when("dag-scale 取证收敛", {
        let result = Rc::clone(&result);
        move |_, _, _| result.borrow().is_some()
    });
    let verify = Step::ExpectState(Box::new(move |_, _, _| match result.borrow_mut().take() {
        Some(Ok(())) => {}
        Some(Err(message)) => panic!("{message}"),
        None => panic!("dag-scale 后台任务未回传结果"),
    }));
    crate::harness::Scenario {
        name: "dag-scale",
        size: SCALE_SIZE,
        steps: vec![run_scale, wait_done, verify],
        ignored: true,
    }
}

fn measure_frame(
    window: &crate::scenarios::wire::WireWindow,
    cx: &mut AsyncApp,
) -> Result<std::time::Duration, String> {
    window.render_elapsed(cx)
}

struct LedgerRow {
    error_type: String,
    summary: String,
    status: String,
}

impl LedgerRow {
    fn from_card(card: &BugCard) -> Self {
        Self {
            error_type: card
                .row
                .error_type
                .clone()
                .unwrap_or_else(|| "—".to_owned()),
            summary: card.row.summary.clone(),
            status: card.row.bug_status.as_str().to_owned(),
        }
    }
}

struct LedgerDelegate {
    rows: Vec<LedgerRow>,
}

impl TableDelegate for LedgerDelegate {
    fn columns_count(&self, _: &gpui_kit::App) -> usize {
        3
    }

    fn rows_count(&self, _: &gpui_kit::App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &gpui_kit::App) -> Column {
        match col_ix {
            0 => Column::new("error-type", "错误类型").width(px(180.)),
            1 => Column::new("summary", "摘要"),
            _ => Column::new("status", "状态").width(px(120.)),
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
        let row = &self.rows[row_ix];
        let cell = match col_ix {
            0 => row.error_type.clone(),
            1 => row.summary.clone(),
            _ => row.status.clone(),
        };
        div()
            .text_size(px(12.5))
            .text_color(theme.foreground)
            .font_family(theme.mono_font_family.clone())
            .child(cell)
    }
}

struct LedgerHost {
    table: Entity<TableState<LedgerDelegate>>,
}

impl Render for LedgerHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(rgb(0xf6_f7_f9))
            .p(px(24.))
            .child(DataTable::new(&self.table).small())
    }
}

fn ledger_scale_scenario() -> crate::harness::Scenario {
    let result: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
    let run_scale = {
        let result = Rc::clone(&result);
        Step::Act {
            describe: "台账全表：全量行数、首帧 / 帧耗时取证",
            action: Box::new(move |_, _, cx| {
                let result = Rc::clone(&result);
                let task = cx.spawn(async move |cx| {
                    let outcome: Result<(), String> = async {
                        let env = fixtures::FixtureEnv::create();
                        fixtures::scale::fx_scale_real(&env);
                        let bugs = fixtures::bugs_of(&env, FIX_PROJECT_KEY);
                        if bugs.total < 400 {
                            return Err(format!(
                                "台账 scale 行数应达规模阈值：{} < 400",
                                bugs.total
                            ));
                        }
                        let rows: Vec<LedgerRow> =
                            bugs.cards.iter().map(LedgerRow::from_card).collect();
                        let row_count = rows.len();

                        let opened = cx.update(|cx| {
                            gpui_kit::open_window(
                                forge_ui::studio_window_options(SCALE_SIZE),
                                cx,
                                move |window, cx| {
                                    let delegate = LedgerDelegate { rows };
                                    let table = cx.new(|cx| TableState::new(delegate, window, cx));
                                    let host = cx.new(|_| LedgerHost { table });
                                    cx.new(|cx| Root::new(host, window, cx))
                                },
                            )
                        });
                        let first_frame_started = Instant::now();
                        let (handle, _) = opened
                            .await
                            .map_err(|error| format!("台账 scale 走查窗口未打开：{error}"))?;
                        let frame_started = Instant::now();
                        handle
                            .update(cx, |_, window, cx| frame(window, cx))
                            .map_err(|error| format!("台账 scale 首帧失败：{error}"))?;
                        let first_frame_elapsed = first_frame_started.elapsed();
                        let frame_elapsed = frame_started.elapsed();

                        let snap_result = handle
                            .update(cx, |_, window, cx| {
                                let render_started = Instant::now();
                                let _ = window
                                    .render_to_image()
                                    .map_err(|error| format!("台账 scale 截图失败：{error}"))?;
                                let render_elapsed = render_started.elapsed();
                                snapshot(
                                    window,
                                    cx,
                                    &output_dir(),
                                    "ledger-scale",
                                    "ledger-scale-full-table",
                                );
                                Ok::<_, String>(render_elapsed)
                            })
                            .map_err(|error| format!("台账 scale 截图更新失败：{error}"))?;
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                        snap_result?;

                        println!(
                            "ledger-scale 取证：全表行数 {row_count}（阈值 ≥400）；\
                             首帧 {first_frame_elapsed:?}；帧 {frame_elapsed:?}"
                        );
                        Ok(())
                    }
                    .await;
                    *result.borrow_mut() = Some(outcome);
                });
                track_bg_task(task);
            }),
        }
    };
    let wait_done = settle_when("ledger-scale 取证收敛", {
        let result = Rc::clone(&result);
        move |_, _, _| result.borrow().is_some()
    });
    let verify = Step::ExpectState(Box::new(move |_, _, _| match result.borrow_mut().take() {
        Some(Ok(())) => {}
        Some(Err(message)) => panic!("{message}"),
        None => panic!("ledger-scale 后台任务未回传结果"),
    }));
    crate::harness::Scenario {
        name: "ledger-scale",
        size: SCALE_SIZE,
        steps: vec![run_scale, wait_done, verify],
        ignored: true,
    }
}

pub(super) fn scenarios() -> Vec<crate::harness::Scenario> {
    vec![dag_scale_scenario(), ledger_scale_scenario()]
}
