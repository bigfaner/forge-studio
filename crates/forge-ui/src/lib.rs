pub mod catalog;
pub mod experts_page;
pub mod integration_page;
pub mod pages;
pub mod shell;
pub mod skills_page;
pub mod widgets;

use gpui_kit::component::theme::{Theme, ThemeRegistry};
use gpui_kit::{
    App, AppContext as _, Bounds, Pixels, Point, Size, TaskExt as _, TitlebarOptions, WindowBounds,
    WindowOptions, px,
};

pub use shell::Studio;

const STUDIO_THEME: &str = r##"{
  "themes": [
    {
      "is_default": false,
      "name": "Studio V2 Light",
      "mode": "light",
      "font.size": 13,
      "font.family": "Microsoft YaHei UI",
      "mono_font.family": "Consolas",
      "mono_font.size": 12,
      "radius": 10,
      "radius.lg": 12,
      "colors": {
        "background": "#f7f8fa",
        "foreground": "#111827",
        "border": "#e5e7eb",
        "secondary.background": "#f1f3f6",
        "secondary.hover.background": "#eef1f5",
        "secondary.active.background": "#e6ecf5",
        "secondary.foreground": "#4b5563",
        "accent.background": "#eef1f5",
        "accent.foreground": "#111827",
        "primary.background": "#2563eb",
        "primary.hover.background": "#1d4ed8",
        "primary.foreground": "#ffffff",
        "muted.background": "#f1f3f6",
        "muted.foreground": "#6b7280",
        "popover.background": "#ffffff",
        "popover.foreground": "#111827",
        "title_bar.background": "#ffffff",
        "title_bar.border": "#e5e7eb",
        "sidebar.background": "#ffffff",
        "sidebar.foreground": "#4b5563",
        "sidebar.border": "#e5e7eb",
        "sidebar.accent.background": "#e6ecf5",
        "sidebar.accent.foreground": "#111827",
        "link": "#2563eb",
        "success.background": "#16a34a",
        "success.foreground": "#ffffff",
        "success.hover.background": "#15803d",
        "warning.background": "#d97706",
        "warning.foreground": "#ffffff",
        "warning.hover.background": "#b45309",
        "danger.background": "#dc2626",
        "danger.foreground": "#ffffff",
        "danger.hover.background": "#b91c1c",
        "ring": "#2563eb",
        "selection.background": "#e6ecf5",
        "tab_bar.background": "#ffffff"
      }
    }
  ]
}"##;

const STUDIO_THEME_NAME: &str = "Studio V2 Light";

pub const DEFAULT_WINDOW_SIZE: Size<Pixels> = Size {
    width: px(1180.),
    height: px(820.),
};

#[expect(
    clippy::expect_used,
    reason = "启动期主题解析失败即无法渲染，直接中止进程"
)]
pub fn apply_studio_theme(cx: &mut App) {
    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(STUDIO_THEME)
        .expect("解析 studio 主题 JSON");
    let config = std::rc::Rc::clone(&ThemeRegistry::global(cx).themes()[STUDIO_THEME_NAME]);
    Theme::update(cx, |theme| theme.apply_config(&config));
}

#[must_use]
pub fn studio_window_options(size: Size<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Point {
                x: px(60.),
                y: px(40.),
            },
            size,
        })),
        titlebar: Some(TitlebarOptions {
            title: Some("Forge Studio".into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub fn run_app() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            apply_studio_theme(cx);
            gpui_kit::open_window(
                studio_window_options(DEFAULT_WINDOW_SIZE),
                cx,
                |window, cx| cx.new(|cx| Studio::new(window, cx)),
            )
            .detach_and_log_err(cx);
        });
}
