//! `forge-spec` 核心供界面复用不拦 actor，人专边与必填理由由本层按边表先拦再放行。

use chrono::{DateTime, Utc};
use forge_spec::doc_writer::DocWriter;
use forge_spec::machines::{SPEC_MACHINE, SpecStatus};
use forge_spec::repos::{SpecRow, spec_status_to_str};
use forge_spec::service::SpecService;
use forge_spec::specs::{TransitionActor, TransitionSpecInput};
use forge_task::machines::TaskStatus;
use serde_json::json;

use crate::errors::ForgeMcpError;

pub fn parse_task_status(value: &str) -> Result<TaskStatus, ForgeMcpError> {
    TaskStatus::all()
        .into_iter()
        .find(|status| status.as_str() == value)
        .ok_or_else(|| {
            ForgeMcpError::args_invalid(format!(
                "to_status 词表外：{value}（合法：pending/in_progress/completed/blocked/suspended/interrupted/skipped/rejected）"
            ))
        })
}

pub fn transition_spec(
    service: &SpecService,
    doc_writer: &dyn DocWriter,
    project_key: &str,
    slug: &str,
    to: SpecStatus,
    note: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(SpecRow, String), ForgeMcpError> {
    let spec = service
        .find_spec(project_key, slug)
        .map_err(|e| ForgeMcpError::from_spec(&e))?
        .ok_or_else(|| {
            ForgeMcpError::spec_with(
                "ERR_SPEC_NOT_FOUND",
                format!("spec 不存在：{slug}"),
                json!({ "entity": "spec" }),
            )
        })?;
    let from = spec.status;
    let from_str = spec_status_to_str(from);
    let to_str = spec_status_to_str(to);
    let meta = SPEC_MACHINE.edge_meta(from, to);
    if let Some(meta) = meta
        && meta.human_only
    {
        return Err(ForgeMcpError::human_only_edge(
            "spec",
            slug,
            from_str,
            to_str,
            meta.note_required,
        ));
    }
    if let Some(meta) = meta
        && meta.note_required
        && note.is_none_or(|n| n.trim().is_empty())
    {
        return Err(ForgeMcpError::reject_note_required(from_str, to_str));
    }
    let row = service
        .transition_spec(
            &TransitionSpecInput {
                project_key: project_key.to_owned(),
                slug: slug.to_owned(),
                to,
                note: note.map(str::to_owned),
                actor: TransitionActor::PluginTool,
            },
            doc_writer,
            now,
        )
        .map_err(|e| ForgeMcpError::from_spec(&e))?;
    Ok((row, from_str.to_owned()))
}
