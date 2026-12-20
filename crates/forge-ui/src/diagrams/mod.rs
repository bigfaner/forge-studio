pub mod cache;
pub mod fallback;
pub mod markdown;
pub mod parse;
pub mod render;
pub mod sizing;
pub mod theme;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, App, Image, ImageFormat, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, Styled as _, StyledImage as _, TestSupportExt as _, Window, div, img, px,
};

pub use fallback::Fallback;
pub use render::DIAGRAMS_LIB_VERSION;

use crate::diagrams::cache::{CacheKey, get as cache_get, put as cache_put};
use crate::diagrams::fallback::fallback_element;
use crate::diagrams::parse::{Verdict, classify};
use crate::diagrams::render::{render_svg, svg_size};
use crate::diagrams::sizing::display_bounds;
use crate::diagrams::theme::DiagramTheme;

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
    match classify(source) {
        Verdict::Unsupported(reason) => {
            fallback_element(cx, source, &Fallback::Unsupported(reason))
        }
        Verdict::Supported | Verdict::KnownFlawed => match render_svg(source, &theme) {
            Ok(svg) => {
                let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
                cache_put(key, Arc::clone(&image));
                svg_element(image, source, theme.font_size(), window, cx)
            }
            Err(reason) => fallback_element(cx, source, &reason),
        },
    }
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
        let window = cx.add_empty_window();
        window.update(|window, cx| {
            let _ = render(window, cx, WARMUP_SOURCE);
            let key = CacheKey {
                source_hash: hash(WARMUP_SOURCE),
                lib_version: DIAGRAMS_LIB_VERSION,
                theme_hash: DiagramTheme::from_app(cx).token_hash(),
            };
            let first = cache_get(&key).expect("first render fills cache");
            let _ = render(window, cx, WARMUP_SOURCE);
            let second = cache_get(&key).expect("second render keeps cache entry");
            assert!(Arc::ptr_eq(&first, &second));
        });
    }
}
