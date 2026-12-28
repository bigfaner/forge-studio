use std::path::PathBuf;

use forge_infra::forge_home::settings::{self, StudioSettings};
use forge_infra::ports::{EnvProbe as _, SystemProbe};
#[cfg(target_os = "macos")]
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::v_flex;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, ThemeMode, h_flex};
use gpui_kit::component::{Disableable as _, WindowExt as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, TestSupportExt as _, Window, div, px,
};

#[cfg(target_os = "macos")]
use forge_infra::forge_home::zshrc::{self, ZshrcError};
#[cfg(target_os = "macos")]
use gpui_kit::Task;

use crate::DEFAULT_WINDOW_SIZE;
use crate::Studio;
use crate::catalog;
use crate::common::widgets::{copy_button, kv_row_w, section_block};
use crate::pages::{NavEvent, PageSeed};
use crate::shell_counts::ShellStatus;
use crate::studio_read::studio_forge_root;

const PATH_PLACEHOLDER: &str = "留空则自动探测";
const PATH_ROW_LABEL: &str = "将 Forge CLI 加入 PATH";
const PATH_LINE_ID: &str = "settings-path-line";
const PATH_ERROR_ID: &str = "settings-forge-cli-path-error";
const PATH_ERROR_NOT_FOUND: &str = "路径不存在";
const PATH_ERROR_NOT_ABSOLUTE: &str = "请填绝对路径";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathError {
    NotFound,
    NotAbsolute,
}

impl PathError {
    fn text(self) -> &'static str {
        match self {
            Self::NotFound => PATH_ERROR_NOT_FOUND,
            Self::NotAbsolute => PATH_ERROR_NOT_ABSOLUTE,
        }
    }
}

#[derive(Debug, Default)]
struct PathCheck {
    seq: u64,
    in_flight: Option<u64>,
    error: Option<PathError>,
}

impl PathCheck {
    fn settle(&mut self, error: Option<PathError>) {
        self.in_flight = None;
        self.error = error;
    }

    fn settle_unless_stale(&mut self, seq: u64, error: Option<PathError>) {
        if self.seq == seq {
            self.settle(error);
        }
    }

    fn is_settled_valid(&self) -> bool {
        self.in_flight.is_none() && self.error.is_none()
    }
}

#[cfg(target_os = "macos")]
pub use zshrc_toggle::ZshrcHomeOverride;

#[cfg(target_os = "macos")]
pub(crate) mod zshrc_toggle {
    use std::path::{Path, PathBuf};

    use forge_infra::forge_home::zshrc::{self, ZshrcError};
    use forge_infra::ports::{EnvProbe, SystemProbe};
    use gpui_kit::component::switch::Switch;
    use gpui_kit::component::{Disableable as _, Sizable as _, h_flex};
    use gpui_kit::{
        AnyElement, App, ElementId, IntoElement, ParentElement as _, SharedString, Styled as _,
        Window,
    };

    use super::PATH_ROW_LABEL;

    pub(crate) const TOGGLE_ID: &str = "settings-path-toggle";

    /// 测试注入的 HOME：全局在场时覆盖 `SystemProbe` 的 HOME，内部 `None` 表示 HOME 缺席。
    #[derive(Debug)]
    pub struct ZshrcHomeOverride(pub Option<PathBuf>);
    impl gpui_kit::Global for ZshrcHomeOverride {}

    #[derive(Debug, Clone)]
    enum Home {
        System,
        At(PathBuf),
        Missing,
    }

    #[derive(Debug)]
    pub(crate) struct ZshrcProbe(Home);

    pub(crate) fn zshrc_probe(cx: &App) -> ZshrcProbe {
        let home = match cx.try_global::<ZshrcHomeOverride>() {
            Some(override_home) => match override_home.0.clone() {
                Some(home) => Home::At(home),
                None => Home::Missing,
            },
            None => Home::System,
        };
        ZshrcProbe(home)
    }

    impl EnvProbe for ZshrcProbe {
        fn env_var(&self, name: &str) -> Option<String> {
            match (&self.0, name) {
                (Home::At(home), "HOME") => Some(home.display().to_string()),
                (Home::Missing, "HOME") => None,
                _ => SystemProbe.env_var(name),
            }
        }

        fn path_exists(&self, path: &Path) -> bool {
            SystemProbe.path_exists(path)
        }

        fn cwd(&self) -> PathBuf {
            SystemProbe.cwd()
        }
    }

    pub(crate) fn write(
        probe: &impl EnvProbe,
        forge_root: &Path,
        enable: bool,
    ) -> Result<(), ZshrcError> {
        if enable {
            zshrc::enable(probe, forge_root)
        } else {
            zshrc::disable(probe)
        }
    }

    pub(crate) fn read_error_text(error: &ZshrcError) -> String {
        format!("无法读取 ~/.zshrc：{error}")
    }

    pub(crate) fn write_error_text(error: &ZshrcError) -> String {
        match error {
            ZshrcError::HomeMissing => "未找到用户主目录，无法定位 ~/.zshrc。".to_owned(),
            ZshrcError::Missing => {
                "无法写入 ~/.zshrc：文件不存在，未自动创建。可手工加入下面的行。".to_owned()
            }
            ZshrcError::ReadOnly => "无法写入 ~/.zshrc：文件只读。".to_owned(),
            ZshrcError::Symlinked => {
                "~/.zshrc 由 dotfiles 软链管理，请手工加入下面的行。".to_owned()
            }
            ZshrcError::Io(_) => format!("无法写入 ~/.zshrc：{error}"),
        }
    }

    pub(crate) fn success_text(enabled: bool) -> &'static str {
        if enabled {
            "已加入 PATH（新开终端生效）"
        } else {
            "已从 PATH 移除"
        }
    }

    pub(crate) fn toggle(
        enabled: bool,
        disabled: bool,
        on_toggle: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let switch = Switch::new(ElementId::from(SharedString::from(TOGGLE_ID)))
            .small()
            .checked(enabled)
            .disabled(disabled)
            .accessibility_label(PATH_ROW_LABEL)
            .on_click(move |checked: &bool, window, cx: &mut App| on_toggle(checked, window, cx));
        h_flex().items_center().child(switch).into_any_element()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn write_error_texts_follow_spec() {
            assert_eq!(
                write_error_text(&ZshrcError::HomeMissing),
                "未找到用户主目录，无法定位 ~/.zshrc。"
            );
            assert_eq!(
                write_error_text(&ZshrcError::Missing),
                "无法写入 ~/.zshrc：文件不存在，未自动创建。可手工加入下面的行。"
            );
            assert_eq!(
                write_error_text(&ZshrcError::ReadOnly),
                "无法写入 ~/.zshrc：文件只读。"
            );
            assert_eq!(
                write_error_text(&ZshrcError::Symlinked),
                "~/.zshrc 由 dotfiles 软链管理，请手工加入下面的行。"
            );
        }

        #[test]
        fn success_texts_follow_spec() {
            assert_eq!(success_text(true), "已加入 PATH（新开终端生效）");
            assert_eq!(success_text(false), "已从 PATH 移除");
        }
    }
}

/// 手抄行值列：`command_row` 同构（等宽 12px + 复制按钮、单行省略、tooltip 全文）。
fn path_line_value(cx: &App, command: &str) -> AnyElement {
    let theme = cx.theme();
    let full_command = command.to_string();
    let value = h_flex()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(
            div()
                .id(ElementId::from(SharedString::from(format!(
                    "{PATH_LINE_ID}-value"
                ))))
                .test_support()
                .flex_1()
                .min_w_0()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(12.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .tooltip(move |window, cx| {
                    Tooltip::new(SharedString::from(full_command.clone())).build(window, cx)
                })
                .child(command.to_string()),
        )
        .child(
            div()
                .flex_shrink_0()
                .child(copy_button(PATH_LINE_ID, command.to_string())),
        );
    value.into_any_element()
}

#[must_use]
pub fn windows_path_command(forge_root: &std::path::Path) -> String {
    format!("setx PATH \"%PATH%;{}\\bin\"", forge_root.display())
}

#[must_use]
pub fn linux_path_command(forge_root: &std::path::Path) -> String {
    format!("export PATH=\"{}/bin:$PATH\"", forge_root.display())
}

#[cfg(not(target_os = "macos"))]
fn path_line_text(forge_root: &std::path::Path) -> String {
    #[cfg(windows)]
    {
        windows_path_command(forge_root)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        linux_path_command(forge_root)
    }
}

fn save_toast(restoring: bool) -> &'static str {
    if restoring {
        "已恢复自动探测"
    } else {
        "已保存 Forge CLI 路径"
    }
}

#[derive(Debug, Default)]
struct ForgeCliSnapshot {
    saved_path: Option<PathBuf>,
    effective: Option<PathBuf>,
    load_warning: Option<String>,
}

#[derive(Debug)]
pub struct SettingsPage {
    forge_root: PathBuf,
    path_input: Entity<InputState>,
    snapshot: Option<ForgeCliSnapshot>,
    saving: bool,
    path_check: PathCheck,
    _path_events: Subscription,
    #[cfg(target_os = "macos")]
    path_enabled: Option<bool>,
    #[cfg(target_os = "macos")]
    path_read_error: Option<String>,
    #[cfg(target_os = "macos")]
    path_writing: bool,
}

impl EventEmitter<NavEvent> for SettingsPage {}
impl EventEmitter<ShellStatus> for SettingsPage {}

#[must_use]
pub fn build(
    window: &mut Window,
    cx: &mut Context<Studio>,
    _seed: &PageSeed,
) -> Entity<SettingsPage> {
    let forge_root = studio_forge_root(cx);
    let path_input = cx.new(|cx| InputState::new(window, cx).placeholder(PATH_PLACEHOLDER));
    cx.new(|cx| {
        let path_events = cx.subscribe(
            &path_input,
            |page: &mut SettingsPage, _, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Change | InputEvent::Blur) {
                    return;
                }
                page.validate_path(cx);
            },
        );
        let page = SettingsPage {
            forge_root,
            path_input,
            snapshot: None,
            saving: false,
            path_check: PathCheck::default(),
            _path_events: path_events,
            #[cfg(target_os = "macos")]
            path_enabled: None,
            #[cfg(target_os = "macos")]
            path_read_error: None,
            #[cfg(target_os = "macos")]
            path_writing: false,
        };
        page.load_forge_cli(cx);
        page
    })
}

impl SettingsPage {
    #[must_use]
    pub fn path_input_value(&self, cx: &App) -> String {
        self.path_input.read(cx).value().to_string()
    }

    pub fn set_path_input(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.path_input
            .update(cx, |input, cx| input.set_value(text, window, cx));
        self.validate_path(cx);
        window.refresh();
        cx.notify();
    }

    /// 当前显示的校验错误；`None` 表示输入为空或已通过校验。
    #[must_use]
    pub fn path_error(&self) -> Option<&'static str> {
        self.path_check.error.map(PathError::text)
    }

    #[must_use]
    pub fn save_enabled(&self) -> bool {
        self.snapshot.is_some() && !self.saving && self.path_check.is_settled_valid()
    }

    fn validate_path(&mut self, cx: &mut Context<Self>) {
        let raw = self.path_input.read(cx).value().trim().to_owned();
        self.path_check.seq += 1;
        let seq = self.path_check.seq;
        let error = match PathBuf::from(&raw) {
            path if !path.is_absolute() => (!raw.is_empty()).then_some(PathError::NotAbsolute),
            path => {
                self.path_check.in_flight = Some(seq);
                cx.notify();
                cx.spawn(async move |page, cx| {
                    let exists = cx
                        .background_spawn(async move { SystemProbe.path_exists(&path) })
                        .await;
                    let _ = page.update(cx, |page, cx| {
                        page.path_check
                            .settle_unless_stale(seq, (!exists).then_some(PathError::NotFound));
                        cx.notify();
                    });
                })
                .detach();
                return;
            }
        };
        self.path_check.settle(error);
        cx.notify();
    }

    #[must_use]
    pub fn forge_cli_ready(&self) -> bool {
        self.snapshot.is_some()
    }

    fn effective_path(&self) -> Option<&std::path::Path> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.effective.as_deref())
    }

    #[must_use]
    pub fn effective_path_label(&self) -> String {
        let effective = self
            .effective_path()
            .map_or_else(|| "未找到".to_owned(), |path| path.display().to_string());
        format!("当前生效：{effective}")
    }

    fn load_forge_cli(&self, cx: &mut Context<Self>) {
        let forge_root = self.forge_root.clone();
        #[cfg(target_os = "macos")]
        let zshrc = Self::zshrc_read(cx);
        cx.spawn(async move |page, cx| {
            let snapshot = cx
                .background_spawn(async move {
                    let (settings, load_warning) = settings::load(&forge_root);
                    ForgeCliSnapshot {
                        saved_path: settings.forge_cli_path,
                        effective: catalog::forge_cli_location(&forge_root)
                            .map(|location| location.path),
                        load_warning,
                    }
                })
                .await;
            #[cfg(target_os = "macos")]
            let zshrc = zshrc.await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.snapshot = Some(snapshot);
                page.sync_path_input(window, cx);
                page.validate_path(cx);
                #[cfg(target_os = "macos")]
                page.apply_zshrc_read(zshrc);
                cx.notify();
            });
        })
        .detach();
    }

    /// 开关显示态：装配读未返回时为 `None`（渲染为关并禁用）。
    #[cfg(target_os = "macos")]
    #[must_use]
    pub fn path_enabled(&self) -> Option<bool> {
        self.path_enabled
    }

    #[cfg(target_os = "macos")]
    #[must_use]
    pub fn path_busy(&self) -> bool {
        self.path_writing
    }

    #[cfg(target_os = "macos")]
    fn zshrc_read(cx: &mut Context<Self>) -> Task<Result<bool, ZshrcError>> {
        let probe = zshrc_toggle::zshrc_probe(cx);
        cx.background_spawn(async move { zshrc::is_enabled(&probe) })
    }

    #[cfg(target_os = "macos")]
    fn apply_zshrc_read(&mut self, result: Result<bool, ZshrcError>) {
        self.path_writing = false;
        match result {
            Ok(enabled) => {
                self.path_enabled = Some(enabled);
                self.path_read_error = None;
            }
            Err(error) => {
                self.path_enabled = None;
                self.path_read_error = Some(zshrc_toggle::read_error_text(&error));
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn set_path_enabled(&mut self, enable: bool, cx: &mut Context<Self>) {
        if self.path_writing || self.snapshot.is_none() || self.path_enabled.is_none() {
            return;
        }
        self.path_writing = true;
        cx.notify();
        let probe = zshrc_toggle::zshrc_probe(cx);
        let forge_root = self.forge_root.clone();
        cx.spawn(async move |page, cx| {
            let written = cx
                .background_spawn(async move { zshrc_toggle::write(&probe, &forge_root, enable) })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.path_writing = false;
                match written {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(zshrc_toggle::success_text(enable)),
                            cx,
                        );
                        Self::reload_zshrc(cx);
                    }
                    Err(error) => {
                        window.push_notification(
                            Notification::error(zshrc_toggle::write_error_text(&error))
                                .autohide(false),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(target_os = "macos")]
    fn reload_zshrc(cx: &mut Context<Self>) {
        let zshrc = Self::zshrc_read(cx);
        cx.spawn(async move |page, cx| {
            let result = zshrc.await;
            let _ = page.update_in(cx, |page, _, cx| {
                page.apply_zshrc_read(result);
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_path_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.saved_path.as_deref())
            .map_or_else(String::new, |path| path.display().to_string());
        self.path_input.update(cx, |input, cx| {
            input.set_value(text.as_str(), window, cx);
        });
        window.refresh();
        cx.notify();
    }

    fn save_forge_cli_path(&mut self, cx: &mut Context<Self>) {
        if !self.save_enabled() {
            return;
        }
        let raw = self.path_input.read(cx).value().to_string();
        let next_path = (!raw.trim().is_empty()).then(|| PathBuf::from(raw.trim()));
        let restoring = next_path.is_none();
        self.saving = true;
        cx.notify();
        let forge_root = self.forge_root.clone();
        let settings = StudioSettings {
            forge_cli_path: next_path.clone(),
        };
        let check_path = next_path.clone();
        cx.spawn(async move |page, cx| {
            enum SaveOutcome {
                Saved(Option<PathBuf>),
                PathMissing,
                StoreFailed(std::io::Error),
            }
            let outcome = cx
                .background_spawn(async move {
                    if let Some(path) = &check_path
                        && !SystemProbe.path_exists(path)
                    {
                        return SaveOutcome::PathMissing;
                    }
                    match settings::store(&forge_root, &settings) {
                        Ok(()) => SaveOutcome::Saved(
                            catalog::forge_cli_location(&forge_root).map(|location| location.path),
                        ),
                        Err(error) => SaveOutcome::StoreFailed(error),
                    }
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.saving = false;
                match outcome {
                    SaveOutcome::Saved(effective) => {
                        page.finish_save(Ok(effective), next_path, restoring, window, cx);
                    }
                    SaveOutcome::PathMissing => {
                        page.path_check.error = Some(PathError::NotFound);
                        page.finish_save(
                            Err(std::io::Error::other(PATH_ERROR_NOT_FOUND)),
                            next_path,
                            restoring,
                            window,
                            cx,
                        );
                    }
                    SaveOutcome::StoreFailed(error) => {
                        page.finish_save(Err(error), next_path, restoring, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_save(
        &mut self,
        saved: std::io::Result<Option<PathBuf>>,
        next_path: Option<PathBuf>,
        restoring: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match saved {
            Ok(effective) => {
                self.snapshot = Some(ForgeCliSnapshot {
                    effective,
                    saved_path: next_path,
                    load_warning: None,
                });
                window.push_notification(Notification::success(save_toast(restoring)), cx);
                cx.emit(ShellStatus::ForgeCliChanged);
            }
            Err(error) => window.push_notification(
                Notification::error(format!("保存 Forge CLI 路径失败：{error}")).autohide(false),
                cx,
            ),
        }
    }

    fn forge_cli_body(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.snapshot.is_some();
        let mut row = h_flex()
            .w_full()
            .flex_1()
            .min_w_0()
            .gap_2()
            .items_center()
            .child(
                Input::new(&self.path_input)
                    .id("settings-forge-cli-path")
                    .small()
                    .w_full()
                    .disabled(!ready || self.saving),
            );
        if ready {
            row = row.child(
                Button::new("settings-forge-cli-save")
                    .small()
                    .primary()
                    .disabled(!self.save_enabled())
                    .label("保存")
                    .on_click(cx.listener(|page, _, _, cx| {
                        page.save_forge_cli_path(cx);
                    })),
            );
        }
        let mut body = v_flex()
            .gap(px(4.))
            .child(kv_row_w(cx, 108., "Forge CLI 可执行文件路径", row))
            .child(kv_row_w(cx, 108., "", self.path_status_value(cx)));
        if let Some(warning) = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.load_warning.as_ref())
        {
            body = body.child(kv_row_w(
                cx,
                108.,
                "",
                div()
                    .id("settings-load-warning")
                    .test_support()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(warning.clone()),
            ));
        }
        self.path_rows(cx, body)
    }

    /// 值列下一行：校验失败时为错误行（`form::Field::error` 同形），否则为「当前生效」。
    fn path_status_value(&self, cx: &App) -> AnyElement {
        let theme = cx.theme();
        if let Some(error) = self.path_check.error {
            return h_flex()
                .id(PATH_ERROR_ID)
                .test_support()
                .min_w_0()
                .gap_1()
                .text_xs()
                .text_color(theme.danger_foreground)
                .child(Icon::new(IconName::CircleX).xsmall())
                .child(div().min_w_0().child(error.text()))
                .into_any_element();
        }
        div()
            .id("settings-forge-cli-effective")
            .test_support()
            .text_size(px(12.5))
            .text_color(if self.effective_path().is_some() {
                theme.foreground
            } else {
                theme.muted_foreground
            })
            .child(self.effective_path_label())
            .into_any_element()
    }

    fn path_rows(&self, cx: &mut Context<Self>, body: Div) -> Div {
        #[cfg(target_os = "macos")]
        {
            let enabled = self.path_enabled.unwrap_or(false);
            let disabled = self.path_writing || self.path_enabled.is_none();
            let on_toggle = cx.listener(|page, checked: &bool, _, cx| {
                page.set_path_enabled(*checked, cx);
            });
            let body = body.child(kv_row_w(
                cx,
                108.,
                PATH_ROW_LABEL,
                zshrc_toggle::toggle(enabled, disabled, move |checked, window, cx| {
                    on_toggle(checked, window, cx);
                }),
            ));
            let body = match &self.path_read_error {
                Some(error) => body.child(kv_row_w(
                    cx,
                    108.,
                    "",
                    div()
                        .id("settings-path-read-error")
                        .test_support()
                        .text_size(px(12.))
                        .text_color(cx.theme().muted_foreground)
                        .child(error.clone()),
                )),
                None => body,
            };
            body.child(kv_row_w(
                cx,
                108.,
                "",
                path_line_value(cx, &zshrc::path_line(&self.forge_root)),
            ))
        }
        #[cfg(not(target_os = "macos"))]
        {
            body.child(kv_row_w(
                cx,
                108.,
                PATH_ROW_LABEL,
                path_line_value(cx, &path_line_text(&self.forge_root)),
            ))
        }
    }
}

#[must_use]
pub fn default_window_size_label() -> String {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "默认窗口尺寸为正整数像素"
    )]
    let width = DEFAULT_WINDOW_SIZE.width.as_f32() as u32;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "默认窗口尺寸为正整数像素"
    )]
    let height = DEFAULT_WINDOW_SIZE.height.as_f32() as u32;
    format!("{width} × {height}")
}

#[must_use]
pub fn theme_label(mode: ThemeMode) -> &'static str {
    if mode.is_dark() {
        "Studio Dark"
    } else {
        "Studio Light"
    }
}

const SHORTCUTS: &[(&str, &str)] = &[
    ("⌘K", "命令面板"),
    ("⌘[ / ⌘]", "后退 / 前进"),
    ("⌘B / ⌘⇧B", "切换一级侧栏 / 切换项目左树"),
    ("Esc", "关闭当前弹窗或返回上一层"),
    ("⌘S / ⌘F", "保存 / 搜索过滤"),
];

fn mono_value(cx: &App, value: impl Into<SharedString>) -> AnyElement {
    div()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(12.5))
        .text_color(cx.theme().foreground)
        .child(value.into())
        .into_any_element()
}

fn plain_value(cx: &App, value: impl Into<SharedString>) -> AnyElement {
    div()
        .text_size(px(12.5))
        .text_color(cx.theme().foreground)
        .child(value.into())
        .into_any_element()
}

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let db_path = studio_forge_root(cx)
            .join("db")
            .join("forge")
            .join("forge.db")
            .display()
            .to_string();
        let theme_name = theme_label(theme.mode);
        let window_size = default_window_size_label();

        let env_body = v_flex()
            .gap(px(4.))
            .child(kv_row_w(cx, 108., "共享库路径", mono_value(cx, db_path)))
            .child(kv_row_w(cx, 108., "主题", plain_value(cx, theme_name)))
            .child(kv_row_w(
                cx,
                108.,
                "默认窗口尺寸",
                mono_value(cx, window_size),
            ));

        let mut shortcut_body = v_flex().gap(px(4.));
        for (keys, desc) in SHORTCUTS {
            shortcut_body = shortcut_body.child(kv_row_w(cx, 108., keys, plain_value(cx, *desc)));
        }

        let forge_cli_body = self.forge_cli_body(cx).into_any_element();
        let forge_cli_card =
            section_block(cx, "Forge CLI", div().into_any_element(), forge_cli_body);
        div()
            .id("settings-page")
            .test_support()
            .size_full()
            .min_h_0()
            .child(
                div().size_full().overflow_y_scrollbar().p(px(24.)).child(
                    v_flex()
                        .w_full()
                        .max_w(px(720.))
                        .mx_auto()
                        .gap(px(14.))
                        .child(
                            div()
                                .text_size(px(18.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child("设置"),
                        )
                        .child(forge_cli_card)
                        .child(section_block(
                            cx,
                            "存储与运行环境（只读）",
                            div().into_any_element(),
                            env_body,
                        ))
                        .child(section_block(
                            cx,
                            "快捷键速查",
                            div().into_any_element(),
                            shortcut_body,
                        )),
                ),
            )
    }
}
