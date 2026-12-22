use crate::ir::{DiagramKind, Graph};
use crate::layout::Layout;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

fn flowchart_node_ranks(graph: &Graph) -> HashMap<String, usize> {
    if graph.kind != DiagramKind::Flowchart {
        return HashMap::new();
    }
    let mut order: Vec<&String> = graph.nodes.keys().collect();
    order.sort_by_key(|id| graph.node_order.get(*id).copied().unwrap_or(usize::MAX));
    let mut back_edges: Vec<(usize, usize)> = Vec::new();
    let mut color: HashMap<&str, u8> = HashMap::new();
    let mut forward_edges: Vec<(usize, usize)> = Vec::new();
    let index_of: HashMap<&str, usize> = order
        .iter()
        .enumerate()
        .map(|(idx, id)| (id.as_str(), idx))
        .collect();
    for edge in &graph.edges {
        let (Some(from), Some(to)) = (
            index_of.get(edge.from.as_str()),
            index_of.get(edge.to.as_str()),
        ) else {
            continue;
        };
        forward_edges.push((*from, *to));
    }
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for root in 0..order.len() {
        if color.get(order[root].as_str()).copied().unwrap_or(0) != 0 {
            continue;
        }
        stack.push((root, 0));
        while let Some(&mut (node, ref mut edge_cursor)) = stack.last_mut() {
            let next = forward_edges
                .iter()
                .enumerate()
                .skip(*edge_cursor)
                .find(|(_, (from, _))| *from == node);
            *edge_cursor = next.map_or(forward_edges.len(), |(idx, _)| idx + 1);
            let Some((_, (_, to))) = next else {
                color.insert(order[node].as_str(), 2);
                stack.pop();
                continue;
            };
            match color.get(order[*to].as_str()).copied().unwrap_or(0) {
                1 => back_edges.push((node, *to)),
                0 => {
                    color.insert(order[*to].as_str(), 1);
                    stack.push((*to, 0));
                }
                _ => {}
            }
        }
    }
    let mut ranks = vec![0usize; order.len()];
    for _ in 0..order.len() {
        let mut changed = false;
        for (from, to) in &forward_edges {
            if back_edges.contains(&(*from, *to)) {
                continue;
            }
            if ranks[*to] < ranks[*from] + 1 {
                ranks[*to] = ranks[*from] + 1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    order
        .iter()
        .enumerate()
        .map(|(idx, id)| ((*id).clone(), ranks[idx]))
        .collect()
}

#[derive(Debug, Serialize)]
pub struct LayoutDump {
    pub kind: String,
    pub direction: String,
    pub width: f32,
    pub height: f32,
    pub nodes: Vec<NodeDump>,
    pub edges: Vec<EdgeDump>,
    pub subgraphs: Vec<SubgraphDump>,
}

#[derive(Debug, Serialize)]
pub struct NodeDump {
    pub id: String,
    pub shape: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub label_width: f32,
    pub label_height: f32,
    pub label_lines: Vec<String>,
    pub anchor_subgraph: Option<usize>,
    pub hidden: bool,
    pub rank: usize,
}

#[derive(Debug, Serialize)]
pub struct EdgeDump {
    pub from: String,
    pub to: String,
    pub directed: bool,
    pub arrow_start: bool,
    pub arrow_end: bool,
    pub points: Vec<[f32; 2]>,
    pub label_anchor: Option<[f32; 2]>,
}

#[derive(Debug, Serialize)]
pub struct SubgraphDump {
    pub index: usize,
    pub id: Option<String>,
    pub label: String,
    pub nodes: Vec<String>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl LayoutDump {
    pub fn from_layout(layout: &Layout, graph: &Graph) -> Self {
        let ranks = flowchart_node_ranks(graph);
        let nodes = layout
            .nodes
            .values()
            .map(|node| NodeDump {
                id: node.id.clone(),
                shape: format!("{:?}", node.shape),
                x: node.x,
                y: node.y,
                width: node.width,
                height: node.height,
                label_width: node.label.width,
                label_height: node.label.height,
                label_lines: node.label.lines.clone(),
                anchor_subgraph: node.anchor_subgraph,
                hidden: node.hidden,
                rank: ranks.get(&node.id).copied().unwrap_or(0),
            })
            .collect();

        let edges = layout
            .edges
            .iter()
            .map(|edge| EdgeDump {
                from: edge.from.clone(),
                to: edge.to.clone(),
                directed: edge.directed,
                arrow_start: edge.arrow_start,
                arrow_end: edge.arrow_end,
                points: edge.points.iter().map(|(x, y)| [*x, *y]).collect(),
                label_anchor: edge.label_anchor.map(|(x, y)| [x, y]),
            })
            .collect();

        let mut subgraphs = Vec::new();
        for (idx, sub) in layout.subgraphs.iter().enumerate() {
            let mut sub_id = None;
            for candidate in &graph.subgraphs {
                if candidate.label == sub.label {
                    sub_id = candidate.id.clone();
                    break;
                }
            }
            subgraphs.push(SubgraphDump {
                index: idx,
                id: sub_id,
                label: sub.label.clone(),
                nodes: sub.nodes.clone(),
                x: sub.x,
                y: sub.y,
                width: sub.width,
                height: sub.height,
            });
        }

        LayoutDump {
            kind: format!("{:?}", layout.kind),
            direction: format!("{:?}", graph.direction),
            width: layout.width,
            height: layout.height,
            nodes,
            edges,
            subgraphs,
        }
    }
}

pub fn write_layout_dump(path: &Path, layout: &Layout, graph: &Graph) -> anyhow::Result<()> {
    let file = File::create(path)?;
    let writer = BufWriter::new(file);
    let dump = LayoutDump::from_layout(layout, graph);
    serde_json::to_writer_pretty(writer, &dump)?;
    Ok(())
}
