use mermaid_rs_renderer::layout::Layout;
use mermaid_rs_renderer::layout_dump::LayoutDump;
use mermaid_rs_renderer::{LayoutConfig, Theme, compute_layout, parse_mermaid};

const BUG_5B1EBE07_FLOWCHART: &str = r#"
flowchart TD
    A[拆解请求] --> B{spec 在场?}
    B -->|在| C[读 AC 原文为判据清单]
    B -->|缺席| D[判据由用户给出并逐条列明]
    C --> E[逐卡定档 · 依赖排序 · 填空]
    D --> E
    E --> F[交付面矩阵:<br/>前后配对类判据在前序交付后是否仍可满足]
    F -->|有「前序已改变」| G[该卡改口径:<br/>结构断言 + 可红反例 + 收口时整批比对]
    F -->|无| H[自查清单]
    G --> H
    H --> I[单次 add_tasks 全批]
    I --> J[task-reviewer 复核]
    J -->|阻断级| K[update_task 修订] --> J
    J -->|通过| L[派发]
    J -->|问题出在 spec 自身| M[停下呈用户]
"#;

fn layout_dump_of(source: &str) -> (Layout, LayoutDump) {
    let parsed = parse_mermaid(source).expect("parse failed");
    let theme = Theme::modern();
    let config = LayoutConfig::default();
    let layout = compute_layout(&parsed.graph, &theme, &config);
    let dump = LayoutDump::from_layout(&layout, &parsed.graph);
    (layout, dump)
}

fn segment_intersects_rect(a: [f32; 2], b: [f32; 2], rect: (f32, f32, f32, f32)) -> bool {
    let (x0, y0, x1, y1) = rect;
    if x0 >= x1 || y0 >= y1 {
        return false;
    }
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for (p, q) in [
        (-dx, a[0] - x0),
        (dx, x1 - a[0]),
        (-dy, a[1] - y0),
        (dy, y1 - a[1]),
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

fn is_axis_aligned(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() <= 0.5 || (a[1] - b[1]).abs() <= 0.5
}

fn segment_rect_distance(a: [f32; 2], b: [f32; 2], rect: (f32, f32, f32, f32)) -> f32 {
    if segment_intersects_rect(a, b, rect) {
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
        .map(|p| {
            let clamp_x = p[0].clamp(rect.0, rect.0 + rect.2);
            let clamp_y = p[1].clamp(rect.1, rect.1 + rect.3);
            ((p[0] - clamp_x).powi(2) + (p[1] - clamp_y).powi(2)).sqrt()
        })
        .fold(f32::MAX, f32::min);
    corner_dist.min(endpoint_dist)
}

fn point_segment_distance(p: (f32, f32), a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= 1e-6 {
        0.0
    } else {
        (((p.0 - a[0]) * dx + (p.1 - a[1]) * dy) / len2).clamp(0.0, 1.0)
    };
    ((p.0 - a[0] - dx * t).powi(2) + (p.1 - a[1] - dy * t).powi(2)).sqrt()
}

#[test]
fn labeled_flowchart_edges_get_anchors_that_follow_the_routed_path() {
    let (_layout, dump) = layout_dump_of(BUG_5B1EBE07_FLOWCHART);
    let unlabeled = dump
        .edges
        .iter()
        .filter(|edge| edge.label_anchor.is_none())
        .count();
    let labeled = dump.edges.len() - unlabeled;
    assert!(
        labeled > 0,
        "fixture should carry center labels; unlabeled={unlabeled}"
    );
    for edge in &dump.edges {
        let has_label = _layout.edges.iter().any(|candidate| {
            candidate.from == edge.from && candidate.to == edge.to && candidate.label.is_some()
        });
        if !has_label || edge.label_anchor.is_some() {
            continue;
        }
        panic!(
            "edge {}->{} has a center label but no anchor following the routed path",
            edge.from, edge.to
        );
    }
    for edge in &dump.edges {
        let Some([ax, ay]) = edge.label_anchor else {
            continue;
        };
        let Some(label) = _layout
            .edges
            .iter()
            .find(|candidate| candidate.from == edge.from && candidate.to == edge.to)
            .and_then(|candidate| candidate.label.as_ref())
        else {
            continue;
        };
        let rect = (
            ax - label.width / 2.0,
            ay - label.height / 2.0,
            label.width,
            label.height,
        );
        let nearest = edge
            .points
            .windows(2)
            .map(|segment| segment_rect_distance(segment[0], segment[1], rect))
            .fold(f32::MAX, f32::min);
        assert!(
            nearest <= 16.0,
            "edge {}->{} label box drifts {}px off the routed path",
            edge.from,
            edge.to,
            nearest
        );
    }
}

#[test]
fn labeled_flowchart_edge_label_boxes_only_mask_axis_aligned_segments() {
    let (_layout, dump) = layout_dump_of(BUG_5B1EBE07_FLOWCHART);
    for edge in &dump.edges {
        let Some([ax, ay]) = edge.label_anchor else {
            continue;
        };
        let label = _layout
            .edges
            .iter()
            .find(|candidate| candidate.from == edge.from && candidate.to == edge.to)
            .and_then(|candidate| candidate.label.as_ref())
            .expect("dumped anchor implies a center label");
        let rect = (
            ax - label.width / 2.0,
            ay - label.height / 2.0,
            label.width,
            label.height,
        );
        for segment in edge.points.windows(2) {
            if segment_intersects_rect(segment[0], segment[1], rect)
                && !is_axis_aligned(segment[0], segment[1])
            {
                panic!(
                    "edge {}->{} label box is crossed by a non-axis-aligned segment",
                    edge.from, edge.to
                );
            }
        }
    }
}

#[test]
fn same_rank_flowchart_nodes_share_the_rank_axis_baseline() {
    let (_layout, dump) = layout_dump_of(BUG_5B1EBE07_FLOWCHART);
    let horizontal = dump.direction == "LeftRight";
    let mut by_rank: std::collections::BTreeMap<
        usize,
        Vec<&mermaid_rs_renderer::layout_dump::NodeDump>,
    > = std::collections::BTreeMap::new();
    for node in &dump.nodes {
        if !node.hidden {
            by_rank.entry(node.rank).or_default().push(node);
        }
    }
    assert!(by_rank.len() >= 4, "fixture should span multiple ranks");
    for (rank, nodes) in &by_rank {
        let spread = if horizontal {
            let min = nodes.iter().map(|n| n.x).fold(f32::MAX, f32::min);
            let max = nodes.iter().map(|n| n.x).fold(f32::MIN, f32::max);
            max - min
        } else {
            let min = nodes.iter().map(|n| n.y).fold(f32::MAX, f32::min);
            let max = nodes.iter().map(|n| n.y).fold(f32::MIN, f32::max);
            max - min
        };
        assert!(
            spread <= 2.0,
            "rank {rank} nodes drift {}px along the rank axis: {:?}",
            spread,
            nodes
                .iter()
                .map(|n| (n.id.as_str(), if horizontal { n.x } else { n.y }))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn flowchart_edge_routes_avoid_non_endpoint_nodes() {
    let (_layout, dump) = layout_dump_of(BUG_5B1EBE07_FLOWCHART);
    for edge in &dump.edges {
        let endpoints = [&edge.from, &edge.to];
        for node in &dump.nodes {
            if node.hidden || endpoints.contains(&&node.id) {
                continue;
            }
            let rect = (
                node.x + 1.0,
                node.y + 1.0,
                node.x + node.width - 2.0,
                node.y + node.height - 2.0,
            );
            for segment in edge.points.windows(2) {
                if segment_intersects_rect(segment[0], segment[1], rect) {
                    panic!(
                        "edge {}->{} body passes through node {}",
                        edge.from, edge.to, node.id
                    );
                }
            }
        }
    }
}
