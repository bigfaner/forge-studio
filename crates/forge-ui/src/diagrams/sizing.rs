pub const MAX_DISPLAY_WIDTH: f32 = 900.0;
pub const MIN_EFFECTIVE_FONT_PX: f32 = 11.0;
pub const DEFAULT_FONT_SIZE_PX: f32 = 16.0;
const HEIGHT_VIEWPORT_FRACTION: f32 = 0.8;

#[derive(Debug)]
pub struct Sizing {
    pub display_w: f32,
    pub display_h: f32,
    pub min_font_px: f32,
}

#[must_use]
pub fn diagram_sizing(
    svg: &str,
    inherent: (f32, f32),
    container_w: f32,
    viewport_h: f32,
    default_font_size: f32,
) -> Sizing {
    let min_font = min_font_size(svg, default_font_size);
    let (inherent_w, inherent_h) = inherent;
    let equivalent_w = inherent_w * MIN_EFFECTIVE_FONT_PX / min_font;
    let max_w = inherent_w.min(MAX_DISPLAY_WIDTH);
    let mut display_w = equivalent_w.max(container_w.min(max_w));
    let aspect = inherent_h / inherent_w;
    let height_cap = viewport_h * HEIGHT_VIEWPORT_FRACTION;
    if display_w * aspect > height_cap {
        display_w = (height_cap / aspect).max(equivalent_w);
    }
    Sizing {
        display_w,
        display_h: display_w * aspect,
        min_font_px: min_font * display_w / inherent_w,
    }
}

#[must_use]
pub fn min_font_size(svg: &str, default_font_size: f32) -> f32 {
    font_size_values(svg)
        .into_iter()
        .min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        .filter(|value| *value > 0.0)
        .unwrap_or(default_font_size)
}

fn font_size_values(svg: &str) -> Vec<f32> {
    const NEEDLE: &str = "font-size";
    let mut values = Vec::new();
    let mut search_from = 0;
    while let Some(offset) = svg[search_from..].find(NEEDLE) {
        let index = search_from + offset;
        let preceded_by_word = svg[..index]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '-');
        if !preceded_by_word && let Some(value) = font_size_value(&svg[index + NEEDLE.len()..]) {
            values.push(value);
        }
        search_from = index + NEEDLE.len();
    }
    values
}

fn font_size_value(rest: &str) -> Option<f32> {
    let rest = rest.trim_start();
    let rest = rest
        .strip_prefix(':')
        .or_else(|| rest.strip_prefix('='))?
        .trim_start();
    let rest = rest
        .strip_prefix('"')
        .or_else(|| rest.strip_prefix('\''))
        .unwrap_or(rest);
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(rest.len());
    rest[..end]
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizing_constants_are_pinned() {
        assert_eq!(MAX_DISPLAY_WIDTH, 900.0);
        assert_eq!(MIN_EFFECTIVE_FONT_PX, 11.0);
        assert_eq!(DEFAULT_FONT_SIZE_PX, 16.0);
    }

    #[test]
    fn min_font_size_takes_smallest_of_all_font_sizes() {
        let svg = r#"<svg><text font-size="14px" style="font-size: 12.5px"/>
            <g font-size='18'/></svg>"#;
        assert_eq!(min_font_size(svg, DEFAULT_FONT_SIZE_PX), 12.5);
    }

    #[test]
    fn min_font_size_falls_back_without_explicit_or_positive_size() {
        assert_eq!(min_font_size("<svg></svg>", 9.0), 9.0);
        assert_eq!(min_font_size(r#"<text font-size="0"/>"#, 9.0), 9.0);
        assert_eq!(
            min_font_size(r#"<text font-size="0" font-size="14"/>"#, 9.0),
            9.0
        );
    }

    #[test]
    fn min_font_size_ignores_lookalike_attribute_names_and_dirty_values() {
        assert_eq!(
            min_font_size(r#"<svg data-font-size="1" Font-Size="2"/></svg>"#, 9.0),
            9.0
        );
        assert_eq!(min_font_size(r#"<text font-size="px"/>"#, 9.0), 9.0);
    }

    #[test]
    fn container_width_within_bounds_is_taken() {
        let sizing = diagram_sizing("", (600., 400.), 450., 1000., DEFAULT_FONT_SIZE_PX);
        assert_eq!(sizing.display_w, 450.);
        assert_eq!(sizing.display_h, 300.);
    }

    #[test]
    fn width_floor_is_the_font_equivalent_width() {
        let sizing = diagram_sizing("", (600., 400.), 100., 1000., DEFAULT_FONT_SIZE_PX);
        let equivalent_w = 600. * MIN_EFFECTIVE_FONT_PX / 16.0;
        assert_eq!(sizing.display_w, equivalent_w);
        assert_eq!(sizing.min_font_px, MIN_EFFECTIVE_FONT_PX);
    }

    #[test]
    fn width_ceiling_is_min_of_inherent_and_max_display_width() {
        let small = diagram_sizing("", (300., 200.), 1000., 100_000., DEFAULT_FONT_SIZE_PX);
        assert_eq!(small.display_w, 300.);
        let large = diagram_sizing(
            "<text font-size=\"30\"/>",
            (2000., 500.),
            1000.,
            100_000.,
            DEFAULT_FONT_SIZE_PX,
        );
        assert_eq!(large.display_w, MAX_DISPLAY_WIDTH);
    }

    #[test]
    fn font_floor_wins_over_the_width_ceiling() {
        let sizing = diagram_sizing("", (200., 100.), 100., 100_000., 5.0);
        let equivalent_w = 200. * MIN_EFFECTIVE_FONT_PX / 5.0;
        assert_eq!(sizing.display_w, equivalent_w);
        assert_eq!(sizing.min_font_px, MIN_EFFECTIVE_FONT_PX);
    }

    #[test]
    fn display_font_size_scales_with_width() {
        let sizing = diagram_sizing("", (600., 400.), 500., 100_000., DEFAULT_FONT_SIZE_PX);
        assert_eq!(sizing.min_font_px, 16.0 * 500.0 / 600.0);
    }

    #[test]
    fn height_cap_shrinks_width_but_not_below_the_font_floor() {
        let sizing = diagram_sizing("", (600., 1200.), 600., 1000., DEFAULT_FONT_SIZE_PX);
        let equivalent_w = 600. * MIN_EFFECTIVE_FONT_PX / 16.0;
        assert_eq!(sizing.display_w, equivalent_w);
        assert_eq!(sizing.display_h, equivalent_w * 2.0);
        let cramped = diagram_sizing("", (600., 12000.), 600., 1000., DEFAULT_FONT_SIZE_PX);
        let equivalent_w = 600. * MIN_EFFECTIVE_FONT_PX / 16.0;
        assert_eq!(cramped.display_w, equivalent_w);
        assert_eq!(cramped.display_h, equivalent_w * 20.0);
    }
}
