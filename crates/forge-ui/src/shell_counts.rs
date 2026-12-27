//! 壳级聚合计数（徽标 / 状态栏）与写径失效令牌：数值装配在生产组合根 studio_read::load_shell_counts；pending 为待裁决四行之和，不含 bug（弹层红 pill）。

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellStatus {
    Pending,
    Workers,
    Crumb { id: String, label: String },
    BugCard { bug_id: String },
    SpecDetailCard { slug: String },
    SelectAgent(String),
    ForgeCliChanged,
}

impl ShellStatus {
    #[must_use]
    pub const fn read_kind(&self) -> Option<crate::read_cache::ReadKind> {
        match self {
            Self::Pending | Self::Workers => Some(crate::read_cache::ReadKind::ShellStatus),
            Self::BugCard { .. } => Some(crate::read_cache::ReadKind::BugCard),
            Self::SpecDetailCard { .. } => Some(crate::read_cache::ReadKind::SpecDetailCard),
            Self::Crumb { .. } | Self::SelectAgent(_) | Self::ForgeCliChanged => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShellCounts {
    pub pending: u64,
    pub workers: u64,
    pub slots: u64,
}
