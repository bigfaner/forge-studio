//! 壳级聚合计数（徽标 / 状态栏）与写径失效令牌：数值装配在生产组合根 studio_read::load_shell_counts；pending 为待裁决四行之和，不含 bug（弹层红 pill）。

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellStatus {
    Pending,
    Workers,
    Crumb { id: String, label: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShellCounts {
    pub pending: u64,
    pub workers: u64,
    pub slots: u64,
}
