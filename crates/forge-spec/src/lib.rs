//! 规格域：四台状态机边表与隐含流转、迁移语句、仓储、服务、文档落盘。

pub mod doc_writer;
pub mod errors;
pub mod machines;
pub mod migrations;
pub mod milestone;
pub mod objective_lifecycle;
pub mod repos;
pub mod restore;
pub mod roadmap;
pub mod service;
pub mod specs;

/// 新行 id（UUID v4——写入点在服务层，业务唯一由各表业务键约束承担）。
#[must_use]
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
