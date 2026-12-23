use std::collections::BTreeMap;

use crate::config::LayoutConfig;
use crate::ir::{DiagramKind, Graph};

use super::super::label_placement::edge_label_padding;
use super::super::routing::is_horizontal;
use super::super::{EdgeLayout, NodeLayout, TextBlock, resolve_edge_style};
use super::path_cleanup::{
    deoverlap_flowchart_paths, reduce_orthogonal_path_crossings,
    simplify_flowchart_axis_oscillations, simplify_flowchart_detour_rectangles,
};
use super::route_labels::RouteLabelPlan;

pub(in crate::layout) fn apply_edge_path_cleanup(
    graph: &Graph,
    nodes: &BTreeMap<String, NodeLayout>,
    routed_points: &mut [Vec<(f32, f32)>],
    config: &LayoutConfig,
) {
    if graph.kind == DiagramKind::Flowchart {
        reduce_orthogonal_path_crossings(graph, nodes, routed_points, config);
        deoverlap_flowchart_paths(graph, nodes, routed_points, config);
        simplify_flowchart_detour_rectangles(graph, nodes, routed_points);
        simplify_flowchart_axis_oscillations(routed_points);
    } else if matches!(
        graph.kind,
        DiagramKind::Class | DiagramKind::Er | DiagramKind::State
    ) {
        reduce_orthogonal_path_crossings(graph, nodes, routed_points, config);
        if graph.kind == DiagramKind::Er {
            deoverlap_flowchart_paths(graph, nodes, routed_points, config);
        }
    }
}

pub(super) fn settle_same_side_loops(
    graph: &Graph,
    nodes: &BTreeMap<String, NodeLayout>,
    routed_points: &mut [Vec<(f32, f32)>],
    route_label_plans: &mut [Option<RouteLabelPlan>],
    edge_route_labels: &[Option<TextBlock>],
    config: &LayoutConfig,
) {
    if graph.kind != DiagramKind::Flowchart {
        return;
    }
    let horizontal = is_horizontal(graph.direction);
    let margin = (config.node_spacing * 0.35).max(14.0);
    let mut channels: Vec<(f32, f32, f32, f32)> = Vec::new();
    for idx in 0..graph.edges.len() {
        let rebuilt = rebuild_same_side_loop(
            nodes,
            routed_points,
            route_label_plans,
            edge_route_labels,
            idx,
            &mut channels,
            horizontal,
            margin,
        );
        if !rebuilt {
            clear_router_loop_channel(
                graph,
                nodes,
                routed_points,
                route_label_plans,
                idx,
                horizontal,
                margin,
            );
        }
    }
}

fn main_coord(horizontal: bool, p: (f32, f32)) -> f32 {
    if horizontal { p.0 } else { p.1 }
}

fn cross_coord(horizontal: bool, p: (f32, f32)) -> f32 {
    if horizontal { p.1 } else { p.0 }
}

fn axis_point(horizontal: bool, m: f32, c: f32) -> (f32, f32) {
    if horizontal { (m, c) } else { (c, m) }
}

#[expect(
    clippy::too_many_arguments,
    reason = "轴系闭包展开为独立函数后参数面显式化"
)]
fn rebuild_same_side_loop(
    nodes: &BTreeMap<String, NodeLayout>,
    routed_points: &mut [Vec<(f32, f32)>],
    route_label_plans: &mut [Option<RouteLabelPlan>],
    edge_route_labels: &[Option<TextBlock>],
    idx: usize,
    channels: &mut Vec<(f32, f32, f32, f32)>,
    horizontal: bool,
    margin: f32,
) -> bool {
    let main = |p: (f32, f32)| main_coord(horizontal, p);
    let cross = |p: (f32, f32)| cross_coord(horizontal, p);
    let point = |m: f32, c: f32| axis_point(horizontal, m, c);
    let node_rect = |node: &NodeLayout| {
        (
            main((node.x, node.y)),
            main((node.x + node.width, node.y + node.height)),
            cross((node.x, node.y)),
            cross((node.x + node.width, node.y + node.height)),
        )
    };
    let Some(plan) = route_label_plans
        .get_mut(idx)
        .and_then(|plan| plan.as_mut())
    else {
        return false;
    };
    let Some(label) = edge_route_labels.get(idx).and_then(|label| label.as_ref()) else {
        return false;
    };
    let points = &routed_points[idx];
    if points.len() < 3 {
        return false;
    }
    let (start, end) = (points[0], points[points.len() - 1]);
    let (start_next, end_prev) = (points[1], points[points.len() - 2]);
    let sign = (cross(plan.center) - cross(start)) * (cross(plan.center) - cross(end));
    if sign <= 0.0 {
        return false;
    }
    let sign = (cross(plan.center) - cross(start)).signum();
    let perpendicular_stub = |from: (f32, f32), to: (f32, f32)| (main(from) - main(to)).abs() < 1.0;
    if !perpendicular_stub(start, start_next) || !perpendicular_stub(end, end_prev) {
        return false;
    }
    let band_near = if sign > 0.0 {
        cross(start).max(cross(end))
    } else {
        cross(start).min(cross(end))
    };
    let mut channel = cross(plan.center);
    let (main_start, main_end) = (main(start).min(main(end)), main(start).max(main(end)));
    for _ in 0..2 {
        for node in nodes.values() {
            let (node_start, node_end, node_near, node_far) = node_rect(node);
            let between = if sign > 0.0 {
                node_near < channel && node_far > band_near
            } else {
                node_far > channel && node_near < band_near
            };
            if node_start < main_end && node_end > main_start && between {
                channel = if sign > 0.0 {
                    channel.max(node_far + margin)
                } else {
                    channel.min(node_near - margin)
                };
            }
        }
    }
    let label_cross = if horizontal {
        label.height
    } else {
        label.width
    };
    for (other_start, other_end, other_channel, other_sign) in channels.iter() {
        if *other_sign == sign && *other_start < main_end && *other_end > main_start {
            channel = if sign > 0.0 {
                channel.max(other_channel + label_cross + margin)
            } else {
                channel.min(other_channel - label_cross - margin)
            };
        }
    }
    channels.push((main_start, main_end, channel, sign));
    routed_points[idx] = vec![
        start,
        point(main(start), channel),
        point(main(end), channel),
        end,
    ];
    plan.center = point(main(plan.center), channel);
    true
}

/// 路由器给出的沿主轴通道段纵穿非端点节点时（成环回边或任意前向路径），
/// 在不破坏两端 stub 的前提下把通道段平移到不穿节点的候选位置，找不到则保持原路径。
fn clear_router_loop_channel(
    graph: &Graph,
    nodes: &BTreeMap<String, NodeLayout>,
    routed_points: &mut [Vec<(f32, f32)>],
    route_label_plans: &mut [Option<RouteLabelPlan>],
    idx: usize,
    horizontal: bool,
    margin: f32,
) {
    let points = &routed_points[idx];
    if points.len() < 4 {
        return;
    }
    if !path_enters_node(points, nodes, horizontal, &own_node_predicate(graph, idx)) {
        return;
    }
    let own_from = &graph.edges[idx].from;
    let own_to = &graph.edges[idx].to;
    let is_own = |node: &NodeLayout| node.id == *own_from || node.id == *own_to;
    let mut points = points.clone();
    let first_channel = points
        .windows(2)
        .enumerate()
        .skip(1)
        .take_while(|(i, _)| *i < points.len() - 2)
        .find(|(_, pair)| {
            (cross_coord(horizontal, pair[0]) - cross_coord(horizontal, pair[1])).abs() <= 0.5
        })
        .map(|(_, pair)| cross_coord(horizontal, pair[0]));
    let mut relocated_to: Option<f32> = None;
    for _ in 0..points.len() {
        let Some((seg_idx, new_cross)) =
            find_channel_relocation(&points, nodes, horizontal, margin, &is_own)
        else {
            break;
        };
        points[seg_idx] = axis_point(
            horizontal,
            main_coord(horizontal, points[seg_idx]),
            new_cross,
        );
        points[seg_idx + 1] = axis_point(
            horizontal,
            main_coord(horizontal, points[seg_idx + 1]),
            new_cross,
        );
        if relocated_to.is_none() {
            relocated_to = Some(new_cross);
        }
    }
    let Some(new_cross) = relocated_to else {
        return;
    };
    routed_points[idx] = points;
    if let (Some(Some(plan)), Some(original_channel)) =
        (route_label_plans.get_mut(idx), first_channel)
        && (cross_coord(horizontal, plan.center) - original_channel).abs() < 1.0
    {
        plan.center = axis_point(horizontal, main_coord(horizontal, plan.center), new_cross);
    }
}

type IsOwnNode<'a> = &'a dyn Fn(&NodeLayout) -> bool;

const LABEL_BOX_PATH_HUG_CLEARANCE: f32 = 12.0;
const LABEL_BOX_HUG_TARGET_GAP: f32 = 6.0;

/// 预留间隙的中心若在布线/清理后远离最终折线（盒与路径距离超过贴附阈值），
/// 把盒沿最近段法线拉回贴附位置（保持盒与自身路径不相交）；盒本就贴附的
/// 保持原样。折线仍与盒相交（gap=0）的残差同样沿最近段法线推出，直到盒
/// 完全脱离自身折线（步进 8px，最多 5 次，两个法向都试）。
fn settle_flowchart_label_anchor(
    anchor: Option<(f32, f32)>,
    label: &TextBlock,
    points: &[(f32, f32)],
    pad_x: f32,
    pad_y: f32,
) -> Option<(f32, f32)> {
    let center = anchor?;
    let rect = (
        center.0 - label.width / 2.0 - pad_x,
        center.1 - label.height / 2.0 - pad_y,
        label.width + 2.0 * pad_x,
        label.height + 2.0 * pad_y,
    );
    let (mut nearest_gap, mut nearest_segment) = (f32::MAX, None);
    for segment in points.windows(2) {
        let gap = segment_rect_distance(segment[0], segment[1], rect);
        if gap < nearest_gap {
            nearest_gap = gap;
            nearest_segment = Some((segment[0], segment[1]));
        }
    }
    if nearest_gap > 0.0 && nearest_gap <= LABEL_BOX_PATH_HUG_CLEARANCE {
        // 贴附分支按含 pad 盒判定间隙，但渲染与走查断言以无 pad 盒为准；
        // 无 pad 盒仍被折线 clip 时不得放行，转入推出分支。
        let unpadded_corners = (
            center.0 - label.width / 2.0,
            center.1 - label.height / 2.0,
            center.0 + label.width / 2.0,
            center.1 + label.height / 2.0,
        );
        if !points
            .windows(2)
            .any(|segment| segment_intersects_rect(segment[0], segment[1], unpadded_corners))
        {
            return Some(center);
        }
    }
    let Some((a, b)) = nearest_segment else {
        return Some(center);
    };
    let horizontal_segment = (b.1 - a.1).abs() <= (b.0 - a.0).abs();
    let nearest = nearest_point_on_segment(center, a, b);
    let half_cross = if horizontal_segment {
        label.height / 2.0 + pad_y
    } else {
        label.width / 2.0 + pad_x
    };
    let raw_sign = if horizontal_segment {
        (center.1 - nearest.1).signum()
    } else {
        (center.0 - nearest.0).signum()
    };
    let signs: [f32; 2] = if raw_sign == 0.0 {
        [1.0, -1.0]
    } else {
        [raw_sign, -raw_sign]
    };
    for sign in signs {
        for attempt in 0..=4u32 {
            let offset = sign * (half_cross + LABEL_BOX_HUG_TARGET_GAP + attempt as f32 * 8.0);
            let moved = if horizontal_segment {
                (center.0, nearest.1 + offset)
            } else {
                (nearest.0 + offset, center.1)
            };
            let moved_corners = (
                moved.0 - label.width / 2.0 - pad_x,
                moved.1 - label.height / 2.0 - pad_y,
                moved.0 + label.width / 2.0 + pad_x,
                moved.1 + label.height / 2.0 + pad_y,
            );
            if !points
                .windows(2)
                .any(|segment| segment_intersects_rect(segment[0], segment[1], moved_corners))
            {
                return Some(moved);
            }
        }
    }
    Some(center)
}

fn segment_rect_distance(a: (f32, f32), b: (f32, f32), rect: (f32, f32, f32, f32)) -> f32 {
    // rect 为 (x, y, w, h)；segment_intersects_rect 以角点 (x0, y0, x1, y1) 为约定。
    let corners = (rect.0, rect.1, rect.0 + rect.2, rect.1 + rect.3);
    if segment_intersects_rect(a, b, corners) {
        return 0.0;
    }
    let corner_dist = [
        (rect.0, rect.1),
        (rect.0 + rect.2, rect.1),
        (rect.0, rect.1 + rect.3),
        (rect.0 + rect.2, rect.1 + rect.3),
    ]
    .into_iter()
    .map(|corner| point_segment_distance(corner, a, b))
    .fold(f32::MAX, f32::min);
    let endpoint_dist = [a, b]
        .into_iter()
        .map(|p| point_rect_distance(p, rect))
        .fold(f32::MAX, f32::min);
    corner_dist.min(endpoint_dist)
}

fn nearest_point_on_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= 1e-6 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    (a.0 + dx * t, a.1 + dy * t)
}

fn point_segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let nearest = nearest_point_on_segment(p, a, b);
    ((p.0 - nearest.0).powi(2) + (p.1 - nearest.1).powi(2)).sqrt()
}

fn point_rect_distance(p: (f32, f32), rect: (f32, f32, f32, f32)) -> f32 {
    let clamp_x = p.0.clamp(rect.0, rect.0 + rect.2);
    let clamp_y = p.1.clamp(rect.1, rect.1 + rect.3);
    ((p.0 - clamp_x).powi(2) + (p.1 - clamp_y).powi(2)).sqrt()
}

fn own_node_predicate(graph: &Graph, idx: usize) -> impl Fn(&NodeLayout) -> bool + '_ {
    let own_from = &graph.edges[idx].from;
    let own_to = &graph.edges[idx].to;
    move |node: &NodeLayout| node.id == *own_from || node.id == *own_to
}

pub(super) fn clear_paths_through_nodes(
    graph: &Graph,
    nodes: &BTreeMap<String, NodeLayout>,
    routed_points: &mut [Vec<(f32, f32)>],
    route_label_plans: &mut [Option<RouteLabelPlan>],
    config: &LayoutConfig,
) {
    if graph.kind != DiagramKind::Flowchart {
        return;
    }
    let horizontal = is_horizontal(graph.direction);
    let margin = (config.node_spacing * 0.35).max(14.0);
    for idx in 0..graph.edges.len() {
        clear_router_loop_channel(
            graph,
            nodes,
            routed_points,
            route_label_plans,
            idx,
            horizontal,
            margin,
        );
    }
}

fn find_channel_relocation(
    points: &[(f32, f32)],
    nodes: &BTreeMap<String, NodeLayout>,
    horizontal: bool,
    margin: f32,
    is_own: IsOwnNode<'_>,
) -> Option<(usize, f32)> {
    for seg_idx in 1..points.len() - 2 {
        let (a, b) = (points[seg_idx], points[seg_idx + 1]);
        if (cross_coord(horizontal, a) - cross_coord(horizontal, b)).abs() > 0.5 {
            continue;
        }
        if main_coord(horizontal, a) == main_coord(horizontal, b) {
            continue;
        }
        let original_cross = cross_coord(horizontal, a);
        let crosses = |cross_value: f32| {
            let moved_a = axis_point(horizontal, main_coord(horizontal, a), cross_value);
            let moved_b = axis_point(horizontal, main_coord(horizontal, b), cross_value);
            let mut patched = points.to_vec();
            patched[seg_idx] = moved_a;
            patched[seg_idx + 1] = moved_b;
            path_enters_node(&patched, nodes, horizontal, is_own)
        };
        if !crosses(original_cross) {
            continue;
        }
        let seg_span = (
            main_coord(horizontal, a).min(main_coord(horizontal, b)),
            main_coord(horizontal, a).max(main_coord(horizontal, b)),
        );
        let mut candidates: Vec<f32> = Vec::new();
        for node in nodes.values() {
            if node.hidden || is_own(node) {
                continue;
            }
            let (node_main_start, node_main_end) = if horizontal {
                (node.x, node.x + node.width)
            } else {
                (node.y, node.y + node.height)
            };
            if node_main_start >= seg_span.1 || node_main_end <= seg_span.0 {
                continue;
            }
            let (node_cross_near, node_cross_far) = if horizontal {
                (node.y, node.y + node.height)
            } else {
                (node.x, node.x + node.width)
            };
            candidates.push(node_cross_near - margin);
            candidates.push(node_cross_far + margin);
        }
        candidates.sort_by(|x, y| {
            (x - original_cross)
                .abs()
                .total_cmp(&(y - original_cross).abs())
        });
        for candidate in candidates {
            if !crosses(candidate) {
                return Some((seg_idx, candidate));
            }
        }
    }
    None
}

fn path_enters_node(
    points: &[(f32, f32)],
    nodes: &BTreeMap<String, NodeLayout>,
    horizontal: bool,
    is_own: IsOwnNode<'_>,
) -> bool {
    let _ = horizontal;
    for node in nodes.values() {
        if node.hidden || is_own(node) {
            continue;
        }
        let rect = (
            node.x + 1.0,
            node.y + 1.0,
            node.x + node.width - 1.0,
            node.y + node.height - 1.0,
        );
        for segment in points.windows(2) {
            if segment_intersects_rect(segment[0], segment[1], rect) {
                return true;
            }
        }
    }
    false
}

fn segment_intersects_rect(a: (f32, f32), b: (f32, f32), rect: (f32, f32, f32, f32)) -> bool {
    let (x0, y0, x1, y1) = rect;
    if x0 >= x1 || y0 >= y1 {
        return false;
    }
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for (p, q) in [
        (-dx, a.0 - x0),
        (dx, x1 - a.0),
        (-dy, a.1 - y0),
        (dy, y1 - a.1),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
        }
        if t0 > t1 {
            return false;
        }
    }
    true
}

pub(in crate::layout) fn build_edge_layouts(
    graph: &Graph,
    routed_points: &[Vec<(f32, f32)>],
    edge_route_labels: &[Option<TextBlock>],
    edge_start_labels: &[Option<TextBlock>],
    edge_end_labels: &[Option<TextBlock>],
    label_anchors: &[Option<(f32, f32)>],
    config: &LayoutConfig,
) -> Vec<EdgeLayout> {
    let mut edges = Vec::with_capacity(graph.edges.len());
    for (idx, edge) in graph.edges.iter().enumerate() {
        let label = edge_route_labels[idx].clone();
        let start_label = edge_start_labels[idx].clone();
        let end_label = edge_end_labels[idx].clone();
        let mut override_style = resolve_edge_style(idx, graph);
        if graph.kind == DiagramKind::Requirement {
            if override_style.stroke.is_none() {
                override_style.stroke = Some(config.requirement.edge_stroke.clone());
            }
            override_style.stroke_width = Some(
                override_style
                    .stroke_width
                    .unwrap_or(config.requirement.edge_stroke_width),
            );
            if override_style.dasharray.is_none() {
                override_style.dasharray = Some(config.requirement.edge_dasharray.clone());
            }
            if override_style.label_color.is_none() {
                override_style.label_color = Some(config.requirement.edge_label_color.clone());
            }
        }
        let mut anchor = label_anchors[idx];
        if graph.kind == DiagramKind::Flowchart
            && label
                .as_ref()
                .is_some_and(|label| label.width > 0.0 && label.height > 0.0)
        {
            let (pad_x, pad_y) = edge_label_padding(graph.kind, config);
            anchor = settle_flowchart_label_anchor(
                anchor,
                label.as_ref().unwrap(),
                &routed_points[idx],
                pad_x,
                pad_y,
            );
        }
        edges.push(EdgeLayout {
            from: edge.from.clone(),
            to: edge.to.clone(),
            label,
            start_label,
            end_label,
            points: routed_points[idx].clone(),
            directed: edge.directed,
            arrow_start: edge.arrow_start,
            arrow_end: edge.arrow_end,
            arrow_start_kind: edge.arrow_start_kind,
            arrow_end_kind: edge.arrow_end_kind,
            start_decoration: edge.start_decoration,
            end_decoration: edge.end_decoration,
            style: edge.style,
            override_style,
            label_anchor: anchor,
            start_label_anchor: None,
            end_label_anchor: None,
        });
    }
    edges
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{RouteLabelPlan, clear_paths_through_nodes, settle_same_side_loops};
    use crate::config::LayoutConfig;
    use crate::ir::{DiagramKind, Direction, EdgeStyle, Graph, NodeShape};
    use crate::layout::flowchart::post_route::build_edge_layouts;
    use crate::layout::{NodeLayout, TextBlock};

    #[test]
    fn build_edge_layouts_applies_requirement_defaults() {
        let mut graph = Graph::new();
        graph.kind = DiagramKind::Requirement;
        graph.ensure_node("A", Some("A".to_string()), Some(NodeShape::Rectangle));
        graph.ensure_node("B", Some("B".to_string()), Some(NodeShape::Rectangle));
        graph.edges.push(crate::ir::Edge {
            from: "A".to_string(),
            to: "B".to_string(),
            label: Some("requires".to_string()),
            start_label: None,
            end_label: None,
            directed: true,
            arrow_start: false,
            arrow_end: true,
            arrow_start_kind: None,
            arrow_end_kind: None,
            start_decoration: None,
            end_decoration: None,
            style: EdgeStyle::Solid,
        });

        let config = LayoutConfig::default();
        let edges = build_edge_layouts(
            &graph,
            &[vec![(0.0, 0.0), (10.0, 0.0)]],
            &[Some(TextBlock {
                lines: vec!["requires".to_string()],
                width: 30.0,
                height: 10.0,
            })],
            &[None],
            &[None],
            &[Some((5.0, 0.0))],
            &config,
        );

        assert_eq!(
            edges[0].override_style.stroke.as_deref(),
            Some(config.requirement.edge_stroke.as_str())
        );
        assert_eq!(
            edges[0].override_style.stroke_width,
            Some(config.requirement.edge_stroke_width)
        );
        assert_eq!(
            edges[0].override_style.label_color.as_deref(),
            Some(config.requirement.edge_label_color.as_str())
        );
    }

    fn node(id: &str, x: f32, y: f32, width: f32, height: f32) -> NodeLayout {
        NodeLayout {
            id: id.to_string(),
            x,
            y,
            width,
            height,
            label: TextBlock {
                lines: vec![id.to_string()],
                width: 10.0,
                height: 10.0,
            },
            shape: NodeShape::Rectangle,
            style: crate::ir::NodeStyle::default(),
            link: None,
            anchor_subgraph: None,
            hidden: false,
            icon: None,
        }
    }

    fn loop_graph(direction: Direction) -> Graph {
        let mut graph = Graph::new();
        graph.kind = DiagramKind::Flowchart;
        graph.direction = direction;
        for id in ["A", "B", "C"] {
            graph.ensure_node(id, Some(id.to_string()), Some(NodeShape::Rectangle));
        }
        graph.edges.push(crate::ir::Edge {
            from: "C".to_string(),
            to: "B".to_string(),
            label: Some("back".to_string()),
            start_label: None,
            end_label: None,
            directed: true,
            arrow_start: false,
            arrow_end: true,
            arrow_start_kind: None,
            arrow_end_kind: None,
            start_decoration: None,
            end_decoration: None,
            style: EdgeStyle::Solid,
        });
        graph
    }

    fn plan(center: (f32, f32)) -> Option<RouteLabelPlan> {
        Some(RouteLabelPlan {
            obstacle_id: "edge-label-reserved:0".to_string(),
            obstacle_index: 0,
            progress: 0.5,
            center,
        })
    }

    fn label() -> Option<TextBlock> {
        Some(TextBlock {
            lines: vec!["back".to_string()],
            width: 30.0,
            height: 14.0,
        })
    }

    #[test]
    fn settle_same_side_loops_routes_loop_through_label_clearing_nodes() {
        let mut nodes = BTreeMap::new();
        nodes.insert("A".to_string(), node("A", 0.0, 0.0, 40.0, 30.0));
        nodes.insert("B".to_string(), node("B", 100.0, 0.0, 40.0, 30.0));
        nodes.insert("C".to_string(), node("C", 200.0, 0.0, 40.0, 60.0));
        nodes.insert("D".to_string(), node("D", 150.0, 0.0, 40.0, 90.0));
        let mut points = vec![vec![
            (220.0, 60.0),
            (220.0, 70.0),
            (120.0, 70.0),
            (120.0, 30.0),
        ]];
        let mut plans = vec![plan((170.0, 70.0))];
        settle_same_side_loops(
            &loop_graph(Direction::LeftRight),
            &nodes,
            &mut points,
            &mut plans,
            &[label()],
            &LayoutConfig::default(),
        );
        let channel = points[0][1].1;
        assert_eq!(
            points[0],
            vec![
                (220.0, 60.0),
                (220.0, channel),
                (120.0, channel),
                (120.0, 30.0)
            ]
        );
        assert!(channel > 90.0, "回边通道应越过中间更高的节点：{channel}");
        assert_eq!(
            plans[0].as_ref().map(|plan| plan.center),
            Some((170.0, channel))
        );
    }

    #[test]
    fn settle_same_side_loops_keeps_forward_edge_with_lifted_label() {
        let mut nodes = BTreeMap::new();
        nodes.insert("A".to_string(), node("A", 0.0, 0.0, 40.0, 30.0));
        nodes.insert("B".to_string(), node("B", 100.0, 0.0, 40.0, 30.0));
        let mut points = vec![vec![(40.0, 15.0), (100.0, 15.0), (100.0, 15.0)]];
        let original = points[0].clone();
        let mut plans = vec![plan((70.0, -10.0))];
        settle_same_side_loops(
            &loop_graph(Direction::LeftRight),
            &nodes,
            &mut points,
            &mut plans,
            &[label()],
            &LayoutConfig::default(),
        );
        assert_eq!(points[0], original);
    }

    #[test]
    fn settle_same_side_loops_stacks_nested_loops_on_the_same_side() {
        let mut nodes = BTreeMap::new();
        nodes.insert("A".to_string(), node("A", 0.0, 0.0, 40.0, 30.0));
        nodes.insert("B".to_string(), node("B", 100.0, 0.0, 40.0, 30.0));
        let mut graph = loop_graph(Direction::LeftRight);
        graph.edges.push(crate::ir::Edge {
            from: "B".to_string(),
            to: "A".to_string(),
            label: Some("outer".to_string()),
            start_label: None,
            end_label: None,
            directed: true,
            arrow_start: false,
            arrow_end: true,
            arrow_start_kind: None,
            arrow_end_kind: None,
            start_decoration: None,
            end_decoration: None,
            style: EdgeStyle::Solid,
        });
        let mut points = vec![
            vec![(120.0, 30.0), (120.0, 40.0), (100.0, 40.0), (100.0, 30.0)],
            vec![(140.0, 30.0), (140.0, 40.0), (40.0, 40.0), (40.0, 30.0)],
        ];
        let mut plans = vec![plan((110.0, 50.0)), plan((90.0, 50.0))];
        settle_same_side_loops(
            &graph,
            &nodes,
            &mut points,
            &mut plans,
            &[label(), label()],
            &LayoutConfig::default(),
        );
        let (inner, outer) = (points[0][1].1, points[1][1].1);
        assert_eq!(inner, 50.0);
        assert!(outer >= inner + 14.0);
    }

    #[test]
    fn clear_paths_through_nodes_moves_forward_path_off_nodes() {
        let mut nodes = BTreeMap::new();
        nodes.insert("A".to_string(), node("A", 0.0, 0.0, 40.0, 30.0));
        nodes.insert("B".to_string(), node("B", 0.0, 200.0, 40.0, 30.0));
        nodes.insert("M".to_string(), node("M", 10.0, 90.0, 20.0, 30.0));
        let original = vec![
            (20.0, 30.0),
            (20.0, 60.0),
            (20.0, 160.0),
            (60.0, 160.0),
            (60.0, 200.0),
        ];
        let mut points = vec![original.clone()];
        let mut plans = vec![None];
        let mut graph = loop_graph(Direction::TopDown);
        graph.edges[0].from = "A".to_string();
        graph.edges[0].to = "B".to_string();
        clear_paths_through_nodes(
            &graph,
            &nodes,
            &mut points,
            &mut plans,
            &LayoutConfig::default(),
        );
        let channel = points[0][2].0;
        assert!(
            channel <= 9.0 || channel >= 31.0,
            "前向路径主体段应平移避开 M 节点：{channel}"
        );
        assert_eq!(points[0][0], original[0], "起点 stub 不应变");
        assert_eq!(points[0][4], original[4], "终点 stub 不应变");
    }

    #[test]
    fn settle_same_side_loops_relocates_router_loop_channel_off_nodes() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "EndTurn".to_string(),
            node("EndTurn", 71.42, 494.12, 281.0, 49.5),
        );
        nodes.insert(
            "Dispatch".to_string(),
            node("Dispatch", 195.24, 360.19, 385.0, 69.0),
        );
        nodes.insert(
            "StopHook".to_string(),
            node("StopHook", 153.44, 0.0, 187.16, 49.5),
        );
        let original = vec![
            (212.84, 494.12),
            (212.84, 481.55),
            (338.14, 481.55),
            (338.14, 62.07),
            (246.10, 62.07),
            (246.10, 49.5),
        ];
        let mut points = vec![original.clone()];
        let mut plans = vec![plan((229.47, 272.73))];
        settle_same_side_loops(
            &loop_graph(Direction::TopDown),
            &nodes,
            &mut points,
            &mut plans,
            &[label()],
            &LayoutConfig::default(),
        );
        let channel = points[0][2].0;
        assert_eq!(points[0][3].0, channel, "通道段应仍与主轴平行");
        assert!(
            channel < 195.24 || channel > 580.24,
            "回边通道应避开 Dispatch 节点：{channel}"
        );
        assert_eq!(points[0][0], original[0], "起点 stub 不应变");
        assert_eq!(points[0][5], original[5], "终点 stub 不应变");
        assert_eq!(
            plans[0].as_ref().map(|plan| plan.center),
            Some((229.47, 272.73)),
            "标签中心不在原通道上时不应被搬动"
        );
    }

    #[test]
    fn settle_same_side_loops_keeps_router_channel_when_no_clear_candidate() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "EndTurn".to_string(),
            node("EndTurn", 71.42, 494.12, 281.0, 49.5),
        );
        nodes.insert(
            "Dispatch".to_string(),
            node("Dispatch", 195.24, 360.19, 385.0, 69.0),
        );
        nodes.insert("Wall".to_string(), node("Wall", 100.0, 460.0, 160.0, 40.0));
        nodes.insert(
            "StopHook".to_string(),
            node("StopHook", 153.44, 0.0, 187.16, 49.5),
        );
        let original = vec![
            (212.84, 494.12),
            (212.84, 481.55),
            (338.14, 481.55),
            (338.14, 62.07),
            (246.10, 62.07),
            (246.10, 49.5),
        ];
        let mut points = vec![original.clone()];
        let mut plans = vec![plan((229.47, 272.73))];
        settle_same_side_loops(
            &loop_graph(Direction::TopDown),
            &nodes,
            &mut points,
            &mut plans,
            &[label()],
            &LayoutConfig::default(),
        );
        assert_eq!(points[0], original, "找不到不穿节点的候选通道时退回原路径");
    }
}
