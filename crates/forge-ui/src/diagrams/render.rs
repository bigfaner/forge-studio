use mermaid_rs_renderer::{LayoutConfig, RenderOptions};

use crate::diagrams::fallback::Fallback;
use crate::diagrams::theme::DiagramTheme;

pub const DIAGRAMS_LIB_VERSION: &str = "0.2.2+forge.1";
pub const MAX_SOURCE_LEN: usize = 32 * 1024;
pub const WARMUP_SOURCE: &str = "flowchart LR\n  A[开始] --> B[结束]\n";

pub fn render_svg(source: &str, theme: &DiagramTheme) -> Result<String, Fallback> {
    if source.len() > MAX_SOURCE_LEN {
        return Err(Fallback::TooLong);
    }
    let options = RenderOptions {
        theme: theme.to_lib_theme(),
        layout: LayoutConfig::default(),
    };
    mermaid_rs_renderer::render_with_options(source, options)
        .map_err(|error| Fallback::Render(error.to_string()))
}

#[must_use]
pub fn svg_size(svg: &str) -> (f32, f32) {
    let attribute = |name: &str| {
        svg.split(name)
            .nth(1)
            .and_then(|rest| rest.strip_prefix("=\""))
            .and_then(|rest| rest.split('"').next())
            .and_then(|value| value.trim().parse::<f32>().ok())
    };
    if let (Some(width), Some(height)) = (attribute("width"), attribute("height")) {
        return (width, height);
    }
    if let Some(view_box) = svg.split("viewBox").nth(1) {
        let numbers: Vec<f32> = view_box
            .split(&['"', ' '][..])
            .filter_map(|part| part.trim().parse::<f32>().ok())
            .collect();
        if let [.., width, height] = numbers.as_slice() {
            return (*width, *height);
        }
    }
    (400., 300.)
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
            (120.5, 80.)
        );
        assert_eq!(
            svg_size("<svg width=\"100%\" viewBox=\"0 0 239.3 281.9\"></svg>"),
            (239.3, 281.9)
        );
        assert_eq!(svg_size("<svg></svg>"), (400., 300.));
    }

    #[test]
    fn renders_a_flowchart_with_theme() {
        let theme = theme::test_theme();
        let svg = render_svg(WARMUP_SOURCE, &theme).expect("flowchart 渲染");
        assert!(svg.contains("<svg"));
    }
}
