use std::collections::BTreeMap;

use crate::config::LayoutConfig;
use crate::ir::{DiagramKind, Graph};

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
    let main = |p: (f32, f32)| if horizontal { p.0 } else { p.1 };
    let cross = |p: (f32, f32)| if horizontal { p.1 } else { p.0 };
    let point = |m: f32, c: f32| if horizontal { (m, c) } else { (c, m) };
    let node_rect = |node: &NodeLayout| {
        (
            main((node.x, node.y)),
            main((node.x + node.width, node.y + node.height)),
            cross((node.x, node.y)),
            cross((node.x + node.width, node.y + node.height)),
        )
    };
    let margin = (config.node_spacing * 0.35).max(14.0);
    let mut channels: Vec<(f32, f32, f32, f32)> = Vec::new();
    for idx in 0..graph.edges.len() {
        let Some(plan) = route_label_plans
            .get_mut(idx)
            .and_then(|plan| plan.as_mut())
        else {
            continue;
        };
        let Some(label) = edge_route_labels.get(idx).and_then(|label| label.as_ref()) else {
            continue;
        };
        let points = &routed_points[idx];
        if points.len() < 3 {
            continue;
        }
        let (start, end) = (points[0], points[points.len() - 1]);
        let (start_next, end_prev) = (points[1], points[points.len() - 2]);
        let sign = (cross(plan.center) - cross(start)) * (cross(plan.center) - cross(end));
        if sign <= 0.0 {
            continue;
        }
        let sign = (cross(plan.center) - cross(start)).signum();
        let perpendicular_stub =
            |from: (f32, f32), to: (f32, f32)| (main(from) - main(to)).abs() < 1.0;
        if !perpendicular_stub(start, start_next) || !perpendicular_stub(end, end_prev) {
            continue;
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
        for (other_start, other_end, other_channel, other_sign) in &channels {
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
    }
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
            label_anchor: label_anchors[idx],
            start_label_anchor: None,
            end_label_anchor: None,
        });
    }
    edges
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{RouteLabelPlan, settle_same_side_loops};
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
}
