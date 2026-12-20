//! 协议层 `ErrorCode` 不承载业务语义，业务码统一放 `data.code`，`message` 仅人读。

use std::borrow::Cow;

use forge_db::OpenError;
use forge_infra::project_key::KeyError;
use forge_spec::errors::SpecError;
use forge_task::errors::TaskError;
use rmcp::model::{ErrorCode, ErrorData};
use serde_json::{Value, json};

#[derive(Debug, thiserror::Error)]
#[error("[{code}] {message}")]
pub struct ForgeMcpError {
    pub code: Cow<'static, str>,
    pub message: String,
    pub data: Value,
}

impl ForgeMcpError {
    fn new(code: &'static str, message: impl Into<String>, data: Value) -> Self {
        Self {
            code: Cow::Borrowed(code),
            message: message.into(),
            data,
        }
    }

    #[must_use]
    pub fn args_invalid(detail: impl Into<String>) -> Self {
        Self::new("ERR_TOOL_ARGS_INVALID", detail, json!({}))
    }

    #[must_use]
    pub fn from_task(err: &TaskError) -> Self {
        let data = match err {
            TaskError::BatchInvalid { errors, .. } => json!({
                "code": err.code(),
                "errors": errors
                    .iter()
                    .map(|item| {
                        json!({
                            "index": item.index,
                            "field": item.field,
                            "code": item.code,
                            "message": item.message,
                            "hint": item.fix_hint,
                        })
                    })
                    .collect::<Vec<_>>(),
            }),
            _ => json!({ "code": err.code() }),
        };
        Self::new(err.code(), err.to_string(), data)
    }

    #[must_use]
    pub fn from_spec(err: &SpecError) -> Self {
        Self::new(
            err.code.as_str(),
            err.message.clone(),
            json!({ "entity": "spec" }),
        )
    }

    #[must_use]
    pub fn spec_with(code: &'static str, message: impl Into<String>, data: Value) -> Self {
        Self::new(code, message, data)
    }

    #[must_use]
    pub fn from_key(err: &KeyError) -> Self {
        Self::new(err.code(), err.to_string(), json!({}))
    }

    #[must_use]
    pub fn from_open(err: &OpenError) -> Self {
        let (code, data) = match err {
            OpenError::DigestMismatch {
                version,
                expected: _,
                found: _,
            } => ("ERR_DB_OPEN_DIGEST_MISMATCH", json!({ "version": version })),
            OpenError::VersionAhead { found, max } => (
                "ERR_DB_OPEN_VERSION_AHEAD",
                json!({ "found": found, "max": max }),
            ),
            OpenError::Backup(_) => ("ERR_DB_OPEN_BACKUP", json!({})),
            OpenError::Sqlite(_) | OpenError::Io(_) => ("ERR_DB_OPEN_IO", json!({})),
            OpenError::ForeignKeysUnavailable | OpenError::PragmaUnapplied { .. } => {
                ("ERR_DB_OPEN_IO", json!({}))
            }
        };
        Self::new(code, err.to_string(), data)
    }

    #[must_use]
    pub fn human_only_edge(
        entity: &str,
        slug: &str,
        from: &str,
        to: &str,
        note_required: bool,
    ) -> Self {
        Self::new(
            "ERR_SPEC_HUMAN_ONLY_EDGE",
            format!("边 {from}→{to} 为人工专属，MCP 工具不开放；请由用户在 dsh 或对话中明确决定"),
            json!({
                "entity": entity,
                "slug": slug,
                "from": from,
                "to": to,
                "note_required": note_required,
            }),
        )
    }

    #[must_use]
    pub fn reject_note_required(from: &str, to: &str) -> Self {
        Self::new(
            "ERR_SPEC_REJECT_NOTE_REQUIRED",
            "该流转必须附理由（note 必填）",
            json!({ "from": from, "to": to }),
        )
    }

    #[must_use]
    pub fn from_project(err: &forge_project::ProjectError) -> Self {
        Self::new(err.code(), err.to_string(), json!({ "code": err.code() }))
    }

    #[must_use]
    pub fn from_dispatch(err: &forge_dispatch::errors::DispatchError) -> Self {
        Self::new(err.code(), err.to_string(), json!({ "code": err.code() }))
    }

    #[must_use]
    pub fn not_bound() -> Self {
        Self::new(
            "ERR_NOT_BOUND",
            "本会话没有活跃的 task-loop 绑定",
            json!({
                "code": "ERR_NOT_BOUND",
                "hint": "先用 claim_task(slug) 成功进入调度建立绑定，再调用 stop_task_loop",
            }),
        )
    }

    #[must_use]
    pub fn poisoned_lock(detail: impl Into<String>) -> Self {
        Self::new("ERR_MCP_LOCK_POISONED", detail, json!({}))
    }

    #[must_use]
    pub fn schema_derive(detail: impl Into<String>) -> Self {
        Self::new("ERR_MCP_SCHEMA_DERIVE", detail, json!({}))
    }

    #[must_use]
    pub fn blocking(detail: impl Into<String>) -> Self {
        Self::new("ERR_MCP_BLOCKING_CALL", detail, json!({}))
    }

    #[must_use]
    pub fn serve(detail: impl Into<String>) -> Self {
        Self::new("ERR_MCP_SERVE", detail, json!({}))
    }
}

impl From<ForgeMcpError> for ErrorData {
    fn from(err: ForgeMcpError) -> Self {
        let code = if err.code == "ERR_TOOL_ARGS_INVALID" {
            ErrorCode::INVALID_PARAMS
        } else {
            ErrorCode::INTERNAL_ERROR
        };
        ErrorData::new(
            code,
            err.message,
            Some(json!({ "code": err.code, "data": err.data })),
        )
    }
}
