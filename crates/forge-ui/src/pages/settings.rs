use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::ThemeMode;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    TestSupportExt as _, Window, div, px,
};

use crate::DEFAULT_WINDOW_SIZE;
use crate::Studio;
use crate::common::widgets::{kv_row_w, section_block};
use crate::pages::{NavEvent, PageSeed, ScopeEvent};
use crate::shell_counts::ShellStatus;
use crate::studio_read::studio_forge_root;

#[derive(Debug)]
pub struct SettingsPage;

impl EventEmitter<NavEvent> for SettingsPage {}
impl EventEmitter<ShellStatus> for SettingsPage {}
impl EventEmitter<ScopeEvent> for SettingsPage {}

#[must_use]
pub fn build(
    _window: &mut Window,
    cx: &mut Context<Studio>,
    _seed: &PageSeed,
) -> Entity<SettingsPage> {
    cx.new(|_| SettingsPage)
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
        let theme = cx.theme();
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
