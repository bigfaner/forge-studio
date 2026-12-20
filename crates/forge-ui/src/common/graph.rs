use std::collections::BTreeMap;

use crate::theme::TYPE_PALETTE;

pub type NodeId = u64;

#[derive(Debug)]
pub struct DagTask {
    pub id: NodeId,
    pub deps: Vec<NodeId>,
}

pub const ENDPOINT_SPACING_PX: f32 = 26.0;
pub const ENDPOINT_LIFT_PX: f32 = 7.0;
pub const BAR_SLOT_PX: f32 = 56.0;
pub const BAR_MAX: usize = 20;

#[must_use]
pub fn layer(tasks: &[DagTask]) -> Vec<Vec<NodeId>> {
    let depth_of = depths(tasks);
    let max_depth = depth_of.values().copied().max().unwrap_or(0) as usize;
    let mut layers: Vec<Vec<NodeId>> = vec![Vec::new(); max_depth + 1];
    for task in tasks {
        layers[depth_of[&task.id] as usize].push(task.id);
    }
    let mut layer_of: BTreeMap<NodeId, usize> = BTreeMap::new();
    for (depth, layer) in layers.iter().enumerate() {
        for id in layer {
            layer_of.insert(*id, depth);
        }
    }
    for depth in 1..=max_depth {
        let previous: Vec<NodeId> = layers[depth - 1].clone();
        layers[depth].sort_by_key(|id| {
            let deps = tasks
                .iter()
                .find(|task| task.id == *id)
                .map(|task| &task.deps);
            deps.and_then(|deps| {
                deps.iter()
                    .filter_map(|dep| previous.iter().position(|prev| prev == dep))
                    .min()
            })
            .unwrap_or(usize::MAX)
        });
    }
    layers
}

fn depths(tasks: &[DagTask]) -> BTreeMap<NodeId, u32> {
    let deps_of: BTreeMap<NodeId, &[NodeId]> = tasks
        .iter()
        .map(|task| (task.id, task.deps.as_slice()))
        .collect();
    let mut depth_of: BTreeMap<NodeId, u32> = BTreeMap::new();
    let mut resolving: Vec<NodeId> = Vec::new();
    for task in tasks {
        resolve_depth(task.id, &deps_of, &mut depth_of, &mut resolving);
    }
    depth_of
}

fn resolve_depth(
    node: NodeId,
    deps_of: &BTreeMap<NodeId, &[NodeId]>,
    depth_of: &mut BTreeMap<NodeId, u32>,
    resolving: &mut Vec<NodeId>,
) -> u32 {
    if let Some(depth) = depth_of.get(&node) {
        return *depth;
    }
    if resolving.contains(&node) {
        return 0;
    }
    resolving.push(node);
    let deps = deps_of.get(&node).copied().unwrap_or(&[]);
    let depth = deps
        .iter()
        .map(|dep| resolve_depth(*dep, deps_of, depth_of, resolving).saturating_add(1))
        .max()
        .unwrap_or(0);
    resolving.pop();
    depth_of.insert(node, depth);
    depth
}

#[must_use]
pub fn stagger(count: usize) -> Vec<f32> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "端点数是 UI 规模小整数，f32 精度足够"
    )]
    let count_f = count as f32;
    (0..count)
        .map(|index| {
            #[expect(clippy::cast_precision_loss, reason = "同上")]
            let index_f = index as f32;
            (index_f - (count_f - 1.0) / 2.0) * ENDPOINT_SPACING_PX
        })
        .collect()
}

#[must_use]
pub fn lifted_endpoint(top_edge_y: f32) -> f32 {
    top_edge_y - ENDPOINT_LIFT_PX
}

#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "floor().max(0.0) 后截断是有意行为"
)]
pub fn bar_window(width: f32, total: usize) -> (usize, usize) {
    let fit = (width / BAR_SLOT_PX).floor().max(0.0) as usize;
    let shown = total.min(fit).min(BAR_MAX);
    (shown, total - shown)
}

#[must_use]
pub fn palette_indices(total: usize) -> Vec<usize> {
    (0..total).map(|index| index % TYPE_PALETTE.len()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: NodeId, deps: &[NodeId]) -> DagTask {
        DagTask {
            id,
            deps: deps.to_vec(),
        }
    }

    #[test]
    fn layers_by_longest_dependency_path() {
        let tasks = vec![
            task(1, &[]),
            task(2, &[1]),
            task(3, &[1]),
            task(4, &[2, 3]),
            task(5, &[4]),
        ];
        assert_eq!(layer(&tasks), vec![vec![1], vec![2, 3], vec![4], vec![5]]);
    }

    #[test]
    fn same_layer_orders_by_predecessor_position_in_previous_layer() {
        let tasks = vec![
            task(1, &[]),
            task(2, &[1]),
            task(3, &[1]),
            task(5, &[3]),
            task(6, &[2]),
        ];
        let layers = layer(&tasks);
        assert_eq!(layers[1], vec![2, 3]);
        assert_eq!(layers[2], vec![6, 5]);
    }

    #[test]
    fn dependency_cycle_terminates_with_every_node_layered() {
        let tasks = vec![task(1, &[2]), task(2, &[1]), task(3, &[1])];
        let layers = layer(&tasks);
        let mut layered: Vec<NodeId> = layers.iter().flatten().copied().collect();
        layered.sort_unstable();
        assert_eq!(layered, vec![1, 2, 3]);
    }

    #[test]
    fn empty_input_gives_single_empty_layer() {
        assert_eq!(layer(&[]), vec![Vec::<NodeId>::new()]);
    }

    #[test]
    fn endpoints_stagger_centered_at_26px() {
        let cases: [(usize, Vec<f32>); 4] = [
            (1, vec![0.0]),
            (2, vec![-13.0, 13.0]),
            (3, vec![-26.0, 0.0, 26.0]),
            (4, vec![-39.0, -13.0, 13.0, 39.0]),
        ];
        for (count, expected) in cases {
            assert_eq!(stagger(count), expected);
        }
    }

    #[test]
    fn endpoint_is_lifted_7px_above_successor_top_edge() {
        assert_eq!(lifted_endpoint(100.0), 93.0);
        assert_eq!(lifted_endpoint(0.0), -7.0);
    }

    #[test]
    fn bar_window_caps_at_20_and_counts_overflow() {
        assert_eq!(bar_window(1120.0, 30), (20, 10));
        assert_eq!(bar_window(3000.0, 5), (5, 0));
        assert_eq!(bar_window(200.0, 5), (3, 2));
        assert_eq!(bar_window(0.0, 5), (0, 5));
        assert_eq!(bar_window(0.0, 0), (0, 0));
    }

    #[test]
    fn palette_indices_keep_adjacent_items_different() {
        for total in 1..=30usize {
            let indices = palette_indices(total);
            assert_eq!(indices.len(), total);
            for pair in indices.windows(2) {
                assert_ne!(pair[0], pair[1], "total={total} 相邻同色");
            }
        }
    }
}
