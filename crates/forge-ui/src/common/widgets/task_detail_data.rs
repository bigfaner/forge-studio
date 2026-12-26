//! 任务详情卡读面装配：只在点开任务浮层时调用，浮层组件不反向依赖 pages。

use forge_dispatch::studio_read::{TaskDetailCard, TaskDetailCardInput};

use crate::common::bug_read::{ReadDiagSink, TaskDetailReader, report_degraded};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskDetailLoadFailure {
    pub code: &'static str,
    pub detail: String,
}

pub fn load_task_detail(
    reader: &dyn TaskDetailReader,
    slug: &str,
    local_id: &str,
    sink: &ReadDiagSink,
) -> Result<TaskDetailCard, TaskDetailLoadFailure> {
    reader
        .task_detail_card(&TaskDetailCardInput {
            slug: slug.to_owned(),
            local_id: local_id.to_owned(),
        })
        .map_err(|error| {
            report_degraded(
                sink,
                "load_task_detail",
                slug,
                error.code(),
                &error.to_string(),
            );
            TaskDetailLoadFailure {
                code: error.code(),
                detail: error.to_string(),
            }
        })
}
