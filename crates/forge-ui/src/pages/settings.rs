use std::path::PathBuf;

use forge_infra::forge_home::settings::{self, StudioSettings};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::v_flex;
use gpui_kit::component::{ActiveTheme as _, ThemeMode};
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, TestSupportExt as _, Window, div, px,
};

use crate::DEFAULT_WINDOW_SIZE;
use crate::Studio;
use crate::catalog;
use crate::common::widgets::{kv_row_w, section_block};
use crate::pages::{NavEvent, PageSeed};
use crate::shell_counts::ShellStatus;
use crate::studio_read::studio_forge_root;

const PATH_PLACEHOLDER: &str = "留空则自动探测";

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
}

#[derive(Debug)]
pub struct SettingsPage {
    forge_root: PathBuf,
    path_input: Entity<InputState>,
    snapshot: Option<ForgeCliSnapshot>,
    saving: bool,
    _path_events: Subscription,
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
        let path_events = cx.subscribe(&path_input, |_, _, _: &InputEvent, cx| cx.notify());
        let page = SettingsPage {
            forge_root,
            path_input,
            snapshot: None,
            saving: false,
            _path_events: path_events,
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
        cx.spawn(async move |page, cx| {
            let snapshot = cx
                .background_spawn(async move {
                    let (settings, _) = settings::load(&forge_root);
                    ForgeCliSnapshot {
                        saved_path: settings.forge_cli_path,
                        effective: catalog::forge_cli_location(&forge_root)
                            .map(|location| location.path),
                    }
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.snapshot = Some(snapshot);
                page.sync_path_input(window, cx);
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
    }

    fn save_forge_cli_path(&mut self, cx: &mut Context<Self>) {
        if self.saving {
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
        cx.spawn(async move |page, cx| {
            let saved = cx
                .background_spawn(async move {
                    let stored = settings::store(&forge_root, &settings);
                    let effective = stored.as_ref().ok().and_then(|()| {
                        catalog::forge_cli_location(&forge_root).map(|location| location.path)
                    });
                    (stored, effective)
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.saving = false;
                page.finish_save(saved, next_path, restoring, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_save(
        &mut self,
        saved: (std::io::Result<()>, Option<PathBuf>),
        next_path: Option<PathBuf>,
        restoring: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match saved {
            (Ok(()), effective) => {
                self.snapshot = Some(ForgeCliSnapshot {
                    effective,
                    saved_path: next_path,
                });
                window.push_notification(Notification::success(save_toast(restoring)), cx);
                cx.emit(ShellStatus::ForgeCliChanged);
            }
            (Err(error), _) => window.push_notification(
                Notification::error(format!("保存 Forge CLI 路径失败：{error}")).autohide(false),
                cx,
            ),
        }
    }

    fn forge_cli_body(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let ready = self.snapshot.is_some();
        let effective_found = self.effective_path().is_some();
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
                    .disabled(self.saving)
                    .label("保存")
                    .on_click(cx.listener(|page, _, _, cx| {
                        page.save_forge_cli_path(cx);
                    })),
            );
        }
        v_flex()
            .gap(px(4.))
            .child(kv_row_w(cx, 108., "Forge CLI 可执行文件路径", row))
            .child(kv_row_w(
                cx,
                108.,
                "",
                div()
                    .id("settings-forge-cli-effective")
                    .test_support()
                    .text_size(px(12.5))
                    .text_color(if effective_found {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    })
                    .child(self.effective_path_label()),
            ))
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
