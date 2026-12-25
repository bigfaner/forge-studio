//! 文档序列弹窗走查（ui-usage §3.1）＋ 产物目录两棵树 / 非根工作区文档弹窗
//! （ui-usage §1.1 A、§1.3：product-tree / doc-dialog-nonroot）。

use super::wire::fixtures;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use fixtures::{FIX_NONROOT_DESIGN_MARK, FIX_NONROOT_SPEC_MARK, FIX_NONROOT_SPEC_SLUG};
use forge_infra::project_key::derive_dir_name;
use forge_ui::catalog;
use forge_ui::common::opener::FolderOpenerHandle;
use forge_ui::pages::PageId;
use forge_ui::Studio;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    App, Bounds, ElementId, Entity, InputEvent as _, Modifiers, MouseMoveEvent, Pixels,
    SharedString, Size, Window, point, px,
};

use crate::harness::{
    Scenario, Step,
    id, sample_when, segment, settle_stable, settle_when,
};
use super::support::{
    assert_path_contains, page_of, scenario, scenario_at, click, page_text,
};
const DOC_DIALOG_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(900.),
};

type DocStateCell =
    Rc<RefCell<Option<Entity<forge_ui::common::dialogs::DocSequenceState>>>>;
type RequestCell = Rc<RefCell<Option<PathBuf>>>;
type ArrowBoundsCell = Rc<RefCell<Option<(Bounds<Pixels>, Bounds<Pixels>)>>>;

fn write_fixture_png(dir: &Path, name: &str, width: u32, height: u32, color: [u8; 3]) {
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
    dir: &Path,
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

/// mermaid 块非背景探针：块 bounds 上缘外 4px 取背景基准，块内部按 8 逻辑像素
/// 步进网格采样，任一点亮度低于背景 30 以上即命中（文字与描边）——空白判红。
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "网格步进与采样点数由 bounds 像素尺寸折算（恒正），截断只影响采样密度不影响判据"
)]
fn probe_mermaid_not_background(window: &mut Window, cx: &mut App) {
    use crate::harness::{frame, probe_point, record_failure};

    let Some(block) = window.try_find(ElementId::from("mermaid-block-0")) else {
        record_failure("mermaid 块 mermaid-block-0 应在场（markdown_block 渲染 mermaid）".to_owned());
        return;
    };
    let bounds = block.bounds();
    frame(window, cx);
    let image = match window.render_to_image() {
        Ok(image) => image,
        Err(error) => {
            record_failure(format!("mermaid 探针 render_to_image 失败：{error}"));
            return;
        }
    };
    let background = {
        let (x, y) = probe_point(
            &image,
            window.viewport_size(),
            point(bounds.left(), bounds.top() - px(4.)),
        );
        let pixel = image.get_pixel(x, y);
        (f32::from(pixel[0]) + f32::from(pixel[1]) + f32::from(pixel[2])) / 3.
    };
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    let cols = ((width - 4.) / 8.).max(1.) as usize;
    let rows = ((height - 4.) / 8.).max(1.) as usize;
    let mut hit = false;
    'outer: for row in 0..=rows {
        for col in 0..=cols {
            let at = point(
                bounds.left() + px(2. + 8. * col as f32),
                bounds.top() + px(2. + 8. * row as f32),
            );
            let (x, y) = probe_point(&image, window.viewport_size(), at);
            let pixel = image.get_pixel(x, y);
            let luminance = (f32::from(pixel[0]) + f32::from(pixel[1]) + f32::from(pixel[2])) / 3.;
            if luminance < background - 30. {
                hit = true;
                break 'outer;
            }
        }
    }
    if !hit {
        record_failure(format!(
            "mermaid 块内部网格采样无深于背景（{background}）30 的像素：图未渲染为像素"
        ));
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "弹窗走查编排：夹具 → 开窗 → 布局/实体/解码断言 → 翻页 → 1:1 → 键盘 → 请求态，顺序语义"
)]
fn doc_dialog_scenario() -> Scenario {
    use forge_ui::common::dialogs::{DocSequenceState, doc_sequence_dialog};

    let state_cell: DocStateCell = Rc::default();
    let requested: RequestCell = Rc::default();
    let fixture_dir: RequestCell = Rc::default();
    let body_width = Rc::new(Cell::new(None::<f32>));
    let arrow_bounds: ArrowBoundsCell = Rc::default();

    // 每页正文首行标记（与夹具 markdown 对应，断言翻页正文随页切换）。
    let page_marks = ["项目文档", "详细设计", "汇总"];
    let expect_page = |describe: &'static str,
                       index: usize,
                       decode_count: usize,
                       shot: Option<&'static str>|
     -> Vec<Step> {
        let body_width = Rc::clone(&body_width);
        let state_cell = Rc::clone(&state_cell);
        let arrow_bounds = Rc::clone(&arrow_bounds);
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
                // 正文走共用 markdown_block：翻页后当前页正文在场。
                assert!(
                    page_text(window).contains(page_marks[index]),
                    "{describe}：第 {index} 页正文标记「{}」应在场",
                    page_marks[index]
                );
                let prev = window
                    .try_find(ElementId::from("doc-arrow-prev"))
                    .map(|el| el.bounds());
                let next = window
                    .try_find(ElementId::from("doc-arrow-next"))
                    .map(|el| el.bounds());
                let mut seen = arrow_bounds.borrow_mut();
                match (seen.as_ref(), prev, next) {
                    (None, Some(prev), Some(next)) => *seen = Some((prev, next)),
                    (
                        Some((seen_prev, seen_next)),
                        Some(prev),
                        Some(next),
                    ) => {
                        assert_eq!(
                            (prev.origin, prev.size),
                            (seen_prev.origin, seen_prev.size),
                            "{describe}：翻页后左箭头 bounds 应与首页相同"
                        );
                        assert_eq!(
                            (next.origin, next.size),
                            (seen_next.origin, seen_next.size),
                            "{describe}：翻页后右箭头 bounds 应与首页相同"
                        );
                    }
                    _ => {}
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
            let state_cell = Rc::clone(&state_cell);
            let requested = Rc::clone(&requested);
            let fixture_dir = Rc::clone(&fixture_dir);
            Box::new(move |_, window, cx| {
                use gpui_kit::component::WindowExt as _;

                let dir = doc_fixture_dir();
                *fixture_dir.borrow_mut() = Some(dir.clone());
                // 首页带 frontmatter + mermaid 走查面：
                // frontmatter 走表格化，mermaid 块紧贴正文开头（块 id = mermaid-block-0）。
                let overview_md = concat!(
                    "---\nreview: 评审状态\n---\n",
                    "```mermaid\nflowchart LR\n  A[甲] --> B[乙]\n```\n",
                    "\n# 项目文档\n\n首页正文段落。\n\n- 列表一\n\n![截图](overview.png)\n",
                );
                let files = vec![
                    doc_fixture_file(&dir, "overview", overview_md),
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
                let requested_cell = Rc::clone(&requested);
                let state = DocSequenceState::new(
                    files,
                    move |dir: &Path, _, _| {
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
    // frontmatter 表格化：共用 markdown_block 的 frontmatter-table 在场。
    steps.push(Step::ExpectState(Box::new(|_: &Studio, window: &Window, _| {
        let table = window
            .try_find(ElementId::from("frontmatter-table"))
            .expect("frontmatter 应表格化（frontmatter-table 元素在场）");
        assert!(
            table.visible() && table.bounds().size.height > px(0.),
            "frontmatter-table 应可见且有布局尺寸：bounds={:?}",
            table.bounds()
        );
    })));
    // mermaid 渲染为图：块内部网格采样命中非背景色。
    steps.push(Step::Act {
        describe: "mermaid 块像素探针：内部命中非背景色",
        action: Box::new(|_, window, cx| probe_mermaid_not_background(window, cx)),
    });
    steps.push(Step::ExpectState(Box::new(|_: &Studio, window: &Window, _| {
        let body = window.find(ElementId::from("doc-body")).bounds();
        for arrow in ["doc-arrow-prev", "doc-arrow-next"] {
            let el = window
                .try_find(ElementId::from(arrow))
                .unwrap_or_else(|| panic!("多文件弹窗应显示两侧箭头 {arrow}"));
            let bounds = el.bounds();
            assert!(
                el.visible() && bounds.size.width > px(0.),
                "两侧箭头 {arrow} 应可见且有尺寸：bounds={bounds:?}"
            );
            // 箭头加大档位（large 档图标钮实测 25.6px，xsmall 档约 16px）
            // 并贴弹窗左右内缘。
            assert!(
                bounds.size.width >= px(24.) && bounds.size.height >= px(24.),
                "翻页箭头应为加大档位（≥24px），实际 {arrow} {bounds:?}"
            );
        }
        let prev = window.find(ElementId::from("doc-arrow-prev")).bounds();
        let next = window.find(ElementId::from("doc-arrow-next")).bounds();
        assert!(
            prev.left() - body.left() < px(8.),
            "左箭头应贴弹窗左内缘：prev.left={:?} body.left={:?}", prev.left(), body.left()
        );
        assert!(
            body.right() - next.right() < px(8.),
            "右箭头应贴弹窗右内缘：body.right={:?} next.right={:?}", body.right(), next.right()
        );
        assert!(
            window.try_find(ElementId::from("doc-chip-0")).is_none(),
            "文档弹窗不应再有底部 chip 行（doc-chip-* 退役）"
        );
        let text = page_text(window);
        assert!(
            text.contains("2026-12-20 21:00") && text.contains("1.2 KB"),
            "元信息「更新」「大小」应有值，实际快照：{text}"
        );
    })));
    steps.extend([settle_image_ready("doc-image-0")]);
    steps.extend([click("右箭头到中页", id("doc-arrow-next"))]);
    steps.extend(expect_page("中页（大图）", 1, 2, Some("doc-mid")));
    steps.extend([settle_image_ready("doc-image-0")]);
    steps.extend([
        click("大图进入 1:1", id("doc-image-0")),
        Step::ExpectState(Box::new({
            let state_cell = Rc::clone(&state_cell);
            move |_: &Studio, window: &Window, cx: &App| {
                assert_eq!(
                    doc_entity(&state_cell).read(cx).zoomed(),
                    Some(0),
                    "点击大图应进入 1:1 内滚动态"
                );
                for id in ["doc-zoom-badge", "doc-zoom-exit"] {
                    let element = window
                        .try_find(ElementId::from(id))
                        .unwrap_or_else(|| panic!("1:1 态 {id} 应在场"));
                    assert!(element.visible(), "1:1 态 {id} 应可见");
                }
            }
        })),
        Step::Snapshot("doc-image-1to1"),
        click("退出 1:1（退出入口按钮）", id("doc-zoom-exit")),
        Step::ExpectState(Box::new({
            let state_cell = Rc::clone(&state_cell);
            move |_: &Studio, _: &Window, cx: &App| {
                assert_eq!(doc_entity(&state_cell).read(cx).zoomed(), None);
            }
        })),
        click("右箭头到末页", id("doc-arrow-next")),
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
        click("左箭头回中页", id("doc-arrow-prev")),
        click("左箭头回首页", id("doc-arrow-prev")),
    ]);
    steps.extend(expect_page("回首页（LRU 命中，解码计数不增）", 0, 2, None));
    steps.extend([
        Step::Keystrokes { text: "right" },
        Step::ExpectState(Box::new({
            let state_cell = Rc::clone(&state_cell);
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
            let state_cell = Rc::clone(&state_cell);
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

    let state_cell: DocStateCell = Rc::default();
    let preset_and_open = Step::Act {
        describe: "预置单文件夹具并打开弹窗",
        action: {
            let state_cell = Rc::clone(&state_cell);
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
                for hidden in ["doc-arrow-prev", "doc-arrow-next", "doc-chip-0"] {
                    assert!(
                        window.try_find(ElementId::from(hidden)).is_none(),
                        "单文件不显示翻页控件与底部 chip 行 {hidden}"
                    );
                }
            })),
            Step::Snapshot("doc-single"),
        ],
    )
}

// ---- 产物目录两棵树与非根工作区文档（ui-usage §1.1 A / §1.3）----

type PathCell = Rc<RefCell<Option<PathBuf>>>;

/// opener 请求记录：FolderOpener 要求 Arc 捕获（Send/Sync 语境），锁内单槽。
type RequestedCell = Arc<Mutex<Option<PathBuf>>>;

fn requested_of(cell: &RequestedCell) -> PathBuf {
    cell.lock()
        .expect("请求记录锁可用")
        .clone()
        .expect("opener 请求应已记录")
}

/// 产物目录行 aria label（`名称｜路径/占位`）的两段。
struct DirRowLabel {
    name: String,
    path: String,
}

fn forge_dir_label_parts(label: &str) -> DirRowLabel {
    let (name, path) = label.split_once('｜').expect("行 aria label 应为 名称｜路径");
    DirRowLabel {
        name: name.to_owned(),
        path: path.to_owned(),
    }
}

/// config.rs 两棵树的表头键（与 FORGE_TREE_KEY / WORKSPACE_TREE_KEY 同源钉住）。
const FORGE_TREE_KEY: &str = "forge.home";
const WORKSPACE_TREE_KEY: &str = "workspace.forge";

fn path_of(cell: &PathCell) -> PathBuf {
    cell.borrow()
        .clone()
        .expect("夹具路径未记录")
}

/// doc-path 行的路径文本（弹窗元信息块路径行，等于真实文件绝对路径）。
/// 经 aria label 取：缓存视图下文本绘制不重采（gpui-base test_support 注记），
/// 元素语义标签是稳定读面。
fn dialog_path_text(window: &Window) -> String {
    window
        .try_find(ElementId::from("doc-path"))
        .and_then(|element| element.label().map(str::to_owned))
        .expect("doc-path 行应在场并带路径文本")
}

fn settle_dialog_body(open: bool) -> Step {
    settle_when(
        if open { "文档弹窗入场" } else { "文档弹窗关闭" },
        move |_, window: &Window, _| {
            window
                .try_find(ElementId::from("doc-body"))
                .is_some_and(|element| element.visible())
                == open
        },
    )
}

/// 概览页右栏项目配置按需重读（非根夹具锚定项目行后触发）。
fn reload_overview_config() -> Step {
    Step::Act {
        describe: "概览页右栏项目配置按需重读（非根锚定后）",
        action: Box::new(|studio, _, cx| {
            let view = page_of(studio.read(cx), PageId::Overview);
            let page = view
                .downcast::<forge_ui::pages::project::overview::OverviewPage>()
                .expect("概览页视图类型不符");
            page.update(
                cx,
                forge_ui::pages::project::overview::OverviewPage::reload_config,
            );
        }),
    }
}

/// 非根工作区夹具 Act：锚定项目行 → 夹具落盘 → 还原键入闭包。
fn nonroot_fixture_act(describe: &'static str, build: impl Fn(&Path) + 'static) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, _, _| {
            let home = catalog::forge_home();
            build(&home);
        }),
    }
}

/// 点击「打开文件夹」并断言收到的请求目录 == 预期路径（不真开目录）。
/// 预期在断言时取（夹具 Act 播种后路径才落 cell），不在场景构造期求值。
fn click_open_and_expect(
    control: &'static str,
    button_id: &'static str,
    requested_cell: RequestedCell,
    expected: impl Fn() -> PathBuf + 'static,
) -> Vec<Step> {
    vec![
        click(control, id(button_id)),
        Step::ExpectState(Box::new(move |_: &Studio, _: &Window, _: &App| {
            assert_eq!(
                requested_of(&requested_cell),
                expected(),
                "{control} 应经可注入 opener 发出打开该目录的请求"
            );
        })),
    ]
}

// tooltip 取证：managed tooltip 500ms 显示延迟且不注册可查询元素——
// 记录悬停时刻与悬停前整帧校验和，采样条件 = 悬停后 ≥700ms 且整帧已变化。
thread_local! {
    static HOVER_AT: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
    static FRAME_BASELINE: Cell<u64> = const { Cell::new(0) };
}

fn frame_checksum(window: &Window) -> u64 {
    let image = window.render_to_image().expect("取证渲染失败");
    let mut checksum = 0u64;
    let mut y = 0u32;
    while y < image.height() {
        let mut x = 0u32;
        while x < image.width() {
            checksum = checksum
                .wrapping_mul(31)
                .wrapping_add(u64::from(u32::from_ne_bytes(image.get_pixel(x, y).0)));
            x += 7;
        }
        y += 7;
    }
    checksum
}

fn tooltip_window_reached(window: &Window) -> bool {
    let Some(hover_at) = HOVER_AT.with(Cell::get) else {
        return false;
    };
    hover_at.elapsed() >= std::time::Duration::from_millis(700)
        && FRAME_BASELINE.with(Cell::get) != frame_checksum(window)
}

/// product-tree 走查：两棵树表头与子行文案齐备、
/// 快照不含退役键与 "." 路径；行尾「打开文件夹」经记录型 opener 断言请求路径；
/// 目录不在场行显示「目录尚未生成」。
#[expect(
    clippy::too_many_lines,
    reason = "两棵树文案/退役键/开目录请求四组断言一场景走完，拆分会散落同一形态口径"
)]
fn product_tree_scenario() -> Scenario {
    let home_cell: PathCell = Rc::default();
    let ws_cell: PathCell = Rc::default();
    let requested: RequestedCell = Arc::default();

    let fixture_cell = Rc::clone(&home_cell);
    let ws_for_fixture = Rc::clone(&ws_cell);
    let mut steps = vec![nonroot_fixture_act(
        "预置非根工作区夹具并记录 forge 根与工作区根",
        move |home| {
            let fx = fixtures::fx_nonroot_workspace(home);
            *fixture_cell.borrow_mut() = Some(home.to_path_buf());
            *ws_for_fixture.borrow_mut() = Some(fx.workspace_root);
        },
    )];
    steps.push(reload_overview_config());
    let ws_for_settle = Rc::clone(&ws_cell);
    steps.extend(vec![
        settle_when(
            "产物目录行元素收敛（非根锚定重读后按新工作区根给出）",
            move |_, window: &Window, _| {
                let Some(ws) = ws_for_settle.borrow().clone() else {
                    return false;
                };
                // 运行数据目录不在场（占位），用规格行（夹具已建 specs 目录）判断
                // 重读收敛：aria 路径段应指向非根工作区的 .forge\specs。
                let ws_text = ws.to_string_lossy().into_owned();
                window
                    .try_find(ElementId::from("cfg-dir-spec.dir"))
                    .and_then(|row| row.label().map(str::to_owned))
                    .is_some_and(|label| label.contains(&ws_text))
            },
        ),
        Step::ExpectState(Box::new({
            let home_cell = Rc::clone(&home_cell);
            let ws_cell = Rc::clone(&ws_cell);
            move |_: &Studio, window: &Window, _: &App| {
                // 行元素标签 = 行首名称 + 相对段 + 路径/「目录尚未生成」：
                // 文本绘制在缓存视图下不重画（gpui-base test_support 注记），
                // 产物目录卡的整卡渲染面按九个行元素逐行取 aria label 断言。
                let label_of = |key: &'static str| -> String {
                    window
                        .try_find(ElementId::from(format!("cfg-dir-{key}")))
                        .and_then(|row| row.label().map(str::to_owned))
                        .unwrap_or_else(|| panic!("产物目录行 {key} 应在场"))
                };
                let home = path_of(&home_cell);
                let ws = path_of(&ws_cell);
                let forge_dir = ws.join(".forge");

                let forge_label = label_of(FORGE_TREE_KEY);
                assert!(
                    forge_label.contains("forge 根"),
                    "树一表头 = forge 根，实际 {forge_label}"
                );
                assert_path_contains(&forge_label, &home);
                let runtime = forge_dir_label_parts(&label_of("project.runtime_dir"));
                assert_eq!(
                    runtime.name, "运行数据",
                    "子行标签 = 目录标签（相对段退役，路径进 tooltip，1ab4d3f1）"
                );
                assert!(
                    runtime.path.contains("目录尚未生成"),
                    "不在场的运行数据目录行应显示「目录尚未生成」（完整路径走 tooltip），实际 {}",
                    runtime.path
                );

                let ws_label = label_of(WORKSPACE_TREE_KEY);
                assert!(
                    ws_label.contains("工作区 .forge"),
                    "树二表头 = 工作区 .forge，实际 {ws_label}"
                );
                assert_path_contains(&ws_label, &forge_dir);
                let child_expectations = [
                    ("project.docs_dir", "文档", forge_dir.join("docs"), false),
                    ("project.probes_dir", "验证脚本", forge_dir.join("probes"), false),
                    ("project.spikes_dir", "方案验证", forge_dir.join("spikes"), false),
                    ("project.tmp_dir", "临时区", forge_dir.join("tmp"), false),
                    ("project.worktrees_dir", "Worktree", forge_dir.join("worktrees"), false),
                    // spec.dir 以项目键为 slug 参数；概览右栏无任务上下文，
                    // 项目键为空 → 目录 = <工作区>/.forge/specs。
                    (
                        "spec.dir",
                        "规格",
                        forge_dir.join("specs"),
                        true,
                    ),
                ];
                for (key, name, dir, exists) in child_expectations {
                    let row = forge_dir_label_parts(&label_of(key));
                    assert_eq!(
                        row.name, name,
                        "树二子行 {name} = 目录标签（路径进 tooltip，1ab4d3f1）"
                    );
                    if exists {
                        assert_path_contains(&row.path, &dir);
                    } else {
                        assert!(
                            row.path.contains("目录尚未生成"),
                            "不在场目录行 {name} 应显示「目录尚未生成」，实际 {}",
                            row.path
                        );
                    }
                }

                // 机械判据：各行标签同一起始位置（bounds.left 相等）、
                // 路径列退役、行 tooltip 注册（悬停全文）。
                let keys = [
                    FORGE_TREE_KEY,
                    "project.runtime_dir",
                    WORKSPACE_TREE_KEY,
                    "project.docs_dir",
                    "project.probes_dir",
                    "project.spikes_dir",
                    "project.tmp_dir",
                    "project.worktrees_dir",
                    "spec.dir",
                ];
                let mut label_left = None;
                for key in keys {
                    let row = window
                        .try_find(ElementId::from(format!("cfg-dir-{key}")))
                        .unwrap_or_else(|| panic!("产物目录行 {key} 应在场"));
                    assert!(
                        row.visible(),
                        "产物目录行 {key} 应可见（无路径列遮挡）"
                    );
                    let left = row.bounds().left();
                    match label_left {
                        None => label_left = Some(left),
                        Some(seen) => assert_eq!(
                            left, seen,
                            "产物目录行 {key} 标签起始位置应与其余行一致（1ab4d3f1）"
                        ),
                    }
                    assert!(
                        window
                            .try_find(ElementId::from(format!("cfg-dir-path-{key}")))
                            .is_none(),
                        "路径列 {key} 应退役（路径进 tooltip）"
                    );
                }

                // 两棵树逐行拼成的整卡渲染面不含退役键字样与 "." 路径；
                // 快照文本作兜底负断言（缓存视图下可能欠采，欠采不减证据）。
                let mut text = page_text(window);
                for key in [
                    FORGE_TREE_KEY,
                    WORKSPACE_TREE_KEY,
                    "project.runtime_dir",
                    "project.docs_dir",
                    "project.probes_dir",
                    "project.spikes_dir",
                    "project.tmp_dir",
                    "project.worktrees_dir",
                    "spec.dir",
                ] {
                    text.push('\n');
                    text.push_str(&label_of(key));
                }
                assert!(
                    !text.contains("任务循环") && !text.contains("能力正本"),
                    "产物目录快照不含退役注册表键字样"
                );
                for line in text.lines() {
                    let trimmed = line.trim();
                    assert!(
                        trimmed != "."
                            && !trimmed.starts_with("./")
                            && !trimmed.starts_with(".\\"),
                        "产物目录快照不含 \".\" 路径：{trimmed}"
                    );
                }
            }
        })),
        Step::Act {
            describe: "注入记录型 FolderOpener（不真开目录）",
            action: {
                let requested = Arc::clone(&requested);
                Box::new(move |_, _, cx: &mut App| {
                    let cell = Arc::clone(&requested);
                    cx.set_global(FolderOpenerHandle(Arc::new(
                        move |dir: &Path, _: &mut Window, _: &mut App| {
                            if let Ok(mut slot) = cell.lock() {
                                *slot = Some(dir.to_path_buf());
                            }
                        },
                    )));
                })
            },
        },
    ]);
    let home_for_expect = Rc::clone(&home_cell);
    steps.extend(click_open_and_expect(
        "打开 forge 根",
        "cfg-dir-open-forge.home",
        Arc::clone(&requested),
        move || path_of(&home_for_expect),
    ));
    let ws_for_ws_open = Rc::clone(&ws_cell);
    steps.extend(click_open_and_expect(
        "打开工作区 .forge",
        "cfg-dir-open-workspace.forge",
        Arc::clone(&requested),
        move || path_of(&ws_for_ws_open).join(".forge"),
    ));
    let ws_for_specs_open = Rc::clone(&ws_cell);
    steps.extend(click_open_and_expect(
        "打开规格行",
        "cfg-dir-open-spec.dir",
        Arc::clone(&requested),
        move || path_of(&ws_for_specs_open).join(".forge").join("specs"),
    ));
    let home_for_runtime = Rc::clone(&home_cell);
    let ws_for_runtime = Rc::clone(&ws_cell);
    steps.extend(click_open_and_expect(
        "打开运行数据行",
        "cfg-dir-open-project.runtime_dir",
        Arc::clone(&requested),
        move || {
            let home = path_of(&home_for_runtime);
            let ws = path_of(&ws_for_runtime);
            home.join("projects")
                .join(derive_dir_name(&ws.to_string_lossy()))
        },
    ));
    steps.push(Step::Snapshot("product-tree"));
    steps.push(Step::ExpectState(Box::new(|_, window, _| {
        FRAME_BASELINE.with(|cell| cell.set(frame_checksum(window)));
    })));
    steps.push(Step::Act {
        describe: "悬停规格目录行（tooltip 完整路径取证）",
        action: Box::new(|_, window, cx| {
            let position = window
                .try_find(ElementId::from("cfg-dir-spec.dir"))
                .expect("规格目录行应在场")
                .bounds()
                .center();
            HOVER_AT.with(|cell| cell.set(Some(std::time::Instant::now())));
            window.dispatch_event(
                MouseMoveEvent {
                    position,
                    modifiers: Modifiers::default(),
                    pressed_button: None,
                }
                .to_platform_input(),
                cx,
            );
        }),
    });
    steps.push(sample_when(
        "tooltip 已绘制（悬停后过显示延迟且整帧变化）",
        |window, _| tooltip_window_reached(window),
    ));
    steps.push(Step::Snapshot("product-tree-tooltip"));
    steps.push(Step::Act {
        describe: "还原共享项目行 forge_dir 默认锚",
        action: Box::new(|_, _, _| {
            fixtures::restore_default_forge_dir(&catalog::forge_home());
        }),
    });
    Scenario {
        ignored: false,
        name: "product-tree",
        size: Size {
            width: px(1600.),
            height: px(900.),
        },
        steps,
    }
}

/// doc-dialog-nonroot 走查：非根工作区项目的 spec.md / design.md /
/// 证据产物三类文档弹窗，路径行文本 == 真实文件绝对路径、正文含夹具内容片段。
#[expect(
    clippy::too_many_lines,
    reason = "三类文档各一弹窗往返，路径与内容断言顺序语义保持单函数"
)]
fn doc_dialog_nonroot_scenario() -> Scenario {
    let spec_path: PathCell = Rc::default();
    let design_path: PathCell = Rc::default();
    let evidence_path: PathCell = Rc::default();

    let spec_for_fixture = Rc::clone(&spec_path);
    let design_for_fixture = Rc::clone(&design_path);
    let evidence_for_fixture = Rc::clone(&evidence_path);
    let mut steps = vec![nonroot_fixture_act(
        "预置非根工作区夹具（spec.md / design.md / 证据 PNG）",
        move |home| {
            let fx = fixtures::fx_nonroot_workspace(home);
            *spec_for_fixture.borrow_mut() = Some(fx.spec_md_path);
            *design_for_fixture.borrow_mut() = Some(fx.design_md_path);
            *evidence_for_fixture.borrow_mut() = Some(fx.evidence_png_path);
        },
    )];
    let spec_row: &'static str =
        Box::leak(format!("tree-spec-{FIX_NONROOT_SPEC_SLUG}").into_boxed_str());
    steps.extend(vec![
        Step::Act {
            describe: "壳层左树重读内核（夹具懒播种后重读）",
            action: Box::new(|studio, _, cx| {
                studio.update(cx, Studio::reload_tree);
            }),
        },
        settle_when("左树重读收敛（夹具锚行在场）", {
            move |_, window: &Window, _| {
                window.try_find(ElementId::from(spec_row)).is_some()
            }
        }),
        Step::Act {
            describe: "独立 Spec 列表展开更多（夹具超出默认窗口时）",
            action: Box::new(move |_, window, cx| {
                if window
                    .try_find(ElementId::from("tree-more-standalone"))
                    .is_some()
                {
                    crate::harness::click(window, &id("tree-more-standalone"), cx);
                }
            }),
        },
        settle_when("展开后目标独立 Spec 行可见", {
            move |_, window: &Window, _| {
                window
                    .try_find(ElementId::from(spec_row))
                    .is_some_and(|element| element.visible())
            }
        }),
        click("独立 Spec 行（左树真实入口）", id(spec_row)),
        settle_when("切页到规格详情", |studio: &Studio, _, _| {
            studio.current_page() == PageId::SpecDetail
        }),
        settle_when("规格详情右栏装配收敛", |_, window: &Window, _| {
            window
                .try_find(ElementId::from("sd-doc-file-spec.md"))
                .is_some_and(|element| element.visible())
        }),
        click("文档行：规格", id("sd-doc-file-spec.md")),
        settle_dialog_body(true),
        Step::ExpectState(Box::new({
            let spec_path = Rc::clone(&spec_path);
            move |_: &Studio, window: &Window, _: &App| {
                assert_eq!(
                    dialog_path_text(window),
                    path_of(&spec_path).display().to_string(),
                    "spec.md 弹窗路径行应指向真实文件绝对路径"
                );
                assert!(
                    page_text(window).contains(FIX_NONROOT_SPEC_MARK),
                    "spec.md 弹窗正文应含夹具内容片段"
                );
            }
        })),
        Step::Snapshot("doc-dialog-nonroot-spec"),
        Step::Keystrokes { text: "escape" },
        settle_dialog_body(false),
        click("文档行：设计", id("sd-doc-file-design.md")),
        settle_dialog_body(true),
        Step::ExpectState(Box::new({
            let design_path = Rc::clone(&design_path);
            move |_: &Studio, window: &Window, _: &App| {
                assert_eq!(
                    dialog_path_text(window),
                    path_of(&design_path).display().to_string(),
                    "design.md 弹窗路径行应指向真实文件绝对路径"
                );
                assert!(
                    page_text(window).contains(FIX_NONROOT_DESIGN_MARK),
                    "design.md 弹窗正文应含夹具内容片段"
                );
            }
        })),
        Step::Snapshot("doc-dialog-nonroot-design"),
        Step::Keystrokes { text: "escape" },
        settle_dialog_body(false),
        click("分段：AC 证据", segment("sd-view-seg", 1)),
        settle_when("证据视图收敛", |_, window: &Window, _| {
            window.try_find(ElementId::from("sd-ev-goal-0")).is_some()
        }),
        click("证据 chip：任务产物截图", id("sd-ev-chip-0-0-0-0")),
        settle_dialog_body(true),
        settle_image_ready("doc-image-0"),
        Step::ExpectState(Box::new({
            let evidence_path = Rc::clone(&evidence_path);
            move |_: &Studio, window: &Window, _: &App| {
                assert_eq!(
                    dialog_path_text(window),
                    path_of(&evidence_path).display().to_string(),
                    "证据产物弹窗路径行应指向真实文件绝对路径"
                );
                // .png 证据弹窗内嵌显示图片（图片元素在场且已解码），
                // 元数据更新时间与大小有值。
                let image = window
                    .try_find(ElementId::from("doc-image-0"))
                    .expect("证据弹窗应内嵌显示图片（doc-image-0 在场）");
                assert!(
                    image.visible() && image.bounds().size.height > px(0.),
                    "内嵌图片应有布局尺寸：bounds={:?}",
                    image.bounds()
                );
                let text = page_text(window);
                assert!(
                    !text.contains("更新 —") && !text.contains("大小 —"),
                    "证据弹窗元数据更新/大小不落「—」占位：{text}"
                );
                for meta in ["doc-meta-updated", "doc-meta-size"] {
                    let el = window
                        .try_find(ElementId::from(meta))
                        .unwrap_or_else(|| panic!("元信息 {meta} 应在场"));
                    assert!(el.visible(), "元信息 {meta} 应可见");
                }
                // 真实文件：更新时间与大小均从文件元数据装配（非「—」占位）。
                let text = page_text(window);
                assert!(
                    !text.contains("更新 —") && !text.contains("大小 —"),
                    "证据弹窗元数据更新/大小不落「—」占位：{text}"
                );
            }
        })),
        Step::Snapshot("doc-dialog-nonroot-evidence"),
        Step::Act {
            describe: "还原共享项目行 forge_dir 默认锚",
            action: Box::new(|_, _, _| {
                fixtures::restore_default_forge_dir(&catalog::forge_home());
            }),
        },
    ]);
    Scenario {
        ignored: false,
        name: "doc-dialog-nonroot",
        size: Size {
            width: px(1600.),
            height: px(900.),
        },
        steps,
    }
}

// ---- 文档弹窗读失败三分类（ui-usage §6.2）----

/// 失败分类夹具子目录（相对项目文档根）。
const FAIL_CASE_DIR: &str = "failure-cases";
/// UTF-16 夹具正文标记（解码成功的正路径断言）。
const UTF16_MARK: &str = "DOC-UTF16-MARK-正文片段";

/// 生产读径装配的单文件弹窗条目：读成功显示正文，读失败按分类落占位文案
/// （与 ins_doc_file / evidence_doc_file 同一入口 `read_doc_file`）。
fn production_doc_file(root: &Path, rel: &Path) -> forge_ui::common::dialogs::DocFile {
    let rel_str = rel.to_string_lossy().into_owned();
    let (name, path, markdown, size, updated) =
        forge_ui::pages::project::spec_detail::docs::read_doc_file(root, &rel_str).unwrap_or_else(
            |failure| {
                forge_ui::pages::project::spec_detail::docs::doc_failure_parts(root, &rel_str, failure)
            },
        );
    forge_ui::common::dialogs::DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::from(markdown),
        kind: SharedString::from("文档"),
        updated: SharedString::from(updated.unwrap_or_else(|| "—".to_owned())),
        size: SharedString::from(size),
        related: Vec::new(),
    }
}

/// 预置三夹具：不存在（故意不写）/ UTF-16 LE BOM 正文 / ACL 拒读。
fn failure_cases_fixture_act() -> Step {
    Step::Act {
        describe: "预置读失败三夹具：不存在 / UTF-16 LE 正文 / ACL 拒读",
        action: Box::new(|_, _, _| {
            let dir = forge_ui::studio_read::decision_doc_root("").join(FAIL_CASE_DIR);
            std::fs::create_dir_all(&dir).expect("创建失败分类夹具目录");
            let mut bytes = vec![0xFFu8, 0xFEu8];
            for unit in format!("UTF-16 夹具正文：{UTF16_MARK}。\n").encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            std::fs::write(dir.join("utf16.md"), bytes).expect("写 UTF-16 夹具");
            // 预置库（FORGE_VISUAL_PRESEEDED_HOME）复用时会残留上轮 ACL 拒读的
            // denied.md，覆盖写会 PermissionDenied：先 /reset 撤 ACE 再删旧重写。
            let denied = dir.join("denied.md");
            if denied.exists() {
                let _ = std::process::Command::new("icacls")
                    .arg(&denied)
                    .arg("/reset")
                    .status();
                let _ = std::fs::remove_file(&denied);
            }
            std::fs::write(&denied, b"denied body").expect("写拒读夹具");
            let status = std::process::Command::new("icacls")
                .arg(dir.join("denied.md"))
                .args(["/deny", "*S-1-1-0:(R)"])
                .status()
                .expect("icacls 可用（Windows 自带）");
            assert!(status.success(), "ACL 拒读设置失败（icacls /deny）");
        }),
    }
}

/// 单夹具开窗 → 断言 → 截图 → 关窗四段。
fn failure_case_steps(
    stem: &'static str,
    describe: &'static str,
    shot: &'static str,
    expect: impl Fn(&Window, &str) + 'static,
) -> Vec<Step> {
    let rel = Path::new(FAIL_CASE_DIR).join(format!("{stem}.md"));
    let rel_for_open = rel.clone();
    vec![
        Step::Act {
            describe,
            action: Box::new(move |_, window, cx| {
                use gpui_kit::component::WindowExt as _;

                let root = forge_ui::studio_read::decision_doc_root("");
                let state = forge_ui::common::dialogs::DocSequenceState::new(
                    vec![production_doc_file(&root, &rel_for_open)],
                    |_, _, _| (),
                    cx,
                );
                let open_state = state.clone();
                window.open_dialog(cx, move |_, window, cx| {
                    forge_ui::common::dialogs::doc_sequence_dialog(&open_state, window, cx)
                });
            }),
        },
        settle_dialog_body(true),
        settle_stable("弹窗正文收敛", "doc-body"),
        Step::ExpectState(Box::new(move |_: &Studio, window: &Window, _: &App| {
            expect(window, &rel.display().to_string());
        })),
        Step::Snapshot(shot),
        Step::Keystrokes { text: "escape" },
        settle_dialog_body(false),
    ]
}

/// doc-dialog-failure-cases 走查：不存在 / UTF-16 / 拒读三夹具各开一窗，
/// 快照分别断言三条分类文案；UTF-16 夹具断言显示正文而非失败文案。
fn doc_dialog_failure_cases_scenario() -> Scenario {
    let mut steps = vec![failure_cases_fixture_act()];
    steps.extend(failure_case_steps(
        "missing",
        "打开不存在文档的弹窗",
        "doc-fail-missing",
        |window, rel| {
            let text = page_text(window);
            let expected = format!("文档未找到：{rel}");
            assert!(
                text.contains(&expected),
                "不存在文档应显示「{expected}」，实际快照：{text}"
            );
            assert!(
                !text.contains("（文档未找到"),
                "全角括号旧文案应退役"
            );
        },
    ));
    steps.extend(failure_case_steps(
        "utf16",
        "打开 UTF-16 文档的弹窗",
        "doc-fail-utf16",
        |window, _| {
            let text = page_text(window);
            assert!(
                text.contains(UTF16_MARK),
                "UTF-16 夹具应解码显示正文（含标记 {UTF16_MARK}）"
            );
            assert!(
                !text.contains("文档编码不支持") && !text.contains("文档未找到") && !text.contains("文档读取被拒"),
                "解码成功不落失败态"
            );
        },
    ));
    steps.extend(failure_case_steps(
        "denied",
        "打开 ACL 拒读文档的弹窗",
        "doc-fail-denied",
        |window, rel| {
            let text = page_text(window);
            let expected = format!("文档读取被拒：{rel}");
            assert!(
                text.contains(&expected),
                "拒读文档应显示「{expected}」，实际快照：{text}"
            );
        },
    ));
    scenario("doc-dialog-failure-cases", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        doc_dialog_scenario(),
        doc_dialog_single_scenario(),
        dialog_drag_resize_scenario(),
        product_tree_scenario(),
        doc_dialog_nonroot_scenario(),
        doc_dialog_failure_cases_scenario(),
    ]
}

/// 对话框壳拖动/改宽走查（裁决 20）：标题栏拖动移位、
/// 右缘拖宽、左缘拖宽（对边固定）、最小宽 480 钳制。
#[expect(
    clippy::too_many_lines,
    reason = "拖动/改宽四段各带开窗与断言，步骤顺序语义保持单函数"
)]
fn dialog_drag_resize_scenario() -> Scenario {
    use forge_ui::common::dialogs::{DocSequenceState, doc_sequence_dialog};

    let state_cell: DocStateCell = Rc::default();
    let preset_and_open = Step::Act {
        describe: "预置单文件夹具并打开弹窗",
        action: {
            let state_cell = Rc::clone(&state_cell);
            Box::new(move |_, window, cx| {
                use gpui_kit::component::WindowExt as _;

                let dir = doc_fixture_dir();
                let files = vec![doc_fixture_file(
                    &dir,
                    "overview",
                    "# 拖动走查文档\n\n正文。\n",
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
    let settle_ready = settle_when("弹窗入场就绪", |_, window, _| {
        window.try_find(ElementId::from("doc-body")).is_some()
    });
    let surface_bounds = |window: &Window| window.find(ElementId::from("surface")).bounds();
    let initial: Rc<RefCell<Option<(f32, f32)>>> = Rc::default();
    let capture_initial = Rc::clone(&initial);
    scenario_at(
        DOC_DIALOG_SIZE,
        "dialog-drag-resize",
        vec![
            preset_and_open,
            settle_ready,
            settle_stable("弹窗入场收敛", "doc-body"),
            Step::ExpectState(Box::new(move |_: &Studio, window: &Window, _: &App| {
                let bounds = surface_bounds(window);
                *capture_initial.borrow_mut() =
                    Some((bounds.left().as_f32(), bounds.top().as_f32()));
            })),
            Step::Snapshot("dlg-initial"),
            // 标题栏拖动：对话框整体移位（+60, +40）。
            Step::DragBy {
                control: "对话框标题栏",
                at: id("dialog-title-drag"),
                dx: px(60.),
                dy: px(40.),
            },
            Step::ExpectState(Box::new(move |_: &Studio, window: &Window, _: &App| {
                let bounds = surface_bounds(window);
                let (x0, y0) = initial.borrow().expect("初始 bounds 已采集");
                assert!(
                    (bounds.left().as_f32() - x0 - 60.).abs() < 3.
                        && (bounds.top().as_f32() - y0 - 40.).abs() < 3.,
                    "标题栏拖 60/40 后表面应整体移位 (60, 40)，初始 ({x0}, {y0}) 实测 {bounds:?}"
                );
            })),
            Step::Snapshot("dlg-dragged"),
            // 右缘拖宽 +80：1200 → 1280。
            Step::DragBy {
                control: "对话框右缘",
                at: id("dialog-edge-trailing"),
                dx: px(80.),
                dy: px(0.),
            },
            Step::ExpectState(Box::new(move |_: &Studio, window: &Window, _: &App| {
                let width = surface_bounds(window).size.width;
                assert!(
                    width >= px(1274.) && width <= px(1286.),
                    "右缘拖 80 后表面宽应 ≈1280，实测 {width:?}"
                );
            })),
            Step::Snapshot("dlg-wider"),
            // 左缘拖宽（对边固定）：再 +60 → 1340。
            Step::DragBy {
                control: "对话框左缘",
                at: id("dialog-edge-leading"),
                dx: px(-60.),
                dy: px(0.),
            },
            Step::ExpectState(Box::new(move |_: &Studio, window: &Window, _: &App| {
                let bounds = surface_bounds(window);
                let width = bounds.size.width;
                assert!(
                    width >= px(1334.) && width <= px(1346.),
                    "左缘拖 -60 后表面宽应 ≈1340，实测 {width:?}"
                );
            })),
            Step::Snapshot("dlg-wider-leading"),
            // 右缘拖到最小宽：480（DIALOG_MIN_WIDTH）钳制（左缘向左是加宽）。
            Step::DragBy {
                control: "对话框右缘（拖到最小宽）",
                at: id("dialog-edge-trailing"),
                dx: px(-2000.),
                dy: px(0.),
            },
            Step::ExpectState(Box::new(move |_: &Studio, window: &Window, _: &App| {
                let width = surface_bounds(window).size.width;
                assert!(
                    width >= px(478.) && width <= px(482.),
                    "右缘拖过最小宽后应钳制在 480，实测 {width:?}"
                );
            })),
            Step::Snapshot("dlg-min-clamped"),
            // 收尾关窗：遗留对话框会遮挡后续场景的输入。
            Step::Keystrokes { text: "escape" },
            settle_when("弹窗已关闭", |_, window, _| {
                window.try_find(ElementId::from("surface")).is_none()
            }),
        ],
    )
}
