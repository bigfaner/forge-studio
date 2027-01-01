#![expect(clippy::expect_used, reason = "结构断言辅助：解析失败即测试失败")]
#![expect(clippy::panic, reason = "测试断言失败即 panic")]

use std::fs;
use std::path::Path;

use forge_ui::diagrams::fallback::Fallback;
use forge_ui::diagrams::parse::{Verdict, classify};
use forge_ui::diagrams::render::{MAX_SOURCE_LEN, render_svg};
use forge_ui::diagrams::theme::DiagramTheme;
use gpui_kit::App;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/diagrams/fixtures");

fn studio_theme(cx: &mut App) -> DiagramTheme {
    gpui_kit::init(cx);
    forge_ui::apply_studio_theme(cx);
    DiagramTheme::from_app(cx)
}

fn fixture_source(name: &str) -> String {
    fs::read_to_string(Path::new(FIXTURES).join(format!("{name}.mmd")))
        .unwrap_or_else(|error| panic!("读 fixture {name}.mmd: {error}"))
}

fn rendered_fixture(name: &str, theme: &DiagramTheme) -> String {
    let source = fixture_source(name);
    render_svg(&source, theme).expect("{name} 应渲染成功")
}

struct TextNode {
    attributes: String,
    content: String,
}

struct Shape {
    attributes: String,
}

impl TextNode {
    fn attr(&self, name: &str) -> Option<f64> {
        attr_value(&self.attributes, name).and_then(|value| value.trim().parse().ok())
    }

    fn fill(&self) -> Option<&str> {
        attr_value(&self.attributes, "fill")
    }

    fn font_size(&self) -> f64 {
        self.attr("font-size").unwrap_or(13.0)
    }

    fn estimated_width(&self) -> f64 {
        estimated_text_width(&self.content, self.font_size())
    }

    fn anchor(&self) -> String {
        attr_value(&self.attributes, "text-anchor")
            .unwrap_or("start")
            .to_owned()
    }
}

impl Shape {
    fn attr(&self, name: &str) -> Option<f64> {
        attr_value(&self.attributes, name).and_then(|value| value.trim().parse().ok())
    }

    fn fill(&self) -> Option<&str> {
        attr_value(&self.attributes, "fill")
    }
}

fn attr_value<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let pattern = format!("{name}=\"");
    let start = attributes.find(&pattern)? + pattern.len();
    let rest = &attributes[start..];
    Some(rest.split('"').next().unwrap_or(""))
}

fn visible_text(tagged: &str) -> String {
    let mut text = String::new();
    let mut rest = tagged;
    while let Some(open) = rest.find('<') {
        text.push_str(&rest[..open]);
        let after = &rest[open..];
        let close = after.find('>').expect("内层标签闭合");
        rest = &after[close + 1..];
    }
    text.push_str(rest);
    text.trim().to_owned()
}

fn text_nodes(svg: &str) -> Vec<TextNode> {
    let mut nodes = Vec::new();
    let mut rest = svg;
    while let Some(open) = rest.find("<text") {
        let after_tag = &rest[open..];
        let end_of_tag = after_tag.find('>').expect("text 标签闭合") + 1;
        let attributes = after_tag[5..end_of_tag - 1].to_owned();
        let body = &rest[open + end_of_tag..];
        let close = body.find("</text>").expect("text 闭标签");
        nodes.push(TextNode {
            attributes,
            content: visible_text(&body[..close]),
        });
        rest = &body[close + 7..];
    }
    nodes
}

fn shapes(svg: &str, tag: &str) -> Vec<Shape> {
    let needle = &format!("<{tag}")[..];
    let mut shapes = Vec::new();
    let mut rest = svg;
    while let Some(open) = rest.find(needle) {
        let after_tag = &rest[open..];
        let end_of_tag = after_tag.find('>').expect("shape 标签闭合") + 1;
        shapes.push(Shape {
            attributes: after_tag[tag.len() + 1..end_of_tag - 1].to_owned(),
        });
        rest = &rest[open + end_of_tag..];
    }
    shapes
}

fn root_svg_tag(svg: &str) -> &str {
    let start = svg.find("<svg").expect("根 svg 标签");
    let after = &svg[start..];
    let end = after.find('>').expect("根 svg 标签闭合");
    &after[..=end]
}

fn css_property<'a>(style: &'a str, property: &str) -> Option<&'a str> {
    for decl in style.split(';') {
        let Some((key, value)) = decl.split_once(':') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case(property) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn canvas_fill(svg: &str) -> Option<String> {
    let root = root_svg_tag(svg);
    if let Some(style) = attr_value(root, "style")
        && let Some(bg) = css_property(style, "background-color")
        && !bg.eq_ignore_ascii_case("transparent")
        && !bg.eq_ignore_ascii_case("none")
    {
        return Some(bg.to_ascii_lowercase());
    }
    let view_box = root_view_box(svg);
    shapes(svg, "rect")
        .into_iter()
        .find(|rect| {
            let full_pct = attr_value(&rect.attributes, "width") == Some("100%")
                && attr_value(&rect.attributes, "height") == Some("100%");
            let at_origin = rect.attr("x") == Some(0.) && rect.attr("y") == Some(0.);
            let matches_view_box = rect.attr("x").is_some_and(|x| (x - view_box.x).abs() < 1.)
                && rect.attr("y").is_some_and(|y| (y - view_box.y).abs() < 1.)
                && rect
                    .attr("width")
                    .is_some_and(|w| (w - view_box.width).abs() < 2.)
                && rect
                    .attr("height")
                    .is_some_and(|h| (h - view_box.height).abs() < 2.);
            full_pct || at_origin || matches_view_box
        })
        .and_then(|rect| rect.fill().map(str::to_ascii_lowercase))
        .filter(|fill| fill != "none" && fill != "transparent")
}

fn style_fills(svg: &str) -> Vec<String> {
    let mut fills = Vec::new();
    let mut rest = svg;
    while let Some(open) = rest.find("<style") {
        let after = &rest[open..];
        let Some(tag_end) = after.find('>') else {
            break;
        };
        let body = &after[tag_end + 1..];
        let Some(close) = body.find("</style>") else {
            break;
        };
        let css = &body[..close];
        let mut css_rest = css;
        while let Some(pos) = css_rest.find("fill:") {
            let after_fill = &css_rest[pos + 5..];
            let end = after_fill.find([';', '}']).unwrap_or(after_fill.len());
            let value = after_fill[..end].trim().to_ascii_lowercase();
            if !value.is_empty()
                && value != "none"
                && value != "transparent"
                && value != "currentcolor"
            {
                fills.push(value);
            }
            css_rest = &after_fill[end..];
        }
        rest = &body[close + 8..];
    }
    fills
}

fn assert_text_fill_differs_from_background(svg: &str) {
    let background = canvas_fill(svg).unwrap_or_else(|| {
        panic!(
            "渲染结果应有画布底色；root={}，前 400 字符={}",
            root_svg_tag(svg),
            &svg[..svg.len().min(400)]
        )
    });
    let texts = text_nodes(svg);
    let _ = texts.first().expect("渲染结果没有任何 <text>");
    let inline_fills: Vec<(&str, String)> = texts
        .iter()
        .filter_map(|text| {
            text.fill()
                .map(|fill| (text.content.as_str(), fill.to_ascii_lowercase()))
        })
        .collect();
    for (content, fill) in &inline_fills {
        assert_ne!(
            fill, &background,
            "文字 fill={fill} 被压成背景 fill={background}（标签 {content:?}）"
        );
    }
    let has_distinct_inline = inline_fills
        .iter()
        .any(|(_, fill)| fill != "none" && fill != &background);
    let has_distinct_style = style_fills(svg).iter().any(|fill| fill != &background);
    assert!(
        has_distinct_inline || has_distinct_style,
        "渲染结果缺少与画布底色 {background} 区分的文字填充色"
    );
}

fn assert_structure(svg: &str, expected_texts: &[&str]) {
    let root = root_svg_tag(svg);
    assert!(
        attr_value(root, "width").is_some()
            || attr_value(root, "height").is_some()
            || root.contains("viewBox"),
        "根 svg 缺 width/height/viewBox"
    );
    assert!(!svg.contains("<foreignObject"), "出现 foreignObject");
    assert_text_fill_differs_from_background(svg);
    let texts = text_nodes(svg);
    assert!(
        texts.len() >= expected_texts.len(),
        "text 数 {} 不足 {}",
        texts.len(),
        expected_texts.len()
    );
    for expected in expected_texts {
        assert!(
            texts.iter().any(|text| text.content.contains(expected)),
            "标签 {expected:?} 未出现在任何 <text>"
        );
    }
}

fn parse_translate(attributes: &str) -> (f64, f64) {
    let Some(transform) = attr_value(attributes, "transform") else {
        return (0., 0.);
    };
    let Some(start) = transform.find("translate(") else {
        return (0., 0.);
    };
    let rest = &transform[start + "translate(".len()..];
    let Some(end) = rest.find(')') else {
        return (0., 0.);
    };
    let coords = &rest[..end];
    let mut parts = coords
        .split([',', ' ', '\t'])
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<f64>().ok());
    let dx = parts.next().unwrap_or(0.);
    let dy = parts.next().unwrap_or(0.);
    (dx, dy)
}

fn find_matching_tspan_close(inner: &str) -> Option<usize> {
    let mut depth = 1usize;
    let mut cursor = 0usize;
    while depth > 0 {
        let next_open = inner[cursor..].find("<tspan").map(|i| cursor + i);
        let next_close = inner[cursor..].find("</tspan>").map(|i| cursor + i);
        match (next_open, next_close) {
            (Some(open), Some(close)) if open < close => {
                let close_gt = inner[open..].find('>').map_or(inner.len(), |i| open + i);
                if !inner[open..close_gt].ends_with('/') {
                    depth += 1;
                }
                cursor = close_gt + 1;
            }
            (_, Some(close)) => {
                depth -= 1;
                if depth == 0 {
                    return Some(close);
                }
                cursor = close + "</tspan>".len();
            }
            _ => return None,
        }
    }
    None
}

fn tspan_lines(body: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest = body;
    while let Some(open) = rest.find("<tspan") {
        let after = &rest[open..];
        let Some(tag_end) = after.find('>') else {
            break;
        };
        let tag = &after[..tag_end];
        if tag.ends_with('/') {
            rest = &after[tag_end + 1..];
            continue;
        }
        let is_row = tag.contains("text-outer-tspan") || tag.contains("class=\"row");
        if !is_row {
            rest = &after[tag_end + 1..];
            continue;
        }
        let inner = &after[tag_end + 1..];
        let Some(close) = find_matching_tspan_close(inner) else {
            break;
        };
        let line = visible_text(&inner[..close]);
        if !line.is_empty() {
            lines.push(line);
        }
        rest = &inner[close + "</tspan>".len()..];
    }
    if lines.is_empty() {
        let single = visible_text(body);
        if !single.is_empty() {
            lines.push(single);
        }
    }
    lines
}

struct PositionedText {
    x: f64,
    y: f64,
    has_explicit_xy: bool,
    attributes: String,
    content: String,
    lines: Vec<String>,
    node_rect_width: Option<f64>,
}

impl PositionedText {
    fn font_size(&self) -> f64 {
        attr_value(&self.attributes, "font-size")
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(13.0)
    }

    fn anchor(&self) -> String {
        attr_value(&self.attributes, "text-anchor")
            .unwrap_or("middle")
            .to_owned()
    }

    fn max_line_estimated_width(&self) -> f64 {
        let font_size = self.font_size();
        self.lines
            .iter()
            .map(|line| estimated_text_width(line, font_size))
            .fold(0.0_f64, f64::max)
    }
}

fn positioned_text_nodes(svg: &str) -> Vec<PositionedText> {
    let mut nodes = Vec::new();
    let mut stack: Vec<(f64, f64, Option<f64>)> = vec![(0., 0., None)];
    let mut rest = svg;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt..];
        if rest.starts_with("</g>") {
            if stack.len() > 1 {
                stack.pop();
            }
            rest = &rest[4..];
            continue;
        }
        if rest.starts_with("<g")
            && rest[2..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_whitespace() || c == '>' || c == '/')
        {
            let Some(end) = rest.find('>') else {
                break;
            };
            let self_closing = rest[..end].ends_with('/');
            if !self_closing {
                let attrs = &rest[2..end];
                let (dx, dy) = parse_translate(attrs);
                let (px, py, p_width) = *stack.last().unwrap_or(&(0., 0., None));
                let node_w = if attr_value(attrs, "class")
                    .is_some_and(|class| class.split_whitespace().any(|tok| tok == "node"))
                {
                    None
                } else {
                    p_width
                };
                stack.push((px + dx, py + dy, node_w));
            }
            rest = &rest[end + 1..];
            continue;
        }
        if rest.starts_with("<rect")
            && rest[5..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_whitespace() || c == '>' || c == '/')
        {
            let Some(end) = rest.find('>') else {
                break;
            };
            let attrs = &rest[5..end];
            if attr_value(attrs, "class").is_some_and(|class| class.contains("label-container"))
                && let Some(width) =
                    attr_value(attrs, "width").and_then(|v| v.trim().parse::<f64>().ok())
                && let Some(top) = stack.last_mut()
            {
                top.2 = Some(width);
            }
            rest = &rest[end + 1..];
            continue;
        }
        if rest.starts_with("<text")
            && rest[5..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_whitespace() || c == '>')
        {
            let Some(end_of_tag) = rest.find('>') else {
                break;
            };
            let attributes = rest[5..end_of_tag].to_owned();
            let body = &rest[end_of_tag + 1..];
            let Some(close) = body.find("</text>") else {
                break;
            };
            let inner = &body[..close];
            let content = visible_text(inner);
            if !content.is_empty() {
                let (tx, ty, node_rect_width) = *stack.last().unwrap_or(&(0., 0., None));
                let explicit_x =
                    attr_value(&attributes, "x").and_then(|v| v.trim().parse::<f64>().ok());
                let explicit_y =
                    attr_value(&attributes, "y").and_then(|v| v.trim().parse::<f64>().ok());
                nodes.push(PositionedText {
                    x: tx + explicit_x.unwrap_or(0.),
                    y: ty + explicit_y.unwrap_or(0.),
                    has_explicit_xy: explicit_x.is_some() && explicit_y.is_some(),
                    attributes,
                    content,
                    lines: tspan_lines(inner),
                    node_rect_width,
                });
            }
            rest = &body[close + 7..];
            continue;
        }
        rest = &rest[1..];
    }
    nodes
}

fn assert_label_not_clipped(svg: &str, label: &str) {
    let texts = positioned_text_nodes(svg);
    let rects = shapes(svg, "rect");
    let needle = normalized_label(label);
    let long_texts = texts
        .iter()
        .filter(|text| normalized_text_content(&text.content).contains(&needle))
        .collect::<Vec<_>>();
    assert!(
        texts
            .iter()
            .any(|text| normalized_text_content(&text.content).contains(&needle)),
        "长标签 {label:?} 未出现在任何 <text>"
    );
    for text in long_texts {
        if let Some(node_w) = text.node_rect_width {
            let est = text.max_line_estimated_width();
            assert!(
                est <= node_w + width_tolerance(est),
                "节点内折行标签单行估宽 {est} 超出父 rect 宽 {node_w}"
            );
            continue;
        }
        assert!(text.has_explicit_xy, "非节点内长标签 text 应有 x/y");
        let est = text.max_line_estimated_width();
        let overflow = match text.anchor().as_str() {
            "middle" => est / 2.,
            "end" => est,
            _ => 0.,
        };
        let parent = rects
            .iter()
            .find(|rect| match (rect.attr("y"), rect.attr("height")) {
                (Some(ry), Some(rh)) => text.y >= ry && text.y <= ry + rh,
                _ => false,
            });
        let parent = parent.expect("长标签 text 应有纵向覆盖它的父 rect");
        let rx = parent.attr("x").expect("rect 有 x");
        let rw = parent.attr("width").expect("rect 有 width");
        assert!(
            text.x + overflow <= rx + rw,
            "标签右端 {} 超出父 rect 右端 {}（est {est}）",
            text.x + overflow,
            rx + rw
        );
    }
}

const ASCII_NARROW_PUNCT: &str = ".,:;'\"-!?";

fn char_width_factor(c: char) -> f64 {
    if c.is_ascii_alphanumeric() {
        0.6
    } else if ASCII_NARROW_PUNCT.contains(c) || c.is_ascii_whitespace() {
        0.35
    } else {
        1.0
    }
}

fn estimated_text_width(content: &str, font_size: f64) -> f64 {
    content.chars().map(char_width_factor).sum::<f64>() * font_size
}

fn anchored_span(x: f64, width: f64, anchor: &str) -> (f64, f64) {
    match anchor {
        "middle" => (x - width / 2., x + width / 2.),
        "end" => (x - width, x),
        _ => (x, x + width),
    }
}

fn width_tolerance(estimated: f64) -> f64 {
    0.15 * estimated + 2.
}

struct ViewBox {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn root_view_box(svg: &str) -> ViewBox {
    let root = root_svg_tag(svg);
    let value = attr_value(root, "viewBox").expect("根 svg 应有 viewBox");
    let mut nums = value
        .split_whitespace()
        .map(|token| token.parse::<f64>().expect("viewBox 应为四个数值"))
        .collect::<Vec<_>>();
    assert_eq!(nums.len(), 4, "viewBox 应为四个数值：{value:?}");
    let height = nums.pop().expect("viewBox height");
    let width = nums.pop().expect("viewBox width");
    let y = nums.pop().expect("viewBox y");
    let x = nums.pop().expect("viewBox x");
    ViewBox {
        x,
        y,
        width,
        height,
    }
}

fn assert_text_within_root_view_box(svg: &str) {
    let view_box = root_view_box(svg);
    let mut violations = Vec::new();
    for text in positioned_text_nodes(svg) {
        let x = text.x;
        let y = text.y;
        let est = text.max_line_estimated_width();
        let tolerance = width_tolerance(est);
        let (left, right) = anchored_span(x, est, &text.anchor());
        let font_size = text.font_size();
        let top = y - font_size;
        let bottom = y + 0.2 * font_size;
        let horizontal_inside =
            left >= view_box.x - tolerance && right <= view_box.x + view_box.width + tolerance;
        let vertical_inside =
            top >= view_box.y - tolerance && bottom <= view_box.y + view_box.height + tolerance;
        if !horizontal_inside {
            violations.push(format!(
                "文本 {:?} 横向越界：x {x}，估宽 {est}，anchor {:?}，占位 [{left}, {right}]，viewBox 横向 [{}, {}]，容差 {tolerance}",
                text.content,
                text.anchor(),
                view_box.x,
                view_box.x + view_box.width,
            ));
        }
        if !vertical_inside {
            violations.push(format!(
                "文本 {:?} 纵向越界：y {y}，字号 {font_size}，占位 [{top}, {bottom}]，viewBox 纵向 [{}, {}]，容差 {tolerance}",
                text.content,
                view_box.y,
                view_box.y + view_box.height,
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "{} 条文本越出根 viewBox：\n{}",
        violations.len(),
        violations.join("\n")
    );
}

#[derive(Debug, Clone, Copy)]
struct SamplePoint {
    x: f64,
    y: f64,
}

#[derive(Debug, Clone, Copy)]
struct RoundedRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    corner_radius: f64,
}

impl RoundedRect {
    fn contains(&self, point: &SamplePoint) -> bool {
        self.contains_with_slack(point, 0.)
    }

    fn contains_with_slack(&self, point: &SamplePoint, slack: f64) -> bool {
        if point.x < self.x - slack
            || point.x > self.x + self.width + slack
            || point.y < self.y - slack
            || point.y > self.y + self.height + slack
        {
            return false;
        }
        let radius = self
            .corner_radius
            .min(self.width / 2.)
            .min(self.height / 2.);
        if radius <= 0. {
            return true;
        }
        let clamped_x = point.x.clamp(self.x + radius, self.x + self.width - radius);
        let clamped_y = point
            .y
            .clamp(self.y + radius, self.y + self.height - radius);
        let dx = point.x - clamped_x;
        let dy = point.y - clamped_y;
        dx * dx + dy * dy <= (radius + slack) * (radius + slack)
    }
}

fn space_bounded_attr<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let pattern = format!(" {name}=\"");
    let start = attributes.find(&pattern)? + pattern.len();
    let rest = &attributes[start..];
    Some(rest.split('"').next().unwrap_or(""))
}

fn numeric_attr(attributes: &str, name: &str) -> Option<f64> {
    space_bounded_attr(attributes, name).and_then(|value| value.trim().parse().ok())
}

struct RectRecord {
    rect: RoundedRect,
    edge_id: Option<String>,
    semi_transparent: bool,
    stroked_opaque: bool,
    canvas_backdrop: bool,
}

fn svg_rect_records(svg: &str) -> Vec<RectRecord> {
    let mut records = Vec::new();
    let mut stack: Vec<(f64, f64, bool, bool)> = vec![(0., 0., false, false)];
    let mut rest = svg;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt..];
        if rest.starts_with("</g>") {
            if stack.len() > 1 {
                stack.pop();
            }
            rest = &rest[4..];
            continue;
        }
        if rest.starts_with("<g")
            && rest[2..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_whitespace() || c == '>' || c == '/')
        {
            let Some(end) = rest.find('>') else {
                break;
            };
            if !rest[..end].ends_with('/') {
                let attrs = &rest[2..end];
                let (dx, dy) = parse_translate(attrs);
                let (px, py, parent_node, parent_edge_label) =
                    *stack.last().unwrap_or(&(0., 0., false, false));
                let class = attr_value(attrs, "class").unwrap_or("");
                let next_node = parent_node || class.split_whitespace().any(|tok| tok == "node");
                let next_edge_label =
                    parent_edge_label || class.split_whitespace().any(|tok| tok == "edgeLabel");
                stack.push((px + dx, py + dy, next_node, next_edge_label));
            }
            rest = &rest[end + 1..];
            continue;
        }
        if rest.starts_with("<rect")
            && rest[5..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_whitespace() || c == '>' || c == '/')
        {
            let Some(end) = rest.find('>') else {
                break;
            };
            let attrs = &rest[5..end];
            let (tx, ty, in_node, in_edge_label) = *stack.last().unwrap_or(&(0., 0., false, false));
            let semi_transparent = space_bounded_attr(attrs, "fill-opacity").is_some()
                || space_bounded_attr(attrs, "opacity").is_some();
            let fill = space_bounded_attr(attrs, "fill");
            let stroke = space_bounded_attr(attrs, "stroke");
            let class = attr_value(attrs, "class").unwrap_or("");
            let x = tx + numeric_attr(attrs, "x").unwrap_or(0.);
            let y = ty + numeric_attr(attrs, "y").unwrap_or(0.);
            let width = numeric_attr(attrs, "width").unwrap_or(0.);
            let height = numeric_attr(attrs, "height").unwrap_or(0.);
            let is_merman_node = in_node && class.contains("label-container");
            let is_merman_edge_label = in_edge_label && class.contains("background");
            let edge_id = space_bounded_attr(attrs, "data-edge-id")
                .map(str::to_owned)
                .or_else(|| is_merman_edge_label.then(|| "edge-label".to_owned()));
            if width > 0. && height > 0. {
                records.push(RectRecord {
                    rect: RoundedRect {
                        x,
                        y,
                        width,
                        height,
                        corner_radius: numeric_attr(attrs, "rx").unwrap_or(0.),
                    },
                    edge_id,
                    semi_transparent,
                    stroked_opaque: is_merman_node
                        || (fill.is_some()
                            && fill != Some("none")
                            && stroke.is_some()
                            && stroke != Some("none")
                            && !semi_transparent),
                    canvas_backdrop: x == 0. && y == 0. && !in_node && !in_edge_label,
                });
            }
            rest = &rest[end + 1..];
            continue;
        }
        rest = &rest[1..];
    }
    records
}

#[derive(Debug, Clone, Copy)]
enum PathSegment {
    Line {
        from: SamplePoint,
        to: SamplePoint,
    },
    Quadratic {
        from: SamplePoint,
        control: SamplePoint,
        to: SamplePoint,
    },
    Cubic {
        from: SamplePoint,
        control_a: SamplePoint,
        control_b: SamplePoint,
        to: SamplePoint,
    },
}

impl PathSegment {
    fn start(&self) -> SamplePoint {
        match *self {
            PathSegment::Line { from, .. }
            | PathSegment::Quadratic { from, .. }
            | PathSegment::Cubic { from, .. } => from,
        }
    }

    fn end(&self) -> SamplePoint {
        match *self {
            PathSegment::Line { to, .. }
            | PathSegment::Quadratic { to, .. }
            | PathSegment::Cubic { to, .. } => to,
        }
    }

    fn length(&self) -> f64 {
        match *self {
            PathSegment::Line { from, to } => point_distance(from, to),
            PathSegment::Quadratic { from, control, to } => {
                point_distance(from, control) + point_distance(control, to)
            }
            PathSegment::Cubic {
                from,
                control_a,
                control_b,
                to,
            } => {
                point_distance(from, control_a)
                    + point_distance(control_a, control_b)
                    + point_distance(control_b, to)
            }
        }
    }

    fn point_at(&self, t: f64) -> SamplePoint {
        match *self {
            PathSegment::Line { from, to } => lerp_point(from, to, t),
            PathSegment::Quadratic { from, control, to } => SamplePoint {
                x: quadratic_bezier(from.x, control.x, to.x, t),
                y: quadratic_bezier(from.y, control.y, to.y, t),
            },
            PathSegment::Cubic {
                from,
                control_a,
                control_b,
                to,
            } => SamplePoint {
                x: cubic_bezier(from.x, control_a.x, control_b.x, to.x, t),
                y: cubic_bezier(from.y, control_a.y, control_b.y, to.y, t),
            },
        }
    }
}

fn point_distance(from: SamplePoint, to: SamplePoint) -> f64 {
    ((to.x - from.x).powi(2) + (to.y - from.y).powi(2)).sqrt()
}

fn lerp_point(from: SamplePoint, to: SamplePoint, t: f64) -> SamplePoint {
    SamplePoint {
        x: from.x + (to.x - from.x) * t,
        y: from.y + (to.y - from.y) * t,
    }
}

fn quadratic_bezier(from: f64, control: f64, to: f64, t: f64) -> f64 {
    let inverse = 1. - t;
    inverse * inverse * from + 2. * inverse * t * control + t * t * to
}

fn cubic_bezier(from: f64, control_a: f64, control_b: f64, to: f64, t: f64) -> f64 {
    let inverse = 1. - t;
    inverse * inverse * inverse * from
        + 3. * inverse * inverse * t * control_a
        + 3. * inverse * t * t * control_b
        + t * t * t * to
}

fn parse_coord_pair(token: &str) -> Option<SamplePoint> {
    let (x, y) = token.split_once(',')?;
    Some(SamplePoint {
        x: x.trim().parse().ok()?,
        y: y.trim().parse().ok()?,
    })
}

fn path_command_token(token: &str) -> Option<char> {
    let mut chars = token.chars();
    let first = chars.next()?;
    (chars.next().is_none() && first.is_ascii_uppercase()).then_some(first)
}

fn emit_path_command(
    command: char,
    points: &[SamplePoint],
    position: &mut Option<SamplePoint>,
) -> Vec<PathSegment> {
    let mut segments = Vec::new();
    match command {
        'M' => {
            *position = points.first().copied();
        }
        'L' => {
            for point in points {
                if let Some(from) = *position {
                    segments.push(PathSegment::Line { from, to: *point });
                }
                *position = Some(*point);
            }
        }
        'Q' => {
            for pair in points.chunks(2) {
                if pair.len() == 2
                    && let Some(from) = *position
                {
                    segments.push(PathSegment::Quadratic {
                        from,
                        control: pair[0],
                        to: pair[1],
                    });
                    *position = Some(pair[1]);
                }
            }
        }
        'C' => {
            for triple in points.chunks(3) {
                if triple.len() == 3
                    && let Some(from) = *position
                {
                    segments.push(PathSegment::Cubic {
                        from,
                        control_a: triple[0],
                        control_b: triple[1],
                        to: triple[2],
                    });
                    *position = Some(triple[2]);
                }
            }
        }
        _ => {}
    }
    segments
}

fn parse_path_segments(d: &str) -> Vec<PathSegment> {
    let mut normalized = String::with_capacity(d.len() + 16);
    for ch in d.chars() {
        if ch.is_ascii_uppercase() {
            normalized.push(' ');
            normalized.push(ch);
            normalized.push(' ');
        } else {
            normalized.push(ch);
        }
    }
    let mut segments = Vec::new();
    let mut position: Option<SamplePoint> = None;
    let mut command = ' ';
    let mut pending: Vec<SamplePoint> = Vec::new();
    for token in normalized.split_whitespace() {
        if let Some(next) = path_command_token(token) {
            if command != ' ' {
                segments.extend(emit_path_command(command, &pending, &mut position));
            }
            command = next;
            pending.clear();
        } else if let Some(point) = parse_coord_pair(token) {
            pending.push(point);
        }
    }
    if command != ' ' {
        segments.extend(emit_path_command(command, &pending, &mut position));
    }
    segments
}

const MIN_SAMPLE_INTERVALS_PER_SEGMENT: usize = 7;
const DEGRADED_SAMPLE_INTERVALS_PER_SEGMENT: usize = 1;
const MAX_SAMPLE_STEP_PX: f64 = 32.;
const EDGE_ANCHOR_SLACK_PX: f64 = 2.;
const LABEL_ZONE_PADDING_PX: f64 = 2.;

#[derive(Debug, Clone, Copy)]
enum SamplingDensity {
    Full,
    Degraded,
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "段长换算只用于加密采样，截断只会减少加密、不影响每段 ≥8 点的下限"
)]
#[expect(
    clippy::cast_sign_loss,
    reason = "length_steps 已先经 max(0.) 收敛为非负，符号损失不可能发生"
)]
fn sample_interval_count(segment: &PathSegment, density: SamplingDensity) -> usize {
    match density {
        SamplingDensity::Full => {
            let length_steps = (segment.length() / MAX_SAMPLE_STEP_PX).ceil();
            MIN_SAMPLE_INTERVALS_PER_SEGMENT.max(length_steps.max(0.) as usize)
        }
        SamplingDensity::Degraded => DEGRADED_SAMPLE_INTERVALS_PER_SEGMENT,
    }
}

#[expect(clippy::cast_precision_loss, reason = "采样点序号转 f64 计算 t 参数")]
fn sample_segment(segment: &PathSegment, density: SamplingDensity) -> Vec<SamplePoint> {
    let intervals = sample_interval_count(segment, density);
    (0..=intervals)
        .map(|step| segment.point_at(step as f64 / intervals as f64))
        .collect()
}

struct EdgeGeometry {
    id: String,
    start: SamplePoint,
    end: SamplePoint,
    segments: Vec<PathSegment>,
}

fn svg_edge_paths(svg: &str) -> Vec<EdgeGeometry> {
    shapes(svg, "path")
        .iter()
        .filter(|shape| {
            space_bounded_attr(&shape.attributes, "class") == Some("edgePath")
                || space_bounded_attr(&shape.attributes, "data-edge") == Some("true")
        })
        .filter_map(|shape| {
            let d = space_bounded_attr(&shape.attributes, "d")?;
            let segments = parse_path_segments(d);
            let start = segments.first()?.start();
            let end = segments.last()?.end();
            let id = space_bounded_attr(&shape.attributes, "data-edge-id")
                .or_else(|| space_bounded_attr(&shape.attributes, "data-id"))
                .or_else(|| space_bounded_attr(&shape.attributes, "id"))?
                .to_owned();
            Some(EdgeGeometry {
                id,
                start,
                end,
                segments,
            })
        })
        .collect()
}

fn edge_label_text_zones(svg: &str, label_anchor_rects: &[RoundedRect]) -> Vec<RoundedRect> {
    text_nodes(svg)
        .iter()
        .filter_map(|text| {
            let x = text.attr("x")?;
            let y = text.attr("y")?;
            let anchor_point = SamplePoint { x, y };
            let anchored = label_anchor_rects
                .iter()
                .any(|rect| rect.contains(&anchor_point));
            if !anchored {
                return None;
            }
            let (left, right) = anchored_span(x, text.estimated_width(), &text.anchor());
            let font_size = text.font_size();
            Some(RoundedRect {
                x: left - LABEL_ZONE_PADDING_PX,
                y: y - font_size - LABEL_ZONE_PADDING_PX,
                width: right - left + 2. * LABEL_ZONE_PADDING_PX,
                height: font_size * 1.2 + 2. * LABEL_ZONE_PADDING_PX,
                corner_radius: 0.,
            })
        })
        .collect()
}

#[derive(Debug)]
struct NodeCrossing {
    edge_id: String,
    node: RoundedRect,
    point: SamplePoint,
}

fn anchored_node_indices(edge: &EdgeGeometry, nodes: &[RoundedRect]) -> Vec<usize> {
    nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| {
            node.contains_with_slack(&edge.start, EDGE_ANCHOR_SLACK_PX)
                || node.contains_with_slack(&edge.end, EDGE_ANCHOR_SLACK_PX)
        })
        .map(|(index, _)| index)
        .collect()
}

fn crossings_at_point(
    edge_id: &str,
    point: SamplePoint,
    nodes: &[RoundedRect],
    anchored: &[usize],
    exclusion_zones: &[RoundedRect],
) -> Vec<NodeCrossing> {
    if exclusion_zones.iter().any(|zone| zone.contains(&point)) {
        return Vec::new();
    }
    nodes
        .iter()
        .enumerate()
        .filter(|(index, node)| !anchored.contains(index) && node.contains(&point))
        .map(|(_, node)| NodeCrossing {
            edge_id: edge_id.to_owned(),
            node: *node,
            point,
        })
        .collect()
}

fn node_crossings(
    edges: &[EdgeGeometry],
    nodes: &[RoundedRect],
    exclusion_zones: &[RoundedRect],
    density: SamplingDensity,
) -> Vec<NodeCrossing> {
    let mut crossings = Vec::new();
    for edge in edges {
        let anchored = anchored_node_indices(edge, nodes);
        for segment in &edge.segments {
            for point in sample_segment(segment, density) {
                crossings.extend(crossings_at_point(
                    &edge.id,
                    point,
                    nodes,
                    &anchored,
                    exclusion_zones,
                ));
            }
        }
    }
    crossings
}

fn svg_node_crossing_reports(svg: &str, density: SamplingDensity) -> Vec<String> {
    let records = svg_rect_records(svg);
    let node_rects: Vec<RoundedRect> = records
        .iter()
        .filter(|record| record.stroked_opaque && !record.canvas_backdrop)
        .map(|record| record.rect)
        .collect();
    let exclusion_zones: Vec<RoundedRect> = records
        .iter()
        .filter(|record| {
            (record.semi_transparent || record.edge_id.is_some()) && !record.canvas_backdrop
        })
        .map(|record| record.rect)
        .collect();
    let label_anchor_rects: Vec<RoundedRect> = records
        .iter()
        .filter(|record| record.edge_id.is_some() && !record.canvas_backdrop)
        .map(|record| record.rect)
        .collect();
    let mut zones = exclusion_zones;
    zones.extend(edge_label_text_zones(svg, &label_anchor_rects));
    let edges = svg_edge_paths(svg);
    node_crossings(&edges, &node_rects, &zones, density)
        .iter()
        .map(|crossing| {
            format!(
                "边 {} 采样点 ({:.2},{:.2}) 落在节点 rect [{:.2},{:.2} w {:.2} h {:.2} rx {:.2}] 内",
                crossing.edge_id,
                crossing.point.x,
                crossing.point.y,
                crossing.node.x,
                crossing.node.y,
                crossing.node.width,
                crossing.node.height,
                crossing.node.corner_radius
            )
        })
        .collect()
}

fn straight_edge(id: &str, from: (f64, f64), to: (f64, f64)) -> EdgeGeometry {
    let start = SamplePoint {
        x: from.0,
        y: from.1,
    };
    let end = SamplePoint { x: to.0, y: to.1 };
    EdgeGeometry {
        id: id.to_owned(),
        start,
        end,
        segments: vec![PathSegment::Line {
            from: start,
            to: end,
        }],
    }
}

fn crossing_fixture() -> (EdgeGeometry, RoundedRect) {
    (
        straight_edge("edge-0", (0., 50.), (200., 50.)),
        RoundedRect {
            x: 80.,
            y: 20.,
            width: 40.,
            height: 60.,
            corner_radius: 3.,
        },
    )
}

#[test]
#[expect(
    clippy::float_cmp,
    reason = "d 字面量坐标是精确十进制数，解析结果按精确相等锁定"
)]
fn parse_path_segments_covers_line_quadratic_cubic() {
    let segments = parse_path_segments("M 0,0 L 10,0 Q 14,0 14,4 C 14,8 10,10 6,10");
    assert_eq!(segments.len(), 3);
    assert!(
        matches!(&segments[0], PathSegment::Line { from, to }
            if from.x == 0. && from.y == 0. && to.x == 10. && to.y == 0.),
        "首段应为 Line"
    );
    assert!(
        matches!(&segments[1], PathSegment::Quadratic { control, .. }
            if control.x == 14. && control.y == 0.),
        "次段应为 Quadratic"
    );
    assert!(
        matches!(&segments[2], PathSegment::Cubic { to, .. } if to.x == 6. && to.y == 10.),
        "末段应为 Cubic"
    );
    let polyline = parse_path_segments("M 0,0 L 5,5 L 10,0");
    assert_eq!(polyline.len(), 2);
    assert_eq!(polyline[1].end().x, 10.);
}

#[test]
fn rounded_rect_hit_respects_corner_radius() {
    let rect = RoundedRect {
        x: 0.,
        y: 0.,
        width: 10.,
        height: 10.,
        corner_radius: 3.,
    };
    assert!(rect.contains(&SamplePoint { x: 5., y: 0. }));
    assert!(rect.contains(&SamplePoint { x: 1., y: 1. }));
    assert!(
        !rect.contains(&SamplePoint { x: 0.5, y: 0.5 }),
        "圆角象限内距圆心超出半径不应命中"
    );
    assert!(!rect.contains(&SamplePoint { x: 11., y: 5. }));
    let sharp = RoundedRect {
        corner_radius: 0.,
        ..rect
    };
    assert!(
        sharp.contains(&SamplePoint { x: 0.5, y: 0.5 }),
        "无 rx 时按直角矩形判定"
    );
}

#[test]
fn dense_sampling_detects_known_node_crossing() {
    let (edge, node) = crossing_fixture();
    let crossings = node_crossings(&[edge], &[node], &[], SamplingDensity::Full);
    assert_eq!(
        crossings.len(),
        2,
        "已知穿节点的折线应命中恰好两个内部采样点"
    );
    for crossing in &crossings {
        assert!(
            crossing.point.x > node.x && crossing.point.x < node.x + node.width,
            "命中点应落在节点横向内部：{:.2}",
            crossing.point.x
        );
    }
}

#[test]
fn degraded_two_point_sampling_misses_known_node_crossing() {
    let (edge, node) = crossing_fixture();
    let crossings = node_crossings(&[edge], &[node], &[], SamplingDensity::Degraded);
    assert!(
        crossings.is_empty(),
        "每段仅取两端点时应已知穿越漏检：{crossings:?}"
    );
}

#[test]
fn crossings_under_overlay_zones_are_not_reported() {
    let (edge, node) = crossing_fixture();
    let overlay = RoundedRect {
        corner_radius: 0.,
        ..node
    };
    let crossings = node_crossings(&[edge], &[node], &[overlay], SamplingDensity::Full);
    assert!(
        crossings.is_empty(),
        "命中点落在半透明覆盖区/标签底 rect 内不应计穿越"
    );
}

#[test]
fn edge_anchored_nodes_are_exempt() {
    let node = RoundedRect {
        x: 80.,
        y: 20.,
        width: 40.,
        height: 60.,
        corner_radius: 3.,
    };
    let edge = straight_edge("edge-0", (100., 50.), (300., 50.));
    let crossings = node_crossings(&[edge], &[node], &[], SamplingDensity::Full);
    assert!(crossings.is_empty(), "边两端锚定的节点应豁免");
}

#[test]
fn edge_anchor_slack_covers_rounded_corner() {
    let node = RoundedRect {
        x: 80.,
        y: 20.,
        width: 40.,
        height: 60.,
        corner_radius: 3.,
    };
    let edge = straight_edge("edge-0", (79., 50.), (300., 50.));
    let crossings = node_crossings(&[edge], &[node], &[], SamplingDensity::Full);
    assert!(
        crossings.is_empty(),
        "端点贴在圆角边界外侧 2px 容差内仍应豁免锚定节点"
    );
}

#[test]
fn char_width_factor_table_is_locked() {
    for c in "字图示意调度流程汉".chars() {
        assert_eq!(char_width_factor(c), 1.0, "CJK 全角 {c} 应为 1.0em");
    }
    for c in "abzABZ019".chars() {
        assert_eq!(char_width_factor(c), 0.6, "ASCII 字母数字 {c} 应为 0.6em");
    }
    for c in ".,:;'\"-!? ".chars() {
        assert_eq!(
            char_width_factor(c),
            0.35,
            "ASCII 窄标点/空白 {c:?} 应为 0.35em"
        );
    }
    for c in "→（）🦀≠".chars() {
        assert_eq!(char_width_factor(c), 1.0, "未知字符 {c} 保守按 1.0em");
    }
}

#[test]
fn estimated_text_width_sums_per_char() {
    let size = 10.0;
    assert_eq!(estimated_text_width("", size), 0.0);
    assert_eq!(estimated_text_width("字", size), size);
    assert_eq!(estimated_text_width("a", size), 0.6 * size);
    assert_eq!(estimated_text_width(".", size), 0.35 * size);
    assert_eq!(
        estimated_text_width("a字.", size),
        (0.6 + 1.0 + 0.35) * size
    );
}

#[test]
fn anchored_span_three_branches() {
    assert_eq!(anchored_span(10.0, 6.0, "start"), (10.0, 16.0));
    assert_eq!(anchored_span(10.0, 6.0, "middle"), (7.0, 13.0));
    assert_eq!(anchored_span(10.0, 6.0, "end"), (4.0, 10.0));
    assert_eq!(
        anchored_span(10.0, 6.0, ""),
        (10.0, 16.0),
        "缺失 anchor 默认 start"
    );
}

#[test]
fn width_tolerance_formula_is_locked() {
    assert_eq!(width_tolerance(100.0), 17.0);
    assert_eq!(width_tolerance(0.0), 2.0);
    assert_eq!(width_tolerance(40.0), 8.0);
}

#[gpui_kit::test]
fn flowchart_lr_renders_chinese_labels(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let svg = rendered_fixture("flowchart_lr", &theme);
        assert_structure(&svg, &["开发者", "预览页", "diagrams 模块"]);
    });
}

#[gpui_kit::test]
fn flowchart_tb_renders_chinese_labels(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let svg = rendered_fixture("flowchart_tb", &theme);
        assert_structure(&svg, &["mermaid 块", "SVG 渲染", "代码块回退"]);
    });
}

#[gpui_kit::test]
fn flowchart_subgraph_renders_chinese_labels(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let svg = rendered_fixture("flowchart_subgraph", &theme);
        assert_structure(&svg, &["技能页", "专家团页", "技能列表", "专家详情"]);
    });
}

#[gpui_kit::test]
fn sequence_renders_chinese_messages(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let svg = rendered_fixture("sequence", &theme);
        assert_structure(&svg, &["开发者", "打开 Markdown 预览", "返回渲染后的图"]);
    });
}

#[gpui_kit::test]
fn pie_renders_chinese_slices(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let source = fixture_source("pie").replace("\n  评审 : 5", "\n  \"评审\" : 5");
        let svg = render_svg(&source, &theme).expect("pie 应渲染成功");
        assert_structure(&svg, &["工时分布", "开发", "评审"]);
    });
}

#[gpui_kit::test]
fn gantt_renders_chinese_tasks(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let svg = rendered_fixture("gantt", &theme);
        assert_structure(&svg, &["迭代计划", "开发", "任务一", "任务二"]);
    });
}

#[gpui_kit::test]
fn state_renders_chinese_states(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let svg = rendered_fixture("state", &theme);
        assert_structure(&svg, &["空闲", "运行中", "启动"]);
    });
}

#[gpui_kit::test]
fn class_renders_chinese_members(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let svg = rendered_fixture("class", &theme);
        assert_structure(&svg, &["动物", "狗"]);
    });
}

#[gpui_kit::test]
fn er_renders_chinese_entities(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let svg = rendered_fixture("er", &theme);
        assert_structure(&svg, &["客户", "订单", "下单"]);
    });
}

#[gpui_kit::test]
fn flowchart_long_label_is_not_clipped(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let svg = rendered_fixture("flowchart_long_label", &theme);
        let label = "统一共享入口输入markdown文本与主题令牌输出渲染结果";
        assert!(label.chars().count() >= 12);
        assert_label_not_clipped(&svg, label);
    });
}

#[gpui_kit::test]
fn sequence_long_label_is_not_clipped(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let svg = rendered_fixture("sequence_long_label", &theme);
        let label = "在技能页查看一段超过十二个汉字的超长消息标签";
        assert!(label.chars().count() >= 12);
        assert_label_not_clipped(&svg, label);
    });
}

#[gpui_kit::test]
fn radar_beta_is_supported_and_renders_svg(cx: &mut gpui_kit::TestAppContext) {
    let source = "radar-beta\n  title 能力雷达\n  axis a[\"架构\"], b[\"编码\"], c[\"测试\"], d[\"文档\"], e[\"性能\"]\n  curve current[\"当前\"]{80, 90, 85, 70, 75}\n";
    assert_eq!(classify(source), Verdict::Supported);
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let svg = render_svg(source, &theme).expect("radar-beta 应渲染成功");
        assert_structure(&svg, &["能力雷达", "架构", "编码", "测试"]);
    });
}

#[test]
fn plain_text_falls_back_to_unsupported() {
    assert!(matches!(
        classify("这是一段纯文本"),
        Verdict::Unsupported("无法识别图类型")
    ));
}

#[test]
fn truncated_type_token_falls_back_to_unsupported() {
    let source = fixture_source("flowchart_lr");
    let cut_to_type_token = &source[..5];
    assert_eq!(
        classify(cut_to_type_token),
        Verdict::Unsupported("无法识别图类型")
    );
    let fallback = Fallback::Unsupported("无法识别图类型");
    assert_eq!(fallback.label(), "不支持");
    assert_eq!(fallback.reason(), "无法识别图类型");
}

#[gpui_kit::test]
fn oversized_source_falls_back_to_too_long(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let long = format!("flowchart LR\n  {}", "a".repeat(MAX_SOURCE_LEN));
        assert_eq!(render_svg(&long, &theme), Err(Fallback::TooLong));
        assert_eq!(Fallback::TooLong.reason(), "源超过 32 KiB 上限");
    });
}

const RUN_TASKS_SKILL_DOC: &str = include_str!("../../../assets/skills/run-tasks/SKILL.md");
const TO_TASKS_SKILL_DOC: &str = include_str!("../../../assets/skills/to-tasks/SKILL.md");
const STUDIO_SCHEDULE_MANAGE_SPEC_DOC: &str =
    include_str!("../../../.forge/specs/studio-schedule-manage/spec.md");

fn mermaid_block_under_heading(doc: &str, heading: &str) -> String {
    let section = doc
        .find(heading)
        .unwrap_or_else(|| panic!("文档缺「{heading}」小节"));
    let rest = &doc[section..];
    let fence = rest
        .find("```mermaid\n")
        .unwrap_or_else(|| panic!("「{heading}」小节缺 mermaid 块"));
    let after_fence = &rest[fence + "```mermaid\n".len()..];
    let close = after_fence.find("\n```").expect("mermaid 块未闭合");
    after_fence[..close].to_owned()
}

fn dispatch_flow_source(skill_doc: &str) -> String {
    mermaid_block_under_heading(skill_doc, "## 调度流程")
}

/// 正本里的 `{{tool:<name>}}` 按 Agent 渲染时才映射成宿主工具名；图只关心标签文字，
/// 这里统一展开为规范工具名。
fn expand_tool_placeholders(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find("{{tool:") {
        out.push_str(&rest[..start]);
        let after = &rest[start + "{{tool:".len()..];
        let end = after.find("}}").expect("tool 占位未闭合");
        out.push_str(&after[..end]);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}
const RUN_TASKS_NODE_LABELS: &[&str] = &[
    "用户要求调度某容器的任务",
    "首次调 claim_task(slug)",
    "按回执枚举分流",
    "Stop hook 自动送回执",
    "派回执指定的专家子代理（找不到该子代理时改派子代理 forge-worker）",
    "按 blocked.kind 分流：scope-mismatch / env-blocked 由主 Agent 直接复核并调 submit_triage，其余派 triage-analyst",
    "未派发/需重派则派子代理 triage-analyst，否则等待",
    "等待在途 worker；若已结束未结算，征得用户同意后 transition_task 转为状态 interrupted 再 claim_task",
    "如实转达编排链顺序，不绕过",
    "完整转达待裁决事项并暂停",
    "派子代理 architect / code-reviewer / ac-auditor 交叉评审 → 逐张 review_task_ac",
    "只记摘要，不替它结算，结束本轮响应",
    "产生修复卡？",
    "调 claim_task(slug) 重开",
    "复盘 → record_impl_checkpoint(mark='retro-done')",
];

const RUN_TASKS_EDGE_LABELS: &[&str] = &[
    "回执：领到（claimed）",
    "回执：要求处置（triage_required）",
    "回执：处置进行中（triage_in_progress）",
    "回执：达到并发上限（concurrency_limit_reached）",
    "回执：被编排门拒（schedule_blocked）",
    "回执：待裁决（awaiting_human）",
    "回执：没有任务（no_claimable_tasks）",
    "Stop 自动领取",
];

fn normalized_label(label: &str) -> String {
    label.chars().filter(|c| !c.is_whitespace()).collect()
}

fn normalized_text_content(content: &str) -> String {
    let unescaped = content
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    normalized_label(&unescaped)
}

fn assert_labels_present(svg: &str, labels: &[&str]) {
    let texts = text_nodes(svg);
    for label in labels {
        let needle = normalized_label(label);
        assert!(
            texts
                .iter()
                .any(|text| normalized_text_content(&text.content).contains(&needle)),
            "标签 {label:?} 未出现在任何 <text>；实际 text 节点：{:?}",
            texts
                .iter()
                .map(|text| text.content.as_str())
                .collect::<Vec<_>>()
        );
    }
}

#[gpui_kit::test]
fn run_tasks_dispatch_flow_renders_full_label_set(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let source = expand_tool_placeholders(&dispatch_flow_source(RUN_TASKS_SKILL_DOC));
        assert!(
            source.starts_with("flowchart TD"),
            "截取的应为「调度流程」flowchart 块，实际开头：{:?}",
            source.lines().next()
        );
        let svg = render_svg(&source, &theme).expect("run-tasks 调度流程图应渲染成功");
        assert_structure(&svg, &["按回执枚举分流"]);
        assert_labels_present(&svg, RUN_TASKS_NODE_LABELS);
        assert_labels_present(&svg, RUN_TASKS_EDGE_LABELS);
        assert_text_within_root_view_box(&svg);
    });
}

#[gpui_kit::test]
fn run_tasks_dispatch_flow_edges_do_not_cross_nodes(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let source = expand_tool_placeholders(&dispatch_flow_source(RUN_TASKS_SKILL_DOC));
        let svg = render_svg(&source, &theme).expect("run-tasks 调度流程图应渲染成功");
        let edges = svg_edge_paths(&svg);
        assert!(
            edges.len() >= RUN_TASKS_EDGE_LABELS.len(),
            "基准图解析出的边路径数 {} 不足带标签边数 {}",
            edges.len(),
            RUN_TASKS_EDGE_LABELS.len()
        );
        let reports = svg_node_crossing_reports(&svg, SamplingDensity::Full);
        assert!(
            reports.is_empty(),
            "基准图存在边穿过其它节点的采样命中 {} 处：\n{}",
            reports.len(),
            reports.join("\n")
        );
    });
}

const TO_TASKS_NODE_LABELS: &[&str] = &[
    "拆解请求",
    "spec 在场?",
    "读 AC 原文为判据清单",
    "判据由用户给出并逐条列明",
    "逐卡定档 · 依赖排序 · 填空",
    "交付面矩阵:",
    "前后配对类判据在前序交付后是否仍可满足",
    "该卡改口径:",
    "结构断言 + 可红反例 + 收口时整批比对",
    "自查清单",
    "单次 add_tasks 全批",
    "task-reviewer 复核",
    "update_task 修订",
    "派发",
    "停下呈用户",
];

const TO_TASKS_EDGE_LABELS: &[&str] = &[
    "在",
    "缺席",
    "有「前序已改变」",
    "无",
    "阻断级",
    "通过",
    "问题出在 spec 自身",
];

#[gpui_kit::test]
fn to_tasks_flow_renders_multiline_chinese_labels_and_valid_svg(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let source =
            expand_tool_placeholders(&mermaid_block_under_heading(TO_TASKS_SKILL_DOC, "## 流程"));
        assert!(source.starts_with("flowchart TD"));
        assert!(source.contains("<br/>"));
        assert_eq!(classify(&source), Verdict::Supported);

        let svg = render_svg(&source, &theme).expect("to-tasks 流程图应渲染成功");
        assert_structure(&svg, &["拆解请求", "交付面矩阵:", "task-reviewer 复核"]);
        assert_labels_present(&svg, TO_TASKS_NODE_LABELS);
        assert_labels_present(&svg, TO_TASKS_EDGE_LABELS);
        assert!(
            !text_nodes(&svg)
                .iter()
                .any(|node| node.content.contains("<br")),
            "折行标签不应把 <br/> 原样输出到 <text>"
        );
        assert_text_within_root_view_box(&svg);
        let reports = svg_node_crossing_reports(&svg, SamplingDensity::Full);
        assert!(
            reports.is_empty(),
            "to-tasks 流程图存在边穿过其它节点的采样命中 {} 处：\n{}",
            reports.len(),
            reports.join("\n")
        );
    });
}

const SCHEDULE_MANAGE_CORE_NODE_LABELS: &[&str] = &[
    "开发者",
    "项目概览页 → 执行队列区块",
    "创建队列对话框",
    "已完成 / 当前执行 / 排队中 · Spec 进度",
    "跳转规格详情页",
    "落库并刷新区块",
    "历史队列（倒序 · 结束类型与停止原因）",
];

fn quoted_edge_labels(source: &str) -> Vec<&str> {
    let mut labels = Vec::new();
    let mut rest = source;
    while let Some(start) = rest.find("-->|\"") {
        let after = &rest[start + "-->|\"".len()..];
        let Some(end) = after.find("\"|") else {
            break;
        };
        labels.push(&after[..end]);
        rest = &after[end + "\"|".len()..];
    }
    labels
}

#[gpui_kit::test]
fn studio_schedule_manage_journey_strips_edge_quotes_and_renders_multiline_labels(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let source = mermaid_block_under_heading(STUDIO_SCHEDULE_MANAGE_SPEC_DOC, "## 用户旅程");
        assert!(source.starts_with("flowchart LR"));
        assert!(source.contains("<br/>"));
        let quoted_edges = quoted_edge_labels(&source);
        assert!(
            quoted_edges.len() >= 8,
            "studio-schedule-manage 用户旅程图应至少含 8 条带引号边标签，实际 {}",
            quoted_edges.len()
        );
        assert_eq!(classify(&source), Verdict::Supported);

        let svg = render_svg(&source, &theme).expect("studio-schedule-manage 用户旅程图应渲染成功");
        assert_structure(&svg, &["开发者", "项目概览页", "落库并刷新区块"]);
        assert_labels_present(&svg, SCHEDULE_MANAGE_CORE_NODE_LABELS);
        assert_labels_present(&svg, &quoted_edges);

        let texts = text_nodes(&svg);
        assert!(
            !texts.iter().any(|node| node.content.contains("<br")),
            "折行标签不应把 <br/> 原样输出到 <text>"
        );
        for edge_label in &quoted_edges {
            let needle = normalized_label(edge_label);
            let exact_matches = texts
                .iter()
                .filter(|node| normalized_text_content(&node.content) == needle)
                .count();
            assert_eq!(
                exact_matches, 1,
                "带引号边标签 {edge_label:?} 应剥离外层引号后精确出现 1 次，实际：{exact_matches}"
            );
            let quoted_needle = format!("\"{needle}\"");
            assert!(
                !texts
                    .iter()
                    .any(|node| normalized_text_content(&node.content).contains(&quoted_needle)),
                "带引号边标签 {edge_label:?} 不应残留外层双引号"
            );
        }
        assert_text_within_root_view_box(&svg);
        let reports = svg_node_crossing_reports(&svg, SamplingDensity::Full);
        assert!(
            reports.is_empty(),
            "studio-schedule-manage 用户旅程图存在边穿过其它节点的采样命中 {} 处：\n{}",
            reports.len(),
            reports.join("\n")
        );
    });
}
