//! 里程碑视图读面装配层：经注入 `SharedReader` 一次调用 `milestone_view`
//! （api-usage §4.2），装配为页头 + 承接 Roadmap AC + 「AC ↔ Spec」边集 +
//! 相关 Bug 卡 + 修订记录的输入形状。

use forge_dispatch::studio_read::{
    AcNode, BugCard, HistoryRow, MilestoneHead, MilestoneModuleAc, MilestoneView,
    MilestoneViewInput,
};

pub use crate::common::highlight::EdgeStatus;
use crate::common::highlight::{Edge, Kinship, NodeId};
use crate::pages::project::overview_data::LoadFailure;
use crate::pages::project::xray_data::COLUMN_STRIDE;
use crate::studio_read::SharedReader;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MilestoneColumn {
    ProductAc,
    ModuleAc,
    Spec,
}

impl MilestoneColumn {
    #[must_use]
    pub const fn code(self) -> NodeId {
        match self {
            Self::ProductAc => 0,
            Self::ModuleAc => 1,
            Self::Spec => 2,
        }
    }
}

#[must_use]
pub fn milestone_node(column: MilestoneColumn, ordinal: NodeId) -> NodeId {
    column.code() * COLUMN_STRIDE + ordinal
}

#[must_use]
pub fn product_ac_node(index: usize) -> NodeId {
    milestone_node(
        MilestoneColumn::ProductAc,
        u64::try_from(index).unwrap_or(u64::MAX),
    )
}

#[must_use]
pub fn module_ac_node(index: usize) -> NodeId {
    milestone_node(
        MilestoneColumn::ModuleAc,
        u64::try_from(index).unwrap_or(u64::MAX),
    )
}

#[must_use]
pub fn spec_node(index: usize) -> NodeId {
    milestone_node(
        MilestoneColumn::Spec,
        u64::try_from(index).unwrap_or(u64::MAX),
    )
}

#[derive(Debug)]
pub struct MilestoneBundle {
    pub head: MilestoneHead,
    pub product_acs: Vec<AcNode>,
    pub module_acs: Vec<MilestoneModuleAc>,
    pub bugs: Vec<BugCard>,
    pub history: Vec<HistoryRow>,
    pub edges: Vec<Edge>,
    pub kinship: Kinship,
}

impl MilestoneBundle {
    /// 相关 Bug 卡仅在该里程碑下属 Spec 有 Bug 时显示（ui-usage §2）。
    #[must_use]
    pub fn renders_bugs(&self) -> bool {
        !self.bugs.is_empty()
    }
}

pub fn load_milestone_view(
    reader: &SharedReader,
    milestone_id: &str,
) -> Result<MilestoneBundle, LoadFailure> {
    let data = reader
        .milestone_view(&MilestoneViewInput {
            milestone_id: milestone_id.to_owned(),
        })
        .map_err(|error| LoadFailure {
            code: error.code(),
            detail: error.to_string(),
        })?;
    Ok(assemble(&data))
}

/// 边集（ui-usage §2「AC ↔ Spec」）：每条模块 AC 行 →（spec_slugs 对齐）Spec 卡，
/// `from_status` 取模块 AC 达标态。亲缘：模块 AC 行亮同亮其承接的产品 AC 行。
#[must_use]
pub fn assemble(data: &MilestoneView) -> MilestoneBundle {
    let mut spec_index_of: Vec<&str> = Vec::new();
    for module in &data.module_acs {
        for slug in &module.spec_progress {
            if !spec_index_of.contains(&slug.slug.as_str()) {
                spec_index_of.push(&slug.slug);
            }
        }
    }

    let mut edges = Vec::new();
    let mut parent_of = std::collections::BTreeMap::new();
    let product_index_of: std::collections::HashMap<&str, usize> = data
        .product_acs
        .iter()
        .enumerate()
        .map(|(index, ac)| (ac.id.as_str(), index))
        .collect();

    for (ac_index, module) in data.module_acs.iter().enumerate() {
        if let Some(&product_index) = product_index_of.get(module.address.as_str()) {
            parent_of.insert(module_ac_node(ac_index), product_ac_node(product_index));
        }
        for slug in &module.spec_slugs {
            if let Some(spec_index) = spec_index_of.iter().position(|known| known == slug) {
                edges.push(Edge {
                    from: module_ac_node(ac_index),
                    to: spec_node(spec_index),
                    from_status: edge_status(module.met),
                });
            }
        }
    }

    MilestoneBundle {
        head: data.milestone.clone(),
        product_acs: data.product_acs.clone(),
        module_acs: data.module_acs.clone(),
        bugs: data.bugs.clone(),
        history: data.history.clone(),
        edges,
        kinship: Kinship::new(parent_of),
    }
}

const fn edge_status(met: bool) -> EdgeStatus {
    if met {
        EdgeStatus::Completed
    } else {
        EdgeStatus::Other
    }
}
