pub mod capability_ops;
pub mod catalog;
pub mod common;
pub mod diagrams;
pub mod experts_page;
pub mod hooks_page;
pub mod icons;
pub mod integration_page;
pub mod mcp_page;
pub mod pages;
pub mod project_list;
pub mod read_cache;
pub mod shell;
pub mod shell_counts;
pub mod skills_page;
pub mod studio_read;
pub mod theme;

use gpui_kit::component::{Root, TitleBar};
use gpui_kit::{
    AppContext as _, Bounds, Pixels, Point, Size, TaskExt as _, WindowBounds, WindowOptions, px,
};

pub use shell::{CountsLoader, ProjectCountsLoader, Studio, TreeRailLoader};
pub use shell_counts::{ShellCounts, ShellStatus};
pub use studio_read::{
    ReadDiagSink, SharedReader, load_shell_counts, production_reader, shell_project_counts,
    stderr_diag_sink,
};
pub use theme::{
    SoftPalette, apply_studio_theme, border_strong, dot_color, soft_accent, soft_amber, soft_green,
    soft_red, type_color,
};

pub const DEFAULT_WINDOW_SIZE: Size<Pixels> = Size {
    width: px(1280.),
    height: px(840.),
};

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
        ..TitleBar::window_options()
    }
}

pub fn run_app() {
    gpui_kit::application()
        .with_assets(icons::StudioAssets)
        .run(|cx: &mut gpui_kit::App| {
            gpui_kit::init(cx);
            apply_studio_theme(cx);
            cx.set_app_identity("dev.forge.studio", "Forge Studio");
            gpui_kit::open_window(
                studio_window_options(DEFAULT_WINDOW_SIZE),
                cx,
                |window, cx| {
                    let studio = cx.new(|cx| Studio::new(window, cx));
                    cx.new(|cx| Root::new(studio, window, cx))
                },
            )
            .detach_and_log_err(cx);
            diagrams::warm_up(cx);
        });
}
