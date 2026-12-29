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

#[cfg(test)]
pub(crate) fn is_environment_ready() -> bool {
    RENDERER.get().is_some() && SVG_ENVIRONMENT.get().is_some()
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

    fn edge_label_background_tags(svg: &str) -> Vec<&str> {
        let mut tags = Vec::new();
        let mut rest = svg;
        while let Some(start) = rest.find("<rect") {
            let after = &rest[start..];
            let Some(end) = after.find('>') else {
                break;
            };
            let tag = &after[..=end];
            if string_attribute(tag, "class")
                .is_some_and(|class| class.contains("merman-edge-label-background"))
            {
                tags.push(tag);
            }
            rest = &after[end + 1..];
        }
        tags
    }

    fn assert_opaque_edge_label_masks_edge(theme: &DiagramTheme) {
        let source = "flowchart LR\n  A[开始] -->|审核通过| B[结束]\n";
        let expected_bg = theme.to_lib_theme().background.to_ascii_lowercase();
        let svg = render_svg(source, theme).expect("带边标签 flowchart 渲染");

        let edge_paths_pos = svg.find("class=\"edgePaths\"").expect("存在 edgePaths 层");
        let edge_labels_pos = svg
            .find("class=\"edgeLabels\"")
            .expect("存在 edgeLabels 层");
        assert!(
            edge_paths_pos < edge_labels_pos,
            "edgePaths 必须先于 edgeLabels 绘制以保证边标签底色遮线"
        );

        let bg_tags = edge_label_background_tags(&svg);
        assert_eq!(
            bg_tags.len(),
            1,
            "单条带标签连线应输出 1 个 merman-edge-label-background rect"
        );
        for tag in &bg_tags {
            let fill = string_attribute(tag, "fill")
                .expect("边标签背景 rect 应有 fill")
                .to_ascii_lowercase();
            assert_eq!(
                fill, expected_bg,
                "边标签背景色应与画布底色一致（无半透明 alpha）"
            );
            assert_eq!(fill.len(), 7, "fill 应为 6 位不透明十六进制色值：{fill}");
            assert!(
                string_attribute(tag, "fill-opacity")
                    .is_none_or(|value| value == "1" || value == "1.0"),
                "边标签背景不应设置半透明 fill-opacity：{tag}"
            );
            assert!(
                string_attribute(tag, "opacity").is_none_or(|value| value == "1" || value == "1.0"),
                "边标签背景不应设置半透明 opacity：{tag}"
            );
        }

        let first_bg_pos = svg
            .find("merman-edge-label-background")
            .expect("存在边标签背景");
        let label_text_pos = svg.find("审核通过").expect("存在边标签文字");
        assert!(
            first_bg_pos < label_text_pos,
            "边标签背景 rect 必须先于标签文字绘制以遮住下方连线"
        );
    }

    #[test]
    fn edge_label_background_uses_opaque_canvas_fill_in_light_and_dark_themes() {
        assert_opaque_edge_label_masks_edge(&theme::test_theme());
        assert_opaque_edge_label_masks_edge(&theme::dark_test_theme());
    }
}
