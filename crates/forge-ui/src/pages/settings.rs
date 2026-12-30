use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_infra::forge_home::settings::{self, StudioSettings};
use forge_infra::forge_home::{
    ForgeCliLevel, ForgeCliLocation, ForgeDbCandidate, FoundLevel, clear_global_pointer,
    detect_forge_db_candidates, forge_db_path, global_pointer_path, preview_forge_home_root,
    read_global_pointer, write_global_pointer,
};
use forge_infra::ports::{EnvProbe, SystemProbe};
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
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, Styled as _, Subscription, TestSupportExt as _, Window, div, px,
};

#[cfg(windows)]
use forge_infra::forge_home::user_path;
#[cfg(target_os = "macos")]
use forge_infra::forge_home::zshrc::{self, ZshrcError};
#[cfg(windows)]
use forge_infra::ports::UserPathError;
#[cfg(target_os = "macos")]
use gpui_kit::Task;

use crate::DEFAULT_WINDOW_SIZE;
use crate::Studio;
use crate::catalog;
use crate::common::widgets::{copy_button, kv_row_w, section_block, warning_alert};
use crate::pages::{NavEvent, PageSeed};
use crate::shell::shortcuts::{self, Action, Platform};
use crate::shell_counts::ShellStatus;
use crate::studio_read::studio_forge_root;

const PATH_PLACEHOLDER: &str = "留空则自动探测";
const PATH_ROW_LABEL: &str = "将 Forge CLI 加入 PATH";
const PATH_LINE_ID: &str = "settings-path-line";
const PATH_ERROR_ID: &str = "settings-forge-cli-path-error";
const PATH_ERROR_NOT_FOUND: &str = "路径不存在";
const PATH_ERROR_NOT_ABSOLUTE: &str = "请填绝对路径";
const PATH_ERROR_NOT_FORGE_CLI: &str = "这不是 Forge CLI";
const FORGE_HOME_PLACEHOLDER: &str = "输入绝对路径切换，留空恢复默认定位";
const FORGE_HOME_ACTIVE_ID: &str = "settings-forge-home-active";
const FORGE_HOME_INPUT_ID: &str = "settings-forge-home-input";
const FORGE_HOME_SAVE_ID: &str = "settings-forge-home-save";
const FORGE_HOME_ERROR_ID: &str = "settings-forge-home-error";
const FORGE_HOME_STATUS_ID: &str = "settings-forge-home-status";
const FORGE_HOME_CONFLICT_ID: &str = "settings-forge-home-conflict";
const FORGE_DB_PATH_ID: &str = "settings-forge-db-path";
const FORGE_HOME_PENDING_ID: &str = "settings-forge-home-pending";
const FORGE_DB_PENDING_ID: &str = "settings-forge-db-pending";
const FORGE_HOME_PENDING_NOTE_ID: &str = "settings-forge-home-pending-note";
const CLI_BROWSE_ID: &str = "settings-forge-cli-browse";
const FORGE_HOME_BROWSE_ID: &str = "settings-forge-home-browse";
const PATH_NOTE_ID: &str = "settings-path-note";
#[cfg(any(target_os = "macos", windows))]
const PATH_READ_ERROR_ID: &str = "settings-path-read-error";
const PATH_HINT_ID: &str = "settings-path-line-hint";
const SETTINGS_KEY_WIDTH: f32 = 180.;

#[derive(Clone)]
struct SharedEnvProbe(Arc<dyn EnvProbe>);

impl std::fmt::Debug for SharedEnvProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SharedEnvProbe")
    }
}

impl EnvProbe for SharedEnvProbe {
    fn env_var(&self, name: &str) -> Option<String> {
        self.0.env_var(name)
    }

    fn path_exists(&self, path: &Path) -> bool {
        self.0.path_exists(path)
    }

    fn path_is_executable(&self, path: &Path) -> bool {
        self.0.path_is_executable(path)
    }

    fn cwd(&self) -> PathBuf {
        self.0.cwd()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ForgeHomeSnapshot {
    pointer_file: PathBuf,
    pointer_target: Option<PathBuf>,
    pointer_read_error: Option<String>,
    db_candidates: Vec<ForgeDbCandidate>,
}

fn found_level_label(level: FoundLevel) -> &'static str {
    match level {
        FoundLevel::EnvForgeHome => "FORGE_HOME 环境变量",
        FoundLevel::GlobalPointer => "全局根指针",
        FoundLevel::UserDefault => "用户默认目录",
        FoundLevel::AppData => "AppData 兼容目录",
    }
}

fn conflict_warning_text(active_db: &Path, candidates: &[ForgeDbCandidate]) -> Option<String> {
    if candidates.len() <= 1 {
        return None;
    }
    let list = candidates
        .iter()
        .map(|candidate| {
            format!(
                "{}（{}）",
                candidate.db_path.display(),
                found_level_label(candidate.level)
            )
        })
        .collect::<Vec<_>>()
        .join("；");
    Some(format!(
        "检测到本机存在 {} 个 forge.db 候选，当前正在读取：{}。全部候选：{}。可在下方切换并保存全局根指针后重启应用。",
        candidates.len(),
        active_db.display(),
        list
    ))
}

fn validate_forge_home_input(raw: &str) -> Option<PathError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || Path::new(trimmed).is_absolute() {
        None
    } else {
        Some(PathError::NotAbsolute)
    }
}

fn load_forge_home_snapshot(probe: &impl EnvProbe) -> ForgeHomeSnapshot {
    let pointer_file = global_pointer_path(probe);
    let (pointer_target, pointer_read_error) = match read_global_pointer(probe) {
        Ok(target) => (target, None),
        Err(error) => (None, Some(error.to_string())),
    };
    let db_candidates = detect_forge_db_candidates(probe);
    ForgeHomeSnapshot {
        pointer_file,
        pointer_target,
        pointer_read_error,
        db_candidates,
    }
}

fn save_forge_home_pointer(probe: &impl EnvProbe, target: Option<&Path>) -> std::io::Result<()> {
    match target {
        Some(path) => write_global_pointer(probe, path),
        None => clear_global_pointer(probe),
    }
}

fn forge_home_save_toast(clearing: bool) -> &'static str {
    if clearing {
        "已清除 forge_home 全局根指针，重启应用后恢复默认定位"
    } else {
        "已切换 forge_home 全局根指针，重启应用后生效"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathError {
    NotFound,
    NotAbsolute,
    InvalidCli,
}

impl PathError {
    fn text(self) -> &'static str {
        match self {
            Self::NotFound => PATH_ERROR_NOT_FOUND,
            Self::NotAbsolute => PATH_ERROR_NOT_ABSOLUTE,
            Self::InvalidCli => PATH_ERROR_NOT_FORGE_CLI,
        }
    }
}

fn check_cli_path(path: &Path) -> Option<PathError> {
    if !SystemProbe.path_exists(path) {
        return Some(PathError::NotFound);
    }
    if !forge_infra::forge_home::validate_explicit(Some(path), &SystemProbe) {
        return Some(PathError::InvalidCli);
    }
    None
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

#[cfg(windows)]
pub use user_path_toggle::UserPathStoreOverride;
#[cfg(target_os = "macos")]
pub use zshrc_toggle::ZshrcHomeOverride;

/// 「加入 PATH」开关的共用件：开关元素与成功文案；后端按平台（macOS 写 ~/.zshrc，Windows 写用户 PATH）。
#[cfg(any(target_os = "macos", windows))]
mod path_toggle {
    use gpui_kit::component::switch::Switch;
    use gpui_kit::component::{Disableable as _, Sizable as _, h_flex};
    use gpui_kit::{
        AnyElement, App, ElementId, IntoElement, ParentElement as _, SharedString, Styled as _,
        Window,
    };

    use super::PATH_ROW_LABEL;

    pub(crate) const TOGGLE_ID: &str = "settings-path-toggle";

    pub(crate) fn success_text(enabled: bool) -> &'static str {
        if enabled {
            enabled_text()
        } else {
            "已从 PATH 移除"
        }
    }

    #[cfg(target_os = "macos")]
    fn enabled_text() -> &'static str {
        "已加入 PATH（新开终端生效）"
    }

    #[cfg(windows)]
    fn enabled_text() -> &'static str {
        "已加入用户 PATH（重新登录后生效）"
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
        fn success_texts_follow_spec() {
            #[cfg(target_os = "macos")]
            assert_eq!(success_text(true), "已加入 PATH（新开终端生效）");
            #[cfg(windows)]
            assert_eq!(success_text(true), "已加入用户 PATH（重新登录后生效）");
            assert_eq!(success_text(false), "已从 PATH 移除");
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod zshrc_toggle {
    use std::path::{Path, PathBuf};

    use forge_infra::forge_home::zshrc::{self, ZshrcError};
    use forge_infra::ports::{EnvProbe, SystemProbe};
    use gpui_kit::App;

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
        cli_dir: &Path,
        enable: bool,
    ) -> Result<(), ZshrcError> {
        if enable {
            zshrc::enable(probe, cli_dir)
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
    }
}

/// Windows 侧开关后端：读写当前用户 PATH（`HKCU\Environment\Path`），其余条目原样保留。
#[cfg(windows)]
pub(crate) mod user_path_toggle {
    use std::path::Path;
    use std::sync::Arc;

    use forge_infra::forge_home::user_path::{self, RegistryUserPath};
    use forge_infra::ports::{UserPathError, UserPathStore};
    use gpui_kit::App;

    /// 测试注入的用户 PATH 存储：全局在场时替代注册表。
    #[derive(Debug)]
    pub struct UserPathStoreOverride(pub Arc<dyn UserPathStore>);
    impl gpui_kit::Global for UserPathStoreOverride {}

    pub(crate) fn store(cx: &App) -> Arc<dyn UserPathStore> {
        match cx.try_global::<UserPathStoreOverride>() {
            Some(override_store) => Arc::clone(&override_store.0),
            None => Arc::new(RegistryUserPath::user_environment()),
        }
    }

    pub(crate) fn write(
        store: &(impl UserPathStore + ?Sized),
        cli_dir: &Path,
        enable: bool,
    ) -> Result<(), UserPathError> {
        if enable {
            user_path::enable(store, cli_dir)
        } else {
            user_path::disable(store, cli_dir)
        }
    }

    pub(crate) fn read_error_text(error: &UserPathError) -> String {
        format!("无法读取用户 PATH：{error}")
    }

    pub(crate) fn write_error_text(error: &UserPathError) -> String {
        format!("无法写入用户 PATH：{error}。可手工执行下方命令。")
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

/// `cli_dir` 是生效 Forge CLI 所在目录（不是 forge 根）。
#[must_use]
pub fn windows_path_command(cli_dir: &Path) -> String {
    let dir = cli_dir.display().to_string().replace('\'', "''");
    format!(
        "[Environment]::SetEnvironmentVariable('Path', [Environment]::GetEnvironmentVariable('Path','User') + ';{dir}', 'User')"
    )
}

#[must_use]
pub fn linux_path_command(cli_dir: &Path) -> String {
    format!("export PATH=\"{}:$PATH\"", cli_dir.display())
}

/// 手抄行下方的终端提示：命令只在写明的终端里成立。
#[must_use]
pub fn path_line_hint() -> Option<&'static str> {
    #[cfg(windows)]
    {
        Some("在 PowerShell 中执行，新开终端后生效")
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Some("仅对当前 shell 生效；永久生效请写入 shell 配置（如 ~/.bashrc、~/.zshrc）")
    }
    #[cfg(target_os = "macos")]
    {
        None
    }
}

#[cfg(not(target_os = "macos"))]
fn path_line_text(cli_dir: &Path) -> String {
    #[cfg(windows)]
    {
        windows_path_command(cli_dir)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        linux_path_command(cli_dir)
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
    effective: Option<ForgeCliLocation>,
    load_warning: Option<String>,
}

#[derive(Debug)]
pub struct SettingsPage {
    forge_root: PathBuf,
    env_probe: SharedEnvProbe,
    path_input: Entity<InputState>,
    snapshot: Option<ForgeCliSnapshot>,
    saving: bool,
    path_check: PathCheck,
    _path_events: Subscription,
    forge_home_input: Entity<InputState>,
    forge_home_snapshot: Option<ForgeHomeSnapshot>,
    forge_home_saving: bool,
    forge_home_error: Option<PathError>,
    pending_forge_home: Option<PathBuf>,
    _forge_home_events: Subscription,
    #[cfg(any(target_os = "macos", windows))]
    path_enabled: Option<bool>,
    #[cfg(any(target_os = "macos", windows))]
    path_read_error: Option<String>,
    #[cfg(any(target_os = "macos", windows))]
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
    SettingsPage::with_probe(forge_root, Arc::new(SystemProbe), window, cx)
}

impl SettingsPage {
    /// 以注入的环境探针装配（测试隔离 HOME / 环境变量；生产走 uild）。
    #[must_use]
    pub fn with_probe(
        forge_root: PathBuf,
        probe: Arc<dyn EnvProbe>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let path_input = cx.new(|cx| InputState::new(window, cx).placeholder(PATH_PLACEHOLDER));
        let forge_home_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(FORGE_HOME_PLACEHOLDER));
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
            let forge_home_events = cx.subscribe(
                &forge_home_input,
                |page: &mut SettingsPage, _, event: &InputEvent, cx| {
                    if !matches!(event, InputEvent::Change | InputEvent::Blur) {
                        return;
                    }
                    page.validate_forge_home(cx);
                },
            );
            let page = SettingsPage {
                forge_root,
                env_probe: SharedEnvProbe(probe),
                path_input,
                snapshot: None,
                saving: false,
                path_check: PathCheck::default(),
                _path_events: path_events,
                forge_home_input,
                forge_home_snapshot: None,
                forge_home_saving: false,
                forge_home_error: None,
                pending_forge_home: None,
                _forge_home_events: forge_home_events,
                #[cfg(any(target_os = "macos", windows))]
                path_enabled: None,
                #[cfg(any(target_os = "macos", windows))]
                path_read_error: None,
                #[cfg(any(target_os = "macos", windows))]
                path_writing: false,
            };
            page.load_forge_cli(cx);
            page.load_forge_home(cx);
            page
        })
    }

    #[must_use]
    pub fn forge_home_ready(&self) -> bool {
        self.forge_home_snapshot.is_some()
    }

    #[must_use]
    pub fn active_forge_home(&self) -> &Path {
        &self.forge_root
    }

    #[must_use]
    pub fn active_db_path(&self) -> PathBuf {
        forge_db_path(&self.forge_root)
    }

    #[must_use]
    pub fn forge_home_input_value(&self, cx: &App) -> String {
        self.forge_home_input.read(cx).value().to_string()
    }

    pub fn set_forge_home_input(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.forge_home_input
            .update(cx, |input, cx| input.set_value(text, window, cx));
        self.validate_forge_home(cx);
        window.refresh();
        cx.notify();
    }

    fn browse_forge_cli(cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 Forge CLI 可执行文件".into()),
        });
        cx.spawn(async move |page, cx| {
            let Ok(Ok(Some(mut paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.pop() else {
                return;
            };
            let _ = page.update_in(cx, |page, window, cx| {
                page.set_path_input(&path.display().to_string(), window, cx);
            });
        })
        .detach();
    }

    fn browse_forge_home(cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择数据目录".into()),
        });
        cx.spawn(async move |page, cx| {
            let Ok(Ok(Some(mut paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.pop() else {
                return;
            };
            let _ = page.update_in(cx, |page, window, cx| {
                page.set_forge_home_input(&path.display().to_string(), window, cx);
            });
        })
        .detach();
    }

    #[must_use]
    pub fn forge_home_error(&self) -> Option<&'static str> {
        self.forge_home_error.map(PathError::text)
    }

    #[must_use]
    pub fn forge_home_save_enabled(&self) -> bool {
        self.forge_home_snapshot.is_some()
            && !self.forge_home_saving
            && self.forge_home_error.is_none()
    }

    #[must_use]
    pub fn forge_home_conflict_warning(&self) -> Option<String> {
        let snapshot = self.forge_home_snapshot.as_ref()?;
        conflict_warning_text(&self.active_db_path(), &snapshot.db_candidates)
    }

    /// 保存根指针后重启将生效的数据目录；与当前根相同（或未切换）时为 None。
    #[must_use]
    pub fn pending_forge_home(&self) -> Option<&Path> {
        self.pending_forge_home.as_deref()
    }

    #[must_use]
    pub fn forge_db_candidates(&self) -> &[ForgeDbCandidate] {
        self.forge_home_snapshot
            .as_ref()
            .map_or(&[], |snapshot| snapshot.db_candidates.as_slice())
    }

    fn validate_forge_home(&mut self, cx: &mut Context<Self>) {
        let raw = self.forge_home_input.read(cx).value().to_string();
        self.forge_home_error = validate_forge_home_input(&raw);
        cx.notify();
    }

    fn load_forge_home(&self, cx: &mut Context<Self>) {
        let probe = self.env_probe.clone();
        cx.spawn(async move |page, cx| {
            let snapshot = cx
                .background_spawn(async move { load_forge_home_snapshot(&probe) })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.forge_home_snapshot = Some(snapshot);
                page.sync_forge_home_input(window, cx);
                page.validate_forge_home(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_forge_home_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self
            .forge_home_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.pointer_target.as_deref())
            .map_or_else(String::new, |path| path.display().to_string());
        self.forge_home_input.update(cx, |input, cx| {
            input.set_value(text.as_str(), window, cx);
        });
        window.refresh();
        cx.notify();
    }

    fn save_forge_home(&mut self, cx: &mut Context<Self>) {
        if !self.forge_home_save_enabled() {
            return;
        }
        let raw = self.forge_home_input.read(cx).value().to_string();
        if let Some(error) = validate_forge_home_input(&raw) {
            self.forge_home_error = Some(error);
            cx.notify();
            return;
        }
        let trimmed = raw.trim();
        let next_target = (!trimmed.is_empty()).then(|| PathBuf::from(trimmed));
        let clearing = next_target.is_none();
        self.forge_home_saving = true;
        cx.notify();
        let probe = self.env_probe.clone();
        cx.spawn(async move |page, cx| {
            let outcome = cx
                .background_spawn(async move {
                    save_forge_home_pointer(&probe, next_target.as_deref()).map(|()| {
                        (
                            load_forge_home_snapshot(&probe),
                            preview_forge_home_root(&probe),
                        )
                    })
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.forge_home_saving = false;
                match outcome {
                    Ok((snapshot, pending)) => {
                        page.pending_forge_home = (pending != page.forge_root).then_some(pending);
                        page.forge_home_snapshot = Some(snapshot);
                        page.sync_forge_home_input(window, cx);
                        page.validate_forge_home(cx);
                        window.push_notification(
                            Notification::success(forge_home_save_toast(clearing)),
                            cx,
                        );
                    }
                    Err(error) => {
                        window.push_notification(
                            Notification::error(format!("保存 forge_home 全局根指针失败：{error}"))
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

    fn forge_home_status_value(&self, cx: &App) -> AnyElement {
        let theme = cx.theme();
        if let Some(error) = self.forge_home_error {
            return h_flex()
                .id(FORGE_HOME_ERROR_ID)
                .test_support()
                .min_w_0()
                .gap_1()
                .text_xs()
                .text_color(theme.danger_foreground)
                .child(Icon::new(IconName::CircleX).xsmall())
                .child(div().min_w_0().child(error.text()))
                .into_any_element();
        }
        let text = match &self.forge_home_snapshot {
            None => "正在探测全局根指针与本地数据库…".to_owned(),
            Some(snapshot) => {
                if let Some(error) = &snapshot.pointer_read_error {
                    format!("读取全局根指针失败：{error}")
                } else if let Some(target) = &snapshot.pointer_target {
                    format!(
                        "已设置全局根指针：{}（{}）",
                        target.display(),
                        snapshot.pointer_file.display()
                    )
                } else {
                    format!(
                        "未设置全局根指针（指针文件：{}）",
                        snapshot.pointer_file.display()
                    )
                }
            }
        };
        div()
            .id(FORGE_HOME_STATUS_ID)
            .test_support()
            .text_size(px(12.))
            .text_color(theme.muted_foreground)
            .child(text)
            .into_any_element()
    }

    fn forge_home_switch_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let ready = self.forge_home_snapshot.is_some();
        let mut row = h_flex()
            .w_full()
            .flex_1()
            .min_w_0()
            .gap_2()
            .items_center()
            .child(
                Input::new(&self.forge_home_input)
                    .id(FORGE_HOME_INPUT_ID)
                    .small()
                    .w_full()
                    .disabled(!ready || self.forge_home_saving),
            );
        if ready {
            row = row
                .child(
                    Button::new(FORGE_HOME_BROWSE_ID)
                        .small()
                        .label("浏览…")
                        .disabled(self.forge_home_saving)
                        .on_click(cx.listener(|_, _, _, cx| Self::browse_forge_home(cx))),
                )
                .child(
                    Button::new(FORGE_HOME_SAVE_ID)
                        .small()
                        .primary()
                        .disabled(!self.forge_home_save_enabled())
                        .label("保存")
                        .on_click(cx.listener(|page, _, _, cx| {
                            page.save_forge_home(cx);
                        })),
                );
        }
        row.into_any_element()
    }

    fn storage_env_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let active_root = self.forge_root.display().to_string();
        let db_path = self.active_db_path().display().to_string();
        let theme_name = theme_label(theme.mode);
        let window_size = default_window_size_label();
        let switch_row = self.forge_home_switch_row(cx);

        let mut body = v_flex().gap(px(4.));
        if let Some(warning) = self.forge_home_conflict_warning() {
            body = body.child(warning_alert(FORGE_HOME_CONFLICT_ID, warning));
        }
        let mut body = body.child(kv_row_w(
            cx,
            SETTINGS_KEY_WIDTH,
            "当前数据目录",
            mono_value_with_id(cx, FORGE_HOME_ACTIVE_ID, active_root),
        ));
        if let Some(pending) = self.pending_forge_home.as_ref() {
            body = body
                .child(kv_row_w(
                    cx,
                    SETTINGS_KEY_WIDTH,
                    "",
                    pending_value(
                        cx,
                        FORGE_HOME_PENDING_ID,
                        format!("重启后生效 → {}", pending.display()),
                    ),
                ))
                .child(kv_row_w(
                    cx,
                    SETTINGS_KEY_WIDTH,
                    "",
                    pending_value(
                        cx,
                        FORGE_HOME_PENDING_NOTE_ID,
                        format!(
                            "显式 Forge CLI 路径设置存于数据目录下（{}），切换后随新根生效",
                            pending.join("studio-settings.json").display()
                        ),
                    ),
                ));
        }
        body = body
            .child(kv_row_w(cx, SETTINGS_KEY_WIDTH, "切换数据目录", switch_row))
            .child(kv_row_w(
                cx,
                SETTINGS_KEY_WIDTH,
                "",
                self.forge_home_status_value(cx),
            ))
            .child(kv_row_w(
                cx,
                SETTINGS_KEY_WIDTH,
                "共享库路径",
                mono_value_with_id(cx, FORGE_DB_PATH_ID, db_path),
            ));
        if let Some(pending) = self.pending_forge_home.as_ref() {
            body = body.child(kv_row_w(
                cx,
                SETTINGS_KEY_WIDTH,
                "",
                pending_value(
                    cx,
                    FORGE_DB_PENDING_ID,
                    format!("重启后生效 → {}", forge_db_path(pending).display()),
                ),
            ));
        }
        body.child(kv_row_w(
            cx,
            SETTINGS_KEY_WIDTH,
            "主题",
            plain_value(cx, theme_name),
        ))
        .child(kv_row_w(
            cx,
            SETTINGS_KEY_WIDTH,
            "默认窗口尺寸",
            mono_value(cx, window_size),
        ))
        .into_any_element()
    }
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
                    let error = cx
                        .background_spawn(async move { check_cli_path(&path) })
                        .await;
                    let _ = page.update(cx, |page, cx| {
                        page.path_check.settle_unless_stale(seq, error);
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

    fn effective_path(&self) -> Option<&Path> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.effective.as_ref())
            .map(|location| location.path.as_path())
    }

    /// 生效 CLI 所在目录；CLI 本就来自 PATH 时为 None（无需再加 PATH）。
    #[must_use]
    pub fn effective_cli_dir(&self) -> Option<PathBuf> {
        let location = self.snapshot.as_ref()?.effective.as_ref()?;
        (!matches!(
            location.level,
            ForgeCliLevel::ProcessPath | ForgeCliLevel::LoginShellPath
        ))
        .then(|| location.path.parent().map(Path::to_path_buf))
        .flatten()
    }

    /// 「加入 PATH」手抄行全文：指向生效 CLI 目录；无 CLI / 已在 PATH 中时为 None（改显说明）。
    #[must_use]
    pub fn path_line_command(&self) -> Option<String> {
        let cli_dir = self.effective_cli_dir()?;
        #[cfg(target_os = "macos")]
        {
            Some(zshrc::path_line(&cli_dir))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Some(path_line_text(&cli_dir))
        }
    }

    /// 「加入 PATH」手抄行的说明：无 CLI / 已在 PATH 中时给出原因而非命令。
    fn path_note(&self) -> Option<String> {
        let Some(location) = self.snapshot.as_ref().and_then(|s| s.effective.as_ref()) else {
            return Some("未找到 Forge CLI，定位后可再加入 PATH".to_owned());
        };
        matches!(
            location.level,
            ForgeCliLevel::ProcessPath | ForgeCliLevel::LoginShellPath
        )
        .then(|| format!("已在 PATH 中：{}", location.path.display()))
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
                        effective: catalog::forge_cli_location(&forge_root),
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
                #[cfg(windows)]
                page.reload_user_path(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// 开关显示态：装配读未返回时为 `None`（渲染为关并禁用）。
    #[cfg(any(target_os = "macos", windows))]
    #[must_use]
    pub fn path_enabled(&self) -> Option<bool> {
        self.path_enabled
    }

    #[cfg(any(target_os = "macos", windows))]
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
        let Some(cli_dir) = self.effective_cli_dir() else {
            return;
        };
        self.path_writing = true;
        cx.notify();
        let probe = zshrc_toggle::zshrc_probe(cx);
        cx.spawn(async move |page, cx| {
            let written = cx
                .background_spawn(async move { zshrc_toggle::write(&probe, &cli_dir, enable) })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.path_writing = false;
                match written {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(path_toggle::success_text(enable)),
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

    #[cfg(windows)]
    fn reload_user_path(&self, cx: &mut Context<Self>) {
        let store = user_path_toggle::store(cx);
        let cli_dir = self.effective_cli_dir();
        cx.spawn(async move |page, cx| {
            let result = match cli_dir {
                Some(dir) => {
                    cx.background_spawn(async move { user_path::is_enabled(&*store, &dir) })
                        .await
                }
                None => Ok(false),
            };
            let _ = page.update_in(cx, |page, _, cx| {
                page.apply_user_path_read(result);
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(windows)]
    fn apply_user_path_read(&mut self, result: Result<bool, UserPathError>) {
        self.path_writing = false;
        match result {
            Ok(enabled) => {
                self.path_enabled = Some(enabled);
                self.path_read_error = None;
            }
            Err(error) => {
                self.path_enabled = None;
                self.path_read_error = Some(user_path_toggle::read_error_text(&error));
            }
        }
    }

    #[cfg(windows)]
    fn set_path_enabled(&mut self, enable: bool, cx: &mut Context<Self>) {
        if self.path_writing || self.snapshot.is_none() || self.path_enabled.is_none() {
            return;
        }
        let Some(cli_dir) = self.effective_cli_dir() else {
            return;
        };
        self.path_writing = true;
        cx.notify();
        let store = user_path_toggle::store(cx);
        cx.spawn(async move |page, cx| {
            let written = cx
                .background_spawn(async move { user_path_toggle::write(&*store, &cli_dir, enable) })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.path_writing = false;
                match written {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(path_toggle::success_text(enable)),
                            cx,
                        );
                        page.reload_user_path(cx);
                    }
                    Err(error) => {
                        window.push_notification(
                            Notification::error(user_path_toggle::write_error_text(&error))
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
                Saved(Option<ForgeCliLocation>),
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
                        Ok(()) => SaveOutcome::Saved(catalog::forge_cli_location(&forge_root)),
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
        saved: std::io::Result<Option<ForgeCliLocation>>,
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
                Button::new(CLI_BROWSE_ID)
                    .small()
                    .label("浏览…")
                    .disabled(self.saving)
                    .on_click(cx.listener(|_, _, _, cx| Self::browse_forge_cli(cx))),
            );
        }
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
            .child(kv_row_w(
                cx,
                SETTINGS_KEY_WIDTH,
                "Forge CLI 可执行文件路径",
                row,
            ))
            .child(kv_row_w(
                cx,
                SETTINGS_KEY_WIDTH,
                "",
                self.path_status_value(cx),
            ));
        if let Some(warning) = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.load_warning.as_ref())
        {
            body = body.child(kv_row_w(
                cx,
                SETTINGS_KEY_WIDTH,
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
        if self.effective_cli_dir().is_none() {
            let note = self.path_note().unwrap_or_default();
            return body.child(kv_row_w(
                cx,
                SETTINGS_KEY_WIDTH,
                PATH_ROW_LABEL,
                path_note_value(cx, PATH_NOTE_ID, &note),
            ));
        }
        #[cfg(any(target_os = "macos", windows))]
        {
            let enabled = self.path_enabled.unwrap_or(false);
            let disabled = self.path_writing || self.path_enabled.is_none();
            let on_toggle = cx.listener(|page, checked: &bool, _, cx| {
                page.set_path_enabled(*checked, cx);
            });
            let body = body.child(kv_row_w(
                cx,
                SETTINGS_KEY_WIDTH,
                PATH_ROW_LABEL,
                path_toggle::toggle(enabled, disabled, move |checked, window, cx| {
                    on_toggle(checked, window, cx);
                }),
            ));
            let body = match &self.path_read_error {
                Some(error) => body.child(kv_row_w(
                    cx,
                    SETTINGS_KEY_WIDTH,
                    "",
                    div()
                        .id(PATH_READ_ERROR_ID)
                        .test_support()
                        .text_size(px(12.))
                        .text_color(cx.theme().muted_foreground)
                        .child(error.clone()),
                )),
                None => body,
            };
            let body = body.child(kv_row_w(
                cx,
                SETTINGS_KEY_WIDTH,
                "",
                path_line_value(cx, &self.path_line_command().unwrap_or_default()),
            ));
            #[cfg(windows)]
            let body = match path_line_hint() {
                Some(hint) => body.child(kv_row_w(
                    cx,
                    SETTINGS_KEY_WIDTH,
                    "",
                    path_note_value(cx, PATH_HINT_ID, hint),
                )),
                None => body,
            };
            body
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let body = body.child(kv_row_w(
                cx,
                SETTINGS_KEY_WIDTH,
                PATH_ROW_LABEL,
                path_line_value(cx, &self.path_line_command().unwrap_or_default()),
            ));
            match path_line_hint() {
                Some(hint) => body.child(kv_row_w(
                    cx,
                    SETTINGS_KEY_WIDTH,
                    "",
                    path_note_value(cx, PATH_HINT_ID, hint),
                )),
                None => body,
            }
        }
    }
}

/// 「加入 PATH」分组的 muted 说明行（无 CLI / 已在 PATH 中 / 终端提示）：无复制按钮。
fn path_note_value(cx: &App, id: &'static str, text: &str) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .min_w_0()
        .text_size(px(12.))
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
        .into_any_element()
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

/// 快捷键速查行：键帽按当前平台取自 shell/shortcuts 键位表（与顶栏、命令面板同源），
/// 描述按动作映射；Esc 不在键位表内，单列一行。
#[must_use]
fn shortcut_rows(platform: Platform) -> Vec<(String, &'static str)> {
    let bindings = shortcuts::bindings(platform);
    let label = |action: Action| {
        bindings
            .iter()
            .find(|binding| binding.action == action)
            .map_or_else(String::new, |binding| binding.label(platform))
    };
    vec![
        (label(Action::CommandPalette), "命令面板"),
        (
            format!("{} / {}", label(Action::Back), label(Action::Forward)),
            "后退 / 前进",
        ),
        (
            format!(
                "{} / {}",
                label(Action::ToggleLeftPanel),
                label(Action::ToggleRightPanel)
            ),
            "切换一级侧栏 / 切换项目左树",
        ),
        ("Esc".to_owned(), "关闭当前弹窗或返回上一层"),
        (
            format!("{} / {}", label(Action::Save), label(Action::Find)),
            "保存 / 搜索过滤",
        ),
    ]
}

/// 单行值：超长省略号；带 id 的值另给悬停全文。
fn mono_value(cx: &App, value: impl Into<SharedString>) -> AnyElement {
    div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(12.5))
        .text_color(cx.theme().foreground)
        .child(value.into())
        .into_any_element()
}

fn mono_value_with_id(cx: &App, id: &'static str, value: impl Into<SharedString>) -> AnyElement {
    let text = value.into();
    let label = text.clone();
    let full = text.clone();
    div()
        .id(id)
        .aria_label(label)
        .test_support()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(12.5))
        .text_color(cx.theme().foreground)
        .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
        .child(text)
        .into_any_element()
}

fn plain_value(cx: &App, value: impl Into<SharedString>) -> AnyElement {
    div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_size(px(12.5))
        .text_color(cx.theme().foreground)
        .child(value.into())
        .into_any_element()
}
/// 待生效提示值：muted 文本（「重启后生效 → 新值」）。
fn pending_value(cx: &App, id: &'static str, text: String) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .min_w_0()
        .text_size(px(12.))
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let env_body = self.storage_env_body(cx);

        let mut shortcut_body = v_flex().gap(px(4.));
        for (keys, desc) in shortcut_rows(Platform::current()) {
            shortcut_body = shortcut_body.child(kv_row_w(
                cx,
                SETTINGS_KEY_WIDTH,
                &keys,
                plain_value(cx, desc),
            ));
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
                            "存储与运行环境",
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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use forge_infra::forge_home::{
        ForgeDbCandidate, FoundLevel, forge_db_path, global_pointer_path, read_global_pointer,
    };
    use forge_infra::ports::EnvProbe;
    use gpui_kit::component::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{Entity, TestAppContext, WindowHandle};

    use super::*;

    struct FakeEnvProbe {
        vars: HashMap<String, String>,
        cwd: PathBuf,
    }

    impl FakeEnvProbe {
        fn with_home(home: &Path, appdata: Option<&Path>) -> Self {
            let mut vars = HashMap::new();
            vars.insert("HOME".to_owned(), home.display().to_string());
            vars.insert("USERPROFILE".to_owned(), home.display().to_string());
            if let Some(appdata) = appdata {
                vars.insert("APPDATA".to_owned(), appdata.display().to_string());
            }
            Self {
                vars,
                cwd: home.to_path_buf(),
            }
        }
    }

    impl EnvProbe for FakeEnvProbe {
        fn env_var(&self, name: &str) -> Option<String> {
            self.vars.get(name).cloned()
        }

        fn path_exists(&self, path: &Path) -> bool {
            path.exists()
        }

        fn cwd(&self) -> PathBuf {
            self.cwd.clone()
        }
    }

    fn touch_db(root: &Path) -> PathBuf {
        let db = forge_db_path(root);
        fs::create_dir_all(db.parent().expect("db 父目录")).expect("创建 db 目录");
        fs::write(&db, b"stub").expect("写入占位 db");
        db
    }

    fn mount_settings(
        forge_root: &Path,
        probe: Arc<dyn EnvProbe>,
        cx: &mut TestAppContext,
    ) -> (WindowHandle<Root>, Entity<SettingsPage>) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut page_holder = None;
        let root_path = forge_root.to_path_buf();
        let window = cx.add_window(|window, cx| {
            let page = SettingsPage::with_probe(root_path, probe, window, cx);
            page_holder = Some(page.clone());
            Root::new(page, window, cx)
        });
        let page = page_holder.expect("SettingsPage 已挂载");
        cx.run_until_parked();
        for _ in 0..20 {
            if page.read_with(cx, |page, _| page.forge_home_ready()) {
                break;
            }
            cx.run_until_parked();
        }
        assert!(
            page.read_with(cx, |page, _| page.forge_home_ready()),
            "forge_home 快照未就绪"
        );
        render_frame(window, cx);
        (window, page)
    }

    fn render_frame(window: WindowHandle<Root>, cx: &mut TestAppContext) {
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("渲染帧");
        cx.run_until_parked();
    }

    fn element_label(
        window: WindowHandle<Root>,
        cx: &mut TestAppContext,
        id: &'static str,
    ) -> Option<String> {
        cx.update_window(window.into(), |_, window, _| {
            window
                .try_find(id)
                .and_then(|el| el.label().map(str::to_owned))
        })
        .expect("读取元素标签")
    }

    fn element_visible(
        window: WindowHandle<Root>,
        cx: &mut TestAppContext,
        id: &'static str,
    ) -> bool {
        cx.update_window(window.into(), |_, window, _| {
            window.try_find(id).is_some_and(|el| el.visible())
        })
        .expect("查询元素")
    }

    #[test]
    fn conflict_warning_only_triggers_when_multiple_candidates_exist() {
        let dir = tempfile::tempdir().expect("临时目录");
        let active_root = dir.path().join("active");
        let active_db = forge_db_path(&active_root);
        assert_eq!(conflict_warning_text(&active_db, &[]), None);
        let single = vec![ForgeDbCandidate {
            root: active_root,
            db_path: active_db.clone(),
            level: FoundLevel::UserDefault,
        }];
        assert_eq!(conflict_warning_text(&active_db, &single), None);

        let alt_root = dir.path().join("alt-appdata");
        let alt_db = forge_db_path(&alt_root);
        let multiple = vec![
            single[0].clone(),
            ForgeDbCandidate {
                root: alt_root,
                db_path: alt_db.clone(),
                level: FoundLevel::AppData,
            },
        ];
        let warning = conflict_warning_text(&active_db, &multiple).expect("多库应产生告警");
        assert!(warning.contains("2 个 forge.db 候选"));
        assert!(warning.contains(&active_db.display().to_string()));
        assert!(warning.contains(&alt_db.display().to_string()));
    }

    #[test]
    fn save_forge_home_pointer_writes_rejects_relative_and_clears() {
        let dir = tempfile::tempdir().expect("临时目录");
        let probe = FakeEnvProbe::with_home(dir.path(), None);
        let target = dir.path().join("custom-forge");

        let err = save_forge_home_pointer(&probe, Some(Path::new("relative/forge")))
            .expect_err("相对路径应拒绝");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(read_global_pointer(&probe).expect("读指针"), None);

        save_forge_home_pointer(&probe, Some(&target)).expect("写入全局根指针");
        assert_eq!(
            read_global_pointer(&probe).expect("回读指针"),
            Some(target.clone())
        );
        assert!(global_pointer_path(&probe).exists());

        save_forge_home_pointer(&probe, None).expect("清除全局根指针");
        assert_eq!(read_global_pointer(&probe).expect("清除后读指针"), None);
    }

    #[gpui_kit::test]
    fn settings_page_displays_active_forge_home_and_switches_global_pointer(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().expect("临时目录");
        let active_root = dir.path().join(".dsh").join("forge");
        let active_db = touch_db(&active_root);
        let next_root = dir.path().join("switched-forge");
        let probe = Arc::new(FakeEnvProbe::with_home(dir.path(), None));

        let (window, page) =
            mount_settings(&active_root, Arc::clone(&probe) as Arc<dyn EnvProbe>, cx);
        assert!(
            element_visible(window, cx, FORGE_HOME_ACTIVE_ID),
            "应渲染当前活跃 forge_home 控件"
        );
        assert_eq!(
            element_label(window, cx, FORGE_HOME_ACTIVE_ID),
            Some(active_root.display().to_string()),
            "应展示当前活跃 forge_home 路径"
        );
        assert_eq!(
            element_label(window, cx, FORGE_DB_PATH_ID),
            Some(active_db.display().to_string()),
            "应展示当前所读共享库路径"
        );
        assert!(
            !element_visible(window, cx, FORGE_HOME_CONFLICT_ID),
            "单库不应渲染冲突告警"
        );

        cx.update_window(window.into(), |_, window, cx| {
            page.update(cx, |page, cx| {
                page.set_forge_home_input("relative/bad", window, cx);
            });
        })
        .expect("填入相对路径");
        render_frame(window, cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.forge_home_error()),
            Some(PATH_ERROR_NOT_ABSOLUTE)
        );
        assert!(!page.read_with(cx, |page, _| page.forge_home_save_enabled()));
        assert!(element_visible(window, cx, FORGE_HOME_ERROR_ID));

        cx.update_window(window.into(), |_, window, cx| {
            page.update(cx, |page, cx| {
                page.set_forge_home_input(&next_root.display().to_string(), window, cx);
            });
        })
        .expect("填入绝对路径");
        render_frame(window, cx);
        assert!(page.read_with(cx, |page, _| page.forge_home_save_enabled()));

        cx.update_window(window.into(), |_, window, cx| {
            window.click(FORGE_HOME_SAVE_ID, cx);
        })
        .expect("点击保存切换");
        cx.run_until_parked();
        render_frame(window, cx);

        assert_eq!(
            read_global_pointer(probe.as_ref()).expect("读全局根指针"),
            Some(next_root.clone()),
            "点击保存后应原子写入全局根指针"
        );
        assert_eq!(
            page.read_with(cx, SettingsPage::forge_home_input_value),
            next_root.display().to_string()
        );

        cx.update_window(window.into(), |_, window, cx| {
            page.update(cx, |page, cx| page.set_forge_home_input("", window, cx));
        })
        .expect("清空输入");
        render_frame(window, cx);
        cx.update_window(window.into(), |_, window, cx| {
            window.click(FORGE_HOME_SAVE_ID, cx);
        })
        .expect("点击保存清除指针");
        cx.run_until_parked();
        render_frame(window, cx);

        assert_eq!(
            read_global_pointer(probe.as_ref()).expect("清除后读全局根指针"),
            None
        );
    }

    #[gpui_kit::test]
    fn settings_page_renders_conflict_alert_when_multiple_forge_dbs_exist(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().expect("临时目录");
        let user_default = dir.path().join(".dsh").join("forge");
        let appdata_base = dir.path().join("appdata");
        let appdata_root = appdata_base
            .join("dsh-desktop")
            .join("harness")
            .join("forge");
        let active_db = touch_db(&user_default);
        let appdata_db = touch_db(&appdata_root);
        let probe = Arc::new(FakeEnvProbe::with_home(dir.path(), Some(&appdata_base)));

        let (window, page) = mount_settings(&user_default, probe, cx);
        assert_eq!(
            page.read_with(cx, |page, _| page.forge_db_candidates().len()),
            2,
            "应探测到两个 forge.db 候选"
        );
        let warning = page
            .read_with(cx, |page, _| page.forge_home_conflict_warning())
            .expect("多库应生成冲突告警");
        assert!(warning.contains(&active_db.display().to_string()));
        assert!(warning.contains(&appdata_db.display().to_string()));
        assert!(
            element_visible(window, cx, FORGE_HOME_CONFLICT_ID),
            "多库冲突告警控件应显式渲染在页面上"
        );
        let rendered_alert =
            element_label(window, cx, FORGE_HOME_CONFLICT_ID).expect("冲突告警应带可见文案");
        assert!(
            rendered_alert.contains("检测到本机存在 2 个 forge.db 候选"),
            "冲突告警应包含候选数量：{rendered_alert}"
        );
        assert!(
            rendered_alert.contains(&active_db.display().to_string()),
            "冲突告警应包含当前所读库路径：{rendered_alert}"
        );
        assert!(
            rendered_alert.contains(&appdata_db.display().to_string()),
            "冲突告警应包含冲突候选库路径：{rendered_alert}"
        );
    }

    #[test]
    fn shortcut_rows_follow_platform_key_table() {
        let windows = shortcut_rows(Platform::WindowsOrLinux);
        assert_eq!(windows[0].0, "Ctrl+K");
        assert_eq!(windows[1].0, "Alt+left / Alt+right");
        assert_eq!(windows[2].0, "Ctrl+B / Ctrl+Shift+B");
        assert_eq!(windows[4].0, "Ctrl+S / Ctrl+F");
        assert!(
            windows.iter().all(|(keys, _)| !keys.contains('⌘')),
            "Windows / Linux 不得出现 macOS 键帽"
        );
        let mac = shortcut_rows(Platform::Macos);
        assert_eq!(mac[0].0, "⌘K");
        assert_eq!(mac[1].0, "⌘[ / ⌘]");
        assert_eq!(mac[2].0, "⌘B / ⌘⇧B");
    }

    #[test]
    fn path_commands_take_cli_directory_verbatim() {
        assert_eq!(
            windows_path_command(Path::new(r"C:\tools\forge")),
            r"[Environment]::SetEnvironmentVariable('Path', [Environment]::GetEnvironmentVariable('Path','User') + ';C:\tools\forge', 'User')"
        );
        assert_eq!(
            linux_path_command(Path::new("/opt/forge/bin")),
            r#"export PATH="/opt/forge/bin:$PATH""#
        );
    }

    #[test]
    fn windows_path_command_escapes_single_quotes() {
        assert_eq!(
            windows_path_command(Path::new(r"C:\o'brien\forge")),
            r"[Environment]::SetEnvironmentVariable('Path', [Environment]::GetEnvironmentVariable('Path','User') + ';C:\o''brien\forge', 'User')"
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn path_line_hint_names_the_terminal() {
        #[cfg(windows)]
        assert_eq!(
            path_line_hint(),
            Some("在 PowerShell 中执行，新开终端后生效")
        );
        #[cfg(all(unix, not(target_os = "macos")))]
        assert_eq!(
            path_line_hint(),
            Some("仅对当前 shell 生效；永久生效请写入 shell 配置（如 ~/.bashrc、~/.zshrc）")
        );
    }
}
