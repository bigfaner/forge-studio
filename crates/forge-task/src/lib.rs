//! 任务卡内核：迁移、仓储、建卡、依赖、状态机、领取、结算、复核、修复链、审计、读面、检查点。

pub mod add;
pub mod audit;
pub mod checkpoints;
pub mod claim;
pub mod errors;
pub mod fixchain;
pub mod list;
pub mod machines;
pub mod migrations;
pub mod query;
pub mod repos;
pub mod review;
pub mod submit;
pub mod transition;
pub mod update;

pub use forge_infra::ports::Clock;
pub use forge_infra::status_machine::{MachineError, StateMachine};
pub use forge_infra::tiers::Tier;

#[must_use]
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
