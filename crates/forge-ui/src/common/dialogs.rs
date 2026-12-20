//! 文档序列弹窗（ui-usage §3.1）：Dialog 1200 / 94vw / 80vh，头部文档名 + N/M +
//! 上一/下一 + ×，←/→ 键盘翻页，元信息块（可注入 opener 发「打开所属文件夹」请求），
//! 正文 TextViewState 同一实体翻页 set_text，图片按路径 LRU ≤ 32，底部 chip 列表。

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::text::{TextView, TextViewState};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::description_list::{DescriptionItem, DescriptionList, DescriptionText};
use gpui_kit::component::dialog::{Dialog, DialogFooter};
use gpui_kit::component::label::Label;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, EntityId, FocusHandle,
    FontWeight, Image, ImageFormat, InteractiveElement as _, IntoElement as _, KeyDownEvent,
    ObjectFit, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, TestSupportExt as _, WeakEntity, Window, div, img, px,
};

/// 可注入的「打开所属文件夹」opener（裁决 23：UI 档只发请求，不真开）。
/// 回调只在主线程触发，不要求 Send/Sync。
pub type FolderOpener = Arc<dyn Fn(&Path, &mut Window, &mut App) + 'static>;

/// 单个文档条目：文件、元信息与 markdown 正文（图片引用走 `![…](路径)` 语法）。
#[derive(Debug)]
pub struct DocFile {
    pub name: SharedString,
    pub path: PathBuf,
    pub markdown: SharedString,
    pub kind: SharedString,
    pub updated: SharedString,
    pub size: SharedString,
    pub related: Vec<SharedString>,
}

const IMAGE_CACHE_CAP: usize = 32;

#[derive(Debug)]
struct ImageLru {
    entries: Vec<(PathBuf, Arc<Image>)>,
}

impl ImageLru {
    fn get(&mut self, path: &Path) -> Option<Arc<Image>> {
        let ix = self.entries.iter().position(|(p, _)| p == path)?;
        let (_, image) = self.entries.remove(ix);
        self.entries
            .insert(0, (path.to_path_buf(), Arc::clone(&image)));
        Some(image)
    }

    fn put(&mut self, path: PathBuf, image: Arc<Image>) {
        self.entries.insert(0, (path, image));
        if self.entries.len() > IMAGE_CACHE_CAP {
            self.entries.truncate(IMAGE_CACHE_CAP);
        }
    }
}

/// 文档序列弹窗状态：翻页只改 index 并对同一 [`TextViewState`] 实体 set_text，
/// 不重建实体（走查 ExpectState 断言 entity id 不变）。
pub struct DocSequenceState {
    files: Vec<DocFile>,
    index: usize,
    text: Entity<TextViewState>,
    images: ImageLru,
    decode_count: usize,
    zoomed: Option<usize>,
    opener: FolderOpener,
    last_folder_request: Option<PathBuf>,
    /// ←/→ 翻页的按键接收焦点：弹窗内容容器持焦，按键沿焦点路径冒泡到此。
    focus: FocusHandle,
    focus_seeded: bool,
}

impl std::fmt::Debug for DocSequenceState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocSequenceState")
            .field("files", &self.files)
            .field("index", &self.index)
            .field("text", &self.text)
            .field("images", &self.images)
            .field("decode_count", &self.decode_count)
            .field("zoomed", &self.zoomed)
            .field("last_folder_request", &self.last_folder_request)
            .finish_non_exhaustive()
    }
}

/// 把 markdown 拆成去图正文与图片路径序列（`![alt](path)`，行内亦剥离）。
#[must_use]
pub fn split_images(source: &str) -> (String, Vec<String>) {
    let mut text = String::with_capacity(source.len());
    let mut paths = Vec::new();
    let mut rest = source;
    while let Some(bang) = rest.find("![") {
        let after_bang = &rest[bang + 2..];
        let Some(closing) = after_bang.find("](") else {
            break;
        };
        let after_link = &after_bang[closing + 2..];
        let Some(end) = after_link.find(')') else {
            break;
        };
        let path = &after_link[..end];
        if !path.is_empty() {
            paths.push(path.to_string());
        }
        text.push_str(&rest[..bang]);
        rest = &after_link[end + 1..];
    }
    text.push_str(rest);
    (text, paths)
}

fn image_format(path: &Path) -> Option<ImageFormat> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "gif" => Some(ImageFormat::Gif),
        "svg" => Some(ImageFormat::Svg),
        "webp" => Some(ImageFormat::Webp),
        "bmp" => Some(ImageFormat::Bmp),
        _ => None,
    }
}

/// 当前页图片槽：已解码复用 `Arc<Image>`（LRU 命中零拷贝），失败落 None。
pub type ImageSlot = Option<Arc<Image>>;

impl DocSequenceState {
    #[must_use]
    pub fn new(
        files: Vec<DocFile>,
        opener: impl Fn(&Path, &mut Window, &mut App) + 'static,
        cx: &mut App,
    ) -> Entity<Self> {
        let first = files
            .first()
            .map_or_default(|file| split_images(&file.markdown).0);
        cx.new(|cx| Self {
            files,
            index: 0,
            text: cx.new(|cx| TextViewState::markdown(&first, cx)),
            images: ImageLru {
                entries: Vec::new(),
            },
            decode_count: 0,
            zoomed: None,
            opener: Arc::new(opener),
            last_folder_request: None,
            focus: cx.focus_handle(),
            focus_seeded: false,
        })
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    #[must_use]
    pub fn index(&self) -> usize {
        self.index
    }

    #[must_use]
    pub fn text_entity_id(&self) -> EntityId {
        self.text.entity_id()
    }

    #[must_use]
    pub fn decode_count(&self) -> usize {
        self.decode_count
    }

    #[must_use]
    pub fn zoomed(&self) -> Option<usize> {
        self.zoomed
    }

    #[must_use]
    pub fn last_folder_request(&self) -> Option<&Path> {
        self.last_folder_request.as_deref()
    }

    /// 打开/重开序列：重置到首页并对同一文本实体 set_text。
    pub fn open(&mut self, files: Vec<DocFile>, cx: &mut Context<Self>) {
        self.files = files;
        self.index = 0;
        self.zoomed = None;
        self.set_page_text(cx);
        cx.notify();
    }

    fn set_page_text(&mut self, cx: &mut Context<Self>) {
        let markdown = self
            .files
            .get(self.index)
            .map_or_default(|file| split_images(&file.markdown).0);
        self.text
            .update(cx, |text, cx| text.set_text(&markdown, cx));
    }

    /// 翻页（+1 / −1），越界为空转；重置 1:1 态并复用文本实体。
    pub fn go(&mut self, delta: isize, cx: &mut Context<Self>) {
        let next = isize::try_from(self.index).unwrap_or(isize::MAX) + delta;
        if next < 0 || next >= self.files.len().cast_signed() {
            return;
        }
        self.index = usize::try_from(next).unwrap_or(self.index);
        self.zoomed = None;
        self.set_page_text(cx);
        cx.notify();
    }

    /// chip 直达（越界为空转）。
    pub fn go_to(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.files.len() || index == self.index {
            return;
        }
        self.index = index;
        self.zoomed = None;
        self.set_page_text(cx);
        cx.notify();
    }

    /// ←/→ 键盘翻页入口（由弹窗内容注册的窗口按键监听驱动）。
    pub fn handle_keystroke(&mut self, key: &str, cx: &mut Context<Self>) {
        match key {
            "left" => self.go(-1, cx),
            "right" => self.go(1, cx),
            _ => {}
        }
    }

    fn image_paths(&self) -> Vec<PathBuf> {
        let base = self.files[self.index]
            .path
            .parent()
            .map_or_default(Path::to_path_buf);
        split_images(&self.files[self.index].markdown)
            .1
            .into_iter()
            .map(|raw| {
                let raw_path = Path::new(&raw);
                if raw_path.is_absolute() {
                    raw_path.to_path_buf()
                } else {
                    base.join(raw_path)
                }
            })
            .collect()
    }

    fn decode(&mut self, path: &Path) -> ImageSlot {
        if let Some(image) = self.images.get(path) {
            return Some(image);
        }
        let bytes = std::fs::read(path).ok()?;
        let format = image_format(path)?;
        self.decode_count += 1;
        let image = Arc::new(Image::from_bytes(format, bytes));
        self.images.put(path.to_path_buf(), Arc::clone(&image));
        Some(image)
    }

    /// 当前页全部图片槽（读盘与解码只发生在此处；LRU 命中复用 Arc）。
    pub fn current_image_slots(&mut self) -> Vec<ImageSlot> {
        self.image_paths()
            .into_iter()
            .map(|path| self.decode(&path))
            .collect()
    }

    /// 点击图片：进入 / 退出 1:1 内滚动态。
    pub fn toggle_zoom(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.zoomed = if self.zoomed == Some(ix) {
            None
        } else {
            Some(ix)
        };
        cx.notify();
    }

    /// 点击路径：记录请求目录并经可注入 opener 发出「打开所属文件夹」请求。
    pub fn open_containing_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.files[self.index]
            .path
            .parent()
            .map_or_default(Path::to_path_buf);
        self.last_folder_request = Some(dir.clone());
        (self.opener)(&dir, window, cx);
        cx.notify();
    }
}

/// 装配文档序列弹窗（宽 1200，上限 94vw；正文滚动容器上限 80vh）。
#[expect(
    clippy::too_many_lines,
    reason = "弹窗装配：元信息/正文/图片/chip 各段共用同一组主题与视口常量，单函数保持上下文连贯"
)]
pub fn doc_sequence_dialog(
    state: &Entity<DocSequenceState>,
    window: &mut Window,
    cx: &mut App,
) -> Dialog {
    let mut slots: Vec<ImageSlot> = Vec::new();
    state.update(cx, |dialog, _| slots = dialog.current_image_slots());
    // 首次装配时把焦点放进内容容器：←/→ 键盘翻页沿焦点路径冒泡到容器监听。
    state.update(cx, |dialog, cx| {
        if !dialog.focus_seeded {
            dialog.focus_seeded = true;
            dialog.focus.focus(window, cx);
        }
    });
    let dialog_state = state.read(cx);
    let file = &dialog_state.files[dialog_state.index];
    let viewport = window.viewport_size();
    let body_cap = px(viewport.height.as_f32() * 0.8 - 190.).max(px(120.));
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let tx2 = theme.secondary_foreground;
    let border = theme.border;
    let ink = theme.primary;
    let link_color = theme.link;
    let multi = dialog_state.files.len() > 1;
    let index = dialog_state.index;
    let total = dialog_state.files.len();
    let zoomed = dialog_state.zoomed;
    let weak = state.downgrade();

    let meta_kv = |label: &'static str, value: SharedString| {
        h_flex()
            .items_center()
            .gap(px(8.))
            .flex_shrink_0()
            .child(div().text_size(px(12.)).text_color(muted).child(label))
            .child(div().text_size(px(12.)).text_color(tx2).child(value))
    };

    let meta_block = v_flex()
        .w_full()
        .gap(px(6.))
        .pb(px(10.))
        .border_b_1()
        .border_color(border)
        .child(
            h_flex()
                .items_center()
                .gap(px(8.))
                .child(div().text_size(px(12.)).text_color(muted).child("路径"))
                .child(
                    div()
                        .id("doc-path")
                        .test_support()
                        .min_w_0()
                        .text_size(px(12.))
                        .font_family(mono.clone())
                        .text_color(link_color)
                        .child(file.path.display().to_string())
                        .on_click({
                            let weak = weak.clone();
                            move |_, window, cx| {
                                let _ = weak.update(cx, |dialog, cx| {
                                    dialog.open_containing_folder(window, cx);
                                });
                            }
                        }),
                ),
        )
        .child(
            h_flex()
                .items_center()
                .gap(px(16.))
                .child(meta_kv("类型", file.kind.clone()))
                .child(meta_kv("更新", file.updated.clone()))
                .child(meta_kv("大小", file.size.clone())),
        )
        .when(!file.related.is_empty(), |block| {
            block.child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(div().text_size(px(12.)).text_color(muted).child("关联"))
                    .children(file.related.iter().map(|item| {
                        Tag::secondary()
                            .outline()
                            .rounded(px(5.))
                            .child(item.clone())
                    })),
            )
        });

    let image_blocks: Vec<_> = (0..dialog_state.image_paths().len())
        .zip(slots)
        .map(|(ix, slot)| {
            image_block(
                ix,
                slot,
                body_cap,
                zoomed == Some(ix),
                weak.clone(),
                mono.clone(),
            )
        })
        .collect();

    let chips = h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .pt(px(10.))
        .border_t_1()
        .border_color(border)
        .children(dialog_state.files.iter().enumerate().map(|(ix, doc)| {
            let chip = if ix == index {
                Tag::custom(theme.popover, tx2, ink)
                    .rounded(px(5.))
                    .child(doc.name.clone())
            } else {
                Tag::secondary()
                    .outline()
                    .rounded(px(5.))
                    .child(doc.name.clone())
            };
            Button::new(SharedString::from(format!("doc-chip-{ix}")))
                .xsmall()
                .ghost()
                .child(chip)
                .on_click({
                    let weak = weak.clone();
                    move |_, _, cx| {
                        let _ = weak.update(cx, |dialog, cx| dialog.go_to(ix, cx));
                    }
                })
        }));

    let weak_arrows = weak.clone();
    let body = v_flex()
        .id("doc-body")
        .test_support()
        .track_focus(&dialog_state.focus)
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            let key = event.keystroke.key.clone();
            if matches!(key.as_str(), "left" | "right") {
                let _ = weak_arrows.update(cx, |dialog, cx| dialog.handle_keystroke(&key, cx));
            }
        })
        .w_full()
        .px(px(24.))
        .py(px(16.))
        .gap(px(12.))
        .child(meta_block)
        .child(
            v_flex()
                .w_full()
                .items_center()
                .child(TextView::new(&dialog_state.text).max_w(px(860.)).w_full()),
        )
        .children(image_blocks)
        .child(chips);

    let header = h_flex()
        .w_full()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(file.name.clone()),
        )
        .when(multi, |bar| {
            bar.child(
                div()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(SharedString::from(format!("{} / {}", index + 1, total))),
            )
            .child(
                Button::new("doc-prev")
                    .xsmall()
                    .ghost()
                    .label("← 上一个")
                    .disabled(index == 0)
                    .on_click({
                        let weak = weak.clone();
                        move |_, _, cx| {
                            let _ = weak.update(cx, |dialog, cx| dialog.go(-1, cx));
                        }
                    }),
            )
            .child(
                Button::new("doc-next")
                    .xsmall()
                    .ghost()
                    .label("下一个 →")
                    .disabled(index + 1 == total)
                    .on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |dialog, cx| dialog.go(1, cx));
                    }),
            )
        });

    Dialog::new(cx)
        .w(px(1200.))
        .max_w(px(viewport.width.as_f32() * 0.94))
        .title(header)
        .close_button(true)
        .overlay_closable(true)
        .child(body)
}

/// 单张图片块：宽度自适应、高 ≤ 80vh−190px，点击进 1:1 内滚动；解码失败落占位。
fn image_block(
    ix: usize,
    slot: ImageSlot,
    height_cap: gpui_kit::Pixels,
    zoomed: bool,
    weak: WeakEntity<DocSequenceState>,
    mono: SharedString,
) -> AnyElement {
    let Some(image) = slot else {
        return v_flex()
            .id(SharedString::from(format!("doc-image-missing-{ix}")))
            .test_support()
            .w_full()
            .items_center()
            .gap(px(6.))
            .py(px(24.))
            .border_1()
            .border_color(gpui_kit::rgb(0xe6_e8_ec))
            .rounded(px(7.))
            .child(
                Label::new("截图文件未找到")
                    .text_size(px(12.))
                    .text_color(gpui_kit::rgb(0x6b_72_80)),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .font_family(mono)
                    .text_color(gpui_kit::rgb(0x9c_a3_af))
                    .text_ellipsis()
                    .child("（缺失图片路径见正文引用）"),
            )
            .into_any_element();
    };

    let toggle = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
        let _ = weak.update(cx, |dialog, cx| dialog.toggle_zoom(ix, cx));
    };
    let element = img(Arc::clone(&image)).object_fit(ObjectFit::Contain);
    if zoomed {
        div()
            .id(SharedString::from(format!("doc-image-{ix}")))
            .test_support()
            .w_full()
            .max_h(height_cap)
            .cursor_pointer()
            .on_click(toggle)
            .child(
                div()
                    .id(SharedString::from(format!("doc-image-zoom-{ix}")))
                    .overflow_scrollbar()
                    .child(element),
            )
            .into_any_element()
    } else {
        div()
            .id(SharedString::from(format!("doc-image-{ix}")))
            .test_support()
            .w_full()
            .max_h(height_cap)
            .overflow_hidden()
            .cursor_pointer()
            .on_click(toggle)
            .child(element.w_full().max_h(height_cap))
            .into_any_element()
    }
}

/// 节点详情弹窗两型（ui-usage §3.4）：stacked 宽 690 单列键列 68、值不折行；
/// wide 宽 800 两列。只读无 footer，有「进入…」动作时 footer 只放该动作。
/// 数据已由页面模块转换完毕，此处不接内核类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailDialogKind {
    Stacked,
    Wide,
}

/// 行值：纯文本或状态 pill（variant + 词），每次装配重新渲染成元素。
#[derive(Clone, Debug)]
pub enum DetailValue {
    Text(SharedString),
    Pill(crate::common::widgets::PillVariant, SharedString),
}

/// 一行键值：值已由调用方装配（纯文本或状态 pill）。
#[derive(Debug)]
pub struct DetailRow {
    pub label: SharedString,
    pub value: DetailValue,
}

impl DetailRow {
    #[must_use]
    pub fn text(label: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            value: DetailValue::Text(value.into()),
        }
    }

    #[must_use]
    pub fn pill(
        label: impl Into<SharedString>,
        variant: crate::common::widgets::PillVariant,
        text: impl Into<SharedString>,
    ) -> Self {
        Self {
            label: label.into(),
            value: DetailValue::Pill(variant, text.into()),
        }
    }
}

impl DetailValue {
    fn element(self) -> AnyElement {
        match self {
            Self::Text(text) => div().child(text).into_any_element(),
            Self::Pill(variant, text) => div()
                .child(
                    crate::common::widgets::pill_preset(variant)
                        .tag()
                        .child(text),
                )
                .into_any_element(),
        }
    }
}

/// 节点详情弹窗的「进入…」动作：footer 只放这一个动作，不附带取消。
pub struct DetailAction {
    pub id: &'static str,
    pub label: SharedString,
    #[expect(
        clippy::type_complexity,
        reason = "回调签名随 gpui 事件管线而定，包装类型反而加间接层"
    )]
    pub on_click: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
}

impl std::fmt::Debug for DetailAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DetailAction")
            .field("id", &self.id)
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// 节点详情弹窗数据（页面模块转换后的视图模型）。
#[derive(Debug)]
pub struct DetailDialogData {
    pub title: SharedString,
    pub desc: Option<SharedString>,
    pub kind: DetailDialogKind,
    pub rows: Vec<DetailRow>,
    pub action: Option<DetailAction>,
}

pub fn detail_dialog(data: &DetailDialogData, _window: &mut Window, cx: &mut App) -> Dialog {
    let stacked = data.kind == DetailDialogKind::Stacked;
    let theme = cx.theme();
    let width = px(if stacked { 690. } else { 800. });
    let title = div()
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.foreground)
        .child(data.title.clone());

    let rows = data
        .rows
        .iter()
        .enumerate()
        .map(|(ix, row)| {
            let label = div()
                .id(SharedString::from(format!("detail-key-{ix}")))
                .test_support()
                .child(row.label.clone());
            let value = div()
                .id(SharedString::from(format!("detail-value-{ix}")))
                .test_support()
                .child(row.value.clone().element());
            let value = if stacked {
                value.whitespace_nowrap()
            } else {
                value
            };
            DescriptionItem::new(DescriptionText::AnyElement(label.into_any_element()))
                .value(DescriptionText::AnyElement(value.into_any_element()))
        })
        .collect::<Vec<_>>();

    let list = DescriptionList::horizontal()
        .bordered(true)
        .columns(if stacked { 1 } else { 2 })
        .label_width(px(68.))
        .children(rows);

    let mut body = v_flex()
        .id("detail-body")
        .test_support()
        .w_full()
        .px(px(24.))
        .py(px(16.))
        .gap(px(12.))
        .child(div().w_full().child(list));
    if let Some(desc) = &data.desc {
        body = body.child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(desc.clone()),
        );
    }

    let mut dialog = Dialog::new(cx)
        .w(width)
        .title(title)
        .close_button(true)
        .overlay_closable(true)
        .child(body);
    if let Some(action) = &data.action {
        let on_click = Rc::clone(&action.on_click);
        // Button::on_click 只收闭包，Rc<dyn Fn> 必须经闭包转发。
        let footer = DialogFooter::new().child(
            Button::new(action.id)
                .small()
                .primary()
                .label(action.label.clone())
                .on_click(move |event, window, cx| on_click(event, window, cx)),
        );
        dialog = dialog.footer(footer);
    }
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_images_peels_refs_in_order() {
        let (text, paths) = split_images("前文 ![a](x.png) 中段 ![b](y.png) 后文");
        assert_eq!(text, "前文  中段  后文");
        assert_eq!(paths, vec!["x.png", "y.png"]);
    }

    #[test]
    fn split_images_without_refs_keeps_source() {
        let (text, paths) = split_images("# 只有正文\n\n- 一\n- 二");
        assert_eq!(text, "# 只有正文\n\n- 一\n- 二");
        assert_eq!(paths, Vec::<String>::new());
    }

    #[test]
    fn image_lru_evicts_beyond_cap_and_promotes_hits() {
        let image = Arc::new(Image::from_bytes(
            ImageFormat::Png,
            vec![0x89, b'P', b'N', b'G'],
        ));
        let mut lru = ImageLru {
            entries: Vec::new(),
        };
        for ix in 0..=IMAGE_CACHE_CAP {
            lru.put(PathBuf::from(format!("p{ix}")), Arc::clone(&image));
        }
        assert_eq!(lru.entries.len(), IMAGE_CACHE_CAP);
        assert_eq!(
            lru.entries[0].0,
            PathBuf::from(format!("p{IMAGE_CACHE_CAP}"))
        );
        let hit = lru.get(&PathBuf::from("p31")).expect("p31 应在缓存中");
        assert!(Arc::ptr_eq(&hit, &image));
        assert_eq!(lru.entries[0].0, PathBuf::from("p31"));
    }
}
