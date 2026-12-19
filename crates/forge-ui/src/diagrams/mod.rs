pub mod cache;
pub mod fallback;
pub mod markdown;
pub mod parse;
pub mod render;
pub mod theme;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, App, Image, ImageFormat, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, Styled as _, StyledImage as _, div, img, px,
};

pub use fallback::Fallback;
pub use render::DIAGRAMS_LIB_VERSION;

use crate::diagrams::cache::{CacheKey, get as cache_get, put as cache_put};
use crate::diagrams::fallback::fallback_element;
use crate::diagrams::parse::{Verdict, classify};
use crate::diagrams::render::{render_svg, svg_size};
use crate::diagrams::theme::DiagramTheme;

#[must_use]
pub fn render(cx: &App, source: &str) -> AnyElement {
    let theme = DiagramTheme::from_app(cx);
    let key = CacheKey {
        source_hash: hash(source),
        lib_version: DIAGRAMS_LIB_VERSION,
        theme_hash: theme.token_hash(),
    };
    if let Some(cached) = cache_get(&key) {
        return svg_element(&cached);
    }
    match classify(source) {
        Verdict::Unsupported(reason) => {
            fallback_element(cx, source, &Fallback::Unsupported(reason))
        }
        Verdict::Supported | Verdict::KnownFlawed => match render_svg(source, &theme) {
            Ok(svg) => {
                cache_put(key, svg.clone());
                svg_element(&svg)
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

fn svg_element(svg: &str) -> AnyElement {
    let image = Image::from_bytes(ImageFormat::Svg, svg.as_bytes().to_vec());
    let (width, height) = svg_size(svg);
    div()
        .id("diagram-scroll")
        .overflow_x_scrollbar()
        .child(
            img(Arc::new(image))
                .min_w(px(width))
                .w_full()
                .aspect_ratio(width / height)
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_hash_is_stable_per_source() {
        assert_eq!(hash("flowchart"), hash("flowchart"));
        assert_ne!(hash("flowchart"), hash("flowchart "));
    }
}
