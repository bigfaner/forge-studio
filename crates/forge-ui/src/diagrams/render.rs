use std::sync::OnceLock;

use merman::{OperationControl, Renderer, SvgEnvironment};
use merman_export::NativeFontOptions;

use crate::diagrams::fallback::Fallback;
use crate::diagrams::theme::DiagramTheme;

pub const DIAGRAMS_LIB_VERSION: &str = "merman-0.14.0";
pub const MAX_SOURCE_LEN: usize = 32 * 1024;
pub const WARMUP_SOURCE: &str = "flowchart LR\n  A[开始] --> B[结束]\n";

static RENDERER: OnceLock<Renderer> = OnceLock::new();
static SVG_ENVIRONMENT: OnceLock<Result<SvgEnvironment, String>> = OnceLock::new();

fn shared_renderer() -> &'static Renderer {
    RENDERER.get_or_init(Renderer::new)
}

fn shared_svg_environment() -> Result<SvgEnvironment, Fallback> {
    let environment = SVG_ENVIRONMENT.get_or_init(|| {
        let control = OperationControl::default();
        let font_context = NativeFontOptions::default()
            .with_system_fonts(true)
            .load(&control)
            .map_err(|error| error.to_string())?;
        SvgEnvironment::default()
            .with_native_font_context(font_context)
            .map_err(|error| error.to_string())
    });
    environment.clone().map_err(Fallback::Render)
}

pub fn render_svg(source: &str, theme: &DiagramTheme) -> Result<String, Fallback> {
    if source.len() > MAX_SOURCE_LEN {
        return Err(Fallback::TooLong);
    }
    let renderer = shared_renderer();
    let environment = shared_svg_environment()?;
    let merman_theme = theme.to_lib_theme();
    let request = renderer
        .default_svg_request()
        .with_auto_output_profile()
        .with_environment(environment)
        .with_prefer_shoal_layout(true)
        .with_native_theme(merman_theme.selection)
        .with_background(merman_theme.background_color);
    renderer
        .render_svg_with(source, request, OperationControl::default())
        .map(|output| output.svg().to_owned())
        .map_err(|error| Fallback::Render(error.to_string()))
}

pub fn svg_size(svg: &str) -> Result<(f32, f32), Fallback> {
    let tag =
        root_svg_attributes(svg).ok_or_else(|| Fallback::Parse("缺少 <svg> 开标签".into()))?;
    if let (Some(width), Some(height)) = (
        numeric_attribute(tag, "width"),
        numeric_attribute(tag, "height"),
    ) {
        return Ok((width, height));
    }
    if let Some(view_box) = string_attribute(tag, "viewBox") {
        let numbers: Vec<f32> = view_box
            .split_whitespace()
            .filter_map(|part| part.parse::<f32>().ok())
            .collect();
        if let [.., width, height] = numbers.as_slice() {
            return Ok((*width, *height));
        }
    }
    Err(Fallback::Parse(
        "SVG 缺少 width/height 属性与 viewBox".into(),
    ))
}

#[must_use]
pub fn root_svg_attributes(svg: &str) -> Option<&str> {
    let start = svg.find("<svg")?;
    let rest = &svg[start + "<svg".len()..];
    if !(rest.starts_with(|c: char| c.is_ascii_whitespace()) || rest.starts_with('>')) {
        return None;
    }
    let end = rest.find('>')?;
    Some(&rest[..end])
}

fn string_attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(index) = rest.find(name) {
        let before_ok = rest[..index]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_ascii_whitespace());
        let after = &rest[index + name.len()..];
        if before_ok
            && let Some(value) = after
                .strip_prefix('=')
                .and_then(|rest| rest.strip_prefix('"'))
                .and_then(|rest| rest.split('"').next())
        {
            return Some(value);
        }
        rest = after;
    }
    None
}

fn numeric_attribute(tag: &str, name: &str) -> Option<f32> {
    string_attribute(tag, name)?
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagrams::theme;

    #[test]
    fn rejects_sources_over_limit() {
        let theme = theme::test_theme();
        let long = "a".repeat(MAX_SOURCE_LEN + 1);
        assert_eq!(render_svg(&long, &theme), Err(Fallback::TooLong));
    }

    #[test]
    fn reads_width_height_then_view_box() {
        assert_eq!(
            svg_size("<svg width=\"120.5\" height=\"80\" xmlns=\"...\"></svg>"),
            Ok((120.5, 80.))
        );
        assert_eq!(
            svg_size("<svg width=\"100%\" viewBox=\"0 0 239.3 281.9\"></svg>"),
            Ok((239.3, 281.9))
        );
    }

    #[test]
    fn falls_back_to_view_box_then_errors() {
        assert_eq!(
            svg_size("<svg viewBox=\"0 0 239.3 281.9\"></svg>"),
            Ok((239.3, 281.9))
        );
        assert_eq!(
            svg_size("<svg xmlns=\"...\"></svg>"),
            Err(Fallback::Parse(
                "SVG 缺少 width/height 属性与 viewBox".into()
            ))
        );
        assert_eq!(
            svg_size(""),
            Err(Fallback::Parse("缺少 <svg> 开标签".into()))
        );
    }

    #[test]
    fn reads_attributes_only_from_root_svg_tag() {
        assert_eq!(
            svg_size(
                "<svg data-width=\"7\" aria-label=\"height 9\" width=\"120.5\" height=\"80\"></svg>"
            ),
            Ok((120.5, 80.))
        );
        assert_eq!(
            svg_size("<svg width=\"40\" height=\"30\"><rect width=\"9\" height=\"9\"/></svg>"),
            Ok((40., 30.))
        );
    }

    #[test]
    fn renders_a_flowchart_with_theme() {
        let theme = theme::test_theme();
        let svg = render_svg(WARMUP_SOURCE, &theme).expect("flowchart 渲染");
        assert!(svg.contains("<svg"));
    }
}
