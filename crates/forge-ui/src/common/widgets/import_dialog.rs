use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::sync::Arc;

use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::attachment::{Attachment, AttachmentContent, AttachmentTitle};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::description_list::{DescriptionItem, DescriptionList, DescriptionText};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputGroup, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, SharedString, Styled as _,
    TestSupportExt as _, WeakEntity, Window, div, px,
};

use super::alert::{danger_alert, warning_alert};
use super::section::segmented;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportPage {
    Skills,
    Experts,
}

impl ImportPage {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Skills => "技能",
            Self::Experts => "专家",
        }
    }

    #[must_use]
    pub fn tabs(self) -> &'static [&'static str] {
        match self {
            Self::Skills => &["URL", "文件", "文件夹"],
            Self::Experts => &["URL", "文件"],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportSpec {
    Url(String),
    File(PathBuf),
    Dir(PathBuf),
}

/// 预览视图：名称与来源形态文案由页面侧适配器（内核读面）转换后注入，
/// 本模块不触内核类型。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportPreviewView {
    pub name: String,
    pub exists: bool,
    pub shape_label: &'static str,
}

pub type PreviewAdapter =
    Arc<dyn Fn(&ImportSpec) -> Result<ImportPreviewView, String> + Send + Sync + 'static>;
type NameCheckAdapter = Arc<dyn Fn(&str) -> Result<bool, String> + 'static>;

#[derive(Clone)]
pub struct ImportDialogOptions {
    pub page: ImportPage,
    pub id_prefix: &'static str,
    pub title: &'static str,
    pub hint: &'static str,
    pub preview: PreviewAdapter,
    pub check_name: NameCheckAdapter,
}

impl std::fmt::Debug for ImportDialogOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportDialogOptions")
            .field("page", &self.page)
            .field("id_prefix", &self.id_prefix)
            .field("title", &self.title)
            .field("hint", &self.hint)
            .finish_non_exhaustive()
    }
}

/// 文件选择器的过滤构造（gpui `PathPromptOptions` 无扩展名过滤参数，允许
/// 集合落 prompt 文案）：单选；目录模式只放开 directories，文件模式按页
/// 给压缩包扩展名（专家页含 .md）。
#[must_use]
pub fn path_prompt_options(page: ImportPage, directory_mode: bool) -> PathPromptOptions {
    let extensions = match page {
        ImportPage::Skills => "zip / tar / tar.gz / tgz",
        ImportPage::Experts => ".md、zip / tar / tar.gz / tgz",
    };
    let prompt = if directory_mode {
        format!("选择{}文件夹", page.label())
    } else {
        format!("选择{}来源文件（{extensions}）", page.label())
    };
    PathPromptOptions {
        files: !directory_mode,
        directories: directory_mode,
        multiple: false,
        prompt: Some(prompt.into()),
    }
}

#[must_use]
pub fn name_is_legal(name: &str) -> bool {
    forge_agents::validate_name(name).is_ok()
}

#[must_use]
pub fn name_warning_text(name: &str) -> String {
    format!(
        "名称 `{name}` 不在合法字符集内（小写字母、数字、连字符），无法直接导入；请修改为合法名称。"
    )
}

#[must_use]
pub(super) fn overwrite_warning_text(name: &str) -> String {
    format!(
        "已存在同名条目「{name}」，继续导入将覆盖它，现有编辑内容会丢失；如需保留请先取消并另存。"
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportTab {
    Url,
    File,
    Dir,
}

impl ImportTab {
    fn index(self) -> usize {
        match self {
            Self::Url => 0,
            Self::File => 1,
            Self::Dir => 2,
        }
    }

    fn from_index(index: usize, page: ImportPage) -> Self {
        match (index, page) {
            (1, _) => Self::File,
            (2, ImportPage::Skills) => Self::Dir,
            _ => Self::Url,
        }
    }
}

pub struct ImportDialogState {
    pub page: ImportPage,
    pub tab: ImportTab,
    pub url: Entity<InputState>,
    pub target_name: Entity<InputState>,
    pub file: Option<PathBuf>,
    pub dir: Option<PathBuf>,
    pub busy: bool,
    pub error: Option<String>,
    preview: Option<Result<ImportPreviewView, String>>,
    preview_adapter: PreviewAdapter,
    check_name: NameCheckAdapter,
    last_preview_name: Option<String>,
    pending_name_sync: Option<String>,
    preview_seq: u64,
    focus_seeded: bool,
}

impl std::fmt::Debug for ImportDialogState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportDialogState")
            .field("page", &self.page)
            .field("tab", &self.tab)
            .field("file", &self.file)
            .field("dir", &self.dir)
            .field("busy", &self.busy)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl ImportDialogState {
    #[must_use]
    pub fn new(options: ImportDialogOptions, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let url = cx.new(|cx| InputState::new(window, cx).placeholder(URL_PLACEHOLDER));
            let target_name =
                cx.new(|cx| InputState::new(window, cx).placeholder("小写字母、数字、连字符"));
            let adapter_template = Arc::clone(&options.preview);
            cx.subscribe_in(
                &url,
                window,
                move |state: &mut ImportDialogState,
                      _: &Entity<InputState>,
                      event: &InputEvent,
                      _: &mut Window,
                      cx: &mut Context<ImportDialogState>| {
                    if matches!(event, InputEvent::Change) {
                        let adapter = Arc::clone(&adapter_template);
                        state.refresh_preview(&adapter, cx);
                    }
                },
            )
            .detach();
            cx.subscribe_in(
                &target_name,
                window,
                move |state: &mut ImportDialogState,
                      _: &Entity<InputState>,
                      event: &InputEvent,
                      _: &mut Window,
                      cx: &mut Context<ImportDialogState>| {
                    if matches!(event, InputEvent::Change) {
                        state.error = None;
                        cx.notify();
                    }
                },
            )
            .detach();
            let mut state = Self {
                page: options.page,
                tab: ImportTab::Url,
                url,
                target_name,
                file: None,
                dir: None,
                busy: false,
                error: None,
                preview: None,
                preview_adapter: options.preview,
                check_name: options.check_name,
                last_preview_name: None,
                pending_name_sync: None,
                preview_seq: 0,
                focus_seeded: false,
            };
            state.seed_focus(window, cx);
            state
        })
    }

    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        if busy {
            self.error = None;
        }
        cx.notify();
    }

    pub fn set_error(&mut self, message: Option<String>, cx: &mut Context<Self>) {
        self.error = message;
        cx.notify();
    }

    #[must_use]
    pub fn current_spec(&self, cx: &App) -> Option<ImportSpec> {
        match self.tab {
            ImportTab::Url => {
                let text = self.url.read(cx).value().trim().to_owned();
                if text.is_empty() {
                    None
                } else {
                    Some(ImportSpec::Url(text))
                }
            }
            ImportTab::File => self.file.clone().map(ImportSpec::File),
            ImportTab::Dir => self.dir.clone().map(ImportSpec::Dir),
        }
    }

    #[must_use]
    pub fn preview_exists(&self) -> bool {
        self.preview
            .as_ref()
            .and_then(|preview| preview.as_ref().ok())
            .is_some_and(|view| view.exists)
    }

    #[must_use]
    pub fn preview_name(&self) -> Option<String> {
        self.preview
            .as_ref()
            .and_then(|preview| preview.as_ref().ok())
            .map(|view| view.name.clone())
    }

    fn apply_preview_result(
        &mut self,
        preview: Option<Result<ImportPreviewView, String>>,
        cx: &mut Context<Self>,
    ) {
        self.preview = preview;
        let next_name = self
            .preview
            .as_ref()
            .and_then(|res| res.as_ref().ok())
            .map(|view| view.name.clone());
        if next_name != self.last_preview_name {
            self.pending_name_sync = Some(next_name.clone().unwrap_or_default());
            self.last_preview_name = next_name;
        }
        cx.notify();
    }

    fn refresh_preview(&mut self, adapter: &PreviewAdapter, cx: &mut Context<Self>) {
        self.preview_seq = self.preview_seq.wrapping_add(1);
        let seq = self.preview_seq;
        let Some(spec) = self.current_spec(cx) else {
            self.apply_preview_result(None, cx);
            return;
        };
        let adapter = Arc::clone(adapter);
        cx.spawn(async move |state, cx| {
            let result = cx.background_spawn(async move { adapter(&spec) }).await;
            let _ = state.update(cx, |state, cx| {
                if state.preview_seq != seq {
                    return;
                }
                state.apply_preview_result(Some(result), cx);
            });
        })
        .detach();
    }

    fn sync_target_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.pending_name_sync.take() {
            self.target_name
                .update(cx, |input, cx| input.set_value(name, window, cx));
        }
    }

    fn seed_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_seeded {
            return;
        }
        self.focus_seeded = true;
        let handle = self.url.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn pick(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match self.tab {
            ImportTab::File => self.file = Some(path),
            ImportTab::Dir => self.dir = Some(path),
            ImportTab::Url => {}
        }
        self.error = None;
        let adapter = Arc::clone(&self.preview_adapter);
        self.refresh_preview(&adapter, cx);
    }

    fn clear_picked(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        match self.tab {
            ImportTab::File => self.file = None,
            ImportTab::Dir => self.dir = None,
            ImportTab::Url => {}
        }
        let adapter = Arc::clone(&self.preview_adapter);
        self.refresh_preview(&adapter, cx);
    }

    fn switch_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.tab = ImportTab::from_index(index, self.page);
        self.error = None;
        let adapter = Arc::clone(&self.preview_adapter);
        self.refresh_preview(&adapter, cx);
    }
}

pub type ImportConfirm =
    Arc<dyn Fn(ImportSpec, Option<String>, bool, &mut Window, &mut App) + 'static>;

/// 打开共享导入对话框（ui-usage §2）：确认只把 [`ImportSpec`] 交还页面
/// 处理函数（run_import），本对话框不落盘、不触内核；成功关框由页面在
/// 写径完成后执行（S7 失败框不关）。
#[expect(
    clippy::too_many_lines,
    reason = "对话框骨架（段切换/输入区/预览/警告/错误/busy/footer）一体成形，拆分会散落上下文"
)]
pub fn open_import_dialog(
    options: &ImportDialogOptions,
    state: Entity<ImportDialogState>,
    on_confirm: ImportConfirm,
    window: &mut Window,
    cx: &mut App,
) {
    let id = options.id_prefix;
    let options = options.clone();
    window.open_dialog(cx, move |dialog, window, cx: &mut App| {
        let on_confirm = Arc::clone(&on_confirm);
        state.update(cx, |state, cx| {
            state.seed_focus(window, cx);
            state.sync_target_name(window, cx);
        });
        let (tab, busy, error, page, preview, check_name, target_entity) = {
            let state = state.read(cx);
            (
                state.tab,
                state.busy,
                state.error.clone(),
                state.page,
                state.preview.clone(),
                Arc::clone(&state.check_name),
                state.target_name.clone(),
            )
        };
        let source = state.read(cx).current_spec(cx);
        let source_invalid = source.is_some() && matches!(&preview, Some(Err(_)));

        let weak = state.downgrade();
        let tab_weak = weak.clone();
        let tabs = segmented(
            "import-source",
            page.tabs(),
            tab.index(),
            move |index, _, cx| {
                let _ = tab_weak.update(cx, |state, cx| state.switch_tab(*index, cx));
            },
        );

        let url_entity = state.read(cx).url.clone();
        let url_block = InputGroup::new(SharedString::from(format!("{id}-url")))
            .input(Input::new(&url_entity).w_full())
            .disabled(busy)
            .invalid(source_invalid)
            .into_any_element();
        let hint_line = div()
            .id(SharedString::from(format!("{id}-hint")))
            .test_support()
            .text_size(px(12.))
            .text_color(cx.theme().muted_foreground)
            .child(options.hint);

        let (picked, pick_label, directory_mode) = {
            let state = state.read(cx);
            match tab {
                ImportTab::Url => (None, "", false),
                ImportTab::File => (state.file.as_deref(), "选择文件…", false),
                ImportTab::Dir => (state.dir.as_deref(), "选择文件夹…", true),
            }
        };
        let source_block: AnyElement = if tab == ImportTab::Url {
            v_flex()
                .w_full()
                .gap_1()
                .child(url_block)
                .child(hint_line)
                .into_any_element()
        } else {
            pick_block(
                &SharedString::from(format!("{id}-pick")),
                pick_label,
                picked,
                directory_mode,
                busy,
                weak.clone(),
            )
            .into_any_element()
        };

        let mut body = v_flex().p_4().gap_2().child(tabs).child(source_block);
        let mut can_confirm = source.is_some() && !source_invalid;
        let mut confirm_target_name: Option<String> = None;
        let mut confirm_overwrite = false;
        match preview {
            Some(Ok(item)) => {
                let initial_check = check_name(&item.name);
                let show_rename = initial_check != Ok(false);
                let effective_name = if show_rename {
                    target_entity.read(cx).value().trim().to_owned()
                } else {
                    item.name.clone()
                };
                let effective_check = if show_rename {
                    check_name(&effective_name)
                } else {
                    initial_check
                };
                body = body.child(preview_block(&item.name, item.shape_label, cx));
                if show_rename {
                    let rename_invalid = effective_check.is_err();
                    body = body.child(
                        v_flex()
                            .w_full()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(cx.theme().muted_foreground)
                                    .child("目标名称（可当场改名）"),
                            )
                            .child(
                                InputGroup::new(SharedString::from(format!("{id}-target-name")))
                                    .input(Input::new(&target_entity).w_full())
                                    .disabled(busy)
                                    .invalid(rename_invalid),
                            ),
                    );
                }
                match effective_check {
                    Ok(false) => {
                        if show_rename && effective_name != item.name {
                            confirm_target_name = Some(effective_name);
                        }
                    }
                    Ok(true) => {
                        confirm_overwrite = true;
                        if show_rename && effective_name != item.name {
                            confirm_target_name = Some(effective_name.clone());
                        }
                        body = body.child(warning_alert(
                            SharedString::from(format!("{id}-overwrite-warning")),
                            overwrite_warning_text(&effective_name),
                        ));
                    }
                    Err(message) => {
                        can_confirm = false;
                        body = body.child(warning_alert(
                            SharedString::from(format!("{id}-name-warning")),
                            message,
                        ));
                    }
                }
            }
            Some(Err(message)) => {
                body = body.child(danger_alert(
                    SharedString::from(format!("{id}-preview-error")),
                    message,
                ));
            }
            None => {}
        }
        if busy {
            body = body.child(
                h_flex()
                    .id(SharedString::from(format!("{id}-busy")))
                    .test_support()
                    .items_center()
                    .gap_2()
                    .child(Spinner::new().small())
                    .child(div().text_size(px(12.)).child("正在导入…")),
            );
        }
        if let Some(message) = error {
            body = body.child(danger_alert(
                SharedString::from(format!("{id}-error")),
                message,
            ));
        }

        let confirm_state = state.clone();
        let footer = DialogFooter::new()
            .gap_2()
            .child(
                Button::new(SharedString::from(format!("{id}-cancel")))
                    .small()
                    .label("取消")
                    .disabled(busy)
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(gpui_kit::base::actions::Cancel), cx);
                    }),
            )
            .child(
                Button::new(SharedString::from(format!("{id}-confirm")))
                    .small()
                    .primary()
                    .label("确认")
                    .disabled(busy || !can_confirm)
                    .on_click(move |_, window, cx| {
                        let Some(spec) = confirm_state.read(cx).current_spec(cx) else {
                            return;
                        };
                        if confirm_state.read(cx).busy {
                            return;
                        }
                        on_confirm(
                            spec,
                            confirm_target_name.clone(),
                            confirm_overwrite,
                            window,
                            cx,
                        );
                    }),
            );

        crate::common::widgets::dialog::shell_dialog(
            dialog
                .w(px(560.))
                .title(options.title)
                .keyboard(!busy)
                .close_button(!busy)
                .overlay_closable(!busy)
                .child(body)
                .footer(footer),
            cx,
        )
    });
}

const URL_PLACEHOLDER: &str = "Git 仓库地址、压缩包下载链接，或仓库内子目录路径";

fn preview_block(name: &str, shape_label: &'static str, cx: &App) -> AnyElement {
    let mono = cx.theme().mono_font_family.clone();
    let name_value = div()
        .id("import-preview-name")
        .test_support()
        .test_text(name.to_owned())
        .font_family(mono)
        .child(name.to_owned());
    let shape_value = div()
        .id("import-preview-shape")
        .test_support()
        .test_text(shape_label)
        .child(shape_label);
    DescriptionList::horizontal()
        .bordered(false)
        .columns(1)
        .label_width(px(72.))
        .child(
            DescriptionItem::new(DescriptionText::AnyElement(
                div().child("名称").into_any_element(),
            ))
            .value(DescriptionText::AnyElement(name_value.into_any_element())),
        )
        .child(
            DescriptionItem::new(DescriptionText::AnyElement(
                div().child("来源形态").into_any_element(),
            ))
            .value(DescriptionText::AnyElement(shape_value.into_any_element())),
        )
        .into_any_element()
}

fn pick_block(
    id: &SharedString,
    label: &'static str,
    picked: Option<&Path>,
    directory_mode: bool,
    busy: bool,
    weak: WeakEntity<ImportDialogState>,
) -> impl IntoElement {
    let display = picked.map(|path| picked_display(path, directory_mode));
    let full_path = picked.map(|path| path.display().to_string());
    let pick_id = SharedString::from(format!("{id}-button"));
    let attachment = display.map(|title| {
        Attachment::new()
            .id(SharedString::from(format!("{id}-attachment")))
            .content(AttachmentContent::new().title(AttachmentTitle::new(title)))
            .tooltip(full_path.unwrap_or_default())
            .on_remove({
                let weak = weak.clone();
                move |_, _, cx| {
                    let _ = weak.update(cx, ImportDialogState::clear_picked);
                }
            })
    });
    v_flex()
        .w_full()
        .gap_1()
        .child(
            Button::new(pick_id)
                .small()
                .label(label)
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    let weak = weak.clone();
                    let receiver =
                        cx.prompt_for_paths(prompt_options_for(&weak, cx, directory_mode));
                    cx.spawn(async move |cx| {
                        let Ok(Ok(Some(mut paths))) = receiver.await else {
                            return;
                        };
                        let Some(path) = paths.drain(..).next() else {
                            return;
                        };
                        let _ = weak.update(cx, |state, cx| state.pick(path, cx));
                    })
                    .detach();
                }),
        )
        .children(attachment)
}

fn prompt_options_for(
    weak: &WeakEntity<ImportDialogState>,
    cx: &App,
    directory_mode: bool,
) -> PathPromptOptions {
    let page = weak
        .upgrade()
        .map_or(ImportPage::Skills, |state| state.read(cx).page);
    path_prompt_options(page, directory_mode)
}

fn picked_display(path: &Path, directory_mode: bool) -> String {
    let Some(last) = path.file_name().and_then(|name| name.to_str()) else {
        return path.display().to_string();
    };
    if directory_mode {
        return format!("…{MAIN_SEPARATOR}{last}");
    }
    let head = path
        .components()
        .next()
        .map_or_else(String::new, |component| {
            component.as_os_str().to_string_lossy().to_string()
        });
    if head == last {
        return last.to_owned();
    }
    format!("{head}…{MAIN_SEPARATOR}{last}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_options_match_page_filters() {
        let skills_file = path_prompt_options(ImportPage::Skills, false);
        assert!(skills_file.files);
        assert!(!skills_file.directories);
        assert!(!skills_file.multiple);
        let skills_prompt = skills_file.prompt.unwrap_or_default().to_string();
        assert!(skills_prompt.contains("技能"));
        assert!(skills_prompt.contains("zip / tar / tar.gz / tgz"));
        assert!(!skills_prompt.contains(".md"));

        let experts_file = path_prompt_options(ImportPage::Experts, false);
        assert!(experts_file.files);
        assert!(!experts_file.directories);
        let experts_prompt = experts_file.prompt.unwrap_or_default().to_string();
        assert!(experts_prompt.contains(".md"));
        assert!(experts_prompt.contains("zip / tar / tar.gz / tgz"));

        let dir_mode = path_prompt_options(ImportPage::Skills, true);
        assert!(dir_mode.directories);
        assert!(!dir_mode.files);
        assert!(!dir_mode.multiple);
        assert!(dir_mode.prompt.unwrap_or_default().contains("文件夹"));
    }

    #[test]
    fn expert_page_drops_dir_tab() {
        assert_eq!(ImportPage::Skills.tabs().len(), 3);
        assert_eq!(ImportPage::Experts.tabs().len(), 2);
        assert!(!ImportPage::Experts.tabs().contains(&"文件夹"));
        assert_eq!(
            ImportTab::from_index(2, ImportPage::Experts),
            ImportTab::Url
        );
        assert_eq!(ImportTab::from_index(2, ImportPage::Skills), ImportTab::Dir);
    }

    #[test]
    fn name_legality_follows_spec_charset() {
        assert!(name_is_legal("my-skill"));
        assert!(name_is_legal("skill2"));
        assert!(!name_is_legal(""));
        assert!(!name_is_legal("My_Skill"));
        assert!(!name_is_legal("技能"));
        assert!(!name_is_legal("a b"));

        let warning = name_warning_text("My_Skill");
        assert!(warning.contains("My_Skill"));
        assert!(warning.contains("无法直接导入"));
        assert!(warning.contains("小写字母、数字、连字符"));

        let overwrite = overwrite_warning_text("dup");
        assert!(overwrite.contains("dup"));
        assert!(overwrite.contains("覆盖"));
        assert!(overwrite.contains("编辑内容会丢失"));
    }

    #[test]
    fn picked_display_truncates_middle_and_dir_shows_last_segment() {
        #[cfg(windows)]
        {
            let file = Path::new("C:\\work\\repo\\dist\\my-skill.tar.gz");
            assert_eq!(picked_display(file, false), "C:…\\my-skill.tar.gz");
            let dir = Path::new("D:\\work\\my-skill");
            assert_eq!(picked_display(dir, true), "…\\my-skill");
        }
        #[cfg(not(windows))]
        {
            let file = Path::new("/work/repo/dist/my-skill.tar.gz");
            assert_eq!(picked_display(file, false), "/…/my-skill.tar.gz");
            let dir = Path::new("/work/my-skill");
            assert_eq!(picked_display(dir, true), "…/my-skill");
        }
        assert_eq!(
            picked_display(Path::new("relative.md"), false),
            "relative.md"
        );
    }

    #[test]
    fn url_tab_index_is_default() {
        assert_eq!(ImportTab::Url.index(), 0);
        assert_eq!(ImportTab::File.index(), 1);
        assert_eq!(ImportTab::Dir.index(), 2);
    }
}
