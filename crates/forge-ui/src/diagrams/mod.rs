pub mod cache;
pub mod fallback;
pub mod markdown;
pub mod parse;
pub mod render;
pub mod sizing;
pub mod theme;

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Image, ImageFormat, InteractiveElement as _,
    IntoElement as _, ObjectFit, ParentElement as _, Styled as _, StyledImage as _,
    TestSupportExt as _, Window, div, img, px,
};

pub use fallback::Fallback;
pub use render::DIAGRAMS_LIB_VERSION;

use crate::diagrams::cache::{CacheKey, get as cache_get, put as cache_put};
use crate::diagrams::fallback::fallback_element;
use crate::diagrams::parse::{Verdict, classify};
use crate::diagrams::render::{render_svg, svg_size};
use crate::diagrams::sizing::display_bounds;
use crate::diagrams::theme::DiagramTheme;

static IN_FLIGHT: OnceLock<Mutex<HashSet<CacheKey>>> = OnceLock::new();
static FAILED: OnceLock<Mutex<HashMap<CacheKey, Fallback>>> = OnceLock::new();

fn in_flight() -> &'static Mutex<HashSet<CacheKey>> {
    IN_FLIGHT.get_or_init(|| Mutex::new(HashSet::new()))
}

fn failed() -> &'static Mutex<HashMap<CacheKey, Fallback>> {
    FAILED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn failed_get(key: &CacheKey) -> Option<Fallback> {
    failed().lock().ok()?.get(key).cloned()
}

fn failed_put(key: CacheKey, reason: Fallback) {
    if let Ok(mut guard) = failed().lock() {
        guard.insert(key, reason);
    }
}

#[must_use]
pub fn render(window: &Window, cx: &App, source: &str) -> AnyElement {
    let theme = DiagramTheme::from_app(cx);
    let key = CacheKey {
        source_hash: hash(source),
        lib_version: DIAGRAMS_LIB_VERSION,
        theme_hash: theme.token_hash(),
    };
    if let Some(cached) = cache_get(&key) {
        return svg_element(cached, source, theme.font_size(), window, cx);
    }
    if let Some(reason) = failed_get(&key) {
        return fallback_element(cx, source, &reason);
    }
    match classify(source) {
        Verdict::Unsupported(reason) => {
            fallback_element(cx, source, &Fallback::Unsupported(reason))
        }
        Verdict::Supported | Verdict::KnownFlawed => {
            schedule_render(key, source.to_owned(), theme, window, cx);
            placeholder_element(cx)
        }
    }
}

fn schedule_render(key: CacheKey, source: String, theme: DiagramTheme, window: &Window, cx: &App) {
    let inserted = in_flight().lock().is_ok_and(|mut guard| guard.insert(key));
    if !inserted {
        return;
    }
    let window_handle = window.window_handle();
    let mut async_cx = cx.to_async();
    let task = cx.background_executor().spawn(async move {
        let result = render_svg(&source, &theme);
        (key, result)
    });
    cx.foreground_executor()
        .spawn(async move {
            let (key, result) = task.await;
            match result {
                Ok(svg) => {
                    let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
                    cache_put(key, image);
                }
                Err(reason) => failed_put(key, reason),
            }
            if let Ok(mut guard) = in_flight().lock() {
                guard.remove(&key);
            }
            let _ = async_cx.update_window(window_handle, |_, window, _| {
                window.refresh();
            });
        })
        .detach();
}

fn placeholder_element(cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .id("diagram-loading")
        .test_support()
        .w_full()
        .py(px(16.))
        .px(px(12.))
        .rounded(px(6.))
        .bg(theme.muted)
        .text_size(px(12.))
        .text_color(theme.muted_foreground)
        .child("渲染中…")
        .into_any_element()
}

pub fn warm_up(cx: &App) {
    let theme = DiagramTheme::from_app(cx);
    cx.background_executor()
        .spawn(async move {
            drop(render_svg(render::WARMUP_SOURCE, &theme));
        })
        .detach();
}

fn hash(source: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    hasher.finish()
}

fn svg_element(
    image: Arc<Image>,
    source: &str,
    default_font_size: f32,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let svg = std::str::from_utf8(&image.bytes).unwrap_or("");
    match svg_size(svg) {
        Ok(inherent) => {
            let bounds = display_bounds(
                svg,
                inherent,
                window.viewport_size().height.as_f32(),
                default_font_size,
            );
            div()
                .id("diagram-scroll")
                .test_support()
                .overflow_x_scrollbar()
                .child(
                    div()
                        .id("diagram")
                        .test_support()
                        .w_full()
                        .min_w(px(bounds.min_w))
                        .max_w(px(bounds.max_w))
                        .aspect_ratio(inherent.0 / inherent.1)
                        .child(img(image).w_full().h_full().object_fit(ObjectFit::Contain)),
                )
                .into_any_element()
        }
        Err(reason) => fallback_element(cx, source, &reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagrams::render::WARMUP_SOURCE;

    #[test]
    fn source_hash_is_stable_per_source() {
        assert_eq!(hash("flowchart"), hash("flowchart"));
        assert_ne!(hash("flowchart"), hash("flowchart "));
    }

    #[gpui_kit::test]
    fn repeated_renders_of_same_source_share_one_cached_image(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx: &mut App| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let (handle, key) = cx.add_empty_window().update(|window, cx| {
            let _ = render(window, cx, WARMUP_SOURCE);
            (
                window.window_handle(),
                CacheKey {
                    source_hash: hash(WARMUP_SOURCE),
                    lib_version: DIAGRAMS_LIB_VERSION,
                    theme_hash: DiagramTheme::from_app(cx).token_hash(),
                },
            )
        });
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            let first = cache_get(&key).expect("background render fills cache");
            let _ = render(window, cx, WARMUP_SOURCE);
            let second = cache_get(&key).expect("second render keeps cache entry");
            assert!(Arc::ptr_eq(&first, &second));
        })
        .expect("second render window update");
    }

    #[gpui_kit::test]
    fn warm_up_initializes_font_context_and_renderer_in_background(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx: &mut App| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
            warm_up(cx);
        });
        cx.run_until_parked();
        assert!(render::is_environment_ready());
    }
}
