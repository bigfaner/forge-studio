//! 任务域读面·单任务族：query_task（身份解析 + include 四节门控）与 task_detail（全量水化详情）。
//! 行为正本：dsh-forge@91a4736d `host/domain/tasks/query.ts` 与 `detail.ts`（actualFiles 的
//! git 反查与 refs 的锚点提取随 docs/git 面分手，本切片不迁）。

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value};

use crate::errors::TaskError;
use crate::list::{TaskCard, hydrate_task_cards, sort_rows, task_rows_sql};
use crate::machines::{TaskStatus, machines};

pub const TASK_COLUMNS: &str = "id, slug, local_id, title, task_type, expert, task_status, \
     brief, ac_json, priority, scope_json, context_json, tiers, fix_of_task_id, complexity, \
     project_key, created_at, updated_at";

pub(crate) struct TaskStorageRow {
    pub(crate) id: String,
    pub(crate) slug: String,
    pub(crate) local_id: String,
    pub(crate) title: String,
    pub(crate) task_type: String,
    pub(crate) expert: Option<String>,
    pub(crate) task_status: String,
    pub(crate) brief: Option<String>,
    pub(crate) ac_json: Option<String>,
    pub(crate) priority: Option<String>,
    pub(crate) scope_json: Option<String>,
    pub(crate) context_json: Option<String>,
    pub(crate) tiers: Option<String>,
    pub(crate) fix_of_task_id: Option<String>,
    pub(crate) complexity: String,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
}

pub(crate) fn read_task_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskStorageRow> {
    Ok(TaskStorageRow {
        id: row.get(0)?,
        slug: row.get(1)?,
        local_id: row.get(2)?,
        title: row.get(3)?,
        task_type: row.get(4)?,
        expert: row.get(5)?,
        task_status: row.get(6)?,
        brief: row.get(7)?,
        ac_json: row.get(8)?,
        priority: row.get(9)?,
        scope_json: row.get(10)?,
        context_json: row.get(11)?,
        tiers: row.get(12)?,
        fix_of_task_id: row.get(13)?,
        complexity: row.get(14)?,
        created_at: row.get(16)?,
        updated_at: row.get(17)?,
    })
}

pub(crate) fn parse_status(value: &str) -> Result<TaskStatus, TaskError> {
    TaskStatus::all()
        .into_iter()
        .find(|status| status.as_str() == value)
        .ok_or_else(|| TaskError::InvalidStoredStatus(value.to_owned()))
}

/// 类型标签位口径：有 expert 取 expert 键，旧任务取原 task_type 词表值（dsh `taskTypeLabelOf`）。
pub(crate) fn task_type_label(row: &TaskStorageRow) -> String {
    match row.expert.as_deref() {
        Some(expert) if !expert.is_empty() => expert.to_owned(),
        _ => row.task_type.clone(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrerequisiteSummary {
    pub slug: String,
    pub local_id: String,
    pub task_status: String,
}

#[derive(Debug, Clone)]
pub struct TaskSnapshot {
    pub task_id: String,
    pub slug: String,
    pub local_id: String,
    pub title: String,
    pub task_type: String,
    pub expert: Option<String>,
    pub task_status: TaskStatus,
    pub brief: Option<String>,
    pub acceptance_criteria: Vec<String>,
    pub priority: Option<String>,
    pub scope: Option<Map<String, Value>>,
    pub context: Option<Map<String, Value>>,
    pub tiers: Vec<String>,
    pub fix_of_task_id: Option<String>,
    pub complexity: String,
    pub created_at: String,
    pub updated_at: String,
}

/// `*_json` 解码：畸形负载 → 缺省（降级不炸读面，dsh `parseScopeJson`/`parseTiersJson` 口径）。
fn string_array_json(raw: Option<&str>) -> Vec<String> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

fn object_json(raw: Option<&str>) -> Option<Map<String, Value>> {
    let raw = raw?;
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

fn snapshot_of(row: &TaskStorageRow) -> Result<TaskSnapshot, TaskError> {
    Ok(TaskSnapshot {
        task_id: row.id.clone(),
        slug: row.slug.clone(),
        local_id: row.local_id.clone(),
        title: row.title.clone(),
        task_type: task_type_label(row),
        expert: row.expert.clone().filter(|expert| !expert.is_empty()),
        task_status: parse_status(&row.task_status)?,
        brief: row.brief.clone(),
        acceptance_criteria: string_array_json(row.ac_json.as_deref()),
        priority: row.priority.clone(),
        scope: object_json(row.scope_json.as_deref()),
        context: object_json(row.context_json.as_deref()),
        tiers: string_array_json(row.tiers.as_deref()),
        fix_of_task_id: row.fix_of_task_id.clone(),
        complexity: row.complexity.clone(),
        created_at: row.created_at.clone(),
        updated_at: row.updated_at.clone(),
    })
}

#[derive(Debug, Clone)]
pub struct TaskRecordEntry {
    pub verb: String,
    pub from_status: Option<String>,
    pub to_status: Option<String>,
    pub note: Option<String>,
    pub payload: Option<Value>,
    pub loop_sourced: bool,
    pub dispatch_digest: Option<String>,
    pub actor: String,
    pub session_id: Option<String>,
    pub created_at: String,
}

/// 记录时间线读（append-only 排序锚 created_at，id 仅 tiebreaker——机检门）。
pub(crate) fn read_task_records(
    conn: &Connection,
    task_id: &str,
) -> Result<Vec<TaskRecordEntry>, TaskError> {
    let mut statement = conn.prepare(
        "SELECT verb, from_status, to_status, note, payload_json, dispatch_digest, loop_sourced, \
         actor, session_id, created_at FROM task_records WHERE task_id = ?1 ORDER BY created_at, id",
    )?;
    let rows = statement.query_map(params![task_id], |row| {
        let payload: Option<String> = row.get(4)?;
        Ok(TaskRecordEntry {
            verb: row.get(0)?,
            from_status: row.get(1)?,
            to_status: row.get(2)?,
            note: row.get(3)?,
            payload: payload.and_then(|raw| serde_json::from_str(&raw).ok()),
            loop_sourced: row.get::<_, i64>(6)? == 1,
            dispatch_digest: row.get(5)?,
            actor: row.get(7)?,
            session_id: row.get(8)?,
            created_at: row.get(9)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionLinkSource {
    Link,
    Record,
}

#[derive(Debug, Clone)]
pub struct SessionTaskLinkCard {
    pub task_id: String,
    pub slug: String,
    pub local_id: String,
    pub title: String,
    pub task_status: String,
    pub session_id: String,
    pub source: SessionLinkSource,
}

/// 挂接会话双源分型读（单任务面）：links（派发会话）∪ records.session_id（执行会话），
/// 同会话双侧参与两卡并存（dsh `readTaskSessions`）。
pub(crate) fn read_task_sessions(
    conn: &Connection,
    row: &TaskStorageRow,
) -> Result<Vec<SessionTaskLinkCard>, TaskError> {
    let mut statement = conn.prepare(
        "SELECT session_id FROM task_session_links WHERE task_id = ?1 ORDER BY created_at, id",
    )?;
    let links: Vec<String> = statement
        .query_map(params![row.id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;

    let mut statement = conn.prepare(
        "SELECT session_id FROM task_records WHERE task_id = ?1 AND session_id IS NOT NULL \
         GROUP BY session_id ORDER BY MIN(created_at), MIN(id)",
    )?;
    let record_sessions: Vec<String> = statement
        .query_map(params![row.id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;

    let card = |session_id: &str, source| SessionTaskLinkCard {
        task_id: row.id.clone(),
        slug: row.slug.clone(),
        local_id: row.local_id.clone(),
        title: row.title.clone(),
        task_status: row.task_status.clone(),
        session_id: session_id.to_owned(),
        source,
    };
    let mut cards: Vec<_> = links
        .iter()
        .map(|s| card(s, SessionLinkSource::Link))
        .collect();
    cards.extend(
        record_sessions
            .iter()
            .map(|s| card(s, SessionLinkSource::Record)),
    );
    Ok(cards)
}

/// 最近一次进入受阻态的时间 SQL（2.11 口径：task_records 该任务最新一行「进入受阻」，
/// to_status = 'blocked'；EQP 锚：task_id + created_at 命中 idx_task_records_task）。
#[must_use]
pub fn last_blocked_entry_sql() -> String {
    "SELECT r.created_at FROM task_records r \
     JOIN task_tasks t ON t.id = r.task_id \
     WHERE t.project_key = ?1 AND r.task_id = ?2 AND r.to_status = 'blocked' \
     ORDER BY r.created_at DESC, r.id DESC LIMIT 1"
        .to_owned()
}

/// 最近一次进入受阻态的时间：从未受阻返回 None；它是记录表时间，不是任务的 updated_at。
pub fn last_blocked_entry_at(
    conn: &Connection,
    project_key: &str,
    task_id: &str,
) -> Result<Option<String>, TaskError> {
    resolve_task_by_id(conn, project_key, task_id)?;
    let sql = last_blocked_entry_sql();
    conn.query_row(&sql, params![project_key, task_id], |row| row.get(0))
        .optional()
        .map_err(TaskError::from)
}

fn resolve_task_ref(
    conn: &Connection,
    project_key: &str,
    slug: &str,
    local_id: &str,
) -> Result<TaskStorageRow, TaskError> {
    let sql = format!(
        "SELECT {TASK_COLUMNS} FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3"
    );
    conn.query_row(&sql, params![project_key, slug, local_id], read_task_row)
        .optional()?
        .ok_or(TaskError::TaskNotFound {
            project_key: project_key.to_owned(),
            task_id: format!("{slug}/{local_id}"),
        })
}

fn resolve_task_by_id(
    conn: &Connection,
    project_key: &str,
    task_id: &str,
) -> Result<TaskStorageRow, TaskError> {
    let sql = format!("SELECT {TASK_COLUMNS} FROM task_tasks WHERE id = ?1 AND project_key = ?2");
    conn.query_row(&sql, params![task_id, project_key], read_task_row)
        .optional()?
        .ok_or(TaskError::TaskNotFound {
            project_key: project_key.to_owned(),
            task_id: task_id.to_owned(),
        })
}

fn prerequisite_summaries(
    conn: &Connection,
    sql: &str,
    task_id: &str,
) -> Result<Vec<PrerequisiteSummary>, TaskError> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map(params![task_id], |row| {
        Ok(PrerequisiteSummary {
            slug: row.get(0)?,
            local_id: row.get(1)?,
            task_status: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

const PREREQUISITES_SQL: &str = "SELECT t.slug, t.local_id, t.task_status FROM task_edges e \
      JOIN task_tasks t ON t.id = e.prerequisite_id WHERE e.task_id = ?1 \
      ORDER BY t.slug, t.local_id";

const WAITING_ON_ME_SQL: &str = "SELECT t.slug, t.local_id, t.task_status FROM task_edges e \
      JOIN task_tasks t ON t.id = e.task_id WHERE e.prerequisite_id = ?1 \
      ORDER BY t.slug, t.local_id";

#[expect(
    clippy::struct_excessive_bools,
    reason = "include 四节门控形状照 dsh queryTask 的 include 入参，逐节独立开关"
)]
#[derive(Debug, Clone, Copy, Default)]
pub struct QueryInclude {
    pub prerequisites: bool,
    pub waiting_on_me: bool,
    pub records: bool,
    pub sessions: bool,
}

#[derive(Debug)]
pub struct QueryTaskInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub local_id: &'a str,
    pub include: QueryInclude,
}

#[derive(Debug)]
pub struct QueryTaskResult {
    pub task: TaskSnapshot,
    pub container_slug: String,
    pub prerequisites: Option<Vec<PrerequisiteSummary>>,
    pub waiting_on_me: Option<Vec<PrerequisiteSummary>>,
    pub records: Option<Vec<TaskRecordEntry>>,
    pub sessions: Option<Vec<SessionTaskLinkCard>>,
}

/// include 四节门控读：前置、等待我的、记录、会话；未请求的节缺席（Option::None）。
pub fn query_task(
    conn: &Connection,
    input: &QueryTaskInput<'_>,
) -> Result<QueryTaskResult, TaskError> {
    let row = resolve_task_ref(conn, input.project_key, input.slug, input.local_id)?;
    let include = input.include;
    Ok(QueryTaskResult {
        container_slug: row.slug.clone(),
        task: snapshot_of(&row)?,
        prerequisites: if include.prerequisites {
            Some(prerequisite_summaries(conn, PREREQUISITES_SQL, &row.id)?)
        } else {
            None
        },
        waiting_on_me: if include.waiting_on_me {
            Some(prerequisite_summaries(conn, WAITING_ON_ME_SQL, &row.id)?)
        } else {
            None
        },
        records: if include.records {
            Some(read_task_records(conn, &row.id)?)
        } else {
            None
        },
        sessions: if include.sessions {
            Some(read_task_sessions(conn, &row)?)
        } else {
            None
        },
    })
}

#[derive(Debug)]
pub struct TaskDetailInput<'a> {
    pub project_key: &'a str,
    pub task_id: &'a str,
}

#[derive(Debug)]
pub struct TaskDetail {
    pub card: TaskCard,
    pub brief: Option<String>,
    pub acceptance_criteria: Vec<String>,
    pub scope: Option<Map<String, Value>>,
    pub context: Option<Map<String, Value>>,
    pub tiers: Vec<String>,
    pub complexity: String,
    pub created_at: String,
    pub updated_at: String,
    pub records: Vec<TaskRecordEntry>,
    pub waiting_on_me: Vec<PrerequisiteSummary>,
    pub sessions: Vec<SessionTaskLinkCard>,
    pub allowed_transitions: Vec<TaskStatus>,
}

/// 详情读面（dsh `taskDetail`）：卡片全量水化 + 快照字段 + 记录 / 等待我的 / 会话 / 人工面可达态。
pub fn task_detail(
    conn: &Connection,
    input: &TaskDetailInput<'_>,
) -> Result<TaskDetail, TaskError> {
    let row = resolve_task_by_id(conn, input.project_key, input.task_id)?;
    let mut cards = hydrate_task_cards(conn, std::slice::from_ref(&row))?;
    let card = cards.pop().ok_or(TaskError::ToolArgsInvalid {
        detail: "task card hydration missing for a resolved row".to_owned(),
    })?;
    let snapshot = snapshot_of(&row)?;
    let allowed_transitions = {
        let mut targets: Vec<_> = machines()
            .human()
            .available_transitions(snapshot.task_status)
            .into_iter()
            .map(|(to, _)| to)
            .collect();
        targets.sort();
        targets
    };
    Ok(TaskDetail {
        brief: snapshot.brief,
        acceptance_criteria: snapshot.acceptance_criteria,
        scope: snapshot.scope,
        context: snapshot.context,
        tiers: snapshot.tiers,
        complexity: snapshot.complexity,
        created_at: snapshot.created_at,
        updated_at: snapshot.updated_at,
        card,
        records: read_task_records(conn, &row.id)?,
        waiting_on_me: prerequisite_summaries(conn, WAITING_ON_ME_SQL, &row.id)?,
        sessions: read_task_sessions(conn, &row)?,
        allowed_transitions,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskGraphEdge {
    pub task_id: String,
    pub prerequisite_id: String,
    pub origin: String,
}

#[derive(Debug)]
pub struct TaskGraphInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
}

#[derive(Debug)]
pub struct TaskGraph {
    pub tasks: Vec<TaskCard>,
    pub edges: Vec<TaskGraphEdge>,
}

/// 依赖图读面（dsh `taskGraph@91a4736d list.ts`）：容器子图——任务卡片
/// 全量水化（created 序）+ 边三元组（DAG/泳道渲染源）。
pub fn task_graph(conn: &Connection, input: &TaskGraphInput<'_>) -> Result<TaskGraph, TaskError> {
    let rows_sql = task_rows_sql(true, 0);
    let mut statement = conn.prepare(&rows_sql)?;
    let rows: Vec<TaskStorageRow> = statement
        .query_map(params![input.project_key, input.slug], read_task_row)?
        .collect::<Result<_, _>>()?;
    let tasks = hydrate_task_cards(conn, &sort_rows(rows, crate::list::ListSort::Created))?;

    let mut statement = conn.prepare(
        "SELECT e.task_id, e.prerequisite_id, e.origin FROM task_edges e \
         JOIN task_tasks t ON t.id = e.task_id \
         WHERE t.project_key = ?1 AND t.slug = ?2 ORDER BY e.task_id, e.prerequisite_id",
    )?;
    let edges = statement
        .query_map(params![input.project_key, input.slug], |row| {
            Ok(TaskGraphEdge {
                task_id: row.get(0)?,
                prerequisite_id: row.get(1)?,
                origin: row.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(TaskGraph { tasks, edges })
}
