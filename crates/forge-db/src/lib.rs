//! 数据库层：开库、迁移、指纹。不含任何路径、键与状态机，不依赖 forge-infra。

pub mod digest;
pub mod errors;
pub mod migrations;
pub mod open;

pub use digest::digest_of;
pub use errors::OpenError;
pub use migrations::Migration;
pub use open::{BUSY_TIMEOUT_MS, SharedConn, open_database, open_readonly, open_shared};
