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

fn canvas_fill(svg: &str) -> Option<String> {
    shapes(svg, "rect")
        .into_iter()
        .find(|rect| rect.attr("x") == Some(0.) && rect.attr("y") == Some(0.))
        .and_then(|rect| rect.fill().map(str::to_owned))
}

fn assert_text_fill_differs_from_background(svg: &str) {
    let background = canvas_fill(svg).expect("渲染结果应有画布底色 rect");
    let texts = text_nodes(svg);
    let filled = texts
        .iter()
        .filter_map(|text| text.fill().map(|fill| (text.content.as_str(), fill)))
        .collect::<Vec<_>>();
    let distinct = filled.iter().find(|(_, fill)| *fill != background);
    assert_ne!(
        distinct,
        None,
        "渲染结果没有任何 <text>，或所有文字 fill 都被压成背景 fill={background}：{}",
        filled
            .iter()
            .map(|(content, fill)| format!("{content}={fill}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    for text in &texts {
        let Some(fill) = text.fill() else {
            continue;
        };
        assert_ne!(
            fill, background,
            "文字 fill={fill} 被压成背景 fill={background}（标签 {:?}）",
            text.content
        );
    }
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

fn assert_label_not_clipped(svg: &str, label: &str) {
    let texts = text_nodes(svg);
    let rects = shapes(svg, "rect");
    let long_texts = texts
        .iter()
        .filter(|text| text.content.contains(label))
        .collect::<Vec<_>>();
    assert!(
        texts.iter().any(|text| text.content.contains(label)),
        "长标签 {label:?} 未出现在任何 <text>"
    );
    for text in long_texts {
        let x = text.attr("x").expect("text 有 x");
        let y = text.attr("y").expect("text 有 y");
        let est = text.estimated_width();
        let overflow = match text.anchor().as_str() {
            "middle" => est / 2.,
            "end" => est,
            _ => 0.,
        };
        let parent = rects
            .iter()
            .find(|rect| match (rect.attr("y"), rect.attr("height")) {
                (Some(ry), Some(rh)) => y >= ry && y <= ry + rh,
                _ => false,
            });
        let parent = parent.expect("长标签 text 应有纵向覆盖它的父 rect");
        let rx = parent.attr("x").expect("rect 有 x");
        let rw = parent.attr("width").expect("rect 有 width");
        assert!(
            x + overflow <= rx + rw,
            "标签右端 {} 超出父 rect 右端 {}（est {est}）",
            x + overflow,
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
    for text in text_nodes(svg) {
        let x = text
            .attr("x")
            .unwrap_or_else(|| panic!("text {:?} 缺 x", text.content));
        let y = text
            .attr("y")
            .unwrap_or_else(|| panic!("text {:?} 缺 y", text.content));
        let est = text.estimated_width();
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
        let svg = rendered_fixture("pie", &theme);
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

#[test]
fn radar_beta_falls_back_to_unsupported() {
    assert_eq!(
        classify("radar-beta\naxis a, b"),
        Verdict::Unsupported("库未实现 radar-beta，输出空白画布")
    );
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

fn dispatch_flow_source(skill_doc: &str) -> String {
    let section = skill_doc
        .find("## 调度流程")
        .expect("run-tasks 正本缺「调度流程」小节");
    let rest = &skill_doc[section..];
    let fence = rest
        .find("```mermaid\n")
        .expect("「调度流程」小节缺 mermaid 块");
    let after_fence = &rest[fence + "```mermaid\n".len()..];
    let close = after_fence.find("\n```").expect("mermaid 块未闭合");
    after_fence[..close].to_owned()
}

const RUN_TASKS_NODE_LABELS: &[&str] = &[
    "用户要求调度某容器的任务",
    "首次调 claim_task(slug)",
    "按回执枚举分流",
    "Stop hook 自动送回执",
    "派回执指定的专家子代理（找不到该子代理时改派子代理 forge-worker）",
    "派子代理 triage-analyst 分析阻塞 → 调 submit_triage，不自行建卡",
    "未派发/需重派则派子代理 triage-analyst，否则等待",
    "等待在途 worker；若已结束未结算，征得用户同意后 transition_task 转为状态 interrupted 再 claim_task",
    "如实转达编排链顺序，不绕过",
    "完整转达待裁决事项并暂停",
    "派子代理 architect-reviewer / code-reviewer / ac-auditor 交叉评审 → 逐张 review_task_ac",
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
#[ignore = "待渲染器 forge.3 画布修复后启用"]
fn run_tasks_dispatch_flow_renders_full_label_set(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let theme = studio_theme(cx);
        let source = dispatch_flow_source(RUN_TASKS_SKILL_DOC);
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
