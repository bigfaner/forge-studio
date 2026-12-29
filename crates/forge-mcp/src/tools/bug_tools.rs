//! bug 台账五工具（正本 dsh@91a4736d `plugins/project/host/tools/bug-tools.ts`，
//! 结构快照见 `tests/snapshots/<工具名>.json`）：record_bug / resolve_bug / update_bug
//! 三写径 + get_bug / list_bugs 两读径。参数口径按 dsh 投影——不进工具面的内核面
//! （`error_types` / `recurrence_only` / `bug_stats`）在此边界剪裁。
//!
//! 不走 `task_db_call!`：`BugService` 自带连接锁与事务，工具层 `spawn_blocking`
//! 直调服务，避免对同一 `Mutex` 二次加锁。hook 对全部 `mcp__forge__*` 调用并入
//! `session_id` / `cwd`，不看工具名；该两键为传输面，不入 inputSchema。

use std::path::Path;
use std::sync::Arc;

use forge_project::repos::{BugStatus, CloseKind};
use forge_project::service::{
    ListBugsInput, ProjectRegistration, RecordBugInput, ResolveBugInput, SessionContext,
    UpdateBugInput,
};
use forge_project::{BugOutcome, ListSort};
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::errors::ForgeMcpError;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::spec_tools::{ctx_route, dyn_tool_route};

pub const BUG_TOOL_NAMES: [&str; 5] = [
    "record_bug",
    "resolve_bug",
    "update_bug",
    "get_bug",
    "list_bugs",
];

pub(crate) fn bug_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![
        route_record_bug()?,
        route_resolve_bug()?,
        route_update_bug()?,
        route_get_bug()?,
        route_list_bugs()?,
    ])
}

/// hook 并入的传输面（session_id / cwd）与项目寻址回退（project_path）：
/// 三键均为执行面装配，不进 inputSchema（正本 dsh 的会话上下文在 exec face 注入）。
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct BugTransport {
    #[schemars(skip)]
    #[serde(default)]
    pub session_id: Option<String>,
    #[schemars(skip)]
    #[serde(default)]
    pub cwd: Option<String>,
    #[schemars(skip)]
    #[serde(default)]
    pub project_path: Option<String>,
}

impl BugTransport {
    fn session_id(&self) -> Option<String> {
        trimmed(self.session_id.as_deref())
    }

    fn session_cwd(&self) -> Option<&str> {
        self.cwd.as_deref().map(str::trim).filter(|c| !c.is_empty())
    }
}

fn trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

fn required_non_empty(value: &str, key: &str, tool: &str) -> Result<(), ForgeMcpError> {
    if value.trim().is_empty() {
        return Err(ForgeMcpError::args_invalid(format!(
            "{tool}: {key} must be a non-empty string"
        )));
    }
    Ok(())
}

async fn bug_call<T, F>(ctx: &ServerCtx, call: F) -> Result<T, ForgeMcpError>
where
    T: Send + 'static,
    F: FnOnce(&forge_project::BugService) -> Result<T, forge_project::ProjectError>
        + Send
        + 'static,
{
    let service = Arc::clone(&ctx.bug_service);
    match tokio::task::spawn_blocking(move || call(&service)).await {
        Ok(inner) => inner.map_err(|err| ForgeMcpError::from_project(&err)),
        Err(err) => Err(ForgeMcpError::blocking(err.to_string())),
    }
}

/// reporter 由工具层以会话 cwd 解析 git 身份，经 `reporter_override` 短路内核 git 路径
/// （`from_parts` 装配下 `git_cwd = None`，git 以服务进程 cwd 执行不可靠）；
/// 解析缺席传 None，由内核落 `unknown` 占位并留痕（fail-soft，同 dsh）。
fn reporter_override(ctx: &ServerCtx, cwd: &Path) -> Option<String> {
    let name = git_config_in(ctx, cwd, "user.name");
    let email = git_config_in(ctx, cwd, "user.email");
    match (name, email) {
        (Some(name), Some(email)) => Some(format!("{name} <{email}>")),
        (Some(name), None) | (None, Some(name)) => Some(name),
        (None, None) => None,
    }
}

fn git_config_in(ctx: &ServerCtx, cwd: &Path, key: &str) -> Option<String> {
    let output = ctx.runner.run("git", &["config", key], Some(cwd)).ok()?;
    (output.code == 0)
        .then(|| output.stdout.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn session_context(ctx: &ServerCtx, transport: &BugTransport, cwd: &Path) -> SessionContext {
    SessionContext {
        reporter_override: reporter_override(ctx, cwd),
        session_id: transport.session_id(),
    }
}

// ── record_bug ──

fn route_record_bug() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<RecordBugArgs>(
        "record_bug",
        "Register a bug in the forge bug ledger (lands an open record and returns its bug_id). Use at diagnosis time per the fix-bug flow; backfill the outcome later via resolve_bug.",
        ctx_route!(handle_record_bug),
    )
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RecordBugArgs {
    #[schemars(description = "One-line summary, max 50 chars; longer summaries are rejected.")]
    pub summary: String,
    #[schemars(description = "Bug: full description of the defect.")]
    pub bug_desc: String,
    #[schemars(description = "Trigger: reproduction steps / input.")]
    pub trigger_desc: String,
    #[schemars(description = "Expected: correct behavior.")]
    pub expected: String,
    #[schemars(description = "Actual: observed behavior.")]
    pub actual: String,
    #[schemars(
        description = "Suspected location (file:line) — optional repair lead for open records."
    )]
    pub suspected: Option<String>,
    #[schemars(
        description = "Free-form error type label (optional stats dimension); reuse an existing ledger label first."
    )]
    pub error_type: Option<String>,
    #[schemars(
        description = "Predecessor bug_id of the SAME problem; omit on first occurrence (dangling reference is rejected)."
    )]
    pub recurrence_of: Option<String>,
    #[schemars(
        description = "Branch where the bug was found (optional); omit to let the kernel read the project repo HEAD."
    )]
    pub branch: Option<String>,
    #[schemars(
        description = "Full 40-char HEAD commit where the bug was found (optional); omit to let the kernel read it."
    )]
    pub commit_hash: Option<String>,
    #[serde(flatten)]
    pub transport: BugTransport,
}

async fn handle_record_bug(ctx: &ServerCtx, args: RecordBugArgs) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve_with_session(
        args.transport.project_path.as_deref(),
        args.transport.session_cwd(),
    )?;
    for (key, value) in [
        ("summary", &args.summary),
        ("bug_desc", &args.bug_desc),
        ("trigger_desc", &args.trigger_desc),
        ("expected", &args.expected),
        ("actual", &args.actual),
    ] {
        required_non_empty(value, key, "record_bug")?;
    }
    let registration = ProjectRegistration {
        title: address.project_root.file_name().map_or_else(
            || address.project_key.clone(),
            |name| name.to_string_lossy().into_owned(),
        ),
        forge_dir: address
            .project_root
            .join(".forge")
            .to_string_lossy()
            .into_owned(),
        worktree_dir: address.workspace_root.to_string_lossy().into_owned(),
    };
    let input = RecordBugInput {
        branch: trimmed(args.branch.as_deref()),
        commit_hash: trimmed(args.commit_hash.as_deref()).map(|hash| hash.to_ascii_lowercase()),
        project_key: address.project_key,
        summary: args.summary,
        bug_desc: args.bug_desc,
        trigger_desc: args.trigger_desc,
        expected: args.expected,
        actual: args.actual,
        suspected: trimmed(args.suspected.as_deref()),
        error_type: trimmed(args.error_type.as_deref()),
        recurrence_of: trimmed(args.recurrence_of.as_deref()),
        source_task_id: None,
        container_slug: None,
    };
    let session = session_context(ctx, &args.transport, &address.project_root);
    let result = bug_call(ctx, move |service| {
        service.record_bug_registering(&input, &registration, &session)
    })
    .await?;
    Ok(render_record_bug(&result))
}

fn render_record_bug(result: &forge_project::service::RecordBugResult) -> String {
    let mut lines = vec![format!(
        "✓ Bug registered (open) — {}",
        result.card.row.summary
    )];
    lines.extend(card_lines(&result.card));
    if !result.error_type_suggestions.is_empty() {
        lines.push(format!(
            "- errorTypeSuggestions (reuse first): {}",
            result.error_type_suggestions.join(", ")
        ));
    }
    lines.join("\n")
}

// ── resolve_bug ──

fn route_resolve_bug() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<ResolveBugArgs>(
        "resolve_bug",
        "Backfill the terminal state of a registered bug (open → fixed | unresolved | closed, one-way). fixed needs commit_hash; unresolved needs unresolved_reason; closed needs close_kind + close_reason.",
        ctx_route!(handle_resolve_bug),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BugOutcomeArg {
    Fixed,
    Unresolved,
    Closed,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ResolveBugArgs {
    #[schemars(description = "Bug id returned by record_bug.")]
    pub bug_id: String,
    #[schemars(description = "'fixed' | 'unresolved' | 'closed'.")]
    pub outcome: BugOutcomeArg,
    #[schemars(
        description = "fixed: atomic commit hash (git rev-parse HEAD right after the commit)."
    )]
    pub commit_hash: Option<String>,
    #[schemars(
        description = "unresolved: why the bug could not be reproduced / fixed (HARD-GATE stop reason)."
    )]
    pub unresolved_reason: Option<String>,
    #[schemars(
        description = "fixed: adopted fix approach (what was fixed, why; recurrence families add coverage:/anchor: lines)."
    )]
    pub fix_approach: Option<String>,
    #[schemars(
        description = "closed: close kind — 'not-a-bug' | 'duplicate' | 'wont-fix' (required with outcome 'closed')."
    )]
    pub close_kind: Option<String>,
    #[schemars(description = "closed: why the bug is closed (required with outcome 'closed').")]
    pub close_reason: Option<String>,
    #[schemars(
        description = "closed with close_kind 'duplicate': the target bug_id this duplicates (must exist, be non-closed, not self)."
    )]
    pub duplicate_of: Option<String>,
    #[serde(flatten)]
    pub transport: BugTransport,
}

async fn handle_resolve_bug(
    ctx: &ServerCtx,
    args: ResolveBugArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve_with_session(
        args.transport.project_path.as_deref(),
        args.transport.session_cwd(),
    )?;
    required_non_empty(&args.bug_id, "bug_id", "resolve_bug")?;
    let outcome = match args.outcome {
        BugOutcomeArg::Fixed => BugOutcome::Fixed,
        BugOutcomeArg::Unresolved => BugOutcome::Unresolved,
        BugOutcomeArg::Closed => BugOutcome::Closed,
    };
    let close_kind = match args.close_kind.as_deref() {
        None | Some("") => None,
        Some("not-a-bug") => Some(CloseKind::NotABug),
        Some("duplicate") => Some(CloseKind::Duplicate),
        Some("wont-fix") => Some(CloseKind::WontFix),
        Some(other) => {
            return Err(ForgeMcpError::args_invalid(format!(
                "resolve_bug: close_kind must be one of [not-a-bug, duplicate, wont-fix], got `{other}`"
            )));
        }
    };
    let input = ResolveBugInput {
        project_key: address.project_key,
        bug_id: args.bug_id,
        outcome,
        commit_hash: trimmed(args.commit_hash.as_deref()),
        fix_approach: trimmed(args.fix_approach.as_deref()),
        unresolved_reason: trimmed(args.unresolved_reason.as_deref()),
        close_kind,
        close_reason: trimmed(args.close_reason.as_deref()),
        duplicate_of: trimmed(args.duplicate_of.as_deref()),
    };
    let session = session_context(ctx, &args.transport, &address.project_root);
    let card = bug_call(ctx, move |service| service.resolve_bug(&input, &session)).await?;
    Ok(render_bug_backfill("✓ Bug backfilled", &card))
}

// ── update_bug ──

fn route_update_bug() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<UpdateBugArgs>(
        "update_bug",
        "Revise an open bug (main-session only; terminal rows frozen). note is REQUIRED. summary/bug_desc/trigger_desc/expected replace; actual/suspected append; error_type/recurrence_of accept \"\" to clear.",
        ctx_route!(handle_update_bug),
    )
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct UpdateBugArgs {
    #[schemars(description = "Bug id returned by record_bug.")]
    pub bug_id: String,
    #[schemars(description = "REQUIRED — why this revision (recorded in bug_revisions).")]
    pub note: String,
    #[schemars(description = "Full replacement; max 50 chars. Omit = unchanged.")]
    pub summary: Option<String>,
    #[schemars(description = "Full replacement. Omit = unchanged.")]
    pub bug_desc: Option<String>,
    #[schemars(description = "Full replacement. Omit = unchanged.")]
    pub trigger_desc: Option<String>,
    #[schemars(description = "Full replacement. Omit = unchanged.")]
    pub expected: Option<String>,
    #[schemars(
        description = "Appended as a timestamped section (original text preserved). Omit = unchanged."
    )]
    pub actual: Option<String>,
    #[schemars(
        description = "Appended as a timestamped section; empty string clears. Omit = unchanged."
    )]
    pub suspected: Option<String>,
    #[schemars(description = "Full replacement; empty string clears. Omit = unchanged.")]
    pub error_type: Option<String>,
    #[schemars(
        description = "Re-point to another bug_id (dangling rejected); empty string unlinks. Omit = unchanged."
    )]
    pub recurrence_of: Option<String>,
    #[serde(flatten)]
    pub transport: BugTransport,
}

async fn handle_update_bug(ctx: &ServerCtx, args: UpdateBugArgs) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve_with_session(
        args.transport.project_path.as_deref(),
        args.transport.session_cwd(),
    )?;
    required_non_empty(&args.bug_id, "bug_id", "update_bug")?;
    required_non_empty(&args.note, "note", "update_bug")?;
    let input = UpdateBugInput {
        project_key: address.project_key,
        bug_id: args.bug_id,
        note: args.note,
        // 空串语义分野（同 dsh）：替换字段空串 = 缺省（unchanged）；
        // clearable 三键原样透传，空串 = 置空/摘链。
        summary: trimmed(args.summary.as_deref()),
        bug_desc: trimmed(args.bug_desc.as_deref()),
        trigger_desc: trimmed(args.trigger_desc.as_deref()),
        expected: trimmed(args.expected.as_deref()),
        actual: trimmed(args.actual.as_deref()),
        suspected: args.suspected,
        error_type: args.error_type,
        recurrence_of: args.recurrence_of,
    };
    let session = session_context(ctx, &args.transport, &address.project_root);
    let card = bug_call(ctx, move |service| service.update_bug(&input, &session)).await?;
    Ok(render_bug_backfill("✓ Bug updated", &card))
}

// ── get_bug ──

fn route_get_bug() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<GetBugArgs>(
        "get_bug",
        "Fetch one bug by bug_id: the full BugCard plus recurrence-chain context (entries, this bug's position, chain length, root) and the revision trail. Unknown bug_id is rejected.",
        ctx_route!(handle_get_bug),
    )
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct GetBugArgs {
    #[schemars(
        description = "Bug id (from list_bugs rows, record_bug results, or dispatch brief chain candidates)."
    )]
    pub bug_id: String,
    #[serde(flatten)]
    pub transport: BugTransport,
}

async fn handle_get_bug(ctx: &ServerCtx, args: GetBugArgs) -> Result<String, ForgeMcpError> {
    let _address = ctx.resolver.resolve_with_session(
        args.transport.project_path.as_deref(),
        args.transport.session_cwd(),
    )?;
    required_non_empty(&args.bug_id, "bug_id", "get_bug")?;
    let bug_id = args.bug_id;
    let response = bug_call(ctx, move |service| service.get_bug(&bug_id)).await?;
    Ok(render_get_bug(&response))
}

fn render_get_bug(response: &forge_project::GetBugResponse) -> String {
    let card = &response.card;
    let mut lines = vec![format!("✓ Bug fetched — {}", card.row.summary)];
    lines.extend(card_lines(card));
    for (key, value) in [
        ("bug_desc", Some(card.row.bug_desc.as_str())),
        ("trigger_desc", Some(card.row.trigger_desc.as_str())),
        ("expected", Some(card.row.expected.as_str())),
        ("actual", Some(card.row.actual.as_str())),
        ("fix_approach", card.row.fix_approach.as_deref()),
        ("unresolved_reason", card.row.unresolved_reason.as_deref()),
        ("close_reason", card.row.close_reason.as_deref()),
    ] {
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            lines.push(format!("- {key}: {value}"));
        }
    }
    if let Some(chain) = &response.chain {
        lines.push(format!(
            "- chain: length {}, position {}, root {}",
            chain.length, chain.current_index, chain.root_bug_id
        ));
    }
    if let Some(target) = &response.duplicate_target_closed {
        lines.push(format!(
            "- duplicate target closed: {target}（目标已 closed——关闭不级联，复核以本条与目标各自状态为准）"
        ));
    }
    if response.revisions.is_empty() {
        lines.push("- revisions: none".to_owned());
    } else {
        for revision in &response.revisions {
            lines.push(format!(
                "- revision_seq: {}, revised_at: {}, fields_changed: {}, note: {}",
                revision.row.revision_seq,
                revision.row.revised_at,
                revision.row.fields_changed_json,
                revision.row.note
            ));
        }
    }
    lines.join("\n")
}

// ── list_bugs ──

fn route_list_bugs() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<ListBugsArgs>(
        "list_bugs",
        "List bug ledger cards. search is case-insensitive substring over the text fields; status filters open/fixed/unresolved/closed; sort = active | created; offset/limit paginate. Read-only.",
        ctx_route!(handle_list_bugs),
    )
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ListBugsArgs {
    #[schemars(
        description = "Free-text keyword (substring hit on the text fields plus close_reason/duplicate_of); omitted = no filter."
    )]
    pub search: Option<String>,
    #[schemars(
        description = "Status chips filter (subset of open/fixed/unresolved/closed); empty or omitted = all."
    )]
    pub status: Option<Vec<String>>,
    #[schemars(description = "active = non-terminal first / created = newest first.")]
    pub sort: Option<String>,
    #[schemars(description = "Pagination offset (default 0).")]
    pub offset: Option<u64>,
    #[schemars(description = "Page size (omitted = full result).")]
    pub limit: Option<u64>,
    #[serde(flatten)]
    pub transport: BugTransport,
}

async fn handle_list_bugs(ctx: &ServerCtx, args: ListBugsArgs) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve_with_session(
        args.transport.project_path.as_deref(),
        args.transport.session_cwd(),
    )?;
    let status = match &args.status {
        None => Vec::new(),
        Some(labels) => labels
            .iter()
            .map(|label| parse_bug_status(label))
            .collect::<Result<Vec<_>, _>>()?,
    };
    let project_key = address.project_key;
    let search = trimmed(args.search.as_deref());
    let sort = match args
        .sort
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None | Some("active") => ListSort::Active,
        Some("created") => ListSort::Created,
        Some(other) => {
            return Err(ForgeMcpError::args_invalid(format!(
                "list_bugs: sort must be one of [active, created], got `{other}`"
            )));
        }
    };
    let offset = args.offset.unwrap_or(0);
    let limit = args.limit;
    let page = bug_call(ctx, move |service| {
        let input = ListBugsInput {
            project_key: &project_key,
            status: &status,
            search: search.as_deref(),
            error_types: &[],
            recurrence_only: None,
            sort,
            offset,
            limit,
        };
        service.list_bugs(&input)
    })
    .await?;
    Ok(render_list_bugs(&page))
}

fn parse_bug_status(label: &str) -> Result<BugStatus, ForgeMcpError> {
    let status = match label {
        "open" => BugStatus::Open,
        "fixed" => BugStatus::Fixed,
        "unresolved" => BugStatus::Unresolved,
        "closed" => BugStatus::Closed,
        other => {
            return Err(ForgeMcpError::args_invalid(format!(
                "list_bugs: status must only contain [open, fixed, unresolved, closed], got `{other}`"
            )));
        }
    };
    Ok(status)
}

fn render_list_bugs(page: &forge_project::BugListPage) -> String {
    let lines: Vec<String> = if page.cards.is_empty() {
        vec!["(no matching bugs)".to_owned()]
    } else {
        page.cards
            .iter()
            .map(|card| {
                let row = &card.row;
                let error_type = match row.error_type.as_deref() {
                    Some(label) => format!(" ({label})"),
                    None => String::new(),
                };
                format!(
                    "- {} [{}] {}{}",
                    row.id,
                    row.bug_status.as_str(),
                    row.summary,
                    error_type
                )
            })
            .collect()
    };
    let mut all = vec![format!("✓ {} bug(s) matched", page.cards.len())];
    all.extend(lines);
    all.join("\n")
}

// ── 回执共用行投影（同 dsh cardLinesOf / kvOf 形制：值缺席键省略） ──

fn card_lines(card: &forge_project::BugCard) -> Vec<String> {
    let row = &card.row;
    [
        ("bugId", Some(row.id.as_str())),
        ("status", Some(row.bug_status.as_str())),
        ("errorType", row.error_type.as_deref()),
        ("suspected", row.suspected.as_deref()),
        ("commitHash", row.commit_hash.as_deref()),
        ("fixer", row.fixer.as_deref()),
        ("recurrenceOf", row.recurrence_of.as_deref()),
    ]
    .into_iter()
    .filter_map(|(key, value)| value.map(|v| format!("- {key}: {v}")))
    .collect()
}

fn render_bug_backfill(headline: &str, card: &forge_project::BugCard) -> String {
    let mut lines = vec![format!(
        "{headline} ({}) — {}",
        card.row.bug_status.as_str(),
        card.row.summary
    )];
    lines.extend(card_lines(card));
    lines.join("\n")
}
