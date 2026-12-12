//! 错误归一层：各 crate 错误归一为结构化错误（码 + data），按 rmcp 的 `ErrorData` 返回。
//!
//! 码是唯一判据，message 仅人读；协议层 `ErrorCode` 不承载业务语义，
//! 业务码放在 `data.code`。

use std::borrow::Cow;

use forge_db::OpenError;
use forge_infra::project_key::KeyError;
use forge_spec::errors::SpecError;
use rmcp::model::{ErrorCode, ErrorData};
use serde_json::{Value, json};

/// 归一后的结构化错误：`code` 为 `ERR_*` 业务码，`data` 为随码附带的负载。
#[derive(Debug, thiserror::Error)]
#[error("[{code}] {message}")]
pub struct ForgeMcpError {
    /// 业务错误码（`ERR_*`）。
    pub code: Cow<'static, str>,
    /// 人读消息。
    pub message: String,
    /// 随码负载。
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

    /// 入参结构错误（缺必填 / 类型不符 / include 未知值）。
    #[must_use]
    pub fn args_invalid(detail: impl Into<String>) -> Self {
        Self::new("ERR_TOOL_ARGS_INVALID", detail, json!({}))
    }

    /// `spec` 域错误透传：码取 [`SpecError`] 的 `ERR_SPEC_*` 码。
    #[must_use]
    pub fn from_spec(err: &SpecError) -> Self {
        Self::new(
            err.code.as_str(),
            err.message.clone(),
            json!({ "entity": "spec" }),
        )
    }

    /// `spec` 域错误码与自定义消息（门层拒绝形态）。
    #[must_use]
    pub fn spec_with(code: &'static str, message: impl Into<String>, data: Value) -> Self {
        Self::new(code, message, data)
    }

    /// 项目寻径错误（相对路径 / 不可达 / 派生失败）。
    #[must_use]
    pub fn from_key(err: &KeyError) -> Self {
        Self::new(err.code(), err.to_string(), json!({}))
    }

    /// 开库失败（指纹不一致 / 版本超前 / 备份失败 / 库文件 IO）。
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

    /// 人专边经 MCP 调用被拒。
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

    /// 须附理由边缺理由。
    #[must_use]
    pub fn reject_note_required(from: &str, to: &str) -> Self {
        Self::new(
            "ERR_SPEC_REJECT_NOTE_REQUIRED",
            "该流转必须附理由（note 必填）",
            json!({ "from": from, "to": to }),
        )
    }

    /// 服务锁中毒（内部服务对象在 panic 后不可信的信号，不恢复继续执行）。
    #[must_use]
    pub fn poisoned_lock(detail: impl Into<String>) -> Self {
        Self::new("ERR_MCP_LOCK_POISONED", detail, json!({}))
    }

    /// 工具入参 schema 派生失败（装配期 fail-closed，不落成空 schema）。
    #[must_use]
    pub fn schema_derive(detail: impl Into<String>) -> Self {
        Self::new("ERR_MCP_SCHEMA_DERIVE", detail, json!({}))
    }

    /// 阻塞调用层失败（任务 panic 或阻塞池关闭）。
    #[must_use]
    pub fn blocking(detail: impl Into<String>) -> Self {
        Self::new("ERR_MCP_BLOCKING_CALL", detail, json!({}))
    }

    /// 服务装配或运行期失败（启动期，不经工具调用面）。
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
