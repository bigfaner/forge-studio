//! MCP 服务：stdio 传输、20 个工具、回执与错误映射。
//!
//! 标准输出只有协议帧，任何非协议内容都写到标准错误。

pub mod db;
pub mod errors;
pub mod gate;
pub mod render;
pub mod server;
pub mod tools;

pub use db::BlockingDb;
pub use errors::ForgeMcpError;
pub use server::{ForgeServer, ServerCtx, ServerDeps, serve_stdio};
