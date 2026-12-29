//! 透视读面装配层：经注入 `SharedReader` 一次调用 `roadmap_xray`（api-usage §4.1），装配为 `common::highlight` 输入形状。

use std::collections::{BTreeMap, HashMap};

use forge_dispatch::studio_read::{
    AcNode, MilestoneXray, RoadmapHead, RoadmapXray, RoadmapXrayInput, SpecXray, TaskXray,
};

pub use crate::common::highlight::EdgeStatus;
use crate::common::highlight::{Edge, Kinship, NodeId};
use crate::pages::project::overview_data::LoadFailure;
use crate::studio_read::SharedReader;

/// NodeId 按「列 + 序号」编码（`data-xr-anchor` 即此值）；卡与 AC 行共列时每卡占 `CARD_STRIDE` 一段，0 号位 = 卡本体。
pub const COLUMN_STRIDE: NodeId = 1_000_000;
pub const CARD_STRIDE: NodeId = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum XrayColumn {
    Roadmap,
    Milestone,
    Spec,
    Task,
}

impl XrayColumn {
    #[must_use]
    pub const fn code(self) -> NodeId {
        match self {
            Self::Roadmap => 0,
            Self::Milestone => 1,
            Self::Spec => 2,
            Self::Task => 3,
        }
    }
}

#[must_use]
pub fn node_id(column: XrayColumn, ordinal: NodeId) -> NodeId {
    column.code() * COLUMN_STRIDE + ordinal
}

#[must_use]
pub fn roadmap_card() -> NodeId {
    node_id(XrayColumn::Roadmap, 0)
}

#[must_use]
pub fn product_ac_row(index: usize) -> NodeId {
    node_id(
        XrayColumn::Roadmap,
        1 + u64::try_from(index).unwrap_or(u64::MAX),
    )
}

#[must_use]
pub fn milestone_card(index: usize) -> NodeId {
    node_id(XrayColumn::Milestone, card_base(index))
}

#[must_use]
pub fn module_ac_row(milestone_index: usize, ac_index: usize) -> NodeId {
    node_id(
        XrayColumn::Milestone,
        card_base(milestone_index) + 1 + row_offset(ac_index),
    )
}

#[must_use]
pub fn spec_card(index: usize) -> NodeId {
    node_id(XrayColumn::Spec, card_base(index))
}

#[must_use]
pub fn spec_ac_row(spec_index: usize, ac_index: usize) -> NodeId {
    node_id(
        XrayColumn::Spec,
        card_base(spec_index) + 1 + row_offset(ac_index),
    )
}

/// Task 列无下属锚点：任务覆盖的 AC 行是 Spec AC 的引用，不是独立节点。
#[must_use]
pub fn task_card(index: usize) -> NodeId {
    node_id(XrayColumn::Task, row_offset(index))
}

fn card_base(index: usize) -> NodeId {
    u64::try_from(index).unwrap_or(u64::MAX) * CARD_STRIDE
}

fn row_offset(index: usize) -> NodeId {
    u64::try_from(index).unwrap_or(u64::MAX)
}

#[derive(Clone, Debug)]
pub struct XrayGraph {
    pub data: RoadmapXray,
    pub edges: Vec<Edge>,
    pub kinship: Kinship,
}

pub fn load_xray_graph(
    reader: &SharedReader,
    roadmap_slug: &str,
) -> Result<XrayGraph, LoadFailure> {
    let data = reader
        .roadmap_xray(&RoadmapXrayInput {
            roadmap_slug: roadmap_slug.to_owned(),
        })
        .map_err(|error| LoadFailure {
            code: error.code(),
            detail: error.to_string(),
        })?;
    Ok(assemble(&data))
}

/// 边集装配（ui-usage §1 连线规则），按里程碑逐个判定：增强（module_acs 非空且
/// address 解析得出产品 AC）= 产品 AC 行 → 模块 AC 行 →（spec_slugs）Spec 卡，加
/// Spec AC 行 →（任务 ac_ids 对齐）任务卡；降级（module_acs 为空）= 产品 AC 行 →
/// 里程碑卡 →（spec 的里程碑归属）该里程碑下属 Spec 卡；模块 AC 存在但 address
/// 全部解析不出承接关系时退回卡级边（产品 AC 行 → 里程碑卡），两列不断开。
/// `from_status` 取来源 AC 达标态，来源为里程碑卡时取其 completed 态。
#[must_use]
pub fn assemble(data: &RoadmapXray) -> XrayGraph {
    let mut edges = Vec::new();
    let mut parent_of: BTreeMap<NodeId, NodeId> = BTreeMap::new();

    for index in 0..data.roadmap.product_acs.len() {
        parent_of.insert(product_ac_row(index), roadmap_card());
    }
    for (spec_index, spec) in data.specs.iter().enumerate() {
        for ac_index in 0..spec.acs.len() {
            parent_of.insert(spec_ac_row(spec_index, ac_index), spec_card(spec_index));
        }
    }

    let spec_index_of: HashMap<&str, usize> = data
        .specs
        .iter()
        .enumerate()
        .map(|(index, spec)| (spec.slug.as_str(), index))
        .collect();

    for (milestone_index, milestone) in data.milestones.iter().enumerate() {
        for ac_index in 0..milestone.module_acs.len() {
            parent_of.insert(
                module_ac_row(milestone_index, ac_index),
                milestone_card(milestone_index),
            );
        }
        if milestone.module_acs.is_empty() {
            push_card_level_edges(&mut edges, &data.roadmap.product_acs, milestone_index);
            for (spec_index, spec) in data.specs.iter().enumerate() {
                if spec.milestone_id.as_deref() == Some(milestone.id.as_str()) {
                    edges.push(Edge {
                        from: milestone_card(milestone_index),
                        to: spec_card(spec_index),
                        from_status: edge_status(milestone.status == "completed"),
                    });
                }
            }
            continue;
        }
        let mut addressed = false;
        for (ac_index, module) in milestone.module_acs.iter().enumerate() {
            if let Some((product_index, product)) = data
                .roadmap
                .product_acs
                .iter()
                .enumerate()
                .find(|(_, ac)| ac.id == module.address)
            {
                addressed = true;
                edges.push(Edge {
                    from: product_ac_row(product_index),
                    to: module_ac_row(milestone_index, ac_index),
                    from_status: edge_status(product.met),
                });
            }
            for slug in &module.spec_slugs {
                if let Some(&spec_index) = spec_index_of.get(slug.as_str()) {
                    edges.push(Edge {
                        from: module_ac_row(milestone_index, ac_index),
                        to: spec_card(spec_index),
                        from_status: edge_status(module.met),
                    });
                }
            }
        }
        if !addressed {
            push_card_level_edges(&mut edges, &data.roadmap.product_acs, milestone_index);
        }
    }

    for (spec_index, spec) in data.specs.iter().enumerate() {
        let ac_index_of = ac_index_of(&spec.acs);
        for (task_index, task) in data.tasks.iter().enumerate() {
            if task.slug != spec.slug {
                continue;
            }
            for ac_id in &task.ac_ids {
                if let Some(&ac_index) = ac_index_of.get(ac_id.as_str()) {
                    edges.push(Edge {
                        from: spec_ac_row(spec_index, ac_index),
                        to: task_card(task_index),
                        from_status: edge_status(spec.acs[ac_index].met),
                    });
                }
            }
        }
    }

    XrayGraph {
        data: data.clone(),
        edges,
        kinship: Kinship::new(parent_of),
    }
}

/// 卡级降级边：模块 AC 声明不出可解析的承接关系时，产品 AC 行整体连到里程碑卡。
fn push_card_level_edges(edges: &mut Vec<Edge>, product_acs: &[AcNode], milestone_index: usize) {
    for (ac_index, ac) in product_acs.iter().enumerate() {
        edges.push(Edge {
            from: product_ac_row(ac_index),
            to: milestone_card(milestone_index),
            from_status: edge_status(ac.met),
        });
    }
}

/// 节点卡 AC 行读面：行标识为卡内 1 起序号，不携带 uuid。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcRowFace {
    pub ordinal: usize,
    pub text: String,
}

/// Task 卡对齐 AC 行读面：`ac_ids` 经 `ac_index_of` 解析为对齐 AC 的序号与
/// 文本；悬空引用两字段均为 `None` 而非 uuid。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlignedAcFace {
    pub ordinal: Option<usize>,
    pub text: Option<String>,
}

#[must_use]
pub fn ac_index_of(acs: &[AcNode]) -> HashMap<&str, usize> {
    acs.iter()
        .enumerate()
        .map(|(index, ac)| (ac.id.as_str(), index))
        .collect()
}

fn ac_rows<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<AcRowFace> {
    texts
        .into_iter()
        .enumerate()
        .map(|(index, text)| AcRowFace {
            ordinal: index + 1,
            text: text.to_owned(),
        })
        .collect()
}

#[must_use]
pub fn product_ac_rows(head: &RoadmapHead) -> Vec<AcRowFace> {
    ac_rows(head.product_acs.iter().map(|ac| ac.text.as_str()))
}

#[must_use]
pub fn milestone_ac_rows(milestone: &MilestoneXray) -> Vec<AcRowFace> {
    ac_rows(milestone.module_acs.iter().map(|ac| ac.text.as_str()))
}

#[must_use]
pub fn spec_ac_rows(spec: &SpecXray) -> Vec<AcRowFace> {
    ac_rows(spec.acs.iter().map(|ac| ac.text.as_str()))
}

#[must_use]
pub fn task_ac_rows(spec: &SpecXray, task: &TaskXray) -> Vec<AlignedAcFace> {
    let index_of = ac_index_of(&spec.acs);
    task.ac_ids
        .iter()
        .map(|ac_id| match index_of.get(ac_id.as_str()) {
            Some(&index) => AlignedAcFace {
                ordinal: Some(index + 1),
                text: Some(spec.acs[index].text.clone()),
            },
            None => AlignedAcFace {
                ordinal: None,
                text: None,
            },
        })
        .collect()
}

#[must_use]
pub const fn edge_status(met: bool) -> EdgeStatus {
    if met {
        EdgeStatus::Completed
    } else {
        EdgeStatus::Other
    }
}
