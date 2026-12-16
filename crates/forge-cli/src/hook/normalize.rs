//! hook 输入归一的薄转发层：实现体在 forge-agents `normalize`（spec 步 5）。

pub(crate) use forge_agents::normalize::{
    EntryKind, NormalizedInput, SessionCtx, StopInput, ToolCall, normalize,
};
