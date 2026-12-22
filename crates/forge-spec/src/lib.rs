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

pub use forge_infra::ports::Clock;
pub use repos::{MilestoneRow, RoadmapRow, spec_status_to_str};

#[must_use]
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
