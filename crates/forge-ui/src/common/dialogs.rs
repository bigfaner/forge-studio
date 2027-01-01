//! 文档序列弹窗（ui-usage §5）：Dialog 1200 / 94vw / 80vh，头部文档名 + N/M +
//! ×，正文两侧箭头图标翻页（多文件，单文件不显示），←/→ 键盘翻页，元信息块
//! （可注入 opener 发「打开所属文件夹」请求），正文走共用 markdown_block 翻页
//! 重算，图片按路径 LRU ≤ 32，无底部 chip 列表。

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use crate::common::widgets::PillVariant;
use forge_infra::ports::CommandRunner;
use forge_project::{BugRow, BugStatus, CloseKind, CommitDetail, CommitReadError, read_commit};

use gpui_kit::base::TestTextExt as _;
use gpui_kit::base::text::{TextView, TextViewState};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::description_list::{DescriptionItem, DescriptionList, DescriptionText};
use gpui_kit::component::dialog::{Dialog, DialogFooter};
use gpui_kit::component::diff::{
    Diff, DiffFile, DiffHunkSeparator, DiffMode, DiffParseOptions, DiffState,
};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, ElementId, Entity, FocusHandle,
    FontWeight, Hsla, Image, ImageSource, InteractiveElement as _, IntoElement as _, KeyDownEvent,
    ObjectFit, ParentElement as _, Pixels, Priority, RenderImage, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, TestSupportExt as _,
    WeakEntity, Window, div, img, px,
};

/// 可注入的「打开所属文件夹」opener（裁决 23：UI 档只发请求，不真开）。
/// 回调只在主线程触发，不要求 Send/Sync。
pub type FolderOpener = Arc<dyn Fn(&Path, &mut Window, &mut App) + 'static>;
pub type FileOpener = Arc<dyn Fn(&Path, &mut Window, &mut App) + 'static>;
pub type ImageDecoder = Arc<dyn Fn(&Path) -> Option<Arc<Image>> + Send + Sync + 'static>;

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
const RENDERED_IMAGE_CACHE_CAP: usize = 8;

/// 详情弹窗头部：状态 chip 与右上角关闭 × 的最小水平间距（走查断言下限）。
pub const DIALOG_HEAD_GAP: f32 = 12.;
/// 弹窗标题行右侧为关闭 × 预留的水平空间（× 按钮宽 + 弹窗右内边距 + 最小间距）。
pub(crate) const HEAD_CLOSE_RESERVE: f32 = 40.;

fn copy_button_labeled(
    id: impl Into<ElementId>,
    text: String,
    tooltip: impl Into<SharedString>,
) -> impl gpui_kit::IntoElement {
    let tooltip = tooltip.into();
    Clipboard::new(id)
        .value(text)
        .small()
        .tooltip(tooltip.clone())
        .accessibility_label(tooltip)
}

fn copy_tooltip_for_detail(headline: Option<&SharedString>) -> &'static str {
    if headline.is_some_and(|text| text.starts_with("Bug ")) {
        "复制 Bug ID"
    } else {
        "复制完整 ID"
    }
}

/// 头部行通用样式：右侧预留关闭 × 的空间，行内元素不与 × 贴合。
fn dialog_header_row() -> Div {
    h_flex().w_full().items_center().pr(px(HEAD_CLOSE_RESERVE))
}

#[derive(Debug)]
struct ImageLru {
    entries: Vec<(PathBuf, Arc<Image>)>,
}

impl ImageLru {
    fn peek(&self, path: &Path) -> Option<Arc<Image>> {
        self.entries
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, image)| Arc::clone(image))
    }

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

#[derive(Clone)]
struct DecodedImages {
    preview: Arc<RenderImage>,
    full: Arc<RenderImage>,
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "视口逻辑像素与缩放因子均为正数，向上取整转像素维度"
)]
fn preview_pixel_cap(width: Pixels, height: Pixels, scale_factor: f32) -> (u32, u32) {
    let scale = scale_factor.max(1.0);
    let max_w = (width.as_f32() * scale).ceil().max(1.0) as u32;
    let max_h = (height.as_f32() * scale).ceil().max(1.0) as u32;
    (max_w, max_h)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "按宽高比等比缩放像素尺寸，维度为正整数"
)]
fn build_decoded_images(full: Arc<RenderImage>, preview_cap: Option<(u32, u32)>) -> DecodedImages {
    let Some((max_w, max_h)) = preview_cap else {
        return DecodedImages {
            preview: Arc::clone(&full),
            full,
        };
    };
    if full.frame_count() != 1 {
        return DecodedImages {
            preview: Arc::clone(&full),
            full,
        };
    }
    let size = full.size(0);
    let src_w = u32::try_from(size.width.0).unwrap_or(0);
    let src_h = u32::try_from(size.height.0).unwrap_or(0);
    if src_w == 0 || src_h == 0 || (src_w <= max_w && src_h <= max_h) {
        return DecodedImages {
            preview: Arc::clone(&full),
            full,
        };
    }
    let ratio = (max_w as f32 / src_w as f32).min(max_h as f32 / src_h as f32);
    let dst_w = ((src_w as f32 * ratio).round() as u32).max(1);
    let dst_h = ((src_h as f32 * ratio).round() as u32).max(1);
    let Some(bytes) = full.as_bytes(0) else {
        return DecodedImages {
            preview: Arc::clone(&full),
            full,
        };
    };
    let Some(buffer) =
        image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(src_w, src_h, bytes.to_vec())
    else {
        return DecodedImages {
            preview: Arc::clone(&full),
            full,
        };
    };
    let resized =
        image::imageops::resize(&buffer, dst_w, dst_h, image::imageops::FilterType::Triangle);
    let preview = Arc::new(RenderImage::new([image::Frame::new(resized)]));
    DecodedImages { preview, full }
}

enum DecodedImageState {
    Loading,
    Ready(DecodedImages),
    Failed,
}

enum ImageRenderSlot {
    Loading,
    Ready(DecodedImages),
    Missing,
}

#[derive(Default)]
struct RenderedImageCache {
    entries: HashMap<PathBuf, DecodedImageState>,
    order: VecDeque<PathBuf>,
}

impl RenderedImageCache {
    fn contains(&self, path: &Path) -> bool {
        self.entries.contains_key(path)
    }

    fn get(&mut self, path: &Path) -> Option<ImageRenderSlot> {
        let slot = match self.entries.get(path)? {
            DecodedImageState::Loading => ImageRenderSlot::Loading,
            DecodedImageState::Ready(images) => ImageRenderSlot::Ready(images.clone()),
            DecodedImageState::Failed => ImageRenderSlot::Missing,
        };
        if matches!(slot, ImageRenderSlot::Ready(_)) {
            self.touch(path);
        }
        Some(slot)
    }

    fn mark_loading(&mut self, path: PathBuf) {
        self.entries.insert(path, DecodedImageState::Loading);
    }

    fn mark_failed(&mut self, path: PathBuf) {
        self.entries.insert(path, DecodedImageState::Failed);
    }

    fn insert_ready(&mut self, path: &Path, images: DecodedImages) {
        self.entries
            .insert(path.to_path_buf(), DecodedImageState::Ready(images));
        self.touch(path);
        while self.order.len() > RENDERED_IMAGE_CACHE_CAP {
            let Some(evicted) = self.order.pop_back() else {
                break;
            };
            if matches!(
                self.entries.get(&evicted),
                Some(DecodedImageState::Ready(_))
            ) {
                self.entries.remove(&evicted);
            }
        }
    }

    fn touch(&mut self, path: &Path) {
        if let Some(pos) = self.order.iter().position(|entry| entry == path) {
            self.order.remove(pos);
        }
        self.order.push_front(path.to_path_buf());
    }
}

/// 文档序列弹窗状态：翻页只改 index 并重算当前页正文（正文一律走
/// 共用 markdown_block——frontmatter 表格化 + mermaid 渲染，不自带 TextView 实体）。
pub struct DocSequenceState {
    files: Vec<DocFile>,
    index: usize,
    /// 当前页去图正文（split_images 产物，装配期经 markdown_block 渲染）。
    body: String,
    images: ImageLru,
    rendered_images: RenderedImageCache,
    last_preview_cap: Option<(u32, u32)>,
    decode_count: usize,
    zoomed: Option<usize>,
    opener: FolderOpener,
    file_opener: Option<FileOpener>,
    image_decoder: ImageDecoder,
    worker_rationale: Option<SharedString>,
    last_folder_request: Option<PathBuf>,
    last_file_request: Option<PathBuf>,
    /// ←/→ 翻页的按键接收焦点：弹窗内容容器持焦，按键沿焦点路径冒泡到此。
    focus: FocusHandle,
    focus_seeded: bool,
}

impl std::fmt::Debug for DocSequenceState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocSequenceState")
            .field("files", &self.files)
            .field("index", &self.index)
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
            text.push_str(&rest[..bang + 2]);
            rest = after_bang;
            continue;
        };
        let alt = &after_bang[..closing];
        if alt.contains('\n') || alt.contains("![") {
            text.push_str(&rest[..bang + 2]);
            rest = after_bang;
            continue;
        }
        let after_link = &after_bang[closing + 2..];
        let Some(end) = after_link.find(')') else {
            text.push_str(&rest[..bang + 2]);
            rest = after_bang;
            continue;
        };
        let path = &after_link[..end];
        if path.contains('\n') || path.contains("![") {
            text.push_str(&rest[..bang + 2]);
            rest = after_bang;
            continue;
        }
        if !path.is_empty() {
            paths.push(path.to_string());
        }
        text.push_str(&rest[..bang]);
        rest = &after_link[end + 1..];
    }
    text.push_str(rest);
    (text, paths)
}

fn short_hash(hash: &str) -> String {
    hash.chars().take(8).collect()
}

// ---------------------------------------------------------------------------
// 文档读盘装配（common 正本）：读失败三分类 + BOM UTF-16 解码；页面侧直接复用
// ---------------------------------------------------------------------------

/// 读失败分类：不存在 / 编码不支持 / 读取被拒。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocReadFailure {
    NotFound,
    UnsupportedEncoding,
    ReadDenied,
}

pub(crate) fn classify_io_error(error: &std::io::Error) -> DocReadFailure {
    match error.kind() {
        std::io::ErrorKind::NotFound => DocReadFailure::NotFound,
        _ => DocReadFailure::ReadDenied,
    }
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> Result<String, DocReadFailure> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(DocReadFailure::UnsupportedEncoding);
    }
    let units: Vec<u16> = pairs
        .iter()
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes(*pair)
            } else {
                u16::from_be_bytes(*pair)
            }
        })
        .collect();
    String::from_utf16(&units).map_err(|_| DocReadFailure::UnsupportedEncoding)
}

pub(crate) fn decode_doc_text(bytes: &[u8]) -> Result<String, DocReadFailure> {
    match bytes {
        [0xFF, 0xFE, rest @ ..] => decode_utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => decode_utf16(rest, false),
        _ => String::from_utf8(bytes.to_vec()).map_err(|_| DocReadFailure::UnsupportedEncoding),
    }
}

/// spec_docs 落库的 rel_path 以 '/' 记载，组件重建使分隔符随 OS。
#[must_use]
pub fn doc_path_of(root: &Path, rel_path: &str) -> PathBuf {
    Path::new(rel_path)
        .components()
        .fold(root.to_path_buf(), |path, component| {
            path.join(component.as_os_str())
        })
}

#[must_use]
pub fn doc_rel_display(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn doc_failure_text(root: &Path, rel_path: &str, failure: DocReadFailure) -> String {
    let rel = doc_rel_display(root, &doc_path_of(root, rel_path));
    match failure {
        DocReadFailure::NotFound => format!("文档未找到：{rel}"),
        DocReadFailure::UnsupportedEncoding => format!("文档编码不支持，无法预览：{rel}"),
        DocReadFailure::ReadDenied => format!("文档读取被拒：{rel}"),
    }
}

/// 缺失走「文档未找到」占位——空数据与读失败可区分（走查复用同一装配入口）。
#[must_use]
pub fn doc_failure_parts(
    root: &Path,
    rel_path: &str,
    failure: DocReadFailure,
) -> (String, PathBuf, String, String, Option<String>) {
    let path = doc_path_of(root, rel_path);
    let name = path.file_name().map_or_else(
        || rel_path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    (
        name,
        path,
        doc_failure_text(root, rel_path, failure),
        "—".to_owned(),
        None,
    )
}

/// 当前页图片槽：已解码复用 `Arc<Image>`（LRU 命中零拷贝），失败落 None。
pub type ImageSlot = Option<Arc<Image>>;

impl DocSequenceState {
    #[must_use]
    pub fn new(
        files: Vec<DocFile>,
        opener: impl Fn(&Path, &mut Window, &mut App) + 'static,
        image_decoder: impl Fn(&Path) -> Option<Arc<Image>> + Send + Sync + 'static,
        cx: &mut App,
    ) -> Entity<Self> {
        let first = files
            .first()
            .map_or_default(|file| split_images(&file.markdown).0);
        cx.new(|cx| Self {
            files,
            index: 0,
            body: first,
            images: ImageLru {
                entries: Vec::new(),
            },
            rendered_images: RenderedImageCache::default(),
            last_preview_cap: None,
            decode_count: 0,
            zoomed: None,
            opener: Arc::new(opener),
            file_opener: None,
            image_decoder: Arc::new(image_decoder),
            worker_rationale: None,
            last_folder_request: None,
            last_file_request: None,
            focus: cx.focus_handle(),
            focus_seeded: false,
        })
    }

    pub fn set_worker_rationale(
        &mut self,
        rationale: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.worker_rationale = rationale.filter(|text| !text.trim().is_empty());
        cx.notify();
    }

    pub fn set_file_opener(&mut self, opener: FileOpener, cx: &mut Context<Self>) {
        self.file_opener = Some(opener);
        cx.notify();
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

    #[must_use]
    pub fn last_file_request(&self) -> Option<&Path> {
        self.last_file_request.as_deref()
    }

    /// 打开/重开序列：重置到首页并对同一文本实体 set_text。
    pub fn open(&mut self, files: Vec<DocFile>, cx: &mut Context<Self>) {
        self.files = files;
        self.index = 0;
        self.zoomed = None;
        self.set_page_text(cx);
        cx.notify();
    }

    /// 从指定页起始（证据 chip 打开序列从点中项开始）；越界回落首页。
    pub fn start_at(&mut self, index: usize, cx: &mut Context<Self>) {
        self.index = index.min(self.files.len().saturating_sub(1));
        self.zoomed = None;
        self.set_page_text(cx);
        cx.notify();
    }

    fn set_page_text(&mut self, cx: &mut Context<Self>) {
        self.body = self
            .files
            .get(self.index)
            .map_or_default(|file| split_images(&file.markdown).0);
        cx.notify();
    }

    /// 翻页（+1 / −1），越界为空转；重置 1:1 态并重算当前页正文。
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

    /// ←/→ 键盘翻页入口（由弹窗内容注册的窗口按键监听驱动）。
    pub fn handle_keystroke(&mut self, key: &str, cx: &mut Context<Self>) {
        match key {
            "left" => self.go(-1, cx),
            "right" => self.go(1, cx),
            _ => {}
        }
    }

    fn image_paths(&self) -> Vec<PathBuf> {
        self.image_paths_at(self.index)
    }

    fn image_paths_at(&self, index: usize) -> Vec<PathBuf> {
        let Some(file) = self.files.get(index) else {
            return Vec::new();
        };
        let base = file.path.parent().map_or_default(Path::to_path_buf);
        split_images(&file.markdown)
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
        let image = (self.image_decoder)(path)?;
        self.decode_count += 1;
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

    fn current_render_slots(
        &mut self,
        preview_cap: Option<(u32, u32)>,
        cx: &mut Context<Self>,
    ) -> Vec<ImageRenderSlot> {
        self.last_preview_cap = preview_cap;
        let paths = self.image_paths();
        let mut slots = Vec::with_capacity(paths.len());
        let mut any_loading = false;
        for path in paths {
            let Some(image) = self.decode(&path) else {
                slots.push(ImageRenderSlot::Missing);
                continue;
            };
            if let Some(slot) = self.rendered_images.get(&path) {
                if matches!(slot, ImageRenderSlot::Loading) {
                    any_loading = true;
                }
                slots.push(slot);
                continue;
            }
            self.rendered_images.mark_loading(path.clone());
            Self::spawn_render_decode(path, image, Priority::High, preview_cap, cx);
            any_loading = true;
            slots.push(ImageRenderSlot::Loading);
        }
        if !any_loading {
            self.prewarm_adjacent_renders(preview_cap, cx);
        }
        slots
    }

    fn prewarm_adjacent_renders(
        &mut self,
        preview_cap: Option<(u32, u32)>,
        cx: &mut Context<Self>,
    ) {
        let mut adjacent = Vec::with_capacity(2);
        if self.index + 1 < self.files.len() {
            adjacent.push(self.index + 1);
        }
        if let Some(prev) = self.index.checked_sub(1) {
            adjacent.push(prev);
        }
        for adj_index in adjacent {
            for path in self.image_paths_at(adj_index) {
                self.spawn_prewarm_decode(path, preview_cap, cx);
            }
        }
    }

    fn spawn_render_decode(
        path: PathBuf,
        image: Arc<Image>,
        priority: Priority,
        preview_cap: Option<(u32, u32)>,
        cx: &mut Context<Self>,
    ) {
        let svg_renderer = cx.svg_renderer();
        let task = cx
            .background_executor()
            .spawn_with_priority(priority, async move {
                let full = image.to_image_data(svg_renderer).ok()?;
                Some(build_decoded_images(full, preview_cap))
            });
        let weak = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let decoded = task.await;
            let _ = weak.update(cx, |dialog, cx| {
                dialog.finish_render_decode(path, decoded, cx);
            });
        })
        .detach();
    }

    fn spawn_prewarm_decode(
        &mut self,
        path: PathBuf,
        preview_cap: Option<(u32, u32)>,
        cx: &mut Context<Self>,
    ) {
        if self.rendered_images.contains(&path) {
            return;
        }
        self.rendered_images.mark_loading(path.clone());
        let cached = self.images.peek(&path);
        let loader = Arc::clone(&self.image_decoder);
        let read_path = path.clone();
        let svg_renderer = cx.svg_renderer();
        let task = cx
            .background_executor()
            .spawn_with_priority(Priority::Medium, async move {
                let image = cached.or_else(|| loader(&read_path))?;
                let full = image.to_image_data(svg_renderer).ok()?;
                Some(build_decoded_images(full, preview_cap))
            });
        let weak = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let decoded = task.await;
            let _ = weak.update(cx, |dialog, cx| {
                dialog.finish_render_decode(path, decoded, cx);
            });
        })
        .detach();
    }

    fn finish_render_decode(
        &mut self,
        path: PathBuf,
        decoded: Option<DecodedImages>,
        cx: &mut Context<Self>,
    ) {
        let visible_paths = self.image_paths();
        let visible = visible_paths.contains(&path);
        match decoded {
            Some(images) => {
                self.rendered_images.insert_ready(&path, images);
            }
            None => {
                self.rendered_images.mark_failed(path);
            }
        }
        if visible {
            let all_settled = visible_paths.iter().all(|item| {
                !matches!(
                    self.rendered_images.get(item),
                    Some(ImageRenderSlot::Loading) | None
                )
            });
            if all_settled {
                self.prewarm_adjacent_renders(self.last_preview_cap, cx);
            }
            cx.notify();
            cx.refresh_windows();
        }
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
        let Some(file) = self.files.get(self.index) else {
            return;
        };
        let dir = file.path.parent().map_or_default(Path::to_path_buf);
        self.last_folder_request = Some(dir.clone());
        (self.opener)(&dir, window, cx);
        cx.notify();
    }

    pub fn open_with_system_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.files.get(self.index) else {
            return;
        };
        let path = file.path.clone();
        self.last_file_request = Some(path.clone());
        if let Some(opener) = self.file_opener.clone() {
            opener(&path, window, cx);
        } else if let Some(handle) = cx.try_global::<crate::common::opener::FileOpenerHandle>() {
            (Arc::clone(&handle.0))(&path, window, cx);
        } else {
            let opener = crate::common::opener::system_file_opener(Arc::new(
                forge_infra::ports::SystemRunner,
            ));
            opener(&path, window, cx);
        }
        cx.notify();
    }
}

fn is_video_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("mp4")
                || ext.eq_ignore_ascii_case("webm")
                || ext.eq_ignore_ascii_case("mov")
        })
}

fn is_video_doc_file(file: &DocFile) -> bool {
    file.kind.as_ref() == "视频" || is_video_extension(&file.path)
}

/// 打开文档序列弹窗：空列表不动；已有弹窗先关再开；`image_decoder` 由调用方注入。
pub fn open_doc_sequence(
    files: Vec<DocFile>,
    start: usize,
    opener: impl Fn(&Path, &mut Window, &mut App) + 'static,
    image_decoder: impl Fn(&Path) -> Option<Arc<Image>> + Send + Sync + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if files.is_empty() {
        return;
    }
    let start = start.min(files.len().saturating_sub(1));
    let state = DocSequenceState::new(files, opener, image_decoder, cx);
    state.update(cx, |docs, cx| {
        docs.start_at(start, cx);
    });
    if window.has_active_dialog(cx) {
        window.close_dialog(cx);
    }
    window.open_dialog(cx, move |_, window, cx| {
        doc_sequence_dialog(&state, window, cx)
    });
}

/// 装配文档序列弹窗（宽 1200，上限 94vw；正文滚动容器上限 80vh）。
#[expect(
    clippy::too_many_lines,
    reason = "弹窗装配：元信息/正文/图片/箭头各段共用同一组主题与视口常量，单函数保持上下文连贯"
)]
pub fn doc_sequence_dialog(
    state: &Entity<DocSequenceState>,
    window: &mut Window,
    cx: &mut App,
) -> Dialog {
    let viewport = window.viewport_size();
    let image_cap = px((viewport.height.as_f32() * 0.72).max(240.));
    let preview_cap = preview_pixel_cap(
        crate::common::widgets::dialog::dialog_max_width(viewport.width),
        image_cap,
        window.scale_factor(),
    );
    let mut slots: Vec<ImageRenderSlot> = Vec::new();
    state.update(cx, |dialog, cx| {
        slots = dialog.current_render_slots(Some(preview_cap), cx);
        if !dialog.focus_seeded {
            dialog.focus_seeded = true;
            dialog.focus.focus(window, cx);
        }
    });
    let dialog_state = state.read(cx);
    let Some(file) = dialog_state.files.get(dialog_state.index) else {
        return crate::common::widgets::dialog::shell_dialog(
            Dialog::new(cx)
                .w(px(crate::common::widgets::dialog::DIALOG_DEFAULT_WIDTH))
                .max_w(crate::common::widgets::dialog::dialog_max_width(
                    viewport.width,
                ))
                .title(
                    dialog_header_row().child(
                        div()
                            .id("doc-empty-title")
                            .test_support()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .child("文档"),
                    ),
                )
                .close_button(true)
                .overlay_closable(true)
                .child(
                    v_flex()
                        .id("doc-empty")
                        .test_support()
                        .w_full()
                        .px(px(24.))
                        .py(px(32.))
                        .items_center()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(cx.theme().muted_foreground)
                                .child("暂无文档"),
                        ),
                ),
            cx,
        );
    };
    let default_height = px((viewport.height.as_f32() * 0.90).max(320.));
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let tx2 = theme.secondary_foreground;
    let border = theme.border;
    let link_color = theme.link;
    let multi = dialog_state.files.len() > 1;
    let index = dialog_state.index;
    let total = dialog_state.files.len();
    let zoomed = dialog_state.zoomed;
    let weak = state.downgrade();

    let meta_kv = |label: &'static str, value_id: &'static str, value: SharedString| {
        h_flex()
            .items_center()
            .gap(px(8.))
            .flex_shrink_0()
            .child(div().text_size(px(12.)).text_color(muted).child(label))
            .child(
                div()
                    .id(value_id)
                    .test_support()
                    // 观察缝：走查经 page_text 断言元信息有值（文本绘制缓存视图不重采）。
                    .test_text(value.clone())
                    .text_size(px(12.))
                    .text_color(tx2)
                    .child(value),
            )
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
                        .aria_label(file.path.display().to_string())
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
                .child(meta_kv("类型", "doc-meta-kind", file.kind.clone()))
                .child(meta_kv("更新", "doc-meta-updated", file.updated.clone()))
                .child(meta_kv("大小", "doc-meta-size", file.size.clone())),
        )
        .when_some(
            dialog_state
                .worker_rationale
                .as_ref()
                .filter(|text| !text.is_empty()),
            |block, rationale| {
                block.child(
                    h_flex()
                        .id("doc-worker-rationale")
                        .test_support()
                        .items_start()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(12.))
                                .text_color(muted)
                                .child("Worker 依据"),
                        )
                        .child(
                            div()
                                .id("doc-worker-rationale-text")
                                .test_support()
                                .test_text(rationale.clone())
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .text_color(theme.foreground)
                                .child(rationale.clone()),
                        ),
                )
            },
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
                image_cap,
                zoomed == Some(ix),
                weak.clone(),
                mono.clone(),
                cx,
            )
        })
        .collect();

    let weak_arrows = weak.clone();

    let page_arrow = |id: &'static str,
                      icon: gpui_kit::component::IconName,
                      delta: isize,
                      disabled: bool,
                      weak: WeakEntity<DocSequenceState>| {
        div()
            .flex_shrink_0()
            .self_stretch()
            .flex()
            .items_center()
            .child(
                Button::new(id)
                    .large()
                    .ghost()
                    .icon(icon)
                    .disabled(disabled)
                    .on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |dialog, cx| dialog.go(delta, cx));
                    }),
            )
    };

    let is_video = is_video_doc_file(file);
    let content_block = if is_video {
        video_meta_card(file, weak.clone(), mono.clone(), cx)
    } else {
        v_flex()
            .w_full()
            .gap(px(12.))
            .child(div().id("doc-md").test_support().w_full().child(
                crate::common::widgets::markdown_block(cx, &dialog_state.body),
            ))
            .children(image_blocks)
            .into_any_element()
    };

    let body = h_flex()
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
        .px(px(4.))
        .py(px(16.))
        .items_start()
        .gap(px(4.))
        .when(multi, |row| {
            row.child(page_arrow(
                "doc-arrow-prev",
                gpui_kit::component::IconName::ArrowLeft,
                -1,
                index == 0,
                weak.clone(),
            ))
        })
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .px(px(16.))
                .gap(px(12.))
                .child(meta_block)
                .child(content_block),
        )
        .when(multi, |row| {
            row.child(page_arrow(
                "doc-arrow-next",
                gpui_kit::component::IconName::ArrowRight,
                1,
                index + 1 == total,
                weak.clone(),
            ))
        });

    let header = dialog_header_row()
        .gap(px(10.))
        .children(crate::common::dialog_stack::back_button(cx))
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
            let weak_prev = weak.clone();
            let weak_next = weak.clone();
            bar.child(
                h_flex()
                    .id("doc-head-switch")
                    .test_support()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        Button::new("doc-head-prev")
                            .xsmall()
                            .outline()
                            .label("‹ 上一条")
                            .disabled(index == 0)
                            .on_click(move |_, _, cx| {
                                let _ = weak_prev.update(cx, |dialog, cx| dialog.go(-1, cx));
                            }),
                    )
                    .child(
                        div()
                            .px(px(4.))
                            .text_size(px(12.))
                            .text_color(muted)
                            .child(SharedString::from(format!("{} / {}", index + 1, total))),
                    )
                    .child(
                        Button::new("doc-head-next")
                            .xsmall()
                            .outline()
                            .label("下一条 ›")
                            .disabled(index + 1 == total)
                            .on_click(move |_, _, cx| {
                                let _ = weak_next.update(cx, |dialog, cx| dialog.go(1, cx));
                            }),
                    ),
            )
        });

    crate::common::widgets::dialog::shell_dialog(
        Dialog::new(cx)
            .w(px(crate::common::widgets::dialog::DIALOG_MAX_WIDTH))
            .max_w(crate::common::widgets::dialog::dialog_max_width(
                viewport.width,
            ))
            .h(default_height)
            .title(header)
            .close_button(true)
            .overlay_closable(true)
            .child(body),
        cx,
    )
}

fn video_meta_card(
    file: &DocFile,
    weak: WeakEntity<DocSequenceState>,
    mono: SharedString,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let ext = file
        .path
        .extension()
        .and_then(|s| s.to_str())
        .map_or_else(|| "VIDEO".to_owned(), str::to_ascii_uppercase);
    let badge = format!("录屏实证 · {ext} · {}", file.size);
    let weak_player = weak.clone();
    let weak_dir = weak;
    v_flex()
        .id("doc-video-card")
        .test_support()
        .w_full()
        .p(px(24.))
        .gap(px(14.))
        .items_center()
        .rounded(px(8.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary)
        .child(
            div()
                .size(px(44.))
                .rounded_full()
                .bg(theme.accent)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(16.))
                .text_color(theme.foreground)
                .child("▶"),
        )
        .child(
            Tag::secondary()
                .outline()
                .rounded_full()
                .child(SharedString::from(badge)),
        )
        .child(
            div()
                .id("doc-video-name")
                .test_support()
                .test_text(file.name.clone())
                .font_family(mono.clone())
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(file.name.clone()),
        )
        .child(
            h_flex()
                .gap(px(14.))
                .flex_wrap()
                .justify_center()
                .text_size(px(12.))
                .text_color(theme.muted_foreground)
                .child(format!("大小 {}", file.size))
                .child(format!("更新 {}", file.updated))
                .child(
                    div()
                        .font_family(mono)
                        .child(file.path.display().to_string()),
                ),
        )
        .child(
            h_flex()
                .gap(px(10.))
                .flex_wrap()
                .justify_center()
                .child(
                    Button::new("doc-video-open-player")
                        .primary()
                        .label("▶ 系统播放器打开")
                        .on_click(move |_, window, cx| {
                            let _ = weak_player.update(cx, |dialog, cx| {
                                dialog.open_with_system_player(window, cx);
                            });
                        }),
                )
                .child(
                    Button::new("doc-video-open-dir")
                        .outline()
                        .icon(gpui_kit::component::IconName::FolderOpen)
                        .label("打开所属目录")
                        .on_click(move |_, window, cx| {
                            let _ = weak_dir.update(cx, |dialog, cx| {
                                dialog.open_containing_folder(window, cx);
                            });
                        }),
                ),
        )
        .into_any_element()
}

/// 单张图片块：宽度自适应、高 ≤ 80vh−190px，点击进 1:1 内滚动；解码失败落占位。
fn image_loading_placeholder(ix: usize, height_cap: Pixels, cx: &App) -> AnyElement {
    let placeholder_h = height_cap.min(px(320.)).max(px(180.));
    v_flex()
        .id(SharedString::from(format!("doc-image-loading-{ix}")))
        .test_support()
        .w_full()
        .h(placeholder_h)
        .items_center()
        .justify_center()
        .gap(px(10.))
        .px(px(24.))
        .border_1()
        .border_color(cx.theme().border)
        .rounded(px(7.))
        .bg(cx.theme().secondary.opacity(0.35))
        .child(Skeleton::new().w(px(240.)).h(px(14.)).rounded(px(4.)))
        .child(
            Label::new("图片加载中…")
                .text_size(px(12.5))
                .text_color(cx.theme().muted_foreground),
        )
        .child(Skeleton::new().w(px(160.)).h(px(10.)).rounded(px(4.)))
        .into_any_element()
}

fn image_block(
    ix: usize,
    slot: ImageRenderSlot,
    height_cap: Pixels,
    zoomed: bool,
    weak: WeakEntity<DocSequenceState>,
    mono: SharedString,
    cx: &App,
) -> AnyElement {
    let images = match slot {
        ImageRenderSlot::Loading => return image_loading_placeholder(ix, height_cap, cx),
        ImageRenderSlot::Ready(images) => images,
        ImageRenderSlot::Missing => {
            return v_flex()
                .id(SharedString::from(format!("doc-image-missing-{ix}")))
                .test_support()
                .w_full()
                .items_center()
                .gap(px(6.))
                .py(px(24.))
                .border_1()
                .border_color(cx.theme().border)
                .rounded(px(7.))
                .child(
                    Label::new("截图文件未找到")
                        .text_size(px(12.))
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .font_family(mono)
                        .text_color(gpui_kit::rgb(crate::theme::TX_PLACEHOLDER))
                        .text_ellipsis()
                        .child("（缺失图片路径见正文引用）"),
                )
                .into_any_element();
        }
    };

    let toggle_zoom = |weak: WeakEntity<DocSequenceState>| {
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |dialog, cx| dialog.toggle_zoom(ix, cx));
        }
    };
    let toggle = toggle_zoom(weak.clone());
    let exit = toggle_zoom(weak);
    let active_image = if zoomed {
        Arc::clone(&images.full)
    } else {
        Arc::clone(&images.preview)
    };
    let element = img(ImageSource::Render(active_image)).object_fit(ObjectFit::Contain);
    if zoomed {
        // 进入 1:1 有「1:1」标识与退出入口（按钮退出 / 点图退出两条路）。
        v_flex()
            .id(SharedString::from(format!("doc-image-{ix}")))
            .test_support()
            .w_full()
            .max_h(height_cap)
            .gap(px(6.))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().id("doc-zoom-badge").test_support().child(
                            Tag::secondary()
                                .outline()
                                .rounded(px(5.))
                                .child(SharedString::from("1:1")),
                        ),
                    )
                    .child(
                        Button::new("doc-zoom-exit")
                            .small()
                            .ghost()
                            .label("退出 1:1")
                            .on_click(exit),
                    ),
            )
            .child(
                div().flex_1().min_h_0().overflow_scrollbar().child(
                    div()
                        .id(SharedString::from(format!("doc-image-zoom-{ix}")))
                        .cursor_pointer()
                        .on_click(toggle)
                        .child(element),
                ),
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

/// 行值：纯文本、状态 pill，或可点值（首发任务链接 / 前序 Bug pill），
/// 每次装配重新渲染成元素。
pub enum DetailValue {
    Text(SharedString),
    Pill(PillVariant, SharedString),
    Link {
        text: SharedString,
        on_click: DetailLinkAction,
    },
    LinkPill {
        /// 稳定查询名（走查锚，如 `bug-commit-pill`）；缺省回退 `detail-link-{ix}`。
        id: Option<SharedString>,
        variant: PillVariant,
        text: SharedString,
        on_click: DetailLinkAction,
    },
    CommitPill {
        id: SharedString,
        project_key: SharedString,
        full_hash: SharedString,
        on_click: DetailLinkAction,
    },
    /// 分支 chip：GitBranch 图标 + 分支名。
    BranchPill(SharedString),
    /// pill 列表单行（ui-usage §3.4：值不折行、pill 列表单行）；可点击项的
    /// 回调只发导航 / 换弹窗请求，不在弹窗内消化。
    Pills(Vec<DetailPill>),
}

/// 可点值的动作：不发事件不落库，由装配方（页面模块）决定跳转语义。
pub type DetailLinkAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// 详情行里的单个 pill：可选「点击进入」回调（如挂接 Spec → Spec 摘要）。
#[derive(Clone)]
pub struct DetailPill {
    pub id: SharedString,
    pub variant: PillVariant,
    pub label: SharedString,
    #[expect(
        clippy::type_complexity,
        reason = "回调签名随 gpui 事件管线而定，包装类型反而加间接层"
    )]
    pub on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
}

impl std::fmt::Debug for DetailPill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DetailPill")
            .field("id", &self.id)
            .field("variant", &self.variant)
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for DetailValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => f.debug_tuple("Text").field(text).finish(),
            Self::Pill(variant, text) => f.debug_tuple("Pill").field(variant).field(text).finish(),
            Self::Link { text, .. } => f
                .debug_struct("Link")
                .field("text", text)
                .finish_non_exhaustive(),
            Self::LinkPill {
                id, variant, text, ..
            } => f
                .debug_struct("LinkPill")
                .field("id", id)
                .field("variant", variant)
                .field("text", text)
                .finish_non_exhaustive(),
            Self::Pills(pills) => f.debug_tuple("Pills").field(pills).finish(),
            Self::CommitPill {
                id,
                project_key,
                full_hash,
                ..
            } => f
                .debug_struct("CommitPill")
                .field("id", id)
                .field("project_key", project_key)
                .field("full_hash", full_hash)
                .finish_non_exhaustive(),
            Self::BranchPill(branch) => f.debug_tuple("BranchPill").field(branch).finish(),
        }
    }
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
        variant: PillVariant,
        text: impl Into<SharedString>,
    ) -> Self {
        Self {
            label: label.into(),
            value: DetailValue::Pill(variant, text.into()),
        }
    }
}

impl DetailValue {
    fn element(&self, ix: usize, cx: &App) -> AnyElement {
        let id = SharedString::from(format!("detail-link-{ix}"));
        match self {
            Self::Text(text) => div().child(text.clone()).into_any_element(),
            Self::Pill(variant, text) => h_flex()
                .items_center()
                .child(crate::common::widgets::pill(cx, *variant, text.clone()))
                .into_any_element(),
            Self::BranchPill(branch) => h_flex()
                .items_center()
                .child(crate::common::widgets::branch_pill(branch))
                .into_any_element(),
            Self::Pills(pills) => div()
                .flex()
                .items_center()
                .gap(px(6.))
                .children(
                    pills
                        .iter()
                        .map(|item| {
                            let pill_el = crate::common::widgets::chip(
                                SharedString::from(format!("{}-chip", item.id)),
                                crate::common::widgets::pill_preset(item.variant),
                                item.label.clone(),
                            );
                            match &item.on_click {
                                None => pill_el,
                                Some(on_click) => {
                                    let on_click = Rc::clone(on_click);
                                    div()
                                        .id(ElementId::Name(item.id.clone()))
                                        .test_support()
                                        .cursor_pointer()
                                        .child(pill_el)
                                        .on_click(move |event, window, cx| {
                                            on_click(event, window, cx);
                                        })
                                        .into_any_element()
                                }
                            }
                        })
                        .collect::<Vec<_>>(),
                )
                .into_any_element(),
            Self::Link { text, on_click } => link_value(id, None, &text.clone(), cx, on_click),
            Self::LinkPill {
                id,
                variant,
                text,
                on_click,
            } => h_flex()
                .items_center()
                .child(link_value(
                    id.clone()
                        .unwrap_or_else(|| SharedString::from(format!("detail-link-{ix}"))),
                    Some(*variant),
                    &text.clone(),
                    cx,
                    on_click,
                ))
                .into_any_element(),
            Self::CommitPill {
                id,
                project_key,
                full_hash,
                on_click,
            } => {
                let on_click = Rc::clone(on_click);
                let project_key = project_key.clone();
                h_flex()
                    .items_center()
                    .child(crate::common::widgets::commit_pill(
                        id.clone(),
                        cx,
                        move |_| project_key.clone(),
                        full_hash.clone(),
                        move |window, cx| on_click(window, cx),
                    ))
                    .into_any_element()
            }
        }
    }
}

fn link_value(
    id: SharedString,
    pill: Option<PillVariant>,
    text: &SharedString,
    cx: &App,
    on_click: &DetailLinkAction,
) -> AnyElement {
    let full_text = text.clone();
    let content = match pill {
        None => div()
            .min_w_0()
            .text_ellipsis()
            .whitespace_nowrap()
            .text_size(px(12.))
            .text_color(cx.theme().link)
            .child(text.clone())
            .into_any_element(),
        Some(variant) => crate::common::widgets::chip(
            SharedString::from(format!("{id}-chip")),
            crate::common::widgets::pill_preset(variant),
            text.clone(),
        ),
    };
    h_flex()
        .id(id)
        .test_support()
        .test_text(text.clone())
        .items_center()
        .max_w_full()
        .min_w_0()
        .cursor_pointer()
        .when(pill.is_none(), |row| {
            row.tooltip(move |window, cx| Tooltip::new(full_text.clone()).build(window, cx))
        })
        .child(content)
        .on_click({
            let on_click = Rc::clone(on_click);
            move |_, window, cx| on_click(window, cx)
        })
        .into_any_element()
}

/// 摘要/描述的加粗标题行。
fn bold_line(id: &'static str, text: SharedString, cx: &App) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .test_text(text.clone())
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().foreground)
        .child(text)
        .into_any_element()
}

/// 分段正区块（标题 + markdown），走查按 `detail-section-*` 锚定；
/// markdown 源文本经 `test_text` 注册为观察缝（渲染文本断言统一取材）。
fn parse_ac_section_rows(markdown: &str) -> Option<Vec<(String, String, bool)>> {
    let met_suffix = format!(" · {}", crate::common::labels::ac_status_label("met").label);
    let unmet_suffix = format!(
        " · {}",
        crate::common::labels::ac_status_label("unmet").label
    );
    let mut rows = Vec::new();
    for line in markdown.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (ordinal, rest) = line.split_once(". ")?;
        if ordinal.is_empty() || !ordinal.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let (text, met) = if let Some(body) = rest.strip_suffix(met_suffix.as_str()) {
            (body, true)
        } else {
            let body = rest.strip_suffix(unmet_suffix.as_str())?;
            (body, false)
        };
        rows.push((ordinal.to_owned(), text.to_owned(), met));
    }
    (!rows.is_empty()).then_some(rows)
}

fn ac_section_rows(ix: usize, rows: Vec<(String, String, bool)>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let fg = theme.foreground;
    v_flex()
        .w_full()
        .gap(px(8.))
        .children(
            rows.into_iter()
                .enumerate()
                .map(|(row_ix, (ord, text, met))| {
                    let status =
                        crate::common::labels::ac_status_label(if met { "met" } else { "unmet" });
                    h_flex()
                        .id(SharedString::from(format!(
                            "detail-section-{ix}-ac-{row_ix}"
                        )))
                        .test_support()
                        .w_full()
                        .items_start()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(mono.clone())
                                .text_size(px(12.))
                                .text_color(muted)
                                .child(format!("{ord}.")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.5))
                                .text_color(fg)
                                .child(text),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "detail-section-{ix}-ac-pill-{row_ix}"
                                )))
                                .test_support()
                                .test_text(status.label)
                                .flex_shrink_0()
                                .child(crate::common::widgets::chip(
                                    SharedString::from(format!(
                                        "detail-section-{ix}-ac-pill-{row_ix}-chip"
                                    )),
                                    crate::common::widgets::pill_preset(status.variant),
                                    status.label,
                                )),
                        )
                }),
        )
        .into_any_element()
}

fn section_block(ix: usize, title: &SharedString, markdown: &str, cx: &App) -> AnyElement {
    let content = match parse_ac_section_rows(markdown) {
        Some(rows) => ac_section_rows(ix, rows, cx),
        None => crate::common::widgets::markdown_block(cx, markdown),
    };
    v_flex()
        .id(SharedString::from(format!("detail-section-{ix}")))
        .test_support()
        .test_text(markdown.to_owned())
        .w_full()
        .gap(px(6.))
        .child(
            div()
                .id(SharedString::from(format!("detail-section-title-{ix}")))
                .test_support()
                .test_text(title.clone())
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.theme().secondary_foreground)
                .child(title.clone()),
        )
        .child(content)
        .into_any_element()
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
    /// 头部标题旁的状态 pill（如「宿主 · 类别」）。
    pub badge: Option<SharedString>,
    pub desc: Option<SharedString>,
    pub kind: DetailDialogKind,
    pub rows: Vec<DetailRow>,
    /// 正文 markdown（「说明」标签下的正文块；None 不渲染）。
    pub markdown: Option<Entity<TextViewState>>,
    pub action: Option<DetailAction>,
    /// 头部状态 pill（标题行右侧），只读弹窗展示当前态。
    pub status: Option<(PillVariant, SharedString)>,
    /// 标题旁的复制值（如 Bug id）：标题值本身可单独复制时给出。
    pub copy_value: Option<SharedString>,
    /// 标题行：元信息之上的摘要行。
    pub headline: Option<SharedString>,
    /// 分段正文（标题, markdown），有则按序显示在元信息之下。
    pub sections: Vec<(SharedString, SharedString)>,
}

pub type DetailStatusAction = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

fn detail_title_row(
    data: &DetailDialogData,
    status_action: Option<&DetailStatusAction>,
    cx: &App,
) -> AnyElement {
    let title = div()
        .id("detail-title")
        .test_support()
        .test_text(data.title.clone())
        .min_w_0()
        .text_ellipsis()
        .whitespace_nowrap()
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().foreground)
        .child(data.title.clone());
    h_flex()
        .w_full()
        .items_center()
        .gap(px(8.))
        .pr(px(HEAD_CLOSE_RESERVE))
        .children(crate::common::dialog_stack::back_button(cx))
        .child(title)
        .when(data.headline.is_none(), |row| {
            row.children(data.copy_value.clone().map(|text| {
                div().flex_shrink_0().child(copy_button_labeled(
                    "detail-copy",
                    text.to_string(),
                    copy_tooltip_for_detail(None),
                ))
            }))
        })
        .children(data.status.as_ref().map(|(variant, label)| {
            match status_action.cloned() {
                Some(on_click) => Button::new("detail-status-btn")
                    .xsmall()
                    .ghost()
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("detail-status")
                            .test_support()
                            .test_text(label.clone())
                            .child(crate::common::widgets::chip(
                                "detail-status-chip",
                                crate::common::widgets::pill_preset(*variant),
                                SharedString::from(format!("{label} ▾")),
                            )),
                    )
                    .on_click(move |_, window, cx| on_click(window, cx))
                    .into_any_element(),
                None => div()
                    .id("detail-status")
                    .test_support()
                    .test_text(label.clone())
                    .flex_shrink_0()
                    .child(crate::common::widgets::chip(
                        "detail-status-chip",
                        crate::common::widgets::pill_preset(*variant),
                        label.clone(),
                    ))
                    .into_any_element(),
            }
        }))
        .children(data.badge.clone().map(|badge| {
            div()
                .id("detail-badge")
                .test_support()
                .flex_shrink_0()
                .child(crate::common::widgets::chip(
                    "detail-badge-chip",
                    crate::common::widgets::pill_preset(PillVariant::Accent),
                    badge,
                ))
        }))
        .child(div().flex_1())
        .into_any_element()
}

fn adaptive_label_width(rows: &[DetailRow]) -> f32 {
    let max_width = rows
        .iter()
        .map(|row| {
            row.label.chars().fold(0.0_f32, |acc, ch| {
                acc + if ch.is_ascii() { 7.5 } else { 13.0 }
            })
        })
        .fold(0.0_f32, f32::max);
    (max_width + 24.0).clamp(68.0, 160.0)
}

fn detail_headline_row(
    headline: SharedString,
    copy_value: Option<&SharedString>,
    cx: &App,
) -> AnyElement {
    let copy_tooltip = copy_tooltip_for_detail(Some(&headline));
    h_flex()
        .items_center()
        .gap(px(6.))
        .child(bold_line("detail-headline", headline, cx))
        .children(copy_value.map(|text| {
            div().flex_shrink_0().child(copy_button_labeled(
                "detail-copy",
                text.to_string(),
                copy_tooltip,
            ))
        }))
        .into_any_element()
}

pub fn detail_dialog(data: &DetailDialogData, window: &mut Window, cx: &mut App) -> Dialog {
    detail_dialog_with_status_action(data, None, window, cx)
}

pub fn detail_dialog_with_status_action(
    data: &DetailDialogData,
    status_action: Option<&DetailStatusAction>,
    window: &mut Window,
    cx: &mut App,
) -> Dialog {
    let stacked = data.kind == DetailDialogKind::Stacked;
    let width = px(if stacked {
        crate::common::widgets::dialog::DIALOG_WIDTH_STACKED
    } else {
        crate::common::widgets::dialog::DIALOG_WIDTH_WIDE
    });
    let max_w = crate::common::widgets::dialog::dialog_max_width(window.viewport_size().width);
    let title_row = detail_title_row(data, status_action, cx);

    let rows = data
        .rows
        .iter()
        .enumerate()
        .map(|(ix, row)| {
            let label = div()
                .id(SharedString::from(format!("detail-key-{ix}")))
                .test_support()
                .whitespace_nowrap()
                .child(row.label.clone());
            let value = div()
                .id(SharedString::from(format!("detail-value-{ix}")))
                .test_support()
                .child(row.value.element(ix, cx));
            // 观察缝：Text 值与 pill 标签注册观察文本（Link 等回调值由元素 id 断言）。
            let value = value.test_text(match &row.value {
                DetailValue::Text(text) => text.to_string(),
                DetailValue::Pills(pills) => pills
                    .iter()
                    .map(|pill| pill.label.to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
                _ => String::new(),
            });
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
        .label_width(px(adaptive_label_width(&data.rows)))
        .children(rows);

    let mut body = v_flex()
        .id("detail-body")
        .test_support()
        .w_full()
        .px(px(24.))
        .py(px(16.))
        .gap(px(12.))
        .children(
            data.headline
                .clone()
                .map(|headline| detail_headline_row(headline, data.copy_value.as_ref(), cx)),
        )
        .child(div().w_full().child(list));
    if let Some(desc) = &data.desc {
        body = body.child(bold_line("detail-desc", desc.clone(), cx));
    }
    if let Some(markdown) = &data.markdown {
        body = body.child(
            div()
                .id("detail-md")
                .test_support()
                .w_full()
                .child(TextView::new(markdown).w_full()),
        );
    }
    body = body.children(
        data.sections
            .iter()
            .enumerate()
            .map(|(ix, (title, markdown))| section_block(ix, title, markdown, cx)),
    );
    let mut dialog = crate::common::widgets::dialog::shell_dialog(
        Dialog::new(cx)
            .w(width)
            .max_w(max_w)
            .title(title_row)
            .close_button(true)
            .overlay_closable(true)
            .child(body),
        cx,
    );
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

/// 状态流转弹窗（ui-usage §3.2，宽 460）：视图模型由页面模块从内核读面转换而来，
/// 本模块不接内核类型、不做边规则二次校验——提交回调直接落内核写径。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionEdgeVerdict {
    Switchable,
    NoteRequired,
    PreconditionsUnmet,
}

impl TransitionEdgeVerdict {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Switchable => "可切换",
            Self::NoteRequired => "须填说明",
            Self::PreconditionsUnmet => "不满足前置条件",
        }
    }

    #[must_use]
    pub const fn variant(self) -> PillVariant {
        match self {
            Self::Switchable => PillVariant::Green,
            Self::NoteRequired => PillVariant::Amber,
            Self::PreconditionsUnmet => PillVariant::Red,
        }
    }
}

/// 「审核证据核验」检查项：结果绿（通过）/ 琥珀（未过）。
#[derive(Debug)]
pub struct TransitionCheck {
    pub label: SharedString,
    pub passed: bool,
}

/// 一条可选目标状态边；`blocked_reason` 非空 = 禁用边（内联阻断原因）。
#[derive(Debug)]
pub struct TransitionEdge {
    pub id: SharedString,
    pub from_label: SharedString,
    pub from_variant: PillVariant,
    pub to_label: SharedString,
    pub to_variant: PillVariant,
    pub verdict: TransitionEdgeVerdict,
    pub description: SharedString,
    pub blocked_reason: Option<SharedString>,
}

impl TransitionEdge {
    #[must_use]
    pub fn is_blocked(&self) -> bool {
        self.blocked_reason.is_some()
    }
}

pub type TransitionConfirmAction = Rc<dyn Fn(&TransitionEdge, &str, &mut Window, &mut App)>;
pub type TransitionDocsAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// 状态流转弹窗数据（页面模块转换后的视图模型）。
pub struct TransitionDialogData {
    pub title: SharedString,
    pub status_variant: PillVariant,
    pub status_label: SharedString,
    pub checks: Vec<TransitionCheck>,
    pub docs: Vec<SharedString>,
    pub edges: Vec<TransitionEdge>,
    pub on_confirm: Option<TransitionConfirmAction>,
    pub on_docs: Option<TransitionDocsAction>,
}

impl std::fmt::Debug for TransitionDialogData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TransitionDialogData")
            .field("title", &self.title)
            .field("status_variant", &self.status_variant)
            .field("status_label", &self.status_label)
            .field("checks", &self.checks)
            .field("docs", &self.docs)
            .field("edges", &self.edges)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for TransitionDialogState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TransitionDialogState")
            .field("data", &self.data)
            .field("selected", &self.selected)
            .field("note", &self.note)
            .field("docs_requested", &self.docs_requested)
            .field("confirmed", &self.confirmed)
            .finish_non_exhaustive()
    }
}

pub struct TransitionDialogState {
    data: TransitionDialogData,
    selected: Option<usize>,
    note: Entity<TextareaState>,
    docs_requested: bool,
    confirmed: Option<(SharedString, String)>,
    on_confirm: Option<TransitionConfirmAction>,
    on_docs: Option<TransitionDocsAction>,
}

impl TransitionDialogState {
    #[must_use]
    pub fn new(mut data: TransitionDialogData, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let on_confirm = data.on_confirm.take();
        let on_docs = data.on_docs.take();
        cx.new(|cx| Self {
            data,
            selected: None,
            note: cx
                .new(|cx| TextareaState::new(window, cx).placeholder("流转说明（记入审计台账）")),
            docs_requested: false,
            confirmed: None,
            on_confirm,
            on_docs,
        })
    }

    #[must_use]
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    #[must_use]
    pub fn selected_edge(&self) -> Option<&TransitionEdge> {
        self.selected.and_then(|ix| self.data.edges.get(ix))
    }

    #[must_use]
    pub fn selected_note_required(&self) -> bool {
        self.selected_edge()
            .is_some_and(|edge| edge.verdict == TransitionEdgeVerdict::NoteRequired)
    }

    #[must_use]
    pub fn docs_requested(&self) -> bool {
        self.docs_requested
    }

    #[must_use]
    pub fn confirmed(&self) -> Option<(&str, &str)> {
        self.confirmed
            .as_ref()
            .map(|(id, note)| (id.as_ref(), note.as_str()))
    }

    #[must_use]
    pub fn note_value(&self, cx: &App) -> String {
        self.note.read(cx).value().to_string()
    }

    /// 直接写入理由（走查与页面装配用的状态注入入口，非用户输入旁路）。
    pub fn set_note_value(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let note = self.note.clone();
        note.update(cx, |note, cx| {
            note.set_value(text, window, cx);
        });
        cx.notify();
    }

    /// 选中/换选目标边；越界与禁用边为空转（禁用边由内联阻断原因呈现，不可选）。
    pub fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self
            .data
            .edges
            .get(ix)
            .is_none_or(TransitionEdge::is_blocked)
        {
            return;
        }
        if self.selected == Some(ix) {
            return;
        }
        self.selected = Some(ix);
        cx.notify();
    }

    #[must_use]
    pub fn can_confirm(&self, cx: &App) -> bool {
        let Some(edge) = self.selected_edge() else {
            return false;
        };
        if edge.is_blocked() {
            return false;
        }
        if self.selected_note_required() {
            return !self.note_value(cx).trim().is_empty();
        }
        true
    }

    /// 确认切换：记录（边 id + 理由）并直发确认回调；回调内落内核写径，成功后由页面关弹窗。
    pub fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.selected else {
            return;
        };
        let note = self.note_value(cx);
        if self.data.edges[ix].is_blocked()
            || (self.selected_note_required() && note.trim().is_empty())
        {
            return;
        }
        let edge = &self.data.edges[ix];
        self.confirmed = Some((edge.id.clone(), note.clone()));
        if let Some(on_confirm) = self.on_confirm.clone() {
            on_confirm(edge, note.as_str(), window, cx);
        }
        cx.notify();
    }

    /// 参考文档 chip 点击：交给文档序列弹窗（回调由页面装配）。
    pub fn open_docs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.docs_requested = true;
        if let Some(on_docs) = self.on_docs.as_ref() {
            on_docs(window, cx);
        }
        cx.notify();
    }
}

fn transition_pill(variant: PillVariant, text: SharedString) -> AnyElement {
    crate::common::widgets::chip(
        SharedString::from(format!("tr-pill-{text}")),
        crate::common::widgets::pill_preset(variant),
        text,
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "弹窗装配：核验/边卡/理由/footer 各段共用同一组主题常量，单函数保持上下文连贯"
)]
pub fn transition_dialog(
    state: &Entity<TransitionDialogState>,
    window: &mut Window,
    cx: &mut App,
) -> Dialog {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let tx2 = theme.secondary_foreground;
    let border = theme.border;
    let ink = theme.primary;
    let danger = theme.danger_foreground;
    let selected = state.read(cx).selected;
    let note_required = state.read(cx).selected_note_required();
    let note_entity = state.read(cx).note.clone();
    let weak = state.downgrade();

    let checks =
        v_flex()
            .w_full()
            .gap(px(6.))
            .children(
                state
                    .read(cx)
                    .data
                    .checks
                    .iter()
                    .enumerate()
                    .map(|(ix, check)| {
                        let (word, color) = if check.passed {
                            ("通过", theme.success_foreground)
                        } else {
                            ("未过", theme.warning_foreground)
                        };
                        h_flex()
                            .id(SharedString::from(format!("tr-check-{ix}")))
                            .test_support()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(tx2)
                                    .child(check.label.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color)
                                    .child(word),
                            )
                    }),
            );

    let doc_chips = h_flex()
        .id("tr-doc-chips")
        .test_support()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .children(
            state
                .read(cx)
                .data
                .docs
                .iter()
                .take(4)
                .enumerate()
                .map(|(ix, doc)| {
                    Button::new(SharedString::from(format!("tr-doc-chip-{ix}")))
                        .xsmall()
                        .ghost()
                        .child(
                            Tag::secondary()
                                .outline()
                                .rounded(px(5.))
                                .child(SharedString::from(format!("⌁ {doc}"))),
                        )
                        .on_click({
                            let weak = weak.clone();
                            move |_, window, cx| {
                                let _ = weak.update(cx, |dialog, cx| dialog.open_docs(window, cx));
                            }
                        })
                }),
        );

    let edge_cards = v_flex()
        .id("tr-edges")
        .test_support()
        .w_full()
        .gap(px(8.))
        .children(
            state
                .read(cx)
                .data
                .edges
                .iter()
                .enumerate()
                .map(|(ix, edge)| {
                    let blocked = edge.is_blocked();
                    let is_selected = selected == Some(ix);
                    let weak = weak.clone();
                    v_flex()
                        .id(SharedString::from(format!("tr-edge-{ix}")))
                        .test_support()
                        .w_full()
                        .gap(px(4.))
                        .px(px(11.))
                        .py(px(9.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(if is_selected { ink } else { border })
                        .when(is_selected, gpui_kit::Styled::border_2)
                        .when(blocked, |card| card.opacity(0.55))
                        .when(!blocked, |card| {
                            card.on_click({
                                let weak = weak.clone();
                                move |_, _, cx| {
                                    let _ = weak.update(cx, |dialog, cx| dialog.select(ix, cx));
                                }
                            })
                        })
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    Radio::new(SharedString::from(format!("tr-radio-{ix}")))
                                        .checked(is_selected)
                                        .disabled(blocked)
                                        .on_click({
                                            let weak = weak.clone();
                                            move |_, _, cx| {
                                                let _ = weak
                                                    .update(cx, |dialog, cx| dialog.select(ix, cx));
                                            }
                                        }),
                                )
                                .child(transition_pill(edge.from_variant, edge.from_label.clone()))
                                .child(div().text_size(px(12.)).text_color(muted).child("→"))
                                .child(transition_pill(edge.to_variant, edge.to_label.clone()))
                                .child(div().flex_1())
                                .child(transition_pill(
                                    edge.verdict.variant(),
                                    SharedString::from(edge.verdict.label()),
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(muted)
                                .child(edge.description.clone()),
                        )
                        .children(edge.blocked_reason.clone().map(|reason| {
                            div()
                                .id(SharedString::from(format!("tr-block-{ix}")))
                                .test_support()
                                .text_size(px(12.))
                                .text_color(danger)
                                .child(SharedString::from(format!("阻断原因：{reason}")))
                        }))
                }),
        );

    let note_block = v_flex()
        .id("tr-note-block")
        .test_support()
        .w_full()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tx2)
                .child(if note_required {
                    "流转说明（必填，记入审计台账）"
                } else {
                    "流转说明（记入审计台账）"
                }),
        )
        .child(Textarea::new(&note_entity).h(px(64.)));

    let has_checks = !state.read(cx).data.checks.is_empty();
    let has_docs = !state.read(cx).data.docs.is_empty();
    let empty_edges = state.read(cx).data.edges.is_empty();
    let body = v_flex()
        .id("tr-body")
        .test_support()
        .w_full()
        .px(px(24.))
        .py(px(16.))
        .gap(px(12.))
        .when(has_checks || has_docs, |body| {
            body.child(
                v_flex()
                    .id("tr-checks-box")
                    .test_support()
                    .w_full()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(border)
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tx2)
                            .child("审核证据核验"),
                    )
                    .when(has_checks, |box_| box_.child(checks))
                    .when(has_docs, |box_| box_.child(doc_chips)),
            )
        })
        .child(
            v_flex()
                .w_full()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tx2)
                        .child("可选目标状态"),
                )
                .when(empty_edges, |section| {
                    section.child(
                        div()
                            .text_size(px(12.5))
                            .text_color(muted)
                            .child("当前处于终态，无可用合法状态迁移。"),
                    )
                })
                .when(!empty_edges, |section| section.child(edge_cards)),
        )
        .when(note_required, |body| body.child(note_block));

    let header = dialog_header_row()
        .gap(px(10.))
        .children(crate::common::dialog_stack::back_button(cx))
        .child(
            div()
                .id("tr-title")
                .test_support()
                .min_w_0()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(state.read(cx).data.title.clone()),
        )
        .child(
            div()
                .id("tr-status")
                .test_support()
                .flex_shrink_0()
                .child(transition_pill(
                    state.read(cx).data.status_variant,
                    state.read(cx).data.status_label.clone(),
                )),
        )
        .child(div().flex_1());

    let weak_confirm = weak.clone();
    let confirm_disabled = !state.read(cx).can_confirm(cx);
    crate::common::widgets::dialog::shell_dialog(
        Dialog::new(cx)
            .w(px(crate::common::widgets::dialog::DIALOG_DEFAULT_WIDTH))
            .max_w(crate::common::widgets::dialog::dialog_max_width(
                window.viewport_size().width,
            ))
            .title(header)
            .close_button(true)
            .overlay_closable(true)
            .footer(
                DialogFooter::new()
                    .gap_2()
                    .child(Button::new("tr-cancel").small().label("取消").on_click(
                        |_, window, cx| {
                            if !crate::common::dialog_stack::try_pop(window, cx) {
                                window.close_dialog(cx);
                            }
                        },
                    ))
                    .child(
                        Button::new("tr-confirm")
                            .small()
                            .primary()
                            .label("确认切换")
                            .disabled(confirm_disabled)
                            .on_click(move |_, window, cx| {
                                let _ = weak_confirm
                                    .update(cx, |dialog, cx| dialog.confirm(window, cx));
                            }),
                    ),
            )
            .child(body),
        cx,
    )
}

/// 状态 pill 语义自持：待修复红 / 已修复绿 / 无法复现琥珀 / 已关闭灰（§1.2）。
#[must_use]
pub(crate) fn status_pill(status: BugStatus) -> (&'static str, PillVariant) {
    let displayed = crate::common::labels::bug_status_pill(status.as_str());
    (displayed.label, displayed.variant)
}

fn bug_meta_text(value: Option<&str>) -> DetailValue {
    DetailValue::Text(
        value
            .filter(|text| !text.is_empty())
            .map_or_else(|| SharedString::from("—"), SharedString::from),
    )
}

/// Bug 详情弹窗视图模型装配（跨入口唯一实现）：跳缝动作由入口注入——台账页经
/// `ledger_dialog_links`，概览页注入同弹窗换 target 的自有页缝。
fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(ix, byte)| match ix {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

pub(crate) fn bug_dialog_data(
    row: &BugRow,
    project_key: &str,
    task_label: Option<String>,
    task_link: Option<DetailLinkAction>,
    predecessor_link: Option<DetailLinkAction>,
    commit_link: Option<DetailLinkAction>,
) -> DetailDialogData {
    let (status_label, status_variant) = status_pill(row.bug_status);
    let task_text = task_label.filter(|label| !label.is_empty()).or_else(|| {
        row.source_task_id
            .as_deref()
            .filter(|task| !task.is_empty())
            .map(|task| {
                if is_uuid(task) {
                    crate::common::labels::short_id(task).to_owned()
                } else {
                    task.to_owned()
                }
            })
    });
    let task = task_text.map(|text| match task_link {
        Some(on_click) => DetailValue::Link {
            text: SharedString::from(text),
            on_click,
        },
        None => DetailValue::Text(SharedString::from(text)),
    });
    let predecessor = row
        .recurrence_of
        .clone()
        .filter(|pred| !pred.is_empty())
        .zip(predecessor_link)
        .map(|(pred, on_click)| DetailValue::LinkPill {
            id: None,
            variant: PillVariant::Amber,
            text: SharedString::from(format!("↩ {}", crate::common::labels::short_id(&pred))),
            on_click,
        });
    // 提交哈希：同一 commit_pill 语义（Gray 短哈希，点击上抛打开提交详情请求）；
    // 无 commit_hash 的结算保留纯文本不渲染 pill。
    let commit = row
        .commit_hash
        .clone()
        .filter(|hash| !hash.is_empty())
        .zip(commit_link)
        .map(|(hash, on_click)| DetailValue::CommitPill {
            id: SharedString::from("bug-commit-pill"),
            project_key: SharedString::from(project_key.to_owned()),
            full_hash: SharedString::from(hash),
            on_click,
        });
    let rows = bug_meta_rows(
        row,
        task.unwrap_or_else(|| bug_meta_text(None)),
        predecessor.unwrap_or_else(|| DetailValue::Text("无 · 链根".into())),
        commit,
    );
    let sections = bug_sections(row);
    DetailDialogData {
        badge: None,
        markdown: None,
        // 标题领头（uuid 降为次行次要信息，id 经复制按钮可取全文）。
        title: SharedString::from(row.summary.clone()),
        copy_value: Some(SharedString::from(row.id.clone())),
        desc: None,
        kind: DetailDialogKind::Wide,
        rows,
        action: None,
        status: Some((status_variant, SharedString::from(status_label))),
        headline: Some(SharedString::from(format!(
            "Bug {}",
            crate::common::labels::short_id(&row.id)
        ))),
        sections,
    }
}

fn bug_meta_rows(
    row: &BugRow,
    task: DetailValue,
    predecessor: DetailValue,
    commit: Option<DetailValue>,
) -> Vec<DetailRow> {
    vec![
        DetailRow {
            label: "错误类型".into(),
            value: bug_meta_text(row.error_type.as_deref()),
        },
        DetailRow {
            label: "首发任务".into(),
            value: task,
        },
        DetailRow {
            label: "前序 Bug".into(),
            value: predecessor,
        },
        DetailRow {
            label: "报告人".into(),
            value: DetailValue::Text(
                crate::common::labels::actor_label(Some(&row.reporter)).into(),
            ),
        },
        DetailRow {
            label: "修复人".into(),
            value: bug_meta_text(row.fixer.as_deref()),
        },
        DetailRow {
            label: "提交哈希".into(),
            value: commit.unwrap_or_else(|| bug_meta_text(row.commit_hash.as_deref())),
        },
        DetailRow {
            label: "分支".into(),
            value: row.branch.clone().map_or_else(
                || bug_meta_text(None),
                |branch| DetailValue::BranchPill(SharedString::from(branch)),
            ),
        },
        DetailRow {
            label: "登记时间".into(),
            value: DetailValue::Text(crate::common::labels::time_label(&row.created_at).into()),
        },
        DetailRow {
            label: "更新时间".into(),
            value: DetailValue::Text(crate::common::labels::time_label(&row.updated_at).into()),
        },
    ]
}

fn bug_sections(row: &BugRow) -> Vec<(SharedString, SharedString)> {
    let present = [
        ("Bug 描述", row.bug_desc.as_str()),
        ("复现步骤", row.trigger_desc.as_str()),
        ("预期行为", row.expected.as_str()),
        ("实际行为", row.actual.as_str()),
    ]
    .into_iter()
    .filter(|(_, source)| !source.is_empty())
    .map(|(title, source)| (title, Some(source)));
    // 疑似位置属正文段（ui-usage §5.2 段序：描述/触发/期望/实际之后），非元信息表。
    let suspected = [("疑似位置", row.suspected.as_deref())]
        .into_iter()
        .map(|(title, source)| (title, source.filter(|text| !text.is_empty())));
    let optional = [
        ("修复方案", row.fix_approach.as_deref()),
        ("未解决原因", row.unresolved_reason.as_deref()),
    ]
    .into_iter()
    .map(|(title, source)| (title, source.filter(|text| !text.is_empty())));
    present
        .chain(suspected)
        .chain(optional)
        .filter_map(|(title, source)| {
            source.map(|source| (SharedString::from(title), SharedString::from(source)))
        })
        .collect()
}

/// 提交详情读取装配缝：git 子进程经注入的 `CommandRunner` 在后台执行
/// （UI 线程不起 git 子进程），工作区根与台账 worktree 列由装配层解析注入。
#[derive(Clone)]
pub struct CommitReadDeps {
    pub runner: Arc<dyn CommandRunner>,
    pub project_root: PathBuf,
    pub ledger_worktree: Option<String>,
}

impl std::fmt::Debug for CommitReadDeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CommitReadDeps")
            .field("project_root", &self.project_root)
            .field("ledger_worktree", &self.ledger_worktree)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub enum CommitPhase {
    Loading,
    Loaded(Box<CommitDetail>),
    Empty,
    NotFound,
    ReadFailed,
}

impl CommitPhase {
    #[must_use]
    pub const fn tag(&self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::Loaded(_) => "loaded",
            Self::Empty => "empty",
            Self::NotFound => "not-found",
            Self::ReadFailed => "read-failed",
        }
    }
}

/// 弹窗宿主实体状态机（ui-usage §8）：持 current_hash 与 request_generation，
/// 同哈希且 Loading 中忽略（在途复用），异哈希 generation+1，回流结果
/// generation 不等即丢弃不回填。
pub struct CommitDetailDialogState {
    current_hash: String,
    generation: u64,
    phase: CommitPhase,
    deps: Option<CommitReadDeps>,
    read_requests: usize,
    diff: Option<Entity<DiffState>>,
}

impl std::fmt::Debug for CommitDetailDialogState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CommitDetailDialogState")
            .field("current_hash", &self.current_hash)
            .field("generation", &self.generation)
            .field("phase", &self.phase.tag())
            .field("read_requests", &self.read_requests)
            .finish_non_exhaustive()
    }
}

impl CommitDetailDialogState {
    pub fn open(hash: &str, deps: CommitReadDeps, cx: &mut App) -> Entity<Self> {
        let normalized = hash.trim().to_ascii_lowercase();
        cx.new(|cx| {
            let mut state = Self {
                current_hash: normalized,
                generation: 0,
                phase: CommitPhase::Loading,
                deps: Some(CommitReadDeps {
                    runner: deps.runner,
                    project_root: deps.project_root,
                    ledger_worktree: deps.ledger_worktree,
                }),
                read_requests: 0,
                diff: None,
            };
            state.spawn_read(cx);
            state
        })
    }

    pub fn open_deferred(
        hash: &str,
        deps_loader: impl FnOnce() -> CommitReadDeps + Send + 'static,
        cx: &mut App,
    ) -> Entity<Self> {
        let normalized = hash.trim().to_ascii_lowercase();
        cx.new(|cx| {
            let state = Self {
                current_hash: normalized.clone(),
                generation: 0,
                phase: CommitPhase::Loading,
                deps: None,
                read_requests: 1,
                diff: None,
            };
            let entity = cx.entity().downgrade();
            cx.spawn(async move |_, cx| {
                let (deps, outcome, parsed_files) = cx
                    .background_spawn(async move {
                        let deps = deps_loader();
                        let outcome = read_commit(
                            deps.runner.as_ref(),
                            &deps.project_root,
                            deps.ledger_worktree.as_deref(),
                            &normalized,
                        );
                        let parsed = parse_diff_files_from_outcome(&outcome);
                        (deps, outcome, parsed)
                    })
                    .await;
                let _ = entity.update(cx, |state: &mut Self, cx| {
                    state.finish_deferred(deps, outcome, parsed_files, cx);
                });
            })
            .detach();
            state
        })
    }

    fn finish_deferred(
        &mut self,
        deps: CommitReadDeps,
        outcome: Result<CommitDetail, CommitReadError>,
        parsed_files: Option<Vec<DiffFile>>,
        cx: &mut Context<Self>,
    ) {
        self.deps = Some(deps);
        if self.generation == 0 {
            self.apply_read(0, outcome, parsed_files, cx);
        } else {
            self.spawn_read(cx);
        }
    }

    #[must_use]
    pub fn current_hash(&self) -> &str {
        &self.current_hash
    }

    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    #[must_use]
    pub const fn read_requests(&self) -> usize {
        self.read_requests
    }

    /// Loaded 态装配的 gpui-kit Diff 宿主（Split 模式，默认全收起）。
    #[must_use]
    pub fn diff(&self) -> Option<&Entity<DiffState>> {
        self.diff.as_ref()
    }

    #[must_use]
    pub const fn phase(&self) -> &CommitPhase {
        &self.phase
    }

    /// 请求（pill 重开 / 重试 / 弹窗内切哈希共用入口）：同哈希且 Loading 中
    /// 忽略（在途复用）；其余 generation+1 重读。
    pub fn request(&mut self, hash: &str, cx: &mut Context<Self>) {
        let hash = hash.trim().to_ascii_lowercase();
        if hash == self.current_hash && matches!(self.phase, CommitPhase::Loading) {
            return;
        }
        self.generation += 1;
        self.current_hash = hash;
        self.phase = CommitPhase::Loading;
        self.diff = None;
        cx.notify();
        self.spawn_read(cx);
    }

    fn spawn_read(&mut self, cx: &mut Context<Self>) {
        let Some(deps) = self.deps.as_ref() else {
            return;
        };
        self.read_requests += 1;
        let generation = self.generation;
        let runner = Arc::clone(&deps.runner);
        let root = deps.project_root.clone();
        let worktree = deps.ledger_worktree.clone();
        let hash = self.current_hash.clone();
        let state = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let (outcome, parsed_files) = cx
                .background_spawn(async move {
                    let outcome = read_commit(runner.as_ref(), &root, worktree.as_deref(), &hash);
                    let parsed = parse_diff_files_from_outcome(&outcome);
                    (outcome, parsed)
                })
                .await;
            let _ = state.update(cx, |state, cx| {
                state.apply_read(generation, outcome, parsed_files, cx);
            });
        })
        .detach();
    }

    fn apply_read(
        &mut self,
        generation: u64,
        outcome: Result<CommitDetail, CommitReadError>,
        parsed_files: Option<Vec<DiffFile>>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation {
            return; // 旧结果不回填、不置终态
        }
        self.phase = match outcome {
            Ok(detail) if detail.files.is_empty() => CommitPhase::Empty,
            Ok(detail) => CommitPhase::Loaded(Box::new(detail)),
            Err(CommitReadError::HashNotFound { .. }) => CommitPhase::NotFound,
            Err(_) => CommitPhase::ReadFailed,
        };
        self.diff = match (&self.phase, parsed_files) {
            (CommitPhase::Loaded(_), Some(files)) => Some(Self::build_diff_from_files(files, cx)),
            _ => None,
        };
        cx.notify();
    }

    fn build_diff_from_files(files: Vec<DiffFile>, cx: &mut Context<Self>) -> Entity<DiffState> {
        let diff = cx.new(|cx| DiffState::new(files, cx).with_mode(DiffMode::Split));
        diff.update(cx, |diff, cx| diff.set_all_files_collapsed(true, cx));
        diff
    }
}

fn parse_diff_files_from_outcome(
    outcome: &Result<CommitDetail, CommitReadError>,
) -> Option<Vec<DiffFile>> {
    let detail = outcome.as_ref().ok()?;
    if detail.files.is_empty() {
        return None;
    }
    DiffFile::parse_with(
        detail.patch.as_str(),
        DiffParseOptions::new().truncated_hunks(true),
    )
    .ok()
}

/// 页面宿主的弹窗装配缓存：consume 消费「打开提交详情」请求（显示 = 实际开窗）。
#[derive(Debug, Default)]
pub struct CommitDialogHost {
    state: Option<Entity<CommitDetailDialogState>>,
    dialog_open: Rc<std::cell::Cell<bool>>,
}

impl CommitDialogHost {
    #[must_use]
    pub fn state(&self) -> Option<Entity<CommitDetailDialogState>> {
        self.state.clone()
    }

    pub fn open_with_loader(
        &mut self,
        hash: &str,
        deps_loader: impl FnOnce() -> CommitReadDeps + Send + 'static,
        window: &mut Window,
        cx: &mut App,
    ) {
        let normalized = hash.trim().to_ascii_lowercase();
        match self.state.clone() {
            Some(state) if state.read(cx).current_hash() == normalized => {}
            Some(state) => state.update(cx, |state, cx| state.request(&normalized, cx)),
            None => {
                let opened = CommitDetailDialogState::open_deferred(&normalized, deps_loader, cx);
                open_commit_dialog(&opened, &self.dialog_open, window, cx);
                self.state = Some(opened);
                return;
            }
        }
        if let Some(state) = self.state.as_ref()
            && (!self.dialog_open.get() || !window.has_active_dialog(cx))
        {
            if window.has_active_dialog(cx) {
                window.close_dialog(cx);
            }
            open_commit_dialog(state, &self.dialog_open, window, cx);
        }
    }

    /// 消费请求：同哈希已装载且提交弹窗仍在开 → 忽略；异哈希 → 同实体换请求
    /// （generation+1，闭包随实体状态重读）；无实体 / 提交弹窗已关 → 开窗。
    pub fn consume(&mut self, hash: &str, deps: CommitReadDeps, window: &mut Window, cx: &mut App) {
        let normalized = hash.trim().to_ascii_lowercase();
        match self.state.clone() {
            Some(state) if state.read(cx).current_hash() == normalized => {}
            Some(state) => state.update(cx, |state, cx| state.request(&normalized, cx)),
            None => {
                let opened = CommitDetailDialogState::open(&normalized, deps, cx);
                open_commit_dialog(&opened, &self.dialog_open, window, cx);
                self.state = Some(opened);
                return;
            }
        }
        if let Some(state) = self.state.as_ref()
            && (!self.dialog_open.get() || !window.has_active_dialog(cx))
        {
            if window.has_active_dialog(cx) {
                window.close_dialog(cx);
            }
            open_commit_dialog(state, &self.dialog_open, window, cx);
        }
    }
}

fn open_commit_dialog(
    state: &Entity<CommitDetailDialogState>,
    dialog_open: &Rc<std::cell::Cell<bool>>,
    window: &mut Window,
    cx: &mut App,
) {
    dialog_open.set(true);
    let state = state.clone();
    let flag = Rc::clone(dialog_open);
    window.open_dialog(cx, move |_, window, cx| {
        let flag = Rc::clone(&flag);
        commit_detail_dialog(&state, window, cx).on_close(move |_, _, cx| {
            flag.set(false);
            crate::common::dialog_stack::clear_if_not_popping(cx);
        })
    });
}

/// 弹窗高度上限（与 doc_sequence_dialog 同口径）：min(640, 80vh−190).max(120)。
fn commit_body_cap(window: &Window) -> Pixels {
    let viewport = window.viewport_size();
    px((viewport.height.as_f32() * 0.8 - 190.).clamp(120., 640.))
}

#[expect(
    clippy::too_many_lines,
    reason = "各态分支与标题区/元信息行共用同一组主题常量，单函数保持装配连贯"
)]
pub fn commit_detail_dialog(
    state: &Entity<CommitDetailDialogState>,
    window: &mut Window,
    cx: &mut App,
) -> Dialog {
    let (phase, hash, title, message, author_time, diff) = {
        let snapshot = state.read(cx);
        let (title, message, author_time) = match &snapshot.phase {
            CommitPhase::Loaded(detail) => (
                detail.title.clone(),
                Some(detail.message.clone()),
                Some((detail.author.clone(), detail.time.clone())),
            ),
            _ => (short_hash(&snapshot.current_hash), None, None),
        };
        (
            snapshot.phase.tag(),
            snapshot.current_hash.clone(),
            title,
            message,
            author_time,
            snapshot.diff().cloned(),
        )
    };
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let tx2 = theme.secondary_foreground;
    let viewport = window.viewport_size();

    let title_text = SharedString::from(title.clone());
    let header = dialog_header_row()
        .gap(px(8.))
        .children(crate::common::dialog_stack::back_button(cx))
        .child(
            div()
                .id("cd-title")
                .test_support()
                .min_w_0()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .aria_label(title_text.clone())
                .tooltip(move |window, cx| Tooltip::new(title_text.clone()).build(window, cx))
                .child(title.clone()),
        );

    let meta_block = h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap_x(px(16.))
        .gap_y(px(6.))
        .pb(px(10.))
        .border_b_1()
        .border_color(theme.border)
        .when_some(author_time, |row, (author, time)| {
            let local_time = crate::common::labels::time_label(&time);
            row.child(meta_kv("cd-author", "作者", author, muted, tx2))
                .child(meta_kv("cd-time", "时间", local_time, muted, tx2))
        })
        .child(
            h_flex()
                .items_center()
                .gap(px(8.))
                .child(div().text_size(px(12.)).text_color(muted).child("提交"))
                .child(
                    div()
                        .id("cd-hash")
                        .test_support()
                        .text_size(px(12.))
                        .font_family(mono.clone())
                        .text_color(tx2)
                        .aria_label(hash.clone())
                        .child(hash.clone()),
                )
                .child(copy_button_labeled(
                    "cd-hash-copy",
                    hash.clone(),
                    "复制完整提交哈希",
                )),
        );

    let message_block = message
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| {
            let text_shared = SharedString::from(text.to_owned());
            v_flex()
                .id("cd-message")
                .test_support()
                .test_text(text_shared.clone())
                .w_full()
                .rounded(px(6.))
                .bg(theme.muted.opacity(0.35))
                .border_1()
                .border_color(theme.border)
                .px(px(12.))
                .py(px(8.))
                .child(
                    div()
                        .w_full()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(tx2)
                        .child(text_shared),
                )
        });

    let cap = commit_body_cap(window);
    let body = match phase {
        "empty" => v_flex()
            .id("cd-empty-body")
            .test_support()
            .w_full()
            .items_center()
            .justify_center()
            .h(cap)
            .child(
                div()
                    .id("cd-empty")
                    .test_support()
                    .text_size(px(12.))
                    .text_color(muted)
                    .aria_label("该提交没有变更文件")
                    .child("该提交没有变更文件"),
            ),
        "loaded" => match diff {
            Some(diff) => v_flex().id("cd-diff").test_support().w_full().h(cap).child(
                Diff::new(&diff)
                    .hunk_separator(DiffHunkSeparator::LineInfo)
                    .h_full()
                    .w_full(),
            ),
            None => v_flex()
                .id("cd-diff-failed")
                .test_support()
                .w_full()
                .items_center()
                .justify_center()
                .h(cap)
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child("Diff 解析失败"),
                ),
        },
        _ => v_flex()
            .id("cd-state-body")
            .test_support()
            .w_full()
            .items_center()
            .justify_center()
            .h(cap)
            .when(phase == "loading", |block| {
                block.child(
                    v_flex()
                        .id("cd-skeleton")
                        .test_support()
                        .w_full()
                        .gap(px(8.))
                        .children(
                            (0..5).map(|_| Skeleton::new().w_full().h(px(20.)).rounded(px(5.))),
                        ),
                )
            })
            .when(phase == "not-found", |block| {
                let copy =
                    SharedString::from(format!("当前工作区找不到该提交 {}", short_hash(&hash)));
                block.child(
                    div()
                        .id("cd-not-found")
                        .test_support()
                        .text_size(px(12.))
                        .text_color(muted)
                        .aria_label(copy.clone())
                        .child(copy),
                )
            })
            .when(phase == "read-failed", |block| {
                block.child(
                    h_flex()
                        .id("cd-retry")
                        .test_support()
                        .items_center()
                        .gap(px(8.))
                        .aria_label("读取失败，请重试")
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(muted)
                                .child("读取失败，请重试"),
                        )
                        .child(
                            Button::new("cd-retry-btn")
                                .xsmall()
                                .ghost()
                                .label("请重试")
                                .on_click({
                                    let state = state.clone();
                                    move |_, _, cx| {
                                        let hash = state.read(cx).current_hash().to_owned();
                                        state.update(cx, |state, cx| state.request(&hash, cx));
                                    }
                                }),
                        ),
                )
            }),
    };

    crate::common::widgets::dialog::shell_dialog(
        Dialog::new(cx)
            .w(px(crate::common::widgets::dialog::DIALOG_MAX_WIDTH))
            .max_w(crate::common::widgets::dialog::dialog_max_width(
                viewport.width,
            ))
            .title(header)
            .close_button(true)
            .overlay_closable(true)
            .child(
                v_flex()
                    .id("cd-dialog")
                    .test_support()
                    .w_full()
                    .px(px(24.))
                    .py(px(16.))
                    .gap(px(12.))
                    .child(meta_block)
                    .children(message_block)
                    .child(body),
            ),
        cx,
    )
}

fn meta_kv(id: &'static str, label: &'static str, value: String, muted: Hsla, tx2: Hsla) -> Div {
    let value_text = SharedString::from(value.clone());
    h_flex()
        .items_center()
        .gap(px(8.))
        .child(div().text_size(px(12.)).text_color(muted).child(label))
        .child(
            div()
                .id(id)
                .test_support()
                .text_size(px(12.))
                .text_color(tx2)
                .aria_label(value_text)
                .child(SharedString::from(value)),
        )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BugTransitionChoice {
    Fixed {
        commit_hash: String,
        fix_approach: String,
    },
    Unresolved {
        reason: String,
    },
    Closed {
        kind: CloseKind,
        reason: String,
        duplicate_of: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BugOutcomeTab {
    Fixed,
    Unresolved,
    Closed,
}

impl BugOutcomeTab {
    const ALL: [Self; 3] = [Self::Fixed, Self::Unresolved, Self::Closed];

    const fn id(self) -> &'static str {
        match self {
            Self::Fixed => "bug-tr-opt-fixed",
            Self::Unresolved => "bug-tr-opt-unresolved",
            Self::Closed => "bug-tr-opt-closed",
        }
    }

    const fn status_key(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Unresolved => "unresolved",
            Self::Closed => "closed",
        }
    }

    fn label(self) -> &'static str {
        crate::common::labels::bug_status_pill(self.status_key()).label
    }

    fn variant(self) -> PillVariant {
        crate::common::labels::bug_status_pill(self.status_key()).variant
    }
}

pub struct BugTransitionDialogData {
    pub summary: SharedString,
    pub current_status: BugStatus,
    #[expect(
        clippy::type_complexity,
        reason = "回调签名随 gpui 事件管线而定，包装类型反而加间接层"
    )]
    pub on_confirm: Rc<dyn Fn(BugTransitionChoice, &mut Window, &mut App) + 'static>,
}

impl std::fmt::Debug for BugTransitionDialogData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BugTransitionDialogData")
            .field("summary", &self.summary)
            .field("current_status", &self.current_status)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct BugTransitionDialogState {
    data: BugTransitionDialogData,
    selected: BugOutcomeTab,
    close_kind: CloseKind,
    commit_input: Entity<InputState>,
    fix_approach: Entity<TextareaState>,
    unresolved_reason: Entity<TextareaState>,
    close_reason: Entity<TextareaState>,
    duplicate_of: Entity<InputState>,
}

impl BugTransitionDialogState {
    #[must_use]
    pub fn new(data: BugTransitionDialogData, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let commit_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入提交哈希（≥ 7 位短哈希或完整 SHA）")
        });
        let fix_approach = cx.new(|cx| TextareaState::new(window, cx).placeholder("说明修复方案…"));
        let unresolved_reason =
            cx.new(|cx| TextareaState::new(window, cx).placeholder("说明无法复现原因…"));
        let close_reason = cx.new(|cx| TextareaState::new(window, cx).placeholder("说明关闭原因…"));
        let duplicate_of =
            cx.new(|cx| InputState::new(window, cx).placeholder("重复 Bug ID（可选）"));
        cx.new(|_| Self {
            data,
            selected: BugOutcomeTab::Fixed,
            close_kind: CloseKind::WontFix,
            commit_input,
            fix_approach,
            unresolved_reason,
            close_reason,
            duplicate_of,
        })
    }

    pub fn select(&mut self, tab: BugOutcomeTab, cx: &mut Context<Self>) {
        self.selected = tab;
        cx.notify();
    }

    pub fn select_close_kind(&mut self, kind: CloseKind, cx: &mut Context<Self>) {
        self.close_kind = kind;
        cx.notify();
    }

    #[must_use]
    pub fn selected(&self) -> BugOutcomeTab {
        self.selected
    }

    #[must_use]
    pub fn can_confirm(&self, cx: &App) -> bool {
        match self.selected {
            BugOutcomeTab::Fixed => {
                let hash = self.commit_input.read(cx).value();
                let hash = hash.trim();
                let approach = self.fix_approach.read(cx).value();
                hash.len() >= 7
                    && hash.chars().all(|ch| ch.is_ascii_hexdigit())
                    && !approach.trim().is_empty()
            }
            BugOutcomeTab::Unresolved => !self.unresolved_reason.read(cx).value().trim().is_empty(),
            BugOutcomeTab::Closed => !self.close_reason.read(cx).value().trim().is_empty(),
        }
    }

    pub fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_confirm(cx) {
            return;
        }
        let choice = match self.selected {
            BugOutcomeTab::Fixed => BugTransitionChoice::Fixed {
                commit_hash: self.commit_input.read(cx).value().trim().to_owned(),
                fix_approach: self.fix_approach.read(cx).value().trim().to_owned(),
            },
            BugOutcomeTab::Unresolved => BugTransitionChoice::Unresolved {
                reason: self.unresolved_reason.read(cx).value().trim().to_owned(),
            },
            BugOutcomeTab::Closed => {
                let dup = self.duplicate_of.read(cx).value().trim().to_owned();
                BugTransitionChoice::Closed {
                    kind: self.close_kind,
                    reason: self.close_reason.read(cx).value().trim().to_owned(),
                    duplicate_of: if self.close_kind == CloseKind::Duplicate && !dup.is_empty() {
                        Some(dup)
                    } else {
                        None
                    },
                }
            }
        };
        let on_confirm = Rc::clone(&self.data.on_confirm);
        on_confirm(choice, window, cx);
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "Bug 流转弹窗包含三分支表单与头部/底部按钮，共用同一组主题令牌"
)]
#[must_use]
pub fn bug_transition_dialog(
    state: &Entity<BugTransitionDialogState>,
    window: &mut Window,
    cx: &mut App,
) -> Dialog {
    let theme = cx.theme();
    let tx2 = theme.secondary_foreground;
    let border = theme.border;
    let ink = theme.primary;
    let snapshot = state.read(cx);
    let selected = snapshot.selected;
    let close_kind = snapshot.close_kind;
    let summary = snapshot.data.summary.clone();
    let (status_label, status_variant) = status_pill(snapshot.data.current_status);
    let commit_input = snapshot.commit_input.clone();
    let fix_approach = snapshot.fix_approach.clone();
    let unresolved_reason = snapshot.unresolved_reason.clone();
    let close_reason = snapshot.close_reason.clone();
    let duplicate_of = snapshot.duplicate_of.clone();
    let can_confirm = snapshot.can_confirm(cx);
    let weak = state.downgrade();

    let options = h_flex()
        .w_full()
        .gap(px(8.))
        .children(BugOutcomeTab::ALL.into_iter().map(|tab| {
            let is_selected = selected == tab;
            let weak = weak.clone();
            h_flex()
                .id(tab.id())
                .test_support()
                .flex_1()
                .items_center()
                .gap(px(6.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(7.))
                .border_1()
                .border_color(if is_selected { ink } else { border })
                .when(is_selected, gpui_kit::Styled::border_2)
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |dialog, cx| dialog.select(tab, cx));
                })
                .child(
                    Radio::new(SharedString::from(format!("{}-radio", tab.id())))
                        .checked(is_selected),
                )
                .child(transition_pill(
                    tab.variant(),
                    SharedString::from(tab.label()),
                ))
        }));

    let fields = match selected {
        BugOutcomeTab::Fixed => v_flex()
            .w_full()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tx2)
                    .child("修复提交哈希"),
            )
            .child(Input::new(&commit_input))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tx2)
                    .child("修复方案"),
            )
            .child(Textarea::new(&fix_approach).h(px(64.))),
        BugOutcomeTab::Unresolved => v_flex()
            .w_full()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tx2)
                    .child("无法复现原因"),
            )
            .child(Textarea::new(&unresolved_reason).h(px(64.))),
        BugOutcomeTab::Closed => {
            let kinds = h_flex().w_full().gap(px(6.)).children(
                [
                    (CloseKind::NotABug, "bug-tr-close-not-a-bug", "非 Bug"),
                    (CloseKind::Duplicate, "bug-tr-close-duplicate", "重复"),
                    (CloseKind::WontFix, "bug-tr-close-wont-fix", "暂不修复"),
                ]
                .into_iter()
                .map(|(kind, id, label)| {
                    let active = close_kind == kind;
                    let weak = weak.clone();
                    let btn = Button::new(id).xsmall().label(label);
                    if active { btn.primary() } else { btn.outline() }.on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |dialog, cx| dialog.select_close_kind(kind, cx));
                    })
                }),
            );
            v_flex()
                .w_full()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tx2)
                        .child("关闭类型"),
                )
                .child(kinds)
                .when(close_kind == CloseKind::Duplicate, |col| {
                    col.child(Input::new(&duplicate_of))
                })
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tx2)
                        .child("关闭说明"),
                )
                .child(Textarea::new(&close_reason).h(px(64.)))
        }
    };

    let header = dialog_header_row()
        .gap(px(10.))
        .children(crate::common::dialog_stack::back_button(cx))
        .child(
            div()
                .id("bug-tr-title")
                .test_support()
                .min_w_0()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(summary),
        )
        .child(
            div()
                .id("bug-tr-status")
                .test_support()
                .flex_shrink_0()
                .child(transition_pill(
                    status_variant,
                    SharedString::from(status_label),
                )),
        )
        .child(div().flex_1());

    let body = v_flex()
        .id("bug-tr-body")
        .test_support()
        .w_full()
        .px(px(24.))
        .py(px(16.))
        .gap(px(12.))
        .child(options)
        .child(fields);

    let weak_confirm = weak.clone();
    crate::common::widgets::dialog::shell_dialog(
        Dialog::new(cx)
            .w(px(crate::common::widgets::dialog::DIALOG_DEFAULT_WIDTH))
            .max_w(crate::common::widgets::dialog::dialog_max_width(
                window.viewport_size().width,
            ))
            .title(header)
            .close_button(true)
            .overlay_closable(true)
            .on_close(|_, _, cx| crate::common::dialog_stack::clear_if_not_popping(cx))
            .footer(
                DialogFooter::new()
                    .gap_2()
                    .child(Button::new("bug-tr-cancel").small().label("取消").on_click(
                        |_, window, cx| {
                            if !crate::common::dialog_stack::try_pop(window, cx) {
                                window.close_dialog(cx);
                            }
                        },
                    ))
                    .child(
                        Button::new("bug-tr-confirm")
                            .small()
                            .primary()
                            .label("确认流转")
                            .disabled(!can_confirm)
                            .on_click(move |_, window, cx| {
                                let _ = weak_confirm
                                    .update(cx, |dialog, cx| dialog.confirm(window, cx));
                            }),
                    ),
            )
            .child(body),
        cx,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::ImageFormat;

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
    fn split_images_keeps_valid_image_after_malformed_syntax() {
        let (text, paths) = split_images("坏图 ![unclosed\n后接 ![ok](a.png) 结尾");
        assert_eq!(paths, vec!["a.png"]);
        assert!(text.contains("![unclosed"));
        assert!(text.contains("结尾"));

        let (text2, paths2) = split_images("![bad](missing-paren\n![good](b.bmp)");
        assert_eq!(paths2, vec!["b.bmp"]);
        assert!(text2.contains("![bad](missing-paren"));

        let (_, paths3) = split_images("![bad]![ok](c.PNG)");
        assert_eq!(paths3, vec!["c.PNG"]);
    }

    #[test]
    fn image_format_matches_is_image_artifact_including_bmp_case() {
        for (name, expected) in [
            ("a.png", ImageFormat::Png),
            ("a.PNG", ImageFormat::Png),
            ("a.jpg", ImageFormat::Jpeg),
            ("a.jpeg", ImageFormat::Jpeg),
            ("a.gif", ImageFormat::Gif),
            ("a.svg", ImageFormat::Svg),
            ("a.webp", ImageFormat::Webp),
            ("a.bmp", ImageFormat::Bmp),
            ("a.BMP", ImageFormat::Bmp),
        ] {
            assert!(crate::common::widgets::is_image_artifact(name), "{name}");
            assert_eq!(
                crate::common::widgets::image_format(Path::new(name)),
                Some(expected),
                "{name}"
            );
        }
        for name in ["a.txt", "a.md", "no-ext"] {
            assert!(!crate::common::widgets::is_image_artifact(name), "{name}");
            assert!(
                crate::common::widgets::image_format(Path::new(name)).is_none(),
                "{name}"
            );
        }
    }

    #[gpui_kit::test]
    fn doc_sequence_dialog_empty_files_does_not_panic(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1280., 800.);
        cx.update_window(window.into(), |_, window, cx| {
            let state = DocSequenceState::new(Vec::new(), |_, _, _| {}, |_| None, cx);
            state.update(cx, |dialog, cx| {
                assert_eq!(dialog.current_image_slots().len(), 0);
                dialog.open_containing_folder(window, cx);
                assert!(dialog.last_folder_request().is_none());
            });
            window.open_dialog(cx, move |_, window, cx| {
                doc_sequence_dialog(&state, window, cx)
            });
        })
        .expect("打开空文档序列弹窗");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("doc-empty"))
                .expect("应渲染空文档占位");
        })
        .expect("断言空文档占位弹窗渲染");
    }

    struct NoopRunner;

    impl CommandRunner for NoopRunner {
        fn run(
            &self,
            _: &str,
            _: &[&str],
            _: Option<&Path>,
        ) -> Result<forge_infra::ports::RunOutput, forge_infra::ports::RunError> {
            Ok(forge_infra::ports::RunOutput {
                stdout: String::new(),
                stderr: String::new(),
                code: 1,
            })
        }
    }

    #[gpui_kit::test]
    fn commit_detail_dialog_short_hash_does_not_panic(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1280., 800.);
        cx.update_window(window.into(), |_, window, cx| {
            let deps = CommitReadDeps {
                runner: Arc::new(NoopRunner),
                project_root: PathBuf::from("."),
                ledger_worktree: None,
            };
            let state = CommitDetailDialogState::open("abc12", deps, cx);
            window.open_dialog(cx, move |_, window, cx| {
                commit_detail_dialog(&state, window, cx)
            });
        })
        .expect("打开短哈希提交弹窗");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("cd-hash"))
                .expect("应渲染短哈希节点");
        })
        .expect("断言短哈希提交弹窗渲染");
    }

    #[gpui_kit::test]
    fn commit_dialog_host_reopens_while_underlying_dialog_stays_open(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1280., 800.);
        let deps = CommitReadDeps {
            runner: Arc::new(NoopRunner),
            project_root: PathBuf::from("."),
            ledger_worktree: None,
        };
        let mut host = CommitDialogHost::default();
        cx.update_window(window.into(), |_, window, cx| {
            window.open_dialog(cx, |dialog, _, _| {
                dialog
                    .title("Bug 详情")
                    .close_button(true)
                    .child(div().child("underlying"))
            });
            host.consume("abc12345", deps.clone(), window, cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("cd-hash"))
                .expect("首次打开应渲染提交哈希");
            window.close_dialog(cx);
            host.dialog_open.set(false);
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(window.try_find(ElementId::from("cd-hash")).is_none());
            host.consume("ABC12345", deps, window, cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("cd-hash"))
                .expect("二次打开应渲染提交哈希");
        })
        .expect("断言弹窗内二次点击提交胶囊可重开");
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

    #[test]
    fn dialog_max_width_caps_at_max_and_90vw() {
        use crate::common::widgets::dialog::{
            DIALOG_DEFAULT_WIDTH, DIALOG_MAX_WIDTH, DIALOG_MIN_WIDTH, DIALOG_WIDTH_STACKED,
            DIALOG_WIDTH_WIDE, dialog_max_width,
        };

        assert_eq!(dialog_max_width(px(1800.)), px(DIALOG_MAX_WIDTH));
        assert_eq!(dialog_max_width(px(800.)), px(720.));
        const {
            assert!(DIALOG_MIN_WIDTH <= DIALOG_DEFAULT_WIDTH);
            assert!(DIALOG_DEFAULT_WIDTH <= DIALOG_WIDTH_STACKED);
            assert!(DIALOG_WIDTH_STACKED <= DIALOG_WIDTH_WIDE);
            assert!(DIALOG_WIDTH_WIDE <= DIALOG_MAX_WIDTH);
        }
    }

    #[test]
    fn ac_section_parser_extracts_status_pills() {
        let rows = parse_ac_section_rows("1. 判据一 · 已达成\n\n2. 判据二 · 未达成")
            .expect("AC 列表应解析为结构化行");
        assert_eq!(
            rows,
            vec![
                ("1".to_owned(), "判据一".to_owned(), true),
                ("2".to_owned(), "判据二".to_owned(), false),
            ]
        );
        assert!(parse_ac_section_rows("—").is_none());
    }

    #[test]
    fn adaptive_label_width_grows_with_longest_label() {
        let short = vec![DetailRow::text("状态", "待办")];
        let long = vec![DetailRow::text("前序缺陷标识", "abc")];
        let very_long = vec![DetailRow::text(
            "这是一段非常长的需要被上限钳制的中文标签",
            "x",
        )];

        assert_eq!(adaptive_label_width(&short), 68.);
        assert!(adaptive_label_width(&long) > 68.);
        assert!(adaptive_label_width(&long) < 160.);
        assert_eq!(adaptive_label_width(&very_long), 160.);
    }

    struct DialogProbe;

    impl gpui_kit::Render for DialogProbe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
            div().id("dialog-probe").size_full()
        }
    }

    fn setup_dialog_window(
        cx: &mut gpui_kit::TestAppContext,
        width: f32,
        height: f32,
    ) -> gpui_kit::WindowHandle<gpui_kit::component::Root> {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            crate::theme::apply_studio_theme(cx);
        });
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|_| DialogProbe);
            gpui_kit::component::Root::new(view, window, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.resize(gpui_kit::size(px(width), px(height)));
            let _ = cx;
        })
        .expect("调整测试窗口尺寸");
        window
    }

    #[gpui_kit::test]
    fn detail_dialog_status_tracks_title_and_clears_close_button(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1280., 800.);
        let make_data = |title: &'static str| DetailDialogData {
            title: SharedString::from(title),
            badge: None,
            desc: None,
            kind: DetailDialogKind::Wide,
            rows: vec![DetailRow::text("关联里程碑", "M1")],
            markdown: None,
            action: None,
            status: Some((PillVariant::Green, SharedString::from("已完成"))),
            copy_value: None,
            headline: None,
            sections: Vec::new(),
        };

        cx.update_window(window.into(), |_, window, cx| {
            window.open_dialog(cx, move |_, window, cx| {
                detail_dialog(&make_data("短标题"), window, cx)
            });
        })
        .expect("打开短标题详情弹窗");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let title = window.find(ElementId::from("detail-title")).bounds();
            let status = window.find(ElementId::from("detail-status")).bounds();
            let close = window.find(ElementId::from("close")).bounds();
            let title_right = (title.origin.x + title.size.width).as_f32();
            let status_left = status.origin.x.as_f32();
            let status_right = (status.origin.x + status.size.width).as_f32();
            let close_left = close.origin.x.as_f32();
            assert!(status_left >= title_right && status_left - title_right <= 48.);
            assert!(status_right + DIALOG_HEAD_GAP <= close_left);
            let surface = window.find(ElementId::from("surface")).bounds();
            let drag_bar = window.find(ElementId::from("dialog-title-drag")).bounds();
            let edge_top = window.find(ElementId::from("dialog-edge-top")).bounds();
            let edge_bottom = window.find(ElementId::from("dialog-edge-bottom")).bounds();
            let edge_leading = window.find(ElementId::from("dialog-edge-leading")).bounds();
            let edge_trailing = window
                .find(ElementId::from("dialog-edge-trailing"))
                .bounds();
            assert!(drag_bar.origin.y >= surface.origin.y);
            assert!(edge_top.origin.y < edge_bottom.origin.y);
            assert!(edge_leading.origin.x < edge_trailing.origin.x);
            window.close_all_dialogs(cx);
        })
        .expect("断言短标题详情弹窗拓扑");

        cx.update_window(window.into(), |_, window, cx| {
            window.open_dialog(cx, move |_, window, cx| {
                detail_dialog(
                    &make_data("这是一段非常非常非常非常非常非常非常非常非常非常非常非常非常非常非常非常非常非常非常非常长的标题文本用于验证省略号与关闭按钮间距"),
                    window,
                    cx,
                )
            });
        })
        .expect("打开长标题详情弹窗");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let status = window.find(ElementId::from("detail-status")).bounds();
            let close = window.find(ElementId::from("close")).bounds();
            let status_right = (status.origin.x + status.size.width).as_f32();
            let close_left = close.origin.x.as_f32();
            assert!(status_right + DIALOG_HEAD_GAP <= close_left);
        })
        .expect("断言长标题详情弹窗拓扑");
    }

    #[gpui_kit::test]
    fn transition_dialog_status_tracks_title_and_clears_close_button(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1280., 800.);
        cx.update_window(window.into(), |_, window, cx| {
            let state = TransitionDialogState::new(
                TransitionDialogData {
                    title: SharedString::from("短流转标题"),
                    status_variant: PillVariant::Gray,
                    status_label: SharedString::from("进行中"),
                    checks: Vec::new(),
                    docs: Vec::new(),
                    edges: Vec::new(),
                    on_confirm: None,
                    on_docs: None,
                },
                window,
                cx,
            );
            window.open_dialog(cx, move |_, window, cx| {
                transition_dialog(&state, window, cx)
            });
        })
        .expect("打开流转弹窗");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let title = window.find(ElementId::from("tr-title")).bounds();
            let status = window.find(ElementId::from("tr-status")).bounds();
            let close = window.find(ElementId::from("close")).bounds();
            let surface = window.find(ElementId::from("surface")).bounds();
            let title_right = (title.origin.x + title.size.width).as_f32();
            let status_left = status.origin.x.as_f32();
            let status_right = (status.origin.x + status.size.width).as_f32();
            let close_left = close.origin.x.as_f32();
            assert!(status_left >= title_right && status_left - title_right <= 48.);
            assert!(status_right + DIALOG_HEAD_GAP <= close_left);
            assert!(
                (surface.size.width.as_f32()
                    - crate::common::widgets::dialog::DIALOG_DEFAULT_WIDTH)
                    .abs()
                    <= 2.
            );
        })
        .expect("断言流转弹窗拓扑");
    }

    #[gpui_kit::test]
    fn doc_sequence_dialog_fills_width_without_860_cap(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1400., 900.);
        cx.update_window(window.into(), |_, window, cx| {
            let state = DocSequenceState::new(
                vec![DocFile {
                    name: SharedString::from("spec.md"),
                    path: PathBuf::from("/tmp/spec.md"),
                    markdown: SharedString::from("# 标题\n\n| 列A | 列B |\n|---|---|\n| 1 | 2 |"),
                    kind: SharedString::from("文档"),
                    updated: SharedString::from("—"),
                    size: SharedString::from("64 B"),
                    related: Vec::new(),
                }],
                |_, _, _| {},
                |_| None,
                cx,
            );
            window.open_dialog(cx, move |_, window, cx| {
                doc_sequence_dialog(&state, window, cx)
            });
        })
        .expect("打开文档弹窗");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let doc_md = window.find(ElementId::from("doc-md")).bounds();
            let surface = window.find(ElementId::from("surface")).bounds();
            assert!(
                surface.size.width.as_f32()
                    <= crate::common::widgets::dialog::DIALOG_MAX_WIDTH + 1.
            );
            assert!(doc_md.size.width.as_f32() > 860.);
            assert!(
                surface.size.height.as_f32() >= 760.,
                "900px 视口下文档弹窗默认高应接近 90vh，实测 {}",
                surface.size.height.as_f32()
            );
        })
        .expect("断言文档弹窗铺满宽度");
    }

    #[gpui_kit::test]
    fn detail_dialog_copy_button_beside_headline_and_pill_fits_content(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1280., 800.);
        cx.update_window(window.into(), |_, window, cx| {
            let data = DetailDialogData {
                title: SharedString::from("Bug 标题"),
                badge: None,
                desc: None,
                kind: DetailDialogKind::Wide,
                rows: vec![
                    DetailRow::pill("状态", PillVariant::Red, "待修复"),
                    DetailRow {
                        label: SharedString::from("提交哈希"),
                        value: DetailValue::LinkPill {
                            id: Some(SharedString::from("bug-commit-pill")),
                            variant: PillVariant::Gray,
                            text: SharedString::from("abc12345"),
                            on_click: Rc::new(|_, _| {}),
                        },
                    },
                ],
                markdown: None,
                action: None,
                status: Some((PillVariant::Red, SharedString::from("待修复"))),
                copy_value: Some(SharedString::from("63e78230-0000-0000-0000-000000000000")),
                headline: Some(SharedString::from("Bug 63e78230")),
                sections: Vec::new(),
            };
            window.open_dialog(cx, move |_, window, cx| detail_dialog(&data, window, cx));
        })
        .expect("打开带短 ID 的 Bug 详情弹窗");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let headline = window.find(ElementId::from("detail-headline")).bounds();
            let copy = window.find(ElementId::from("detail-copy")).bounds();
            let value_cell = window.find(ElementId::from("detail-value-1")).bounds();
            let commit_pill = window.find(ElementId::from("bug-commit-pill")).bounds();
            assert!((copy.origin.y - headline.origin.y).abs().as_f32() <= 12.);
            assert!(copy.origin.x >= headline.origin.x + headline.size.width);
            assert!(commit_pill.size.width < value_cell.size.width * 0.75);
        })
        .expect("断言复制钮位置与胶囊收宽");
    }

    #[test]
    fn bug_dialog_data_formats_source_task_without_raw_uuid() {
        let base_row = |source_task_id: Option<&str>| BugRow {
            id: "63e78230-0000-0000-0000-000000000000".to_owned(),
            project_key: "proj".to_owned(),
            summary: "缺陷".to_owned(),
            bug_desc: String::new(),
            trigger_desc: String::new(),
            expected: String::new(),
            actual: String::new(),
            suspected: None,
            error_type: None,
            bug_status: BugStatus::Open,
            recurrence_of: None,
            source_task_id: source_task_id.map(str::to_owned),
            container_slug: Some("bug-paydown-5".to_owned()),
            reporter: "agent".to_owned(),
            fixer: None,
            commit_hash: None,
            worktree: None,
            branch: None,
            unresolved_reason: None,
            fix_approach: None,
            close_kind: None,
            close_reason: None,
            duplicate_of: None,
            report_session_id: None,
            fix_session_id: None,
            created_at: "2026-01-15T08:00:00+00:00".to_owned(),
            updated_at: "2026-01-15T08:00:00+00:00".to_owned(),
        };
        let task_value = |data: DetailDialogData| {
            data.rows
                .into_iter()
                .find(|row| row.label == "首发任务")
                .expect("首发任务行")
                .value
        };
        let raw_uuid = "11111111-2222-3333-4444-555555555555";
        let resolved = bug_dialog_data(
            &base_row(Some(raw_uuid)),
            "proj-test",
            Some("bug-paydown-5/2.2 回填首发任务标签".to_owned()),
            Some(Rc::new(|_, _| {})),
            None,
            None,
        );
        match task_value(resolved) {
            DetailValue::Link { text, .. } => {
                assert_eq!(text.as_ref(), "bug-paydown-5/2.2 回填首发任务标签");
            }
            _ => panic!("首发任务应渲染为可点链接"),
        }

        let unresolved_uuid = bug_dialog_data(
            &base_row(Some(raw_uuid)),
            "proj-test",
            None,
            Some(Rc::new(|_, _| {})),
            None,
            None,
        );
        match task_value(unresolved_uuid) {
            DetailValue::Link { text, .. } => {
                assert_ne!(text.as_ref(), raw_uuid);
                assert_eq!(text.as_ref(), "11111111");
            }
            _ => panic!("未解析 UUID 也应保留短 ID 链接而不渲染 36 位裸 UUID"),
        }

        let legacy = bug_dialog_data(
            &base_row(Some("studio-project-ledger/2.5")),
            "proj-test",
            None,
            Some(Rc::new(|_, _| {})),
            None,
            None,
        );
        match task_value(legacy) {
            DetailValue::Link { text, .. } => {
                assert_eq!(text.as_ref(), "studio-project-ledger/2.5");
            }
            _ => panic!("非 UUID 首发任务文本应原样保留"),
        }

        let empty = bug_dialog_data(&base_row(None), "proj-test", None, None, None, None);
        match task_value(empty) {
            DetailValue::Text(text) => assert_eq!(text.as_ref(), "—"),
            _ => panic!("无首发任务应渲染占位符"),
        }
    }

    #[gpui_kit::test]
    fn detail_dialog_pill_value_hugs_content_in_description_cell(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1280., 800.);
        let data = DetailDialogData {
            title: SharedString::from("分支胶囊宽度"),
            badge: None,
            desc: None,
            kind: DetailDialogKind::Wide,
            rows: vec![
                DetailRow::pill("分支", PillVariant::Gray, "main"),
                DetailRow::text("登记时间", "2026-12-29 22:57"),
            ],
            markdown: None,
            action: None,
            status: None,
            copy_value: None,
            headline: None,
            sections: Vec::new(),
        };
        cx.update_window(window.into(), |_, window, cx| {
            window.open_dialog(cx, move |_, window, cx| detail_dialog(&data, window, cx));
        })
        .expect("打开详情弹窗");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let chip = window.find(ElementId::from("tag-main")).bounds();
            let cell = window.find(ElementId::from("detail-value-0")).bounds();
            assert!(
                cell.size.width > px(200.),
                "值单元格应足够宽以暴露拉伸：{cell:?}"
            );
            assert!(
                chip.size.width <= px(120.),
                "单值 pill 应收缩到内容宽度而非撑满值单元格：chip={chip:?} cell={cell:?}"
            );
            assert!(
                chip.right() <= cell.right() && chip.left() >= cell.left(),
                "pill 应落在值单元格内：chip={chip:?} cell={cell:?}"
            );
        })
        .expect("断言单值 pill 宽度");
    }

    #[gpui_kit::test]
    fn bug_dialog_branch_chip_leads_with_branch_icon(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1280., 800.);
        let row = BugRow {
            id: "e0c9e6dc-0000-0000-0000-000000000000".to_owned(),
            project_key: "proj".to_owned(),
            summary: "forge_home 未命中断言漏 cargo-bin 探测层".to_owned(),
            bug_desc: String::new(),
            trigger_desc: String::new(),
            expected: String::new(),
            actual: String::new(),
            suspected: None,
            error_type: None,
            bug_status: BugStatus::Open,
            recurrence_of: None,
            source_task_id: None,
            container_slug: None,
            reporter: "agent".to_owned(),
            fixer: None,
            commit_hash: None,
            worktree: None,
            branch: Some("main".to_owned()),
            unresolved_reason: None,
            fix_approach: None,
            close_kind: None,
            close_reason: None,
            duplicate_of: None,
            report_session_id: None,
            fix_session_id: None,
            created_at: "2026-12-29T14:57:00+00:00".to_owned(),
            updated_at: "2026-12-29T14:57:00+00:00".to_owned(),
        };
        let data = bug_dialog_data(&row, "proj", None, None, None, None);
        let branch_row = data
            .rows
            .iter()
            .position(|row| row.label == "分支")
            .expect("分支行");
        let value_id = ElementId::from(SharedString::from(format!("detail-value-{branch_row}")));
        let chip_id = ElementId::from("tag-main");
        let icon_id = ElementId::from("tag-main-icon");

        cx.update_window(window.into(), |_, window, cx| {
            window.open_dialog(cx, move |_, window, cx| detail_dialog(&data, window, cx));
        })
        .expect("打开 Bug 详情弹窗");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let chip = window.find(chip_id.clone()).bounds();
            let cell = window.find(value_id).bounds();
            assert!(
                chip.right() <= cell.right() && chip.left() >= cell.left(),
                "分支 chip 应落在值单元格内：chip={chip:?} cell={cell:?}"
            );
            let icon = window.find(icon_id).bounds();
            assert_eq!(
                (icon.size.width, icon.size.height),
                (px(12.), px(12.)),
                "分支图标应为 12px 方形"
            );
            assert!(icon.right() <= chip.right(), "图标应落在 chip 内");
            let chip_text: Vec<String> = gpui_kit::base::test_support::texts(window)
                .into_iter()
                .filter(|text| text.path().contains(&chip_id))
                .map(|text| text.text().to_owned())
                .collect();
            assert_eq!(
                chip_text,
                Vec::from(["main".to_owned()]),
                "chip 文本只含分支名"
            );
        })
        .expect("断言分支 chip 图标");
    }

    #[gpui_kit::test]
    fn transition_dialog_hides_note_for_switchable_and_empty_checks_box(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1280., 800.);
        let confirmed = Rc::new(std::cell::RefCell::new(None::<(String, String)>));
        let confirmed_cb = Rc::clone(&confirmed);
        let state_cell = Rc::new(std::cell::RefCell::new(
            None::<Entity<TransitionDialogState>>,
        ));
        let state_open = Rc::clone(&state_cell);
        cx.update_window(window.into(), |_, window, cx| {
            let state = TransitionDialogState::new(
                TransitionDialogData {
                    title: SharedString::from("状态流转 · spec demo"),
                    status_variant: PillVariant::Amber,
                    status_label: SharedString::from("待评审"),
                    checks: Vec::new(),
                    docs: Vec::new(),
                    edges: vec![
                        TransitionEdge {
                            id: SharedString::from("edge-switch"),
                            from_label: SharedString::from("待评审"),
                            from_variant: PillVariant::Amber,
                            to_label: SharedString::from("已批准"),
                            to_variant: PillVariant::Gray,
                            verdict: TransitionEdgeVerdict::Switchable,
                            description: SharedString::from("可切换。"),
                            blocked_reason: None,
                        },
                        TransitionEdge {
                            id: SharedString::from("edge-note"),
                            from_label: SharedString::from("待评审"),
                            from_variant: PillVariant::Amber,
                            to_label: SharedString::from("草稿"),
                            to_variant: PillVariant::Gray,
                            verdict: TransitionEdgeVerdict::NoteRequired,
                            description: SharedString::from("须填说明。"),
                            blocked_reason: None,
                        },
                    ],
                    on_confirm: Some(Rc::new(move |edge, note, _, _| {
                        *confirmed_cb.borrow_mut() = Some((edge.id.to_string(), note.to_owned()));
                    })),
                    on_docs: None,
                },
                window,
                cx,
            );
            state.update(cx, |dialog, cx| dialog.select(0, cx));
            *state_open.borrow_mut() = Some(state.clone());
            window.open_dialog(cx, move |_, window, cx| {
                transition_dialog(&state, window, cx)
            });
        })
        .expect("打开流转弹窗");

        let state = state_cell.borrow().clone().expect("状态应已创建");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.try_find(ElementId::from("tr-checks-box")).is_none());
            assert!(window.try_find(ElementId::from("tr-note-block")).is_none());
            assert!(state.read(cx).can_confirm(cx));
            state.update(cx, |dialog, cx| dialog.confirm(window, cx));
            assert_eq!(
                confirmed.borrow().clone(),
                Some(("edge-switch".to_owned(), String::new()))
            );
        })
        .expect("断言 Switchable 分支与空核验框隐藏");

        cx.update_window(window.into(), |_, window, cx| {
            state.update(cx, |dialog, cx| dialog.select(1, cx));
            window.render_frame(cx);
            window.render_frame(cx);
            let note_block = window.find(ElementId::from("tr-note-block")).bounds();
            assert!(note_block.size.height > px(0.));
            assert!(!state.read(cx).can_confirm(cx));
        })
        .expect("断言 NoteRequired 分支显示说明块且阻断空提交");
    }

    #[gpui_kit::test]
    fn commit_detail_dialog_renders_diff_failed_when_patch_invalid(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1280., 800.);
        let state = cx
            .update_window(window.into(), |_, window, cx| {
                let deps = CommitReadDeps {
                    runner: Arc::new(NoopRunner),
                    project_root: PathBuf::from("."),
                    ledger_worktree: None,
                };
                let state = CommitDetailDialogState::open("abc1234", deps, cx);
                state.update(cx, |state, cx| {
                    let outcome = Ok(CommitDetail {
                        hash: "abc1234".to_owned(),
                        title: "fix: demo".to_owned(),
                        message: "fix: demo".to_owned(),
                        author: "dev".to_owned(),
                        time: "2026-01-01".to_owned(),
                        files: vec![forge_project::ChangedFile {
                            status: forge_project::FileStatus::Modified,
                            old_path: None,
                            path: "a.rs".to_owned(),
                            additions: 1,
                            deletions: 0,
                            binary: false,
                        }],
                        patch: "not a valid git diff".to_owned(),
                    });
                    let parsed = parse_diff_files_from_outcome(&outcome);
                    state.apply_read(0, outcome, parsed, cx);
                });
                let opened = state.clone();
                window.open_dialog(cx, move |_, window, cx| {
                    commit_detail_dialog(&opened, window, cx)
                });
                state
            })
            .expect("打开 Diff 失败提交弹窗");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(state.read(cx).diff().is_none(), "解析失败时 diff 为 None");
            let _ = window
                .try_find(ElementId::from("cd-diff-failed"))
                .expect("应渲染 Diff 解析失败兜底态");
        })
        .expect("断言 Diff 失败态渲染");
    }

    #[gpui_kit::test]
    fn commit_detail_dialog_renders_full_message_between_meta_and_diff(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1280., 800.);
        let full_msg = "feat(ui): 完整提交标题\n\n第一行正文说明\n第二行正文说明";
        let patch = "\
diff --git a/src/lib.rs b/src/lib.rs
index 1111111..2222222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1 +1 @@
-let x = 1;
+let x = 2;
";
        cx.update_window(window.into(), |_, window, cx| {
            let deps = CommitReadDeps {
                runner: Arc::new(NoopRunner),
                project_root: PathBuf::from("."),
                ledger_worktree: None,
            };
            let state = CommitDetailDialogState::open("abc1234", deps, cx);
            state.update(cx, |state, cx| {
                let outcome = Ok(CommitDetail {
                    hash: "abc1234".to_owned(),
                    title: "feat(ui): 完整提交标题".to_owned(),
                    message: full_msg.to_owned(),
                    author: "Alice".to_owned(),
                    time: "2026-12-26T10:00:00Z".to_owned(),
                    files: vec![forge_project::ChangedFile {
                        status: forge_project::FileStatus::Modified,
                        old_path: None,
                        path: "src/lib.rs".to_owned(),
                        additions: 1,
                        deletions: 1,
                        binary: false,
                    }],
                    patch: patch.to_owned(),
                });
                let parsed = parse_diff_files_from_outcome(&outcome);
                state.apply_read(0, outcome, parsed, cx);
            });
            window.open_dialog(cx, move |_, window, cx| {
                commit_detail_dialog(&state, window, cx)
            });
        })
        .expect("打开带多行提交说明的详情弹窗");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let meta = window.find(ElementId::from("cd-author")).bounds();
            let time_bounds = window.find(ElementId::from("cd-time")).bounds();
            let hash_bounds = window.find(ElementId::from("cd-hash")).bounds();
            let message_bounds = window.find(ElementId::from("cd-message")).bounds();
            let diff = window.find(ElementId::from("cd-diff")).bounds();
            assert!(meta.origin.x < time_bounds.origin.x);
            assert!(time_bounds.origin.x < hash_bounds.origin.x);
            let time_el = window.find(ElementId::from("cd-time"));
            let time_aria = time_el.label().unwrap_or_default();
            assert!(
                !time_aria.contains('T') && !time_aria.contains('Z'),
                "提交时间应转为本地日期时间：{time_aria}"
            );
            let message_text = gpui_kit::base::test_support::texts(window)
                .into_iter()
                .find(|t| t.path().last() == Some(&ElementId::from("cd-message")))
                .map_or_default(|t| t.text().to_owned());
            assert!(message_text.contains("完整提交标题"));
            assert!(message_text.contains("第一行正文说明"));
            assert!(message_text.contains("第二行正文说明"));
            assert!(message_bounds.origin.y >= meta.bottom());
            assert!(message_bounds.bottom() <= diff.origin.y);
        })
        .expect("断言 commit message 在元信息行与 Diff 之间完整展示");
    }

    #[gpui_kit::test]
    fn bug_transition_dialog_validates_branches_and_respects_dialog_stack(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        let window = setup_dialog_window(cx, 1280., 800.);
        let reopened = Rc::new(std::cell::Cell::new(0_u32));
        let state_cell = Rc::new(std::cell::RefCell::new(None));
        let state_hold = Rc::clone(&state_cell);

        cx.update_window(window.into(), |_, window, cx| {
            crate::common::dialog_stack::clear_in(cx);
            let data = BugTransitionDialogData {
                summary: SharedString::from("列表刷新后选中状态丢失"),
                current_status: BugStatus::Open,
                on_confirm: Rc::new(|_, _, _| {}),
            };
            let state = BugTransitionDialogState::new(data, window, cx);
            *state_hold.borrow_mut() = Some(state.clone());
            window.open_dialog(cx, move |_, window, cx| {
                bug_transition_dialog(&state, window, cx)
            });
        })
        .expect("从列表直达打开 Bug 流转弹窗");

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(ElementId::from("dialog-back")).is_none());
            let state = state_cell.borrow().clone().expect("dialog state");
            assert_eq!(state.read(cx).selected(), BugOutcomeTab::Fixed);
            assert!(!state.read(cx).can_confirm(cx));

            state.update(cx, |s, cx| {
                s.commit_input.update(cx, |input, cx| {
                    input.set_value("deadbe", window, cx);
                });
                s.fix_approach.update(cx, |ta, cx| {
                    ta.set_value("修复状态同步", window, cx);
                });
            });
            assert!(!state.read(cx).can_confirm(cx));

            state.update(cx, |s, cx| {
                s.commit_input.update(cx, |input, cx| {
                    input.set_value("deadbee", window, cx);
                });
            });
            assert!(state.read(cx).can_confirm(cx));

            state.update(cx, |s, cx| s.select(BugOutcomeTab::Unresolved, cx));
            assert!(!state.read(cx).can_confirm(cx));
            state.update(cx, |s, cx| {
                s.unresolved_reason.update(cx, |ta, cx| {
                    ta.set_value("本地无复现环境", window, cx);
                });
            });
            assert!(state.read(cx).can_confirm(cx));

            state.update(cx, |s, cx| s.select(BugOutcomeTab::Closed, cx));
            assert!(!state.read(cx).can_confirm(cx));
            state.update(cx, |s, cx| {
                s.close_reason.update(cx, |ta, cx| {
                    ta.set_value("按设计预期工作", window, cx);
                });
            });
            assert!(state.read(cx).can_confirm(cx));
            window.close_dialog(cx);
        })
        .expect("校验三分支输入与列表直达无返回按钮");

        cx.update_window(window.into(), |_, window, cx| {
            let hit = Rc::clone(&reopened);
            crate::common::dialog_stack::push_frame(cx, move |_, _| {
                hit.set(hit.get() + 1);
            });
            let state = state_cell.borrow().clone().expect("dialog state");
            window.open_dialog(cx, move |_, window, cx| {
                bug_transition_dialog(&state, window, cx)
            });
        })
        .expect("压栈打开 Bug 流转弹窗");

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let back = window
                .try_find(ElementId::from("dialog-back"))
                .expect("压栈打开时应渲染 ← 返回按钮");
            assert!(back.bounds().size.width > px(0.));
            window.click(ElementId::from("bug-tr-cancel"), cx);
            assert_eq!(reopened.get(), 1);
            assert!(!crate::common::dialog_stack::has_back(cx));
        })
        .expect("点击取消应退回原详情弹窗");
    }

    #[gpui_kit::test]
    fn doc_sequence_dialog_renders_video_meta_card_rationale_and_injected_openers(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use std::cell::RefCell;
        use std::sync::Mutex;

        let window = setup_dialog_window(cx, 1280., 800.);
        let opened_files = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let opened_dirs = Rc::new(RefCell::new(Vec::<PathBuf>::new()));
        let state_cell: Rc<RefCell<Option<Entity<DocSequenceState>>>> = Rc::new(RefCell::new(None));

        cx.update_window(window.into(), |_, window, cx| {
            let dir_log = Rc::clone(&opened_dirs);
            let file_log = Arc::clone(&opened_files);
            let state = DocSequenceState::new(
                vec![
                    DocFile {
                        name: SharedString::from("walkthrough.mp4"),
                        path: PathBuf::from("/tmp/evidence/walkthrough.mp4"),
                        markdown: SharedString::new(""),
                        kind: SharedString::from("视频"),
                        updated: SharedString::from("2026-12-26 10:00"),
                        size: SharedString::from("1.2 MB"),
                        related: vec![SharedString::from("关联 AC AC-1.1")],
                    },
                    DocFile {
                        name: SharedString::from("run.log"),
                        path: PathBuf::from("/tmp/evidence/run.log"),
                        markdown: SharedString::from("all passed"),
                        kind: SharedString::from("日志"),
                        updated: SharedString::from("2026-12-26 10:01"),
                        size: SharedString::from("128 B"),
                        related: vec![SharedString::from("关联 AC AC-1.1")],
                    },
                ],
                move |dir, _, _| {
                    dir_log.borrow_mut().push(dir.to_path_buf());
                },
                |_| None,
                cx,
            );
            state.update(cx, |docs, cx| {
                docs.set_worker_rationale(
                    Some(SharedString::from("真机走查录屏与日志均已验证通过")),
                    cx,
                );
                docs.set_file_opener(
                    Arc::new(move |file, _, _| {
                        file_log.lock().expect("file log").push(file.to_path_buf());
                    }),
                    cx,
                );
            });
            *state_cell.borrow_mut() = Some(state.clone());
            window.open_dialog(cx, move |_, window, cx| {
                doc_sequence_dialog(&state, window, cx)
            });
        })
        .expect("打开视频实证预览弹窗");

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("doc-path"))
                .expect("顶部应展示路径");
            let _ = window
                .try_find(ElementId::from("doc-head-switch"))
                .expect("顶部应展示多条切换");
            let rationale = gpui_kit::base::test_support::texts(window)
                .into_iter()
                .find(|t| t.path().last() == Some(&ElementId::from("doc-worker-rationale-text")))
                .map_or_default(|t| t.text().to_owned());
            assert_eq!(rationale, "真机走查录屏与日志均已验证通过");

            let _ = window
                .try_find(ElementId::from("doc-video-card"))
                .expect("Video 应渲染结构化元数据卡");
            assert!(window.try_find(ElementId::from("doc-md")).is_none());

            window.click(ElementId::from("doc-video-open-player"), cx);
            window.click(ElementId::from("doc-video-open-dir"), cx);

            assert_eq!(
                opened_files.lock().expect("file log").as_slice(),
                &[PathBuf::from("/tmp/evidence/walkthrough.mp4")]
            );
            assert_eq!(
                opened_dirs.borrow().as_slice(),
                &[PathBuf::from("/tmp/evidence")]
            );

            window.click(ElementId::from("doc-head-next"), cx);
        })
        .expect("校验视频元数据卡与注入 opener");

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let state = state_cell.borrow().clone().expect("state");
            assert_eq!(state.read(cx).index(), 1);
            assert!(window.try_find(ElementId::from("doc-video-card")).is_none());
            let _ = window
                .try_find(ElementId::from("doc-md"))
                .expect("切换至日志后应渲染正文");
        })
        .expect("校验多条切换");
    }

    #[gpui_kit::test]
    fn doc_sequence_dialog_shows_loading_then_decoded_image(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        use std::cell::RefCell;

        let mut png_bytes = Vec::new();
        let buffer = image::RgbaImage::from_pixel(4, 4, image::Rgba([0x22, 0x88, 0xee, 0xff]));
        image::DynamicImage::ImageRgba8(buffer)
            .write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .expect("编码测试 PNG");
        let valid_image = Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes));
        let corrupt_image = Arc::new(Image::from_bytes(ImageFormat::Png, vec![0, 1, 2, 3]));

        let window = setup_dialog_window(cx, 1280., 800.);
        let state_cell: Rc<RefCell<Option<Entity<DocSequenceState>>>> = Rc::new(RefCell::new(None));
        let state_store = Rc::clone(&state_cell);
        cx.update_window(window.into(), |_, window, cx| {
            let valid = Arc::clone(&valid_image);
            let corrupt = Arc::clone(&corrupt_image);
            let state = DocSequenceState::new(
                vec![
                    DocFile {
                        name: SharedString::from("shot.png"),
                        path: PathBuf::from("/tmp/evidence/shot.png"),
                        markdown: SharedString::from("![shot](shot.png)"),
                        kind: SharedString::from("图片"),
                        updated: SharedString::from("2026-12-29 19:30"),
                        size: SharedString::from("512 KB"),
                        related: Vec::new(),
                    },
                    DocFile {
                        name: SharedString::from("corrupt.png"),
                        path: PathBuf::from("/tmp/evidence/corrupt.png"),
                        markdown: SharedString::from("![corrupt](corrupt.png)"),
                        kind: SharedString::from("图片"),
                        updated: SharedString::from("2026-12-29 19:30"),
                        size: SharedString::from("4 B"),
                        related: Vec::new(),
                    },
                ],
                |_, _, _| {},
                move |path| {
                    if path.ends_with("shot.png") {
                        Some(Arc::clone(&valid))
                    } else if path.ends_with("corrupt.png") {
                        Some(Arc::clone(&corrupt))
                    } else {
                        None
                    }
                },
                cx,
            );
            *state_store.borrow_mut() = Some(state.clone());
            window.open_dialog(cx, move |_, window, cx| {
                doc_sequence_dialog(&state, window, cx)
            });
        })
        .expect("打开图片证据弹窗");

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let loading = window
                .try_find(ElementId::from("doc-image-loading-0"))
                .expect("解码完成前应立即展示 loading 占位");
            assert!(
                loading.bounds().size.height > px(0.),
                "loading 占位应有可见高度"
            );
            assert!(window.try_find(ElementId::from("doc-image-0")).is_none());
        })
        .expect("校验首帧 loading 态");

        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(
                window
                    .try_find(ElementId::from("doc-image-loading-0"))
                    .is_none(),
                "解码完成后 loading 占位应消失"
            );
            let image_el = window
                .try_find(ElementId::from("doc-image-0"))
                .expect("解码完成后应展示图片");
            assert!(image_el.bounds().size.height > px(0.), "图片应有非零高度");
            let state = state_cell.borrow().clone().expect("state");
            state.update(cx, |dialog, cx| dialog.go(1, cx));
        })
        .expect("校验解码完成态并翻页到损坏图片");

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("doc-image-missing-0"))
                .expect("损坏图片应回落到缺失占位而非永久 loading");
        })
        .expect("校验损坏图片回落");
    }

    #[gpui_kit::test]
    fn shell_dialog_edge_drag_widens_without_max_w(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{Modifiers, MouseButton, VisualTestContext, point};

        let window = setup_dialog_window(cx, 1280., 800.);
        cx.update_window(window.into(), |_, window, cx| {
            window.open_dialog(cx, |dialog, _, cx| {
                crate::common::widgets::dialog::shell_dialog(
                    dialog.w(px(800.)).title("Resizable").child("body"),
                    cx,
                )
            });
        })
        .expect("打开可拖动弹窗");

        let mut vcx = VisualTestContext::from_window(*window, cx);
        let (before, right_edge) = vcx.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            (
                window.find(ElementId::from("surface")).bounds(),
                window
                    .find(ElementId::from("dialog-edge-trailing"))
                    .bounds()
                    .center(),
            )
        });
        assert_eq!(before.size.width, px(800.));

        vcx.simulate_mouse_move(right_edge, None, Modifiers::none());
        vcx.simulate_mouse_down(right_edge, MouseButton::Left, Modifiers::none());
        for step in 1u16..=4 {
            let pos = point(
                right_edge.x + px(150. * (f32::from(step) / 4.)),
                right_edge.y,
            );
            vcx.simulate_mouse_move(pos, Some(MouseButton::Left), Modifiers::none());
        }
        vcx.simulate_mouse_up(
            point(right_edge.x + px(150.), right_edge.y),
            MouseButton::Left,
            Modifiers::none(),
        );

        let after = vcx.update(|window, cx| {
            window.render_frame(cx);
            window.find(ElementId::from("surface")).bounds()
        });
        assert!(
            (after.size.width - px(950.)).abs() < px(2.),
            "未设 max_w 的弹窗向右拖动右边框应能加宽到 950px：before={before:?}, after={after:?}"
        );
        assert!(
            (after.left() - before.left()).abs() < px(2.),
            "向右拖动右边框时左边框应保持不动：before={before:?}, after={after:?}"
        );
    }

    #[test]
    fn build_decoded_images_downsamples_oversized_preview_and_keeps_full() {
        let large_buf = image::RgbaImage::from_pixel(2000, 1000, image::Rgba([10, 20, 30, 255]));
        let large_full = Arc::new(RenderImage::new([image::Frame::new(large_buf)]));
        let pair = build_decoded_images(Arc::clone(&large_full), Some((1000, 800)));
        assert_eq!(pair.full.size(0).width.0, 2000);
        assert_eq!(pair.full.size(0).height.0, 1000);
        assert_eq!(pair.preview.size(0).width.0, 1000);
        assert_eq!(pair.preview.size(0).height.0, 500);

        let small_buf = image::RgbaImage::from_pixel(800, 400, image::Rgba([10, 20, 30, 255]));
        let small_full = Arc::new(RenderImage::new([image::Frame::new(small_buf)]));
        let same = build_decoded_images(Arc::clone(&small_full), Some((1000, 800)));
        assert!(Arc::ptr_eq(&same.preview, &same.full));
    }

    #[gpui_kit::test]
    fn doc_sequence_state_defers_adjacent_prewarm_until_current_page_settles(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut png_bytes = Vec::new();
        let buffer = image::RgbaImage::from_pixel(4, 4, image::Rgba([0x11, 0x22, 0x33, 0xff]));
        image::DynamicImage::ImageRgba8(buffer)
            .write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .expect("编码测试 PNG");
        let shared = Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes));
        let p1 = PathBuf::from("/tmp/evidence/p1.png");
        let p2 = PathBuf::from("/tmp/evidence/p2.png");

        let state = cx.update(|cx| {
            let img = Arc::clone(&shared);
            let state = DocSequenceState::new(
                vec![
                    DocFile {
                        name: SharedString::from("p1.png"),
                        path: p1.clone(),
                        markdown: SharedString::from("![p1](p1.png)"),
                        kind: SharedString::from("图片"),
                        updated: SharedString::from("2026-12-30 14:00"),
                        size: SharedString::from("1 KB"),
                        related: Vec::new(),
                    },
                    DocFile {
                        name: SharedString::from("p2.png"),
                        path: p2.clone(),
                        markdown: SharedString::from("![p2](p2.png)"),
                        kind: SharedString::from("图片"),
                        updated: SharedString::from("2026-12-30 14:00"),
                        size: SharedString::from("1 KB"),
                        related: Vec::new(),
                    },
                ],
                |_, _, _| {},
                move |_| Some(Arc::clone(&img)),
                cx,
            );
            state.update(cx, |dialog, cx| {
                let slots = dialog.current_render_slots(Some((1200, 800)), cx);
                assert_eq!(slots.len(), 1);
                assert!(matches!(slots[0], ImageRenderSlot::Loading));
                assert!(
                    !dialog.rendered_images.contains(&p2),
                    "当前页尚未解码完成前不得启动相邻页预热"
                );
            });
            state
        });

        cx.run_until_parked();
        cx.update(|cx| {
            state.update(cx, |dialog, _| {
                assert!(matches!(
                    dialog.rendered_images.get(&p1),
                    Some(ImageRenderSlot::Ready(_))
                ));
                assert!(
                    matches!(
                        dialog.rendered_images.get(&p2),
                        Some(ImageRenderSlot::Ready(_))
                    ),
                    "当前页解码完成后应自动预热相邻页"
                );
            });
        });
    }
}
