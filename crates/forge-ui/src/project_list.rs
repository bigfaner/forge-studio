//! 项目切换清单读入口：装配在生产组合根 studio_read::list_projects，三类计数与壳徽标同源 shell_status（studio-read-faces G4）。

use std::path::Path;
use std::sync::Arc;

use crate::studio_read::SharedReader;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectRow {
    pub key: String,
    pub title: String,
    pub path: String,
    pub pending: u64,
    pub bugs: u64,
    pub running: u64,
}

pub type ProjectListSource = Arc<dyn Fn(&Path, SharedReader) -> Vec<ProjectRow> + Send + Sync>;
