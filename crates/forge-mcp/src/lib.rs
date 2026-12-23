//! MCP 协议不变量：stdout 只输出协议帧，所有诊断均写往 stderr。

pub mod db;
pub mod errors;
pub mod gate;
pub mod render;
pub mod server;
pub mod tools;

pub use db::BlockingDb;
pub use errors::ForgeMcpError;
pub use server::{ForgeServer, ServerCtx, ServerDeps, serve_stdio};
pub use tools::{TASK_TOOL_NAMES, TOOL_NAMES};
