use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

pub type NodeId = u64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EdgeStatus {
    Completed,
    Blocked,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct EdgeKey {
    pub from: NodeId,
    pub to: NodeId,
}

#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub from: NodeId,
    pub to: NodeId,
    pub from_status: EdgeStatus,
}

#[derive(Clone, Debug, Default)]
pub struct Kinship {
    parent_of: BTreeMap<NodeId, NodeId>,
}

impl Kinship {
    #[must_use]
    pub fn new(parent_of: BTreeMap<NodeId, NodeId>) -> Self {
        Self { parent_of }
    }

    fn parent_of(&self, node: NodeId) -> Option<NodeId> {
        self.parent_of.get(&node).copied()
    }

    fn children_of(&self, node: NodeId) -> Vec<NodeId> {
        self.parent_of
            .iter()
            .filter(|(_, parent)| **parent == node)
            .map(|(child, _)| *child)
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NodeClass {
    Hl,
    HlPass,
    HlWait,
    HlBlock,
    Dim,
    Normal,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EdgeClass {
    Up { status: EdgeStatus },
    Down,
    Sibling,
    Dimmed,
    Idle,
}

#[derive(Clone, Debug, Default)]
pub struct HighlightOut {
    pub edge_class: HashMap<EdgeKey, EdgeClass>,
    pub node_state: HashMap<NodeId, NodeClass>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MemoKey {
    pub anchor: Option<NodeId>,
    pub edge_rev: u64,
}

#[derive(Debug, Default)]
pub struct HighlightMemo {
    key: Option<MemoKey>,
    out: Option<HighlightOut>,
}

impl HighlightMemo {
    pub fn highlight(&mut self, edges: &[Edge], key: MemoKey, kin: &Kinship) -> &HighlightOut {
        if self.key != Some(key) {
            self.key = Some(key);
            self.out = None;
        }
        self.out
            .get_or_insert_with(|| highlight(edges, key.anchor, kin))
    }
}

#[must_use]
pub fn highlight(edges: &[Edge], anchor: Option<NodeId>, kin: &Kinship) -> HighlightOut {
    let mut edge_class: HashMap<EdgeKey, EdgeClass> = HashMap::with_capacity(edges.len());
    let mut node_state: HashMap<NodeId, NodeClass> = HashMap::new();
    let Some(anchor) = anchor else {
        for edge in edges {
            edge_class.insert(key_of(*edge), EdgeClass::Idle);
            node_state.insert(edge.from, NodeClass::Normal);
            node_state.insert(edge.to, NodeClass::Normal);
        }
        for node in kin.parent_of.keys() {
            node_state.entry(*node).or_insert(NodeClass::Normal);
        }
        return HighlightOut {
            edge_class,
            node_state,
        };
    };

    let graph = IndexedGraph::new(edges);
    let upstream = graph.closure(anchor, Direction::Upstream);
    let downstream = graph.closure(anchor, Direction::Downstream);
    let relatives = relatives_of(anchor, kin);

    for (index, &id) in graph.ids.iter().enumerate() {
        let state = if id == anchor || downstream[index] {
            NodeClass::Hl
        } else {
            NodeClass::Dim
        };
        node_state.insert(id, state);
    }
    for node in kin.parent_of.keys() {
        node_state.entry(*node).or_insert(NodeClass::Dim);
    }
    for (edge, &(from, to)) in edges.iter().zip(&graph.endpoints) {
        if upstream[from] && upstream[to] && edge.from != anchor {
            node_state.insert(edge.from, upstream_node_class(edge.from_status));
        }
        let class = if upstream[from] && upstream[to] {
            EdgeClass::Up {
                status: edge.from_status,
            }
        } else if downstream[from] {
            EdgeClass::Down
        } else if relatives.contains(&edge.to) {
            EdgeClass::Sibling
        } else {
            EdgeClass::Dimmed
        };
        edge_class.insert(key_of(*edge), class);
    }
    for node in &relatives {
        match node_state.get_mut(node) {
            Some(state @ NodeClass::Dim) => *state = NodeClass::Hl,
            Some(_) => {}
            None => {
                node_state.insert(*node, NodeClass::Hl);
            }
        }
    }
    node_state.insert(anchor, NodeClass::Hl);

    HighlightOut {
        edge_class,
        node_state,
    }
}

struct IndexedGraph {
    ids: Vec<NodeId>,
    endpoints: Vec<(usize, usize)>,
    forward: Csr,
    reverse: Csr,
}

struct Csr {
    offsets: Vec<usize>,
    targets: Vec<usize>,
}

impl Csr {
    fn new(node_count: usize, endpoints: &[(usize, usize)], by_source: bool) -> Self {
        let mut offsets = vec![0usize; node_count + 1];
        for &(source, target) in endpoints {
            let key = if by_source { source } else { target };
            offsets[key + 1] += 1;
        }
        for slot in 1..offsets.len() {
            offsets[slot] += offsets[slot - 1];
        }
        let mut targets = vec![0usize; endpoints.len()];
        let mut cursor = offsets.clone();
        for &(source, target) in endpoints {
            let (key, value) = if by_source {
                (source, target)
            } else {
                (target, source)
            };
            targets[cursor[key]] = value;
            cursor[key] += 1;
        }
        Self { offsets, targets }
    }

    fn neighbors(&self, node: usize) -> &[usize] {
        &self.targets[self.offsets[node]..self.offsets[node + 1]]
    }
}

#[derive(Clone, Copy)]
enum Direction {
    Upstream,
    Downstream,
}

impl IndexedGraph {
    fn new(edges: &[Edge]) -> Self {
        let mut index_of: HashMap<NodeId, usize> = HashMap::with_capacity(edges.len() * 2);
        let mut ids: Vec<NodeId> = Vec::with_capacity(edges.len() * 2);
        for edge in edges {
            for id in [edge.from, edge.to] {
                index_of.entry(id).or_insert_with(|| {
                    ids.push(id);
                    ids.len() - 1
                });
            }
        }
        let mut endpoints = Vec::with_capacity(edges.len());
        for edge in edges {
            endpoints.push((index_of[&edge.from], index_of[&edge.to]));
        }
        let node_count = ids.len();
        let forward = Csr::new(node_count, &endpoints, true);
        let reverse = Csr::new(node_count, &endpoints, false);
        Self {
            ids,
            endpoints,
            forward,
            reverse,
        }
    }

    fn closure(&self, anchor: NodeId, direction: Direction) -> Vec<bool> {
        let adjacency = match direction {
            Direction::Downstream => &self.forward,
            Direction::Upstream => &self.reverse,
        };
        let mut visited = vec![false; self.ids.len()];
        let Some(start) = self.ids.iter().position(|id| *id == anchor) else {
            return visited;
        };
        let mut queue = VecDeque::from([start]);
        visited[start] = true;
        while let Some(node) = queue.pop_front() {
            for next in adjacency.neighbors(node) {
                if !visited[*next] {
                    visited[*next] = true;
                    queue.push_back(*next);
                }
            }
        }
        visited
    }
}

fn relatives_of(anchor: NodeId, kin: &Kinship) -> HashSet<NodeId> {
    let mut relatives = HashSet::new();
    let mut ancestor = kin.parent_of(anchor);
    while let Some(node) = ancestor {
        relatives.insert(node);
        ancestor = kin.parent_of(node);
    }
    if let Some(parent) = kin.parent_of(anchor) {
        relatives.extend(kin.children_of(parent).into_iter().filter(|n| *n != anchor));
    }
    relatives.extend(kin.children_of(anchor));
    relatives
}

fn upstream_node_class(status: EdgeStatus) -> NodeClass {
    match status {
        EdgeStatus::Completed => NodeClass::HlPass,
        EdgeStatus::Blocked => NodeClass::HlBlock,
        EdgeStatus::Other => NodeClass::HlWait,
    }
}

fn key_of(edge: Edge) -> EdgeKey {
    EdgeKey {
        from: edge.from,
        to: edge.to,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(from: NodeId, to: NodeId, from_status: EdgeStatus) -> Edge {
        Edge {
            from,
            to,
            from_status,
        }
    }

    fn chain_edges() -> Vec<Edge> {
        vec![
            edge(1, 2, EdgeStatus::Completed),
            edge(2, 3, EdgeStatus::Blocked),
            edge(4, 5, EdgeStatus::Other),
        ]
    }

    #[test]
    fn upstream_closure_lights_by_source_status() {
        let out = highlight(&chain_edges(), Some(3), &Kinship::default());
        assert_eq!(out.node_state[&1], NodeClass::HlPass);
        assert_eq!(out.node_state[&2], NodeClass::HlBlock);
        assert_eq!(out.node_state[&3], NodeClass::Hl);
        assert_eq!(
            out.edge_class[&EdgeKey { from: 1, to: 2 }],
            EdgeClass::Up {
                status: EdgeStatus::Completed
            }
        );
        assert_eq!(
            out.edge_class[&EdgeKey { from: 2, to: 3 }],
            EdgeClass::Up {
                status: EdgeStatus::Blocked
            }
        );
    }

    #[test]
    fn downstream_closure_is_blue_and_unrelated_dims() {
        let out = highlight(&chain_edges(), Some(1), &Kinship::default());
        assert_eq!(out.node_state[&2], NodeClass::Hl);
        assert_eq!(out.node_state[&3], NodeClass::Hl);
        assert_eq!(out.edge_class[&EdgeKey { from: 1, to: 2 }], EdgeClass::Down);
        assert_eq!(out.edge_class[&EdgeKey { from: 2, to: 3 }], EdgeClass::Down);
        assert_eq!(out.node_state[&5], NodeClass::Dim);
        assert_eq!(
            out.edge_class[&EdgeKey { from: 4, to: 5 }],
            EdgeClass::Dimmed
        );
    }

    #[test]
    fn downstream_edge_losing_to_upstream_is_colored_upstream() {
        let edges = vec![
            edge(1, 2, EdgeStatus::Other),
            edge(1, 3, EdgeStatus::Other),
            edge(2, 4, EdgeStatus::Other),
            edge(3, 4, EdgeStatus::Other),
        ];
        let out = highlight(&edges, Some(2), &Kinship::default());
        assert_eq!(out.node_state[&1], NodeClass::HlWait);
        assert_eq!(out.node_state[&4], NodeClass::Hl);
        assert_eq!(
            out.edge_class[&EdgeKey { from: 1, to: 2 }],
            EdgeClass::Up {
                status: EdgeStatus::Other
            }
        );
        assert_eq!(out.edge_class[&EdgeKey { from: 2, to: 4 }], EdgeClass::Down);
        assert_eq!(
            out.edge_class[&EdgeKey { from: 1, to: 3 }],
            EdgeClass::Dimmed
        );
        assert_eq!(
            out.edge_class[&EdgeKey { from: 3, to: 4 }],
            EdgeClass::Dimmed
        );
    }

    #[test]
    fn hovering_child_lights_same_parent_siblings() {
        let mut parent_of = BTreeMap::new();
        parent_of.insert(10, 1);
        parent_of.insert(11, 1);
        parent_of.insert(12, 1);
        let kin = Kinship::new(parent_of);
        let edges = vec![
            edge(5, 10, EdgeStatus::Other),
            edge(6, 12, EdgeStatus::Other),
        ];
        let out = highlight(&edges, Some(11), &kin);
        assert_eq!(out.node_state[&10], NodeClass::Hl);
        assert_eq!(out.node_state[&12], NodeClass::Hl);
        assert_eq!(
            out.edge_class[&EdgeKey { from: 5, to: 10 }],
            EdgeClass::Sibling
        );
        assert_eq!(
            out.edge_class[&EdgeKey { from: 6, to: 12 }],
            EdgeClass::Sibling
        );
        assert_eq!(out.node_state[&5], NodeClass::Dim);
    }

    #[test]
    fn kinship_extends_only_upward_from_anchor() {
        let mut parent_of = BTreeMap::new();
        parent_of.insert(7, 8);
        parent_of.insert(75, 8);
        parent_of.insert(8, 9);
        parent_of.insert(22, 9);
        let kin = Kinship::new(parent_of);
        let out = highlight(&[], Some(7), &kin);
        assert_eq!(out.node_state[&7], NodeClass::Hl);
        assert_eq!(out.node_state[&8], NodeClass::Hl);
        assert_eq!(out.node_state[&9], NodeClass::Hl);
        assert_eq!(out.node_state[&75], NodeClass::Hl);
        assert_eq!(out.node_state[&22], NodeClass::Dim);
    }

    #[test]
    fn hovering_card_lights_rows_inside_it() {
        let mut parent_of = BTreeMap::new();
        parent_of.insert(20, 1);
        parent_of.insert(21, 1);
        let kin = Kinship::new(parent_of);
        let out = highlight(&[], Some(1), &kin);
        assert_eq!(out.node_state[&20], NodeClass::Hl);
        assert_eq!(out.node_state[&21], NodeClass::Hl);
    }

    #[test]
    fn no_anchor_keeps_everything_idle() {
        let out = highlight(&chain_edges(), None, &Kinship::default());
        for class in out.edge_class.values() {
            assert_eq!(class, &EdgeClass::Idle);
        }
        for state in out.node_state.values() {
            assert_eq!(state, &NodeClass::Normal);
        }
    }

    #[test]
    fn memo_reuses_result_while_key_unchanged() {
        let mut edges = chain_edges();
        let kin = Kinship::default();
        let mut memo = HighlightMemo::default();
        let key = MemoKey {
            anchor: Some(1),
            edge_rev: 1,
        };
        let first = memo.highlight(&edges, key, &kin);
        assert!(first.edge_class.contains_key(&EdgeKey { from: 4, to: 5 }));

        edges.push(edge(4, 6, EdgeStatus::Other));
        let reused = memo.highlight(&edges, key, &kin);
        assert!(!reused.edge_class.contains_key(&EdgeKey { from: 4, to: 6 }));

        let bumped = memo.highlight(
            &edges,
            MemoKey {
                anchor: Some(1),
                edge_rev: 2,
            },
            &kin,
        );
        assert!(bumped.edge_class.contains_key(&EdgeKey { from: 4, to: 6 }));
    }

    #[test]
    fn cycles_terminate() {
        let edges = vec![edge(1, 2, EdgeStatus::Other), edge(2, 1, EdgeStatus::Other)];
        let out = highlight(&edges, Some(1), &Kinship::default());
        assert!(out.node_state.contains_key(&1));
        assert!(out.node_state.contains_key(&2));
        assert!(
            out.edge_class
                .values()
                .all(|class| *class != EdgeClass::Idle)
        );
    }

    #[test]
    #[ignore = "release 性能用例：cargo test -p forge-ui --release --lib -- --ignored"]
    fn perf_1000_nodes_2000_edges_single_call_under_1ms() {
        let edges: Vec<Edge> = (0..1000u64)
            .flat_map(|node| {
                let to = 1000 + node;
                [
                    edge(node, to, EdgeStatus::Other),
                    edge(to, 1000 + (node + 1) % 1000, EdgeStatus::Other),
                ]
            })
            .collect();
        let kin = Kinship::default();
        let warmup = highlight(&edges, Some(0), &kin);
        assert_eq!(warmup.node_state.len(), 2000);
        for _ in 0..10 {
            let started = std::time::Instant::now();
            let out = highlight(&edges, Some(0), &kin);
            let elapsed = started.elapsed();
            assert_eq!(out.node_state.len(), 2000);
            assert!(
                elapsed.as_secs_f64() * 1000.0 < 1.0,
                "单次 highlight 应 < 1ms，实测 {} ms",
                elapsed.as_secs_f64() * 1000.0
            );
        }
    }
}
