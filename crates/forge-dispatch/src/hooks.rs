//! hook 内核切片（design §3.4）：`pre-tool-use` 派发支路（主会话守卫 + 严格四重校验 +
//! 首条 prompt 现拼改写）、`worker-start` 恒定纪律注入与尝试绑定、`worker-stop` 只拦一次。
//! 拦不拦、注入什么都在本切片；agent 应用差异归 forge-cli 的归一与渲染（spec 2.5）。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::DateTime;
use forge_infra::forge_dirs::{DirParams, DirSources, registry, resolve};
use forge_infra::ports::Clock;
use forge_task::add::{FIX_CHAIN_DEPTH_LIMIT, fix_chain_depth};
use forge_task::repos::TaskRepo;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value};

use crate::attempts::{AttemptRecord, executing, fold as fold_attempts};
use crate::brief::{
    BriefPaths, BriefTask, DispatchKind, DispatchPlaceholder, GENERIC_WORKER, PrerequisiteSnapshot,
    ScopeFiles, TRIAGE_ANALYST, TriageFixChain, TriagePoolSnapshot, TriagePromptInput,
    TriageRecordLine, compose_dispatch_brief, compose_triage_prompt, parse_dispatch_placeholder,
};
use crate::claim::{container_counts, task_status};
use crate::errors::DispatchError;
use crate::events::{DispatchAppend, DispatchEvent, EventLog, EventType, Stream};
use crate::progress::{StalledInput, StalledKind, record_attempt_stalled};
use crate::runs::{active_binding, fold as fold_runs};
use crate::triage::{blocked_reason, pending_of};

/// 执行超时告警阈值（秒）：worker 已启动且仍在执行超过该值即写 `attempt.stalled` 告警，
/// 不改任务状态、不记待裁决（spec 2.11）。
const EXECUTION_TIMEOUT_SECS: i64 = 4 * 3600;
const TRANSCRIPT_SCAN_LINES: usize = 200;
const SUBAGENT_IDENTITY_SCOPE: &str = "_subagent";

/// cwd 派生的寻址上下文：项目键、项目检出根与 forge 根，由调用方（forge-cli 装配层）
/// 从 hook 事件内置 `cwd` 解析后注入；测试内直接构造。
#[derive(Debug, Clone)]
pub struct DispatchPaths {
    pub project_key: String,
    pub project_root: PathBuf,
    pub forge_home: PathBuf,
}

impl DispatchPaths {
    pub fn task_dir(&self, slug: &str, local_id: &str) -> Result<PathBuf, DispatchError> {
        let sources = DirSources {
            forge_home: self.forge_home.clone(),
            workspace_root: self.project_root.clone(),
            project_root: self.project_root.clone(),
        };
        let mut params = DirParams::new();
        params.insert("slug".to_owned(), slug.to_owned());
        params.insert("localId".to_owned(), local_id.to_owned());
        let dirs = resolve(&registry(), &sources, &params)
            .map_err(|error| DispatchError::DirResolution(error.to_string()))?;
        dirs.get("task_loop.task_dir")
            .and_then(|dir| dir.dir.clone())
            .ok_or(DispatchError::DirResolution(
                "task_loop.task_dir 未解析出目录".to_owned(),
            ))
    }

    fn spec_dir(&self, slug: &str) -> PathBuf {
        self.project_root.join(".forge").join("specs").join(slug)
    }
}

/// `pre-tool-use` 派发支路输入：工具入参全量（改写时保留全部未改字段）。
#[derive(Debug, Clone)]
pub enum DispatchTool {
    /// Claude Code `Agent` / `Task`：`tool_input` 全量。
    Claude { input: Map<String, Value> },
    /// Antigravity `invoke_subagent`：顶层平铺参数（`TypeName`、`Role`、`Prompt` 等）。
    Agy { input: Map<String, Value> },
}

#[derive(Debug, Clone)]
pub struct PreToolUseDispatch<'a> {
    /// 带 agent 前缀的会话号。
    pub session_id: &'a str,
    /// 主会话发起守卫（Claude 无 `agent_id`、Agy `rootConversationId == conversationId`）
    /// 已由调用方判定；子代理嵌套派发直接放行。
    pub from_main_session: bool,
    pub paths: &'a DispatchPaths,
    /// 简报 `<resume>` 段的效度域（调用方按当前 HEAD / 基线解析，fail-soft 空串）。
    pub validity_domain: &'a str,
    pub tool: DispatchTool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreToolUseOutcome {
    /// 完整工具入参改写（Claude `updatedInput` / Agy `overwrite`）。
    Rewrite(Map<String, Value>),
    /// 带前缀但对账或类型核验失败：拒绝本次调用并把原因给模型。
    Deny(String),
    Pass,
}

pub const MERGED_CONTEXT_INLINE_LIMIT: usize = 8_000;
pub const DISPATCH_BRIEF_FILE_NAME: &str = "dispatch-brief.md";
pub const TRIAGE_PROMPT_FILE_NAME: &str = "triage-prompt.md";

/// `worker-start` 输入。
#[derive(Debug, Clone)]
pub struct WorkerStartInput<'a> {
    pub session_id: &'a str,
    pub agent_id: &'a str,
    pub agent_type: Option<&'a str>,
    /// 恒定纪律正文（`worker-core.md` 资产，零占位变量）由调用方传入。
    pub worker_core: &'a str,
}

#[derive(Debug, Clone)]
pub struct MergedWorkerStartInput<'a> {
    pub session_id: &'a str,
    pub agent_id: &'a str,
    pub agent_type: Option<&'a str>,
    pub worker_core: &'a str,
    pub paths: Option<&'a DispatchPaths>,
    pub validity_domain: &'a str,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WorkerStartOutcome {
    pub inject: Option<String>,
    /// 不落事件、只写标准错误的诊断（多条在途尝试不猜测归属等）。
    pub diagnostics: Vec<String>,
}

/// `worker-stop` 输入。
#[derive(Debug, Clone)]
pub struct WorkerStopInput<'a> {
    pub session_id: &'a str,
    pub agent_id: &'a str,
    /// Claude Code transcript 反查兜底需要 cwd 派生寻址；缺席时跳过兜底。
    pub paths: Option<&'a DispatchPaths>,
    pub transcript_path: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerStopOutcome {
    Block(String),
    Diagnostics(Vec<String>),
    Pass,
}

pub fn pre_tool_use_dispatch(
    conn: &Connection,
    clock: &dyn Clock,
    input: &PreToolUseDispatch<'_>,
) -> Result<PreToolUseOutcome, DispatchError> {
    if !input.from_main_session {
        return Ok(PreToolUseOutcome::Pass);
    }
    match &input.tool {
        DispatchTool::Claude { input: tool_input } => {
            claude_dispatch(conn, clock, input, tool_input)
        }
        DispatchTool::Agy { input: tool_input } => agy_dispatch(conn, clock, input, tool_input),
    }
}

fn claude_dispatch(
    conn: &Connection,
    clock: &dyn Clock,
    input: &PreToolUseDispatch<'_>,
    tool_input: &Map<String, Value>,
) -> Result<PreToolUseOutcome, DispatchError> {
    let Some(prompt) = tool_input.get("prompt").and_then(Value::as_str) else {
        return Ok(PreToolUseOutcome::Pass);
    };
    let Some(placeholder) = parse_dispatch_placeholder(prompt) else {
        return Ok(PreToolUseOutcome::Pass);
    };
    let subagent_type = tool_input
        .get("subagent_type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match placeholder.kind {
        DispatchKind::Task => {
            match verify_task(
                conn,
                clock,
                input,
                &placeholder,
                subagent_type,
                "subagent_type",
            ) {
                Ok(attempt) => {
                    let brief = compose_task_brief(conn, input, &attempt)?;
                    let mut updated = tool_input.clone();
                    updated.insert("prompt".to_owned(), Value::String(brief));
                    Ok(PreToolUseOutcome::Rewrite(updated))
                }
                Err(reason) => Ok(PreToolUseOutcome::Deny(reason)),
            }
        }
        DispatchKind::Triage => {
            match verify_triage(conn, clock, input, &placeholder, subagent_type) {
                Ok(()) => {
                    record_analyst_dispatched(conn, clock, input, &placeholder)?;
                    let prompt = compose_triage_prompt_text(conn, input, &placeholder)?;
                    let mut updated = tool_input.clone();
                    updated.insert("prompt".to_owned(), Value::String(prompt));
                    Ok(PreToolUseOutcome::Rewrite(updated))
                }
                Err(reason) => Ok(PreToolUseOutcome::Deny(reason)),
            }
        }
    }
}

enum AgySlotOutcome {
    Pass,
    Rewrite(String),
    Deny(String),
}

fn agy_dispatch(
    conn: &Connection,
    clock: &dyn Clock,
    input: &PreToolUseDispatch<'_>,
    tool_input: &Map<String, Value>,
) -> Result<PreToolUseOutcome, DispatchError> {
    if let Some(subagents) = tool_input.get("Subagents").and_then(Value::as_array) {
        return agy_dispatch_batch(conn, clock, input, subagents);
    }
    let mut recorded = Vec::new();
    match rewrite_agy_slot(conn, clock, input, tool_input, &mut recorded)? {
        AgySlotOutcome::Pass => Ok(PreToolUseOutcome::Pass),
        AgySlotOutcome::Deny(reason) => Ok(PreToolUseOutcome::Deny(reason)),
        AgySlotOutcome::Rewrite(rewritten) => {
            let mut overwrite = Map::new();
            overwrite.insert("Prompt".to_owned(), Value::String(rewritten));
            Ok(PreToolUseOutcome::Rewrite(overwrite))
        }
    }
}

fn agy_dispatch_batch(
    conn: &Connection,
    clock: &dyn Clock,
    input: &PreToolUseDispatch<'_>,
    subagents: &[Value],
) -> Result<PreToolUseOutcome, DispatchError> {
    let mut rewritten: Vec<Map<String, Value>> = Vec::with_capacity(subagents.len());
    let mut recorded = Vec::new();
    let mut any_rewritten = false;
    for slot in subagents {
        let Some(object) = slot.as_object() else {
            return Ok(PreToolUseOutcome::Pass);
        };
        match rewrite_agy_slot(conn, clock, input, object, &mut recorded)? {
            AgySlotOutcome::Pass => rewritten.push(object.clone()),
            AgySlotOutcome::Deny(reason) => return Ok(PreToolUseOutcome::Deny(reason)),
            AgySlotOutcome::Rewrite(prompt) => {
                any_rewritten = true;
                let mut item = object.clone();
                item.insert("Prompt".to_owned(), Value::String(prompt));
                rewritten.push(item);
            }
        }
    }
    if !any_rewritten {
        return Ok(PreToolUseOutcome::Pass);
    }
    let mut overwrite = Map::new();
    overwrite.insert(
        "Subagents".to_owned(),
        Value::Array(rewritten.into_iter().map(Value::Object).collect()),
    );
    Ok(PreToolUseOutcome::Rewrite(overwrite))
}

fn rewrite_agy_slot(
    conn: &Connection,
    clock: &dyn Clock,
    input: &PreToolUseDispatch<'_>,
    slot: &Map<String, Value>,
    recorded_attempts: &mut Vec<String>,
) -> Result<AgySlotOutcome, DispatchError> {
    let Some(prompt) = slot.get("Prompt").and_then(Value::as_str) else {
        return Ok(AgySlotOutcome::Pass);
    };
    let Some(placeholder) = parse_dispatch_placeholder(prompt) else {
        return Ok(AgySlotOutcome::Pass);
    };
    let type_name = slot
        .get("TypeName")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match placeholder.kind {
        DispatchKind::Task => {
            let attempt = match verify_task(conn, clock, input, &placeholder, type_name, "TypeName")
            {
                Ok(attempt) => attempt,
                Err(reason) => return Ok(AgySlotOutcome::Deny(reason)),
            };
            if !recorded_attempts.contains(&attempt.attempt_id) {
                record_expected_type(conn, clock, input, &attempt, type_name)?;
                recorded_attempts.push(attempt.attempt_id.clone());
            }
            Ok(AgySlotOutcome::Rewrite(compose_task_brief(
                conn, input, &attempt,
            )?))
        }
        DispatchKind::Triage => {
            if let Err(reason) = verify_triage(conn, clock, input, &placeholder, type_name) {
                return Ok(AgySlotOutcome::Deny(reason));
            }
            record_analyst_dispatched(conn, clock, input, &placeholder)?;
            Ok(AgySlotOutcome::Rewrite(compose_triage_prompt_text(
                conn,
                input,
                &placeholder,
            )?))
        }
    }
}

/// 严格四重校验（task 支路）：session 对账 + `local_id` 精确定位当前执行尝试 + 类型匹配。
fn verify_task(
    conn: &Connection,
    clock: &dyn Clock,
    input: &PreToolUseDispatch<'_>,
    placeholder: &DispatchPlaceholder,
    agent_type: &str,
    type_field: &str,
) -> Result<AttemptRecord, String> {
    let paths = &input.paths;
    let run_events = EventLog::new(conn, clock)
        .list_by_scope(&paths.project_key, Stream::Run, Some(&placeholder.slug))
        .map_err(reconcile_failure)?;
    let state = fold_runs(&run_events);
    if state.run_id.is_none() {
        return Err(format!(
            "容器 {} 当前没有未结束的调度运行——请先由主会话调用 claim_task 进入调度后再派发",
            placeholder.slug
        ));
    }
    if state.driver.as_deref() != Some(input.session_id) {
        return Err(format!(
            "容器 {} 的活跃驱动会话不是本会话，拒绝越会话派发",
            placeholder.slug
        ));
    }
    let attempt_events = EventLog::new(conn, clock)
        .list_by_scope(&paths.project_key, Stream::Attempt, Some(&placeholder.slug))
        .map_err(reconcile_failure)?;
    let records = fold_attempts(&attempt_events);
    let in_flight: Vec<&AttemptRecord> = executing(&records, |task_id| {
        task_status(conn, &paths.project_key, task_id)
            .ok()
            .flatten()
    });
    let matched: Vec<&&AttemptRecord> = in_flight
        .iter()
        .filter(|record| {
            record.claim.local_id == placeholder.local_id
                && record.session_id.as_deref() == Some(input.session_id)
        })
        .collect();
    let attempt = match matched.len() {
        0 => {
            return Err(format!(
                "容器 {} 中没有会话归属本会话、local_id 为 {} 的执行中尝试——核对回执给出的任务键",
                placeholder.slug, placeholder.local_id
            ));
        }
        1 => (*matched[0]).clone(),
        _ => {
            return Err(format!(
                "容器 {} 中 local_id {} 命中多条在途尝试，拒绝猜测派发目标",
                placeholder.slug, placeholder.local_id
            ));
        }
    };
    let expert = attempt.claim.expert.as_deref().unwrap_or(GENERIC_WORKER);
    if agent_type != expert && agent_type != GENERIC_WORKER {
        return Err(format!(
            "子代理类型 {type_field}=\"{agent_type}\" 与任务期望的专家 \"{expert}\" 不符——按调度技能的映射把派发类型填为回执给出的专家名"
        ));
    }
    Ok(attempt)
}

/// 严格四重校验（triage 支路）：类型为 `triage-analyst` + 处置待提交核对（活跃驱动对账）。
fn verify_triage(
    conn: &Connection,
    clock: &dyn Clock,
    input: &PreToolUseDispatch<'_>,
    placeholder: &DispatchPlaceholder,
    agent_type: &str,
) -> Result<(), String> {
    if agent_type != TRIAGE_ANALYST {
        return Err(format!(
            "处置派发的子代理类型必须是 {TRIAGE_ANALYST}，收到 \"{agent_type}\"——按调度技能的映射填写派发类型"
        ));
    }
    let paths = &input.paths;
    let task_id = container_task_id(conn, paths, &placeholder.slug, &placeholder.local_id)
        .map_err(reconcile_failure)?;
    let pending =
        pending_of(conn, clock, &paths.project_key, &task_id).map_err(reconcile_failure)?;
    if pending.is_none() {
        return Err(format!(
            "任务 {}/{} 当前不处于处置待提交状态——先由主会话 claim_task 取得 triage_required 回执后再派发处置",
            placeholder.slug, placeholder.local_id
        ));
    }
    let run_events = EventLog::new(conn, clock)
        .list_by_scope(&paths.project_key, Stream::Run, Some(&placeholder.slug))
        .map_err(reconcile_failure)?;
    let state = fold_runs(&run_events);
    if state.driver.as_deref() != Some(input.session_id) {
        return Err(format!(
            "容器 {} 的活跃驱动会话不是本会话，拒绝越会话派发处置",
            placeholder.slug
        ));
    }
    Ok(())
}

fn compose_task_brief(
    conn: &Connection,
    input: &PreToolUseDispatch<'_>,
    attempt: &AttemptRecord,
) -> Result<String, DispatchError> {
    compose_task_brief_with(conn, input.paths, input.validity_domain, attempt)
}

fn compose_task_brief_with(
    conn: &Connection,
    paths: &DispatchPaths,
    validity_domain: &str,
    attempt: &AttemptRecord,
) -> Result<String, DispatchError> {
    let card = load_card(conn, &paths.project_key, &attempt.claim.task_id)?;
    let task_dir = paths.task_dir(&attempt.slug, &attempt.claim.local_id)?;
    let spec_dir = paths.spec_dir(&attempt.slug);
    let brief_task = BriefTask {
        slug: attempt.slug.clone(),
        local_id: attempt.claim.local_id.clone(),
        title: card.title,
        brief: card.brief,
        acceptance_criteria: card.acceptance_criteria,
        scope: card.scope,
        context: card.context,
        tiers: card.tiers,
        priority: card.priority,
        complexity: card.complexity,
        fix_of: card.fix_of,
        prerequisites: card.prerequisites,
    };
    let brief_paths = BriefPaths {
        project_root: paths.project_root.clone(),
        task_dir,
        spec_file: spec_dir.join("spec.md"),
        design_dir: spec_dir.join("design"),
    };
    compose_dispatch_brief(&brief_task, &brief_paths, validity_domain)
}

fn compose_triage_prompt_text(
    conn: &Connection,
    input: &PreToolUseDispatch<'_>,
    placeholder: &DispatchPlaceholder,
) -> Result<String, DispatchError> {
    compose_triage_prompt_for(conn, input.paths, &placeholder.slug, &placeholder.local_id)
}

fn compose_triage_prompt_for(
    conn: &Connection,
    paths: &DispatchPaths,
    slug: &str,
    local_id: &str,
) -> Result<String, DispatchError> {
    let task_id = container_task_id(conn, paths, slug, local_id)?;
    let card = load_card(conn, &paths.project_key, &task_id)?;
    let counts = container_counts(conn, &paths.project_key, slug)?;
    let pool = TriagePoolSnapshot {
        pending: counts.pending,
        in_progress: counts.in_progress,
        blocked: counts.blocked,
        unmet_pending: 0,
    };
    let depth = fix_chain_depth(&TaskRepo::new(conn), &task_id)?;
    let reason = blocked_reason(conn, &paths.project_key, &task_id)?;
    Ok(compose_triage_prompt(&TriagePromptInput {
        task_key: format!("{slug}/{local_id}"),
        title: card.title,
        expert_label: card.expert.unwrap_or_else(|| "通用 worker".to_owned()),
        brief: card.brief,
        acceptance_criteria: card.acceptance_criteria,
        blocked_reason: reason,
        pool,
        records: recent_records(conn, &task_id),
        fix_chain: Some(TriageFixChain {
            depth,
            limit: FIX_CHAIN_DEPTH_LIMIT,
            remaining: FIX_CHAIN_DEPTH_LIMIT.saturating_sub(depth),
        }),
        no_progress: false,
        last_failure: None,
    }))
}

/// `triage.analyst_dispatched`（幂等）：同一次处置（最新 `triage.requested` 之后）只落一行。
fn record_analyst_dispatched(
    conn: &Connection,
    clock: &dyn Clock,
    input: &PreToolUseDispatch<'_>,
    placeholder: &DispatchPlaceholder,
) -> Result<(), DispatchError> {
    record_analyst_dispatched_for(
        conn,
        clock,
        &input.paths.project_key,
        &placeholder.slug,
        &placeholder.local_id,
        input.session_id,
    )
}

fn record_analyst_dispatched_for(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
    local_id: &str,
    session_id: &str,
) -> Result<(), DispatchError> {
    let task_id = TaskRepo::new(conn)
        .container_task_id(project_key, slug, local_id)?
        .ok_or(DispatchError::Task(
            forge_task::errors::TaskError::TaskNotFound {
                project_key: project_key.to_owned(),
                task_id: format!("{slug}/{local_id}"),
            },
        ))?;
    let events =
        EventLog::new(conn, clock).list_by_entity(project_key, Stream::Triage, &task_id)?;
    let requested_seq = events
        .iter()
        .rev()
        .find(|event| event.event_type == EventType::TriageRequested)
        .map_or(i64::MAX, |event| event.seq);
    let already = events.iter().any(|event| {
        event.event_type == EventType::TriageAnalystDispatched && event.seq > requested_seq
    });
    if already {
        return Ok(());
    }
    let run_id = fold_runs(&EventLog::new(conn, clock).list_by_scope(
        project_key,
        Stream::Run,
        Some(slug),
    )?)
    .run_id;
    EventLog::new(conn, clock).append(&DispatchAppend {
        project_key: project_key.to_owned(),
        slug: Some(slug.to_owned()),
        event_type: EventType::TriageAnalystDispatched,
        entity_id: Some(task_id),
        session_id: Some(session_id.to_owned()),
        payload: serde_json::json!({
            "run_id": run_id,
            "local_id": local_id,
            "session_id": session_id,
        }),
    })?;
    Ok(())
}

/// Antigravity 编码派发对账命中执行中尝试时记 `attempt.expected_type`（每尝试一行）；
/// 未命中或未携带占位不落事件。
fn record_expected_type(
    conn: &Connection,
    clock: &dyn Clock,
    input: &PreToolUseDispatch<'_>,
    attempt: &AttemptRecord,
    type_name: &str,
) -> Result<(), DispatchError> {
    let paths = &input.paths;
    EventLog::new(conn, clock).append(&DispatchAppend {
        project_key: paths.project_key.clone(),
        slug: Some(attempt.slug.clone()),
        event_type: EventType::AttemptExpectedType,
        entity_id: Some(attempt.attempt_id.clone()),
        session_id: Some(input.session_id.to_owned()),
        payload: serde_json::json!({
            "task_id": attempt.claim.task_id,
            "expected_types": [type_name],
        }),
    })?;
    Ok(())
}

fn container_task_id(
    conn: &Connection,
    paths: &DispatchPaths,
    slug: &str,
    local_id: &str,
) -> Result<String, DispatchError> {
    TaskRepo::new(conn)
        .container_task_id(&paths.project_key, slug, local_id)?
        .ok_or(DispatchError::Task(
            forge_task::errors::TaskError::TaskNotFound {
                project_key: paths.project_key.clone(),
                task_id: format!("{slug}/{local_id}"),
            },
        ))
}

fn reconcile_failure(error: impl std::fmt::Display) -> String {
    format!("派发对账失败：{error}")
}

struct TaskCard {
    title: String,
    expert: Option<String>,
    brief: Option<String>,
    acceptance_criteria: Vec<String>,
    scope: Option<ScopeFiles>,
    context: BTreeMap<String, String>,
    tiers: Vec<String>,
    priority: Option<String>,
    complexity: String,
    fix_of: Option<String>,
    prerequisites: Vec<PrerequisiteSnapshot>,
}

#[derive(serde::Deserialize, Default)]
struct ScopeJson {
    #[serde(default)]
    created: Vec<String>,
    #[serde(default)]
    modified: Vec<String>,
    #[serde(default)]
    removed: Vec<String>,
}

fn load_card(
    conn: &Connection,
    project_key: &str,
    task_id: &str,
) -> Result<TaskCard, DispatchError> {
    let row = conn
        .query_row(
            "SELECT title, expert, brief, ac_json, priority, scope_json, context_json, tiers, \
                    complexity, fix_of_task_id FROM task_tasks WHERE project_key = ?1 AND id = ?2",
            params![project_key, task_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, Option<String>>(9)?,
                ))
            },
        )
        .optional()?
        .ok_or(DispatchError::Task(
            forge_task::errors::TaskError::TaskNotFound {
                project_key: project_key.to_owned(),
                task_id: task_id.to_owned(),
            },
        ))?;
    let fix_of = match row.9.as_deref() {
        Some(fix_of_id) => conn
            .query_row(
                "SELECT slug, local_id FROM task_tasks WHERE id = ?1",
                params![fix_of_id],
                |fix_row| {
                    Ok(format!(
                        "{}/{}",
                        fix_row.get::<_, String>(0)?,
                        fix_row.get::<_, String>(1)?
                    ))
                },
            )
            .optional()?,
        None => None,
    };
    let mut prerequisites = Vec::new();
    let mut statement = conn.prepare(
        "SELECT t.slug, t.local_id, t.task_status FROM task_edges e \
         JOIN task_tasks t ON t.id = e.prerequisite_id WHERE e.task_id = ?1 ORDER BY t.local_id",
    )?;
    let rows = statement.query_map(params![task_id], |prereq_row| {
        Ok(PrerequisiteSnapshot {
            slug: prereq_row.get(0)?,
            local_id: prereq_row.get(1)?,
            task_status: prereq_row.get(2)?,
        })
    })?;
    for snapshot in rows {
        prerequisites.push(snapshot?);
    }
    let scope = row
        .5
        .as_deref()
        .and_then(|json| serde_json::from_str::<ScopeJson>(json).ok())
        .map(|scope| ScopeFiles {
            created: scope.created,
            modified: scope.modified,
            removed: scope.removed,
        });
    Ok(TaskCard {
        title: row.0,
        expert: row.1.filter(|expert| !expert.is_empty()),
        brief: row.2,
        acceptance_criteria: parse_string_array(row.3.as_deref()),
        scope,
        context: row
            .6
            .as_deref()
            .and_then(|json| serde_json::from_str::<BTreeMap<String, String>>(json).ok())
            .unwrap_or_default(),
        tiers: parse_string_array(row.7.as_deref()),
        priority: row.4.filter(|priority| !priority.is_empty()),
        complexity: row.8,
        fix_of,
        prerequisites,
    })
}

fn parse_string_array(json: Option<&str>) -> Vec<String> {
    json.and_then(|json| serde_json::from_str::<Vec<String>>(json).ok())
        .unwrap_or_default()
}

fn recent_records(conn: &Connection, task_id: &str) -> Vec<TriageRecordLine> {
    let Ok(mut statement) = conn.prepare(
        "SELECT verb, to_status, note FROM task_records \
         WHERE task_id = ?1 ORDER BY seq DESC LIMIT 20",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = statement.query_map(params![task_id], |row| {
        Ok(TriageRecordLine {
            verb: row.get(0)?,
            to_status: row.get(1)?,
            note: row.get(2)?,
        })
    }) else {
        return Vec::new();
    };
    rows.collect::<Result<Vec<_>, _>>().unwrap_or_default()
}

enum SubagentIdentityAction {
    AlreadyRecorded,
    RecordFallback,
    Skip,
}

pub fn worker_start_merged(
    conn: &Connection,
    clock: &dyn Clock,
    input: &MergedWorkerStartInput<'_>,
) -> Result<WorkerStartOutcome, DispatchError> {
    let container = active_binding(conn, clock, input.session_id)?.map_or_else(
        || fallback_attempt_container(conn, clock, input.session_id, input.agent_id),
        |binding| Ok(Some((binding.project_key, binding.slug))),
    )?;
    let Some((project_key, slug)) = container else {
        let project_key = input
            .paths
            .map_or(SUBAGENT_IDENTITY_SCOPE, |p| p.project_key.as_str());
        record_subagent_identity(
            conn,
            clock,
            project_key,
            SUBAGENT_IDENTITY_SCOPE,
            input.session_id,
            input.agent_id,
            input.agent_type,
        )?;
        return Ok(WorkerStartOutcome::default());
    };
    let (outcome, identity_action) =
        worker_start_merged_in_container(conn, clock, &project_key, &slug, input)?;
    if matches!(identity_action, SubagentIdentityAction::RecordFallback) {
        record_subagent_identity(
            conn,
            clock,
            &project_key,
            &slug,
            input.session_id,
            input.agent_id,
            input.agent_type,
        )?;
    }
    Ok(outcome)
}

fn worker_start_merged_in_container(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
    input: &MergedWorkerStartInput<'_>,
) -> Result<(WorkerStartOutcome, SubagentIdentityAction), DispatchError> {
    let Some(paths) = input.paths else {
        return Ok((
            WorkerStartOutcome {
                inject: None,
                diagnostics: vec![format!(
                    "worker-start：缺少 cwd 解析上下文，跳过容器 {slug} 注入"
                )],
            },
            SubagentIdentityAction::Skip,
        ));
    };
    if paths.project_key != project_key {
        return Ok((
            WorkerStartOutcome {
                inject: None,
                diagnostics: vec![format!(
                    "worker-start：cwd 项目键 {} 与活跃绑定 {project_key} 不一致，跳过注入",
                    paths.project_key
                )],
            },
            SubagentIdentityAction::Skip,
        ));
    }
    sweep_stalled(conn, clock, project_key, slug)?;
    if input.agent_type == Some(TRIAGE_ANALYST)
        && let Some((_task_id, local_id)) = pending_triage_task(conn, clock, project_key, slug)?
    {
        record_analyst_dispatched_for(conn, clock, project_key, slug, &local_id, input.session_id)?;
        let prompt = compose_triage_prompt_for(conn, paths, slug, &local_id)?;
        let inject = inline_or_overflow_triage(paths, slug, &local_id, prompt)?;
        return Ok((
            WorkerStartOutcome {
                inject: Some(inject),
                diagnostics: Vec::new(),
            },
            SubagentIdentityAction::RecordFallback,
        ));
    }
    let log = EventLog::new(conn, clock);
    let events = log.list_by_scope(project_key, Stream::Attempt, Some(slug))?;
    let records = fold_attempts(&events);
    let in_flight: Vec<&AttemptRecord> = executing(&records, |task_id| {
        task_status(conn, project_key, task_id).ok().flatten()
    });
    if in_flight.is_empty() {
        return Ok((
            WorkerStartOutcome::default(),
            SubagentIdentityAction::RecordFallback,
        ));
    }
    let matched: Vec<&AttemptRecord> = in_flight
        .iter()
        .copied()
        .filter(|record| type_matches(record, input.agent_type))
        .collect();
    if matched.is_empty() {
        let outcome = handle_merged_mismatch(&log, project_key, slug, &in_flight, input)?;
        return Ok((outcome, SubagentIdentityAction::RecordFallback));
    }
    let (attempt, identity_action) =
        match resolve_merged_target_attempt(&log, project_key, slug, &events, &matched, input)? {
            Ok(resolved) => resolved,
            Err(diagnostics) => {
                return Ok((
                    WorkerStartOutcome {
                        inject: None,
                        diagnostics,
                    },
                    SubagentIdentityAction::RecordFallback,
                ));
            }
        };
    let brief = compose_task_brief_with(conn, paths, input.validity_domain, attempt)?;
    let inject = inline_or_overflow_brief(
        paths,
        input.worker_core,
        &attempt.slug,
        &attempt.claim.local_id,
        &brief,
    )?;
    Ok((
        WorkerStartOutcome {
            inject: Some(inject),
            diagnostics: Vec::new(),
        },
        identity_action,
    ))
}

fn resolve_merged_target_attempt<'a>(
    log: &EventLog<'_>,
    project_key: &str,
    slug: &str,
    events: &[DispatchEvent],
    matched: &[&'a AttemptRecord],
    input: &MergedWorkerStartInput<'_>,
) -> Result<Result<(&'a AttemptRecord, SubagentIdentityAction), Vec<String>>, DispatchError> {
    if let Some(bound) = bound_attempt_for_worker(events, matched, input.session_id, input.agent_id)
    {
        return Ok(Ok((bound, SubagentIdentityAction::AlreadyRecorded)));
    }
    let unstarted: Vec<&AttemptRecord> = matched
        .iter()
        .copied()
        .filter(|record| !has_worker_started(events, &record.attempt_id))
        .collect();
    if unstarted.len() == 1 {
        let record = unstarted[0];
        append_worker_started(log, project_key, slug, record, input)?;
        return Ok(Ok((record, SubagentIdentityAction::AlreadyRecorded)));
    }
    if unstarted.is_empty() && matched.len() == 1 {
        return Ok(Ok((matched[0], SubagentIdentityAction::RecordFallback)));
    }
    Ok(Err(vec![format!(
        "worker-start：容器 {slug} 有多条匹配类型 {:?} 的在途尝试，不猜测归属",
        input.agent_type
    )]))
}

fn bound_attempt_for_worker<'a>(
    events: &[DispatchEvent],
    matched: &[&'a AttemptRecord],
    session_id: &str,
    agent_id: &str,
) -> Option<&'a AttemptRecord> {
    for event in events.iter().rev() {
        if event.event_type != EventType::AttemptWorkerStarted
            || event.session_id.as_deref() != Some(session_id)
        {
            continue;
        }
        let Ok(payload) = serde_json::from_str::<WorkerStartedPayload>(&event.payload_json) else {
            continue;
        };
        if payload.worker_agent_id != agent_id {
            continue;
        }
        if let Some(attempt_id) = event.entity_id.as_deref()
            && let Some(record) = matched.iter().copied().find(|r| r.attempt_id == attempt_id)
        {
            return Some(record);
        }
    }
    None
}

fn append_worker_started(
    log: &EventLog<'_>,
    project_key: &str,
    slug: &str,
    record: &AttemptRecord,
    input: &MergedWorkerStartInput<'_>,
) -> Result<(), DispatchError> {
    log.append(&DispatchAppend {
        project_key: project_key.to_owned(),
        slug: Some(slug.to_owned()),
        event_type: EventType::AttemptWorkerStarted,
        entity_id: Some(record.attempt_id.clone()),
        session_id: Some(input.session_id.to_owned()),
        payload: serde_json::json!({
            "task_id": record.claim.task_id,
            "worker_agent_id": input.agent_id,
            "agent_type": input.agent_type.unwrap_or_default(),
            "matched_generic": input.agent_type == Some(GENERIC_WORKER),
        }),
    })?;
    Ok(())
}

fn handle_merged_mismatch(
    log: &EventLog<'_>,
    project_key: &str,
    slug: &str,
    in_flight: &[&AttemptRecord],
    input: &MergedWorkerStartInput<'_>,
) -> Result<WorkerStartOutcome, DispatchError> {
    let mut outcome = WorkerStartOutcome::default();
    if in_flight.len() == 1 {
        let record = in_flight[0];
        log.append(&DispatchAppend {
            project_key: project_key.to_owned(),
            slug: Some(slug.to_owned()),
            event_type: EventType::AttemptAgentTypeMismatch,
            entity_id: Some(record.attempt_id.clone()),
            session_id: Some(input.session_id.to_owned()),
            payload: serde_json::json!({
                "task_id": record.claim.task_id,
                "worker_agent_id": input.agent_id,
                "actual_agent_type": input.agent_type.unwrap_or_default(),
            }),
        })?;
    } else {
        outcome.diagnostics.push(format!(
            "worker-start：容器 {slug} 有 {} 条在途尝试且启动类型 {:?} 均不匹配，不猜测归属",
            in_flight.len(),
            input.agent_type
        ));
    }
    Ok(outcome)
}

fn inline_or_overflow_brief(
    paths: &DispatchPaths,
    worker_core: &str,
    slug: &str,
    local_id: &str,
    brief: &str,
) -> Result<String, DispatchError> {
    let merged = format!("{worker_core}\n\n---\n\n{brief}");
    if merged.chars().count() <= MERGED_CONTEXT_INLINE_LIMIT {
        return Ok(merged);
    }
    let brief_path = paths
        .task_dir(slug, local_id)?
        .join(DISPATCH_BRIEF_FILE_NAME);
    atomic_write_file(&brief_path, brief)?;
    Ok(format!(
        "{worker_core}\n\n---\n\n任务简报正文超过内联上限，已完整写入以下绝对路径文件，开工前必须先完整读取该文件：\n{}",
        brief_path.display()
    ))
}

fn inline_or_overflow_triage(
    paths: &DispatchPaths,
    slug: &str,
    local_id: &str,
    prompt: String,
) -> Result<String, DispatchError> {
    if prompt.chars().count() <= MERGED_CONTEXT_INLINE_LIMIT {
        return Ok(prompt);
    }
    let prompt_path = paths
        .task_dir(slug, local_id)?
        .join(TRIAGE_PROMPT_FILE_NAME);
    atomic_write_file(&prompt_path, &prompt)?;
    Ok(format!(
        "处置提示词正文超过内联上限，已完整写入以下绝对路径文件，处置前必须先完整读取该文件：\n{}",
        prompt_path.display()
    ))
}

fn atomic_write_file(path: &Path, content: &str) -> Result<(), DispatchError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let tmp_name = format!(
        ".{file_name}.tmp-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    );
    let tmp_path = path.with_file_name(tmp_name);
    if let Err(error) = std::fs::write(&tmp_path, content.as_bytes()) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(error.into());
    }
    if let Err(error) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(error.into());
    }
    Ok(())
}

pub fn worker_start(
    conn: &Connection,
    clock: &dyn Clock,
    input: &WorkerStartInput<'_>,
) -> Result<WorkerStartOutcome, DispatchError> {
    let container = active_binding(conn, clock, input.session_id)?.map_or_else(
        || fallback_attempt_container(conn, clock, input.session_id, input.agent_id),
        |binding| Ok(Some((binding.project_key, binding.slug))),
    )?;
    let Some((project_key, slug)) = container else {
        record_subagent_identity(
            conn,
            clock,
            SUBAGENT_IDENTITY_SCOPE,
            SUBAGENT_IDENTITY_SCOPE,
            input.session_id,
            input.agent_id,
            input.agent_type,
        )?;
        return Ok(WorkerStartOutcome::default());
    };
    let (outcome, identity_recorded) =
        worker_start_in_container(conn, clock, &project_key, &slug, input)?;
    if !identity_recorded {
        record_subagent_identity(
            conn,
            clock,
            &project_key,
            &slug,
            input.session_id,
            input.agent_id,
            input.agent_type,
        )?;
    }
    Ok(outcome)
}

fn worker_start_in_container(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
    input: &WorkerStartInput<'_>,
) -> Result<(WorkerStartOutcome, bool), DispatchError> {
    sweep_stalled(conn, clock, project_key, slug)?;
    let log = EventLog::new(conn, clock);
    let events = log.list_by_scope(project_key, Stream::Attempt, Some(slug))?;
    let records = fold_attempts(&events);
    let in_flight: Vec<&AttemptRecord> = executing(&records, |task_id| {
        task_status(conn, project_key, task_id).ok().flatten()
    });
    if in_flight.is_empty() {
        return Ok((WorkerStartOutcome::default(), false));
    }
    if input.agent_type == Some(TRIAGE_ANALYST)
        && container_has_pending_triage(conn, clock, project_key, slug)?
    {
        return Ok((WorkerStartOutcome::default(), false));
    }
    if input.agent_type.is_none() {
        let outcome =
            worker_start_by_expected_type(&log, project_key, slug, &events, &in_flight, input)?;
        return Ok((outcome, true));
    }
    let matched_attempts: Vec<&&AttemptRecord> = in_flight
        .iter()
        .filter(|record| type_matches(record, input.agent_type))
        .collect();
    if !matched_attempts.is_empty() {
        let unstarted: Vec<&&&AttemptRecord> = matched_attempts
            .iter()
            .filter(|record| !has_worker_started(&events, &record.attempt_id))
            .collect();
        let identity_recorded = if unstarted.len() == 1 {
            let record = **unstarted[0];
            log.append(&DispatchAppend {
                project_key: project_key.to_owned(),
                slug: Some(slug.to_owned()),
                event_type: EventType::AttemptWorkerStarted,
                entity_id: Some(record.attempt_id.clone()),
                session_id: Some(input.session_id.to_owned()),
                payload: serde_json::json!({
                    "task_id": record.claim.task_id,
                    "worker_agent_id": input.agent_id,
                    "agent_type": input.agent_type.unwrap_or_default(),
                    "matched_generic": input.agent_type == Some(GENERIC_WORKER),
                }),
            })?;
            true
        } else {
            false
        };
        return Ok((
            WorkerStartOutcome {
                inject: Some(input.worker_core.to_owned()),
                diagnostics: Vec::new(),
            },
            identity_recorded,
        ));
    }
    let mut outcome = WorkerStartOutcome::default();
    if in_flight.len() == 1 {
        let record = in_flight[0];
        log.append(&DispatchAppend {
            project_key: project_key.to_owned(),
            slug: Some(slug.to_owned()),
            event_type: EventType::AttemptAgentTypeMismatch,
            entity_id: Some(record.attempt_id.clone()),
            session_id: Some(input.session_id.to_owned()),
            payload: serde_json::json!({
                "task_id": record.claim.task_id,
                "worker_agent_id": input.agent_id,
                "actual_agent_type": input.agent_type.unwrap_or_default(),
            }),
        })?;
    } else {
        outcome.diagnostics.push(format!(
            "worker-start：容器 {slug} 有 {} 条在途尝试且启动类型 {:?} 均不匹配，不猜测归属",
            in_flight.len(),
            input.agent_type
        ));
    }
    Ok((outcome, false))
}

/// 类型匹配 = 恰为该尝试的专家名或通用 worker 名（不含 triage-analyst）。
fn type_matches(record: &AttemptRecord, agent_type: Option<&str>) -> bool {
    let Some(agent_type) = agent_type else {
        return false;
    };
    agent_type == GENERIC_WORKER || record.claim.expert.as_deref() == Some(agent_type)
}

fn has_worker_started(events: &[DispatchEvent], attempt_id: &str) -> bool {
    events.iter().any(|event| {
        event.entity_id.as_deref() == Some(attempt_id)
            && event.event_type == EventType::AttemptWorkerStarted
    })
}

fn worker_start_by_expected_type(
    log: &EventLog<'_>,
    project_key: &str,
    slug: &str,
    events: &[DispatchEvent],
    in_flight: &[&AttemptRecord],
    input: &WorkerStartInput<'_>,
) -> Result<WorkerStartOutcome, DispatchError> {
    let expected_unstarted: Vec<(&AttemptRecord, String)> = in_flight
        .iter()
        .filter(|record| !has_worker_started(events, &record.attempt_id))
        .filter_map(|record| expected_type_for(events, &record.attempt_id).map(|ty| (*record, ty)))
        .collect();
    if expected_unstarted.is_empty() {
        return Ok(WorkerStartOutcome::default());
    }
    if expected_unstarted.len() == 1 {
        let (record, expected_type) = &expected_unstarted[0];
        log.append(&DispatchAppend {
            project_key: project_key.to_owned(),
            slug: Some(slug.to_owned()),
            event_type: EventType::AttemptWorkerStarted,
            entity_id: Some(record.attempt_id.clone()),
            session_id: Some(input.session_id.to_owned()),
            payload: serde_json::json!({
                "task_id": record.claim.task_id,
                "worker_agent_id": input.agent_id,
                "agent_type": expected_type,
                "matched_generic": expected_type == GENERIC_WORKER,
            }),
        })?;
    }
    Ok(WorkerStartOutcome {
        inject: Some(input.worker_core.to_owned()),
        diagnostics: Vec::new(),
    })
}

fn expected_type_for(events: &[DispatchEvent], attempt_id: &str) -> Option<String> {
    events
        .iter()
        .rev()
        .find(|event| {
            event.entity_id.as_deref() == Some(attempt_id)
                && event.event_type == EventType::AttemptExpectedType
        })
        .and_then(|event| serde_json::from_str::<ExpectedTypePayload>(&event.payload_json).ok())
        .and_then(|payload| payload.expected_types.into_iter().next())
}

#[derive(serde::Deserialize)]
struct ExpectedTypePayload {
    expected_types: Vec<String>,
}

/// 无活跃绑定（含已解绑）时按 `(session_id, agent_id)` 回落 `attempt` 流：
/// 最近一次以本子代理标识启动且仍未结束的尝试所在容器。
fn fallback_attempt_container(
    conn: &Connection,
    clock: &dyn Clock,
    session_id: &str,
    agent_id: &str,
) -> Result<Option<(String, String)>, DispatchError> {
    let events = EventLog::new(conn, clock).list_by_session(session_id, Stream::Attempt)?;
    for event in events.iter().rev() {
        if event.event_type != EventType::AttemptWorkerStarted {
            continue;
        }
        let Ok(payload) = serde_json::from_str::<WorkerStartedPayload>(&event.payload_json) else {
            continue;
        };
        if payload.worker_agent_id != agent_id {
            continue;
        }
        let (Some(project_key), Some(slug), Some(attempt_id)) = (
            Some(event.project_key.clone()),
            event.slug.clone(),
            event.entity_id.clone(),
        ) else {
            continue;
        };
        let records = fold_attempts(&EventLog::new(conn, clock).list_by_scope(
            &project_key,
            Stream::Attempt,
            Some(&slug),
        )?);
        if records
            .iter()
            .any(|record| record.attempt_id == attempt_id && record.terminal_status.is_none())
        {
            return Ok(Some((project_key, slug)));
        }
    }
    Ok(None)
}

#[derive(serde::Deserialize)]
struct WorkerStartedPayload {
    worker_agent_id: String,
    #[serde(default)]
    agent_type: String,
}

fn record_subagent_identity(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
    session_id: &str,
    agent_id: &str,
    agent_type: Option<&str>,
) -> Result<(), DispatchError> {
    let Some(agent_type) = agent_type.filter(|ty| !ty.is_empty()) else {
        return Ok(());
    };
    if session_id.is_empty() || agent_id.is_empty() {
        return Ok(());
    }
    if lookup_worker_agent_type(conn, clock, session_id, agent_id)?.as_deref() == Some(agent_type) {
        return Ok(());
    }
    EventLog::new(conn, clock).append(&DispatchAppend {
        project_key: project_key.to_owned(),
        slug: Some(slug.to_owned()),
        event_type: EventType::AttemptWorkerStarted,
        entity_id: None,
        session_id: Some(session_id.to_owned()),
        payload: serde_json::json!({
            "worker_agent_id": agent_id,
            "agent_type": agent_type,
        }),
    })?;
    Ok(())
}

pub fn lookup_worker_agent_type(
    conn: &Connection,
    clock: &dyn Clock,
    session_id: &str,
    agent_id: &str,
) -> Result<Option<String>, DispatchError> {
    if session_id.is_empty() || agent_id.is_empty() {
        return Ok(None);
    }
    let events = EventLog::new(conn, clock).list_by_session(session_id, Stream::Attempt)?;
    for event in events.iter().rev() {
        if event.event_type != EventType::AttemptWorkerStarted {
            continue;
        }
        let Ok(payload) = serde_json::from_str::<WorkerStartedPayload>(&event.payload_json) else {
            continue;
        };
        if payload.worker_agent_id == agent_id && !payload.agent_type.is_empty() {
            return Ok(Some(payload.agent_type));
        }
    }
    Ok(None)
}

/// 容器内是否存在处置待提交（按受阻候选逐个核对锚点）。
fn container_has_pending_triage(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<bool, DispatchError> {
    Ok(pending_triage_task(conn, clock, project_key, slug)?.is_some())
}

fn pending_triage_task(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<Option<(String, String)>, DispatchError> {
    let mut statement = conn.prepare(
        "SELECT id, local_id FROM task_tasks \
         WHERE project_key = ?1 AND slug = ?2 AND task_status = 'blocked' ORDER BY id",
    )?;
    let candidates = statement
        .query_map(params![project_key, slug], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (task_id, local_id) in candidates {
        if pending_of(conn, clock, project_key, &task_id)?.is_some() {
            return Ok(Some((task_id, local_id)));
        }
    }
    Ok(None)
}

/// 执行超时告警巡检：worker 已启动、仍在执行且超过阈值 → `attempt.stalled`（去重）。
pub fn sweep_stalled(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<(), DispatchError> {
    let events =
        EventLog::new(conn, clock).list_by_scope(project_key, Stream::Attempt, Some(slug))?;
    let started_at = |attempt_id: &str| -> Option<String> {
        events
            .iter()
            .find(|event| {
                event.entity_id.as_deref() == Some(attempt_id)
                    && event.event_type == EventType::AttemptWorkerStarted
            })
            .map(|event| event.created_at.clone())
    };
    let records = fold_attempts(&events);
    for record in executing(&records, |task_id| {
        task_status(conn, project_key, task_id).ok().flatten()
    }) {
        let Some(started) = started_at(&record.attempt_id) else {
            continue;
        };
        let elapsed_secs = DateTime::parse_from_rfc3339(&started).map_or(0, |started| {
            (clock.now() - started.with_timezone(&chrono::Utc))
                .num_seconds()
                .max(0)
        });
        if elapsed_secs > EXECUTION_TIMEOUT_SECS {
            record_attempt_stalled(
                conn,
                clock,
                &StalledInput {
                    project_key,
                    slug,
                    attempt_id: &record.attempt_id,
                    task_id: &record.claim.task_id,
                    kind: StalledKind::ExecutionTimeout,
                    elapsed_secs: u64::try_from(elapsed_secs).unwrap_or(u64::MAX),
                },
            )?;
        }
    }
    Ok(())
}

pub fn worker_stop(
    conn: &Connection,
    clock: &dyn Clock,
    input: &WorkerStopInput<'_>,
) -> Result<WorkerStopOutcome, DispatchError> {
    let (project_key, slug, record) = match locate_attempt(conn, clock, input)? {
        LocateAttempt::Found {
            project_key,
            slug,
            record,
        } => (project_key, slug, *record),
        LocateAttempt::Ambiguous(diagnostics) => {
            return Ok(WorkerStopOutcome::Diagnostics(diagnostics));
        }
        LocateAttempt::NotFound => return Ok(WorkerStopOutcome::Pass),
    };
    sweep_stalled(conn, clock, &project_key, &slug)?;
    let log = EventLog::new(conn, clock);
    if record.terminal_status.is_some() {
        log.append(&DispatchAppend {
            project_key: project_key.clone(),
            slug: Some(slug.clone()),
            event_type: EventType::AttemptWorkerStopped,
            entity_id: Some(record.attempt_id.clone()),
            session_id: Some(input.session_id.to_owned()),
            payload: serde_json::json!({
                "task_id": record.claim.task_id,
                "worker_agent_id": input.agent_id,
                "settled": true,
                "exited_without_submit": false,
            }),
        })?;
        return Ok(WorkerStopOutcome::Pass);
    }
    let status = task_status(conn, &project_key, &record.claim.task_id)?;
    if record.released || status.as_deref() != Some("in_progress") {
        return Ok(WorkerStopOutcome::Pass);
    }
    let attempt_events = log.list_by_entity(&project_key, Stream::Attempt, &record.attempt_id)?;
    let reminded = attempt_events
        .iter()
        .any(|event| event.event_type == EventType::AttemptSubmitReminded);
    if reminded {
        log.append(&DispatchAppend {
            project_key: project_key.clone(),
            slug: Some(slug.clone()),
            event_type: EventType::AttemptWorkerStopped,
            entity_id: Some(record.attempt_id.clone()),
            session_id: Some(input.session_id.to_owned()),
            payload: serde_json::json!({
                "task_id": record.claim.task_id,
                "worker_agent_id": input.agent_id,
                "settled": false,
                "exited_without_submit": true,
            }),
        })?;
        return Ok(WorkerStopOutcome::Pass);
    }
    log.append(&DispatchAppend {
        project_key: project_key.clone(),
        slug: Some(slug.clone()),
        event_type: EventType::AttemptSubmitReminded,
        entity_id: Some(record.attempt_id.clone()),
        session_id: Some(input.session_id.to_owned()),
        payload: serde_json::json!({
            "task_id": record.claim.task_id,
            "worker_agent_id": input.agent_id,
        }),
    })?;
    let task_key = format!("{}/{}", record.slug, record.claim.local_id);
    Ok(WorkerStopOutcome::Block(format!(
        "任务 {task_key} 尚未结算，请勿直接结束回合。完成目标请调用 submit_task(slug=\"{}\", local_id=\"{}\", result=\"success\", ...)；受阻请按三步（提交已过门改动 → 写 resume.md → result=\"blocked\"）结算后再结束（字段填写细则见 submit-task 技能）。",
        record.slug, record.claim.local_id
    )))
}

enum LocateAttempt {
    Found {
        project_key: String,
        slug: String,
        record: Box<AttemptRecord>,
    },
    Ambiguous(Vec<String>),
    NotFound,
}

/// 定位：优先 `(session_id, agent_id)` 精确匹配已启动尝试；Claude Code 多尝试未绑定时
/// 扫描 `agent_transcript_path` 前若干条 user 消息的 `TASK_ID` 反查；最后回落活跃绑定单尝试。
fn locate_attempt(
    conn: &Connection,
    clock: &dyn Clock,
    input: &WorkerStopInput<'_>,
) -> Result<LocateAttempt, DispatchError> {
    let events = EventLog::new(conn, clock).list_by_session(input.session_id, Stream::Attempt)?;
    for event in events.iter().rev() {
        if event.event_type != EventType::AttemptWorkerStarted {
            continue;
        }
        let Ok(payload) = serde_json::from_str::<WorkerStartedPayload>(&event.payload_json) else {
            continue;
        };
        if payload.worker_agent_id != input.agent_id {
            continue;
        }
        let (Some(project_key), Some(slug), Some(attempt_id)) = (
            Some(event.project_key.clone()),
            event.slug.clone(),
            event.entity_id.clone(),
        ) else {
            continue;
        };
        let records = fold_attempts(&EventLog::new(conn, clock).list_by_scope(
            &project_key,
            Stream::Attempt,
            Some(&slug),
        )?);
        if let Some(record) = records
            .iter()
            .find(|record| record.attempt_id == attempt_id)
            .cloned()
        {
            return Ok(LocateAttempt::Found {
                project_key,
                slug,
                record: Box::new(record),
            });
        }
    }
    if let (Some(paths), Some(transcript)) = (input.paths, input.transcript_path)
        && let Some(task_key) = transcript_task_id(transcript)
        && let Some((slug, local_id)) = task_key.rsplit_once('/')
        && let Ok(task_id) = container_task_id(conn, paths, slug, local_id)
    {
        let records = fold_attempts(&EventLog::new(conn, clock).list_by_scope(
            &paths.project_key,
            Stream::Attempt,
            Some(slug),
        )?);
        if let Some(record) = records
            .iter()
            .rev()
            .find(|record| record.claim.task_id == task_id)
            .cloned()
        {
            return Ok(LocateAttempt::Found {
                project_key: paths.project_key.clone(),
                slug: slug.to_owned(),
                record: Box::new(record),
            });
        }
    }
    let Some(binding) = active_binding(conn, clock, input.session_id)? else {
        return Ok(LocateAttempt::NotFound);
    };
    let records = fold_attempts(&EventLog::new(conn, clock).list_by_scope(
        &binding.project_key,
        Stream::Attempt,
        Some(&binding.slug),
    )?);
    let unsettled: Vec<&AttemptRecord> = executing(&records, |task_id| {
        task_status(conn, &binding.project_key, task_id)
            .ok()
            .flatten()
    });
    match unsettled.len() {
        1 => Ok(LocateAttempt::Found {
            project_key: binding.project_key,
            slug: binding.slug,
            record: Box::new(unsettled[0].clone()),
        }),
        n if n > 1 => Ok(LocateAttempt::Ambiguous(vec![format!(
            "worker-stop：容器 {} 有 {n} 条未结算在途尝试且未绑定 agent_id {}，不猜测归属",
            binding.slug, input.agent_id
        )])),
        _ => Ok(LocateAttempt::NotFound),
    }
}

/// 扫描 transcript 前若干行（兼容块数组与 `- ` 列表前缀），取首个
/// `TASK_KEY: <slug>/<local_id>`（兼容旧 `TASK_ID: `）。
fn transcript_task_id(path: &str) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    for line in raw.lines().take(TRANSCRIPT_SCAN_LINES) {
        let rest = ["TASK_KEY: ", "TASK_ID: "]
            .into_iter()
            .find_map(|prefix| line.find(prefix).map(|index| &line[index + prefix.len()..]));
        let Some(rest) = rest else {
            continue;
        };
        let value: String = rest
            .chars()
            .take_while(|c| !matches!(c, '"' | ' ' | '\\' | '\n'))
            .collect();
        let value = value.trim();
        if value.contains('/') {
            return Some(value.to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_scan_tolerates_block_arrays_and_list_prefixes() {
        let dir = std::env::temp_dir().join(format!(
            "forge-hooks-scan-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("t.jsonl");
        std::fs::write(
            &path,
            concat!(
                r#"{"type":"user","message":{"content":[{"type":"text","text":"- 任务目录锚点：TASK_KEY: demo-slug/3.2\n缩进行为绝对路径"}]}}"#,
                "\n",
                r#"{"type":"assistant","message":{"content":" TASK_KEY: other/9 "}}"#,
            ),
        )
        .expect("write transcript");
        let found = transcript_task_id(path.to_string_lossy().as_ref());
        assert_eq!(found.as_deref(), Some("demo-slug/3.2"));
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    struct FixedClock(DateTime<chrono::Utc>);

    impl Clock for FixedClock {
        fn now(&self) -> DateTime<chrono::Utc> {
            self.0
        }
    }

    fn memory_conn() -> Connection {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        for migration in crate::migrations::dispatch_migrations() {
            for stmt in migration.statements {
                conn.execute_batch(&stmt).expect("apply migration");
            }
        }
        conn
    }

    fn fixed_clock() -> FixedClock {
        FixedClock(
            DateTime::parse_from_rfc3339("2026-12-28T10:00:00Z")
                .expect("valid timestamp")
                .with_timezone(&chrono::Utc),
        )
    }

    #[test]
    fn non_loop_worker_start_records_identity_for_claude_and_agy_lookup() {
        let conn = memory_conn();
        let clock = fixed_clock();

        let claude_out = worker_start(
            &conn,
            &clock,
            &WorkerStartInput {
                session_id: "claude-code:sess-1",
                agent_id: "agent-auditor",
                agent_type: Some("ac-auditor"),
                worker_core: "core",
            },
        )
        .expect("claude worker_start");
        assert_eq!(claude_out, WorkerStartOutcome::default());
        assert_eq!(
            lookup_worker_agent_type(&conn, &clock, "claude-code:sess-1", "agent-auditor")
                .expect("lookup claude"),
            Some("ac-auditor".to_owned())
        );

        let agy_out = worker_start(
            &conn,
            &clock,
            &WorkerStartInput {
                session_id: "agy:root-1",
                agent_id: "agy:child-review",
                agent_type: Some("task-reviewer"),
                worker_core: "core",
            },
        )
        .expect("agy worker_start");
        assert_eq!(agy_out, WorkerStartOutcome::default());
        assert_eq!(
            lookup_worker_agent_type(&conn, &clock, "agy:root-1", "agy:child-review")
                .expect("lookup agy"),
            Some("task-reviewer".to_owned())
        );

        assert_eq!(
            lookup_worker_agent_type(&conn, &clock, "claude-code:sess-1", "unknown-agent")
                .expect("lookup unknown"),
            None
        );

        let events = EventLog::new(&conn, &clock)
            .list_by_session("claude-code:sess-1", Stream::Attempt)
            .expect("list events");
        assert_eq!(fold_attempts(&events), Vec::new());
    }

    #[test]
    fn merged_worker_start_records_identity_for_codex_non_loop_subagent() {
        let conn = memory_conn();
        let clock = fixed_clock();

        let out = worker_start_merged(
            &conn,
            &clock,
            &MergedWorkerStartInput {
                session_id: "codex:thread-1",
                agent_id: "sub-triage",
                agent_type: Some("triage-analyst"),
                worker_core: "core",
                paths: None,
                validity_domain: "",
            },
        )
        .expect("codex worker_start_merged");
        assert_eq!(out, WorkerStartOutcome::default());
        assert_eq!(
            lookup_worker_agent_type(&conn, &clock, "codex:thread-1", "sub-triage")
                .expect("lookup codex"),
            Some("triage-analyst".to_owned())
        );
    }
}
