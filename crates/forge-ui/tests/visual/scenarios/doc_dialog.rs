//! 文档序列弹窗走查（ui-usage §3.1）。

use super::support::{
    scenario, 
    click,
};

use std::path::PathBuf;

use forge_ui::Studio;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    App, ElementId, Entity, Pixels,
    SharedString, Size, Window, px,
};

use crate::harness::{
    Scenario, Step,
    id, settle_stable, settle_when,
};
const DOC_DIALOG_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(900.),
};

type DocStateCell =
    std::rc::Rc<std::cell::RefCell<Option<Entity<forge_ui::common::dialogs::DocSequenceState>>>>;
type RequestCell = std::rc::Rc<std::cell::RefCell<Option<PathBuf>>>;

fn write_fixture_png(dir: &std::path::Path, name: &str, width: u32, height: u32, color: [u8; 3]) {
    image::RgbaImage::from_pixel(
        width,
        height,
        image::Rgba([color[0], color[1], color[2], 255]),
    )
    .save(dir.join(name))
    .expect("写入夹具 PNG");
}

fn doc_fixture_dir() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("系统时钟早于 UNIX_EPOCH")
        .subsec_millis();
    let dir = std::env::temp_dir().join(format!("forge-doc-dialog-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("创建文档序列夹具目录");
    write_fixture_png(&dir, "overview.png", 800, 400, [0x93, 0xc5, 0xfd]);
    write_fixture_png(&dir, "big.png", 1400, 1000, [0x86, 0xef, 0xac]);
    // missing.png 故意不写：第三页应落「截图文件未找到」占位
    dir
}

fn doc_fixture_file(
    dir: &std::path::Path,
    stem: &str,
    markdown: &str,
) -> forge_ui::common::dialogs::DocFile {
    forge_ui::common::dialogs::DocFile {
        name: SharedString::from(format!("{stem}.md")),
        path: dir.join(format!("{stem}.md")),
        markdown: SharedString::from(markdown.to_string()),
        kind: SharedString::from("Markdown"),
        updated: SharedString::from("2026-12-20 21:00"),
        size: SharedString::from("1.2 KB"),
        related: vec![
            SharedString::from("AC 4.2 文档序列"),
            SharedString::from("裁决 23"),
        ],
    }
}

fn doc_entity(cell: &DocStateCell) -> Entity<forge_ui::common::dialogs::DocSequenceState> {
    cell.borrow()
        .as_ref()
        .expect("文档序列弹窗状态未构造")
        .clone()
}

/// 图片资产解码是异步的：首帧高度为 0，等待解码完成后布局才稳定。
fn settle_image_ready(element: &'static str) -> Step {
    settle_when("图片解码完成", move |_, window, _| {
        window
            .try_find(ElementId::from(element))
            .is_some_and(|snapshot| snapshot.bounds().size.height > px(0.))
    })
}

#[expect(
    clippy::too_many_lines,
    reason = "弹窗走查编排：夹具 → 开窗 → 布局/实体/解码断言 → 翻页 → 1:1 → 键盘 → 请求态，顺序语义"
)]
fn doc_dialog_scenario() -> Scenario {
    use forge_ui::common::dialogs::{DocSequenceState, doc_sequence_dialog};

    let state_cell: DocStateCell = std::rc::Rc::default();
    let requested: RequestCell = std::rc::Rc::default();
    let fixture_dir: RequestCell = std::rc::Rc::default();
    let text_id = std::rc::Rc::new(std::cell::RefCell::new(None::<gpui_kit::EntityId>));
    let body_width = std::rc::Rc::new(std::cell::Cell::new(None::<f32>));

    let expect_page = |describe: &'static str,
                       index: usize,
                       decode_count: usize,
                       shot: Option<&'static str>|
     -> Vec<Step> {
        let text_id = std::rc::Rc::clone(&text_id);
        let body_width = std::rc::Rc::clone(&body_width);
        let state_cell = std::rc::Rc::clone(&state_cell);
        let mut steps = vec![Step::ExpectState(Box::new(
            move |_: &Studio, window: &Window, cx: &App| {
                let state = doc_entity(&state_cell).read(cx);
                assert_eq!(state.index(), index, "{describe}：应在第 {index} 页");
                assert_eq!(
                    state.decode_count(),
                    decode_count,
                    "{describe}：图片解码计数应为 {decode_count}"
                );
                let width = window
                    .find(ElementId::from("doc-body"))
                    .bounds()
                    .size
                    .width
                    .as_f32();
                if let Some(seen) = body_width.get() {
                    assert_eq!(width, seen, "{describe}：翻页不应改变弹窗内容宽 {seen}");
                } else {
                    assert!(
                        (1100. ..=1210.).contains(&width),
                        "doc-body 宽 {width} 应接近 Dialog 1200"
                    );
                    body_width.set(Some(width));
                }
                let id = state.text_entity_id();
                let mut seen = text_id.borrow_mut();
                match *seen {
                    Some(before) => {
                        assert_eq!(id, before, "{describe}：翻页应复用同一 TextViewState 实体");
                    }
                    None => *seen = Some(id),
                }
            },
        ))];
        if let Some(shot) = shot {
            steps.push(Step::Snapshot(shot));
        }
        steps
    };

    let preset_and_open = Step::Act {
        describe: "预置文档夹具（三份 markdown + 两张 PNG，一张缺图）并打开弹窗",
        action: {
            let state_cell = std::rc::Rc::clone(&state_cell);
            let requested = std::rc::Rc::clone(&requested);
            let fixture_dir = std::rc::Rc::clone(&fixture_dir);
            Box::new(move |_, window, cx| {
                use gpui_kit::component::WindowExt as _;

                let dir = doc_fixture_dir();
                *fixture_dir.borrow_mut() = Some(dir.clone());
                let files = vec![
                    doc_fixture_file(
                        &dir,
                        "overview",
                        "# 项目文档\n\n首页正文段落。\n\n- 列表一\n\n![截图](overview.png)\n",
                    ),
                    doc_fixture_file(
                        &dir,
                        "details",
                        "# 详细设计\n\n设计正文。\n\n![大图](big.png)\n",
                    ),
                    doc_fixture_file(
                        &dir,
                        "summary",
                        "# 汇总\n\n汇总正文。\n\n![缺图](missing.png)\n",
                    ),
                ];
                let requested_cell = std::rc::Rc::clone(&requested);
                let state = DocSequenceState::new(
                    files,
                    move |dir: &std::path::Path, _, _| {
                        *requested_cell.borrow_mut() = Some(dir.to_path_buf());
                    },
                    cx,
                );
                let open_state = state.clone();
                window.open_dialog(cx, move |_, window, cx| {
                    doc_sequence_dialog(&open_state, window, cx)
                });
                *state_cell.borrow_mut() = Some(state);
            })
        },
    };
    let settle_ready = settle_when("文档弹窗入场就绪", |_, window, _| {
        window.try_find(ElementId::from("doc-body")).is_some()
    });

    let mut steps = vec![
        preset_and_open,
        settle_ready,
        settle_stable("弹窗入场收敛", "doc-body"),
        Step::ExpectWidth {
            element: "surface",
            min: px(1195.),
            max: px(1205.),
        },
    ];
    steps.extend(expect_page("首页", 0, 1, Some("doc-first")));
    steps.extend([settle_image_ready("doc-image-0")]);
    steps.extend([click("chip 直达 details.md", id("doc-chip-1"))]);
    steps.extend(expect_page("中页（大图）", 1, 2, Some("doc-mid")));
    steps.extend([settle_image_ready("doc-image-0")]);
    steps.extend([
        click("大图进入 1:1", id("doc-image-0")),
        Step::ExpectState(Box::new({
            let state_cell = std::rc::Rc::clone(&state_cell);
            move |_: &Studio, _: &Window, cx: &App| {
                assert_eq!(
                    doc_entity(&state_cell).read(cx).zoomed(),
                    Some(0),
                    "点击大图应进入 1:1 内滚动态"
                );
            }
        })),
        Step::Snapshot("doc-image-1to1"),
        click("退出 1:1", id("doc-image-0")),
        Step::ExpectState(Box::new({
            let state_cell = std::rc::Rc::clone(&state_cell);
            move |_: &Studio, _: &Window, cx: &App| {
                assert_eq!(doc_entity(&state_cell).read(cx).zoomed(), None);
            }
        })),
        click("下一个 →", id("doc-next")),
    ]);
    steps.extend(expect_page("末页（缺图占位）", 2, 2, Some("doc-last")));
    steps.extend([
        Step::ExpectState(Box::new(move |_: &Studio, window: &Window, _: &App| {
            let placeholder = window
                .try_find(ElementId::from("doc-image-missing-0"))
                .expect("缺图页应渲染「截图文件未找到」占位");
            assert!(
                placeholder.visible() && placeholder.bounds().size.height > px(0.),
                "缺图占位应可见且有布局尺寸：bounds={:?}",
                placeholder.bounds()
            );
        })),
        click("chip 直达 overview.md", id("doc-chip-0")),
    ]);
    steps.extend(expect_page("回首页（LRU 命中，解码计数不增）", 0, 2, None));
    steps.extend([
        Step::Keystrokes { text: "right" },
        Step::ExpectState(Box::new({
            let state_cell = std::rc::Rc::clone(&state_cell);
            move |_: &Studio, _: &Window, cx: &App| {
                assert_eq!(
                    doc_entity(&state_cell).read(cx).index(),
                    1,
                    "→ 应翻到第 2 页"
                );
            }
        })),
        Step::Keystrokes { text: "left" },
        Step::ExpectState(Box::new({
            let state_cell = std::rc::Rc::clone(&state_cell);
            move |_: &Studio, _: &Window, cx: &App| {
                assert_eq!(doc_entity(&state_cell).read(cx).index(), 0, "← 应翻回首页");
            }
        })),
        click("点击路径发「打开所属文件夹」请求", id("doc-path")),
        Step::ExpectState(Box::new(move |_: &Studio, _: &Window, _: &App| {
            let wanted = fixture_dir
                .borrow()
                .as_ref()
                .expect("夹具目录未记录")
                .clone();
            assert_eq!(
                requested.borrow().clone(),
                Some(wanted),
                "点击路径应经可注入 opener 发出打开所属文件夹请求"
            );
        })),
        Step::Snapshot("doc-path-request"),
    ]);
    Scenario {
        ignored: false,
        name: "doc-dialog",
        size: DOC_DIALOG_SIZE,
        steps,
    }
}

fn doc_dialog_single_scenario() -> Scenario {
    use forge_ui::common::dialogs::{DocSequenceState, doc_sequence_dialog};

    let state_cell: DocStateCell = std::rc::Rc::default();
    let preset_and_open = Step::Act {
        describe: "预置单文件夹具并打开弹窗",
        action: {
            let state_cell = std::rc::Rc::clone(&state_cell);
            Box::new(move |_, window, cx| {
                use gpui_kit::component::WindowExt as _;

                let dir = doc_fixture_dir();
                let files = vec![doc_fixture_file(
                    &dir,
                    "overview",
                    "# 单文件文档\n\n正文。\n",
                )];
                let state = DocSequenceState::new(files, |_, _, _| (), cx);
                let open_state = state.clone();
                window.open_dialog(cx, move |_, window, cx| {
                    doc_sequence_dialog(&open_state, window, cx)
                });
                *state_cell.borrow_mut() = Some(state);
            })
        },
    };
    let settle_ready = settle_when("单文件弹窗入场就绪", |_, window, _| {
        window.try_find(ElementId::from("doc-body")).is_some()
    });
    scenario(
        "doc-dialog-single",
        vec![
            preset_and_open,
            settle_ready,
            settle_stable("单文件弹窗入场收敛", "doc-body"),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                for hidden in ["doc-prev", "doc-next"] {
                    assert!(
                        window.try_find(ElementId::from(hidden)).is_none(),
                        "单文件不显示翻页控件 {hidden}"
                    );
                }
            })),
            Step::Snapshot("doc-single"),
        ],
    )
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        doc_dialog_scenario(),
        doc_dialog_single_scenario(),
    ]
}
