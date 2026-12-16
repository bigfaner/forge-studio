//! 资产渲染的薄调用层：解释器在 forge-agents 的 render，这里只转发公开 API。

pub(crate) use forge_agents::render::{RenderError, render_method_text, render_skill_files};
