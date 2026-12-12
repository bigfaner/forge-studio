//! MCP 策略门：人专边拒绝、须附理由边强制、操作者恒记 plugin-tool。
//!
//! forge-spec 的服务核心不拦 actor（界面节点复用）；人专边拒绝随 MCP 协议
//! 适配归本层——流转入口先查边表元数据，再放行核心服务。

use chrono::{DateTime, Utc};
use forge_spec::doc_writer::DocWriter;
use forge_spec::machines::{SPEC_MACHINE, SpecStatus};
use forge_spec::repos::{SpecRow, spec_status_to_str};
use forge_spec::service::SpecService;
use forge_spec::specs::{TransitionActor, TransitionSpecInput};
use serde_json::json;

use crate::errors::ForgeMcpError;

/// 经 MCP 的规格流转：策略门先行（人专边拒 / 须理由边强制），核心服务单事务收口。
///
/// 返回终态快照（含批准连跳）与流转前状态。
///
/// # Errors
/// spec 缺席、人专边（`ERR_SPEC_HUMAN_ONLY_EDGE`）、须理由边缺 note
/// （`ERR_SPEC_REJECT_NOTE_REQUIRED`）与核心服务自身的错误均结构化上抛。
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
