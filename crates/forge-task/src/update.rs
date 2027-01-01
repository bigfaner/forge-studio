//! 修改写动词（spec 2.4）：只有待领取、受阻、挂起三种状态的任务可改；其余状态拒改
//! 零写入；修复来源与链深不可经修改变更（入参携带即拒）。
//!
//! 依赖整体置换（`replace_depends_on`，存活边保留原 origin）与增量增删
//! （`add_depends_on` / `remove_depends_on`）二选一；remove 须是既有前置、
//! 增删后成环即拒且回滚依赖不变；受阻任务补上依赖边后，在同一事务里补跑恢复判定
//! （前置全部满足即回到待领取，见 `fixchain::restore_blocked_waiter`）。
//! 字段整体置换的形制校验（判据、档位、范围、上下文、专家键）对齐 `add.rs` 的口径；
//! 事务内被拒（悬空依赖、remove 非前置、成环）走事务回滚，效果等同零写入。

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use forge_infra::tiers::Tier;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::audit::{AuditActor, AuditAppend, TaskRecordRepo};
use crate::errors::TaskError;
use crate::machines::{TaskAction, TaskStatus, machines, parse_status};
use crate::repos::TaskRepo;

#[derive(Debug)]
pub struct UpdateTaskInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub local_id: &'a str,
    pub title: Option<&'a str>,
    pub brief: Option<&'a str>,
    pub expert: Option<&'a str>,
    pub priority: Option<&'a str>,
    pub complexity: Option<&'a str>,
    pub acceptance_criteria_json: Option<&'a str>,
    pub tiers_json: Option<&'a str>,
    pub spec_tiers: Option<&'a [Tier]>,
    pub scope_json: Option<&'a str>,
    pub context_json: Option<&'a str>,
    /// 依赖整体置换：新前置全集（空集 = 清空），与增量增删互斥。
    pub replace_depends_on: Option<Vec<&'a str>>,
    pub add_depends_on: Vec<&'a str>,
    pub remove_depends_on: Vec<&'a str>,
    /// 不可变字段：修复来源一经建卡绑定，携带即拒。
    pub fix_of: Option<&'a str>,
    /// 不可变字段：链深由 fix_of 链上溯现算，携带即拒。
    pub chain_depth: Option<u64>,
}

#[derive(Debug)]
pub struct UpdateTaskResult {
    pub task_id: String,
    pub slug: String,
    pub local_id: String,
    pub status: String,
    /// 受阻任务补边后前置全部满足，同事务回到待领取。
    pub restored: bool,
}

const EDITABLE_STATUSES: [TaskStatus; 3] = [
    TaskStatus::Pending,
    TaskStatus::Blocked,
    TaskStatus::Suspended,
];

pub fn update_task(
    conn: &Connection,
    clock: &dyn Clock,
    input: &UpdateTaskInput<'_>,
) -> Result<UpdateTaskResult, TaskError> {
    let task_ref = input.local_id;
    if input.fix_of.is_some() || input.chain_depth.is_some() {
        return Err(TaskError::FixFieldsImmutable {
            task_id: task_ref.to_owned(),
        });
    }
    let sets = collect_field_sets(input)?;

    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let repo = TaskRepo::new(&tx);
    let task_id = repo
        .container_task_id(input.project_key, input.slug, input.local_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: task_ref.to_owned(),
        })?;
    let from = repo
        .status_of(input.project_key, &task_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: task_ref.to_owned(),
        })?;
    let from = parse_status(&from)?;
    if !EDITABLE_STATUSES.contains(&from) {
        return Err(TaskError::TaskLocked {
            task_id: task_ref.to_owned(),
            status: from.as_str().to_owned(),
        });
    }
    if sets.is_empty()
        && input.replace_depends_on.is_none()
        && input.add_depends_on.is_empty()
        && input.remove_depends_on.is_empty()
    {
        return Err(TaskError::DependencyContractInvalid {
            task_id: task_ref.to_owned(),
            detail: "update 为空：须带至少一个可改字段或依赖增删键".to_owned(),
        });
    }
    if input.replace_depends_on.is_some()
        && (!input.add_depends_on.is_empty() || !input.remove_depends_on.is_empty())
    {
        return Err(TaskError::DependencyContractInvalid {
            task_id: task_ref.to_owned(),
            detail: "依赖整体置换与增量增删互斥，单次调用只能二选一".to_owned(),
        });
    }
    for dep in &input.add_depends_on {
        if input.remove_depends_on.contains(dep) {
            return Err(TaskError::DependencyContractInvalid {
                task_id: task_ref.to_owned(),
                detail: format!("依赖 '{dep}' 同时出现在 add 与 remove"),
            });
        }
    }

    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);
    apply_field_sets(&tx, input, &sets, &task_id, &now)?;
    let add_ids = apply_dependency_changes(&tx, &repo, input, &task_id, &now)?;

    TaskRecordRepo::new(&tx, clock).append(&AuditAppend {
        task_id: &task_id,
        verb: "update",
        from_status: Some(from.as_str()),
        to_status: Some(from.as_str()),
        note: None,
        payload_json: None,
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::PluginTool,
        session_id: None,
    })?;

    let restored = if from == TaskStatus::Blocked && !add_ids.is_empty() {
        crate::fixchain::restore_blocked_waiter(&tx, clock, &task_id)?.is_some()
    } else {
        false
    };
    let status = if restored {
        TaskStatus::Pending.as_str().to_owned()
    } else {
        from.as_str().to_owned()
    };
    tx.commit()?;
    Ok(UpdateTaskResult {
        task_id,
        slug: input.slug.to_owned(),
        local_id: input.local_id.to_owned(),
        status,
        restored,
    })
}

/// 依赖变更二选一：整体置换（存活边保留原 origin）或增量增删。
/// remove 须是既有前置（不在即拒），改后成环即拒；
/// 事务内被拒由调用方事务回滚，效果等同零写入。
/// 返回本次净新增的前置 id，供受阻恢复判定使用。
fn apply_dependency_changes(
    conn: &Connection,
    repo: &TaskRepo<'_>,
    input: &UpdateTaskInput<'_>,
    task_id: &str,
    now: &str,
) -> Result<Vec<String>, TaskError> {
    match input.replace_depends_on {
        Some(ref replace) => apply_dependency_replacement(conn, repo, input, task_id, now, replace),
        None => apply_dependency_delta(conn, repo, input, task_id, now),
    }
}

fn apply_dependency_replacement(
    conn: &Connection,
    repo: &TaskRepo<'_>,
    input: &UpdateTaskInput<'_>,
    task_id: &str,
    now: &str,
    replace: &[&str],
) -> Result<Vec<String>, TaskError> {
    let existing = repo.edge_origins(task_id)?;
    let new_ids = replace
        .iter()
        .map(|&dep_local_id| resolve_local_id(repo, input, dep_local_id))
        .collect::<Result<Vec<_>, _>>()?;
    let added = new_ids
        .iter()
        .filter(|id| !existing.iter().any(|(prev, _)| prev == *id))
        .cloned()
        .collect::<Vec<_>>();
    repo.delete_edges(task_id)?;
    for dep_id in &new_ids {
        let origin = existing
            .iter()
            .find(|(prev, _)| prev == dep_id)
            .map_or("manual", |(_, origin)| origin.as_str());
        repo.insert_edge(task_id, dep_id, origin, now)?;
    }
    if !new_ids.is_empty()
        && let Some(path) = find_cycle(conn, task_id)?
    {
        return Err(TaskError::CycleDetected {
            task_id: input.local_id.to_owned(),
            path,
        });
    }
    Ok(added)
}

fn apply_dependency_delta(
    conn: &Connection,
    repo: &TaskRepo<'_>,
    input: &UpdateTaskInput<'_>,
    task_id: &str,
    now: &str,
) -> Result<Vec<String>, TaskError> {
    let mut add_ids = Vec::with_capacity(input.add_depends_on.len());
    for &dep_local_id in &input.add_depends_on {
        let dep_id = resolve_local_id(repo, input, dep_local_id)?;
        add_ids.push(dep_id);
    }
    for &dep_local_id in &input.remove_depends_on {
        let dep_id = resolve_local_id(repo, input, dep_local_id)?;
        let attached: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM task_edges WHERE task_id = ?1 AND prerequisite_id = ?2",
                params![task_id, dep_id],
                |row| row.get(0),
            )
            .optional()?;
        if attached.is_none() {
            return Err(TaskError::DependencyContractInvalid {
                task_id: input.local_id.to_owned(),
                detail: format!("remove 目标 '{dep_local_id}' 不在现有前置里"),
            });
        }
        conn.execute(
            "DELETE FROM task_edges WHERE task_id = ?1 AND prerequisite_id = ?2",
            params![task_id, dep_id],
        )?;
    }
    for dep_id in &add_ids {
        conn.execute(
            "INSERT OR IGNORE INTO task_edges (task_id, prerequisite_id, origin, created_at, updated_at)
             VALUES (?1, ?2, 'manual', ?3, ?3)",
            params![task_id, dep_id, now],
        )?;
    }
    if !add_ids.is_empty()
        && let Some(path) = find_cycle(conn, task_id)?
    {
        return Err(TaskError::CycleDetected {
            task_id: input.local_id.to_owned(),
            path,
        });
    }
    Ok(add_ids)
}

fn resolve_local_id(
    repo: &TaskRepo<'_>,
    input: &UpdateTaskInput<'_>,
    dep_local_id: &str,
) -> Result<String, TaskError> {
    repo.container_task_id(input.project_key, input.slug, dep_local_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: dep_local_id.to_owned(),
        })
}

fn collect_field_sets(
    input: &UpdateTaskInput<'_>,
) -> Result<Vec<(&'static str, String)>, TaskError> {
    let field = |code: &'static str, detail: String| TaskError::UpdateFieldInvalid {
        task_id: input.local_id.to_owned(),
        code,
        detail,
    };
    let mut sets = Vec::new();
    if let Some(title) = input.title {
        if title.trim().is_empty() {
            return Err(field("ERR_TOOL_ARGS_INVALID", "title 须非空".to_owned()));
        }
        sets.push(("title", title.to_owned()));
    }
    if let Some(brief) = input.brief {
        sets.push(("brief", brief.to_owned()));
    }
    if let Some(expert) = input.expert {
        if !is_expert_form(expert) {
            return Err(field(
                "ERR_EXPERT_INVALID",
                format!("expert '{expert}' 形制须为 ^[a-z][a-z0-9-]*$"),
            ));
        }
        sets.push(("expert", expert.to_owned()));
    }
    if let Some(priority) = input.priority {
        if !matches!(priority, "P0" | "P1" | "P2") {
            return Err(field(
                "ERR_TOOL_ARGS_INVALID",
                format!("priority '{priority}' 须为 P0 / P1 / P2"),
            ));
        }
        sets.push(("priority", priority.to_owned()));
    }
    if let Some(complexity) = input.complexity {
        if !matches!(complexity, "low" | "medium" | "high") {
            return Err(field(
                "ERR_TOOL_ARGS_INVALID",
                format!("complexity '{complexity}' 须为 low / medium / high"),
            ));
        }
        sets.push(("complexity", complexity.to_owned()));
    }
    if let Some(json) = input.acceptance_criteria_json {
        if !ac_json_is_valid(json) {
            return Err(field(
                "ERR_AC_REQUIRED",
                "acceptance_criteria 须是非空数组且无空白条目".to_owned(),
            ));
        }
        sets.push(("ac_json", json.to_owned()));
    }
    if let Some(json) = input.tiers_json {
        let Some(tiers) = parse_tiers(json) else {
            return Err(field(
                "ERR_TIERS_INVALID",
                "tiers 须是非空字符串数组且各值属六档词表".to_owned(),
            ));
        };
        if let Some(spec_tiers) = input.spec_tiers
            && tiers.iter().any(|tier| !spec_tiers.contains(tier))
        {
            return Err(field(
                "ERR_TIERS_NOT_IN_SPEC",
                format!(
                    "档位超出规格档位集 [{}]",
                    spec_tiers
                        .iter()
                        .map(|tier| tier.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
        sets.push(("tiers", json.to_owned()));
    }
    if let Some(json) = input.scope_json {
        if let Some(detail) = scope_issue(json) {
            return Err(field("ERR_SCOPE_INVALID", detail));
        }
        sets.push(("scope_json", json.to_owned()));
    }
    if let Some(json) = input.context_json {
        if let Some(detail) = context_issue(json) {
            return Err(field("ERR_CONTEXT_INVALID", detail));
        }
        sets.push(("context_json", json.to_owned()));
    }
    Ok(sets)
}

fn apply_field_sets(
    conn: &Connection,
    input: &UpdateTaskInput<'_>,
    sets: &[(&'static str, String)],
    task_id: &str,
    now: &str,
) -> Result<(), TaskError> {
    if sets.is_empty() {
        return Ok(());
    }
    let mut sql = String::from("UPDATE task_tasks SET ");
    let mut bind: Vec<&str> = Vec::with_capacity(sets.len() + 3);
    for (index, (column, value)) in sets.iter().enumerate() {
        if index > 0 {
            sql.push_str(", ");
        }
        let _ = write!(sql, "{column} = ?{}", index + 1);
        bind.push(value);
    }
    let _ = write!(sql, ", updated_at = ?{}", sets.len() + 1);
    bind.push(now);
    let _ = write!(
        sql,
        " WHERE id = ?{} AND project_key = ?{}",
        sets.len() + 2,
        sets.len() + 3
    );
    bind.push(task_id);
    bind.push(input.project_key);
    conn.execute(&sql, rusqlite::params_from_iter(bind.iter()))?;
    Ok(())
}

fn is_expert_form(expert: &str) -> bool {
    let mut chars = expert.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// 判据合格谓词（与 `add.rs` 同口径）：非空数组且无空白条目。
fn ac_json_is_valid(json: &str) -> bool {
    let Ok(items) = serde_json::from_str::<Vec<String>>(json) else {
        return false;
    };
    !items.is_empty() && items.iter().all(|item| !item.trim().is_empty())
}

fn parse_tiers(json: &str) -> Option<Vec<Tier>> {
    let values = serde_json::from_str::<Vec<serde_json::Value>>(json).ok()?;
    if values.is_empty() {
        return None;
    }
    values
        .iter()
        .map(|value| value.as_str().and_then(Tier::parse))
        .collect()
}

const SCOPE_KEYS: [&str; 3] = ["created", "modified", "removed"];

fn scope_issue(json: &str) -> Option<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Some("scope 须是对象".to_owned());
    };
    let Some(map) = value.as_object() else {
        return Some("scope 须是对象".to_owned());
    };
    if let Some(first) = map.keys().find(|key| !SCOPE_KEYS.contains(&key.as_str())) {
        return Some(format!("scope 含未知键 '{first}'"));
    }
    let mut seen_paths: HashSet<&str> = HashSet::new();
    for key in SCOPE_KEYS {
        let Some(entries) = map.get(key) else {
            continue;
        };
        let Some(list) = entries.as_array() else {
            return Some(format!("scope.{key} 须是字符串数组"));
        };
        for entry in list {
            let Some(path) = entry.as_str() else {
                return Some(format!("scope.{key} 含非字符串条目"));
            };
            if let Err(detail) = validate_scope_path(path) {
                return Some(format!("scope.{key} {detail}"));
            }
            if !seen_paths.insert(path) {
                return Some(format!("路径 '{path}' 跨列表重复"));
            }
        }
    }
    None
}

pub fn validate_scope_path(path: &str) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err("含空路径".to_owned());
    }
    if is_absolute_path(path) {
        return Err(format!("含绝对路径 '{path}'"));
    }
    if path.split(['/', '\\']).any(|segment| segment == "..") {
        return Err(format!("含越界路径段 '..' '{path}'"));
    }
    Ok(())
}

fn is_absolute_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.first().is_some_and(|&b| b == b'/' || b == b'\\')
        || (bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic())
}

fn context_issue(json: &str) -> Option<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Some("context 须是 JSON 对象".to_owned());
    };
    let Some(entries) = value.as_object() else {
        return Some("context 须是 JSON 对象".to_owned());
    };
    for (key, entry) in entries {
        if key.is_empty() {
            return Some("context 键为空".to_owned());
        }
        if entry.as_str().is_none() {
            return Some("context 含非字符串值".to_owned());
        }
    }
    None
}

/// 成环检测：从被改任务沿前置边深搜回到自身即环；回报路径为 local_id 序列
/// （起点与终点同为被改任务），库内不可解析的 id 原样落径。
fn find_cycle(conn: &Connection, start: &str) -> Result<Option<Vec<String>>, TaskError> {
    let mut stack = vec![(start.to_owned(), vec![start.to_owned()])];
    let mut visited: HashSet<String> = HashSet::new();
    while let Some((node, path)) = stack.pop() {
        for next in prerequisite_ids(conn, &node)? {
            if next == start {
                let mut cycle = Vec::with_capacity(path.len() + 1);
                for id in &path {
                    cycle.push(local_label(conn, id)?);
                }
                cycle.push(local_label(conn, start)?);
                return Ok(Some(cycle));
            }
            if visited.insert(next.clone()) {
                let mut next_path = path.clone();
                next_path.push(next.clone());
                stack.push((next, next_path));
            }
        }
    }
    Ok(None)
}

fn prerequisite_ids(conn: &Connection, task_id: &str) -> Result<Vec<String>, TaskError> {
    let mut statement =
        conn.prepare("SELECT prerequisite_id FROM task_edges WHERE task_id = ?1")?;
    let rows = statement.query_map(params![task_id], |row| row.get(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn local_label(conn: &Connection, task_id: &str) -> Result<String, TaskError> {
    Ok(TaskRepo::new(conn)
        .local_id_of(task_id)?
        .unwrap_or_else(|| task_id.to_owned()))
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScopeDelta {
    #[serde(default)]
    pub created: Vec<String>,
    #[serde(default)]
    pub modified: Vec<String>,
    #[serde(default)]
    pub removed: Vec<String>,
}

#[derive(Debug)]
pub struct ExpandScopeInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub local_id: &'a str,
    pub scope_add: &'a ScopeDelta,
    pub reason: &'a str,
    pub session_id: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandScopeOutcome {
    pub task_id: String,
    pub local_id: String,
    pub merged_scope_json: String,
    pub added_count: usize,
}

pub fn expand_scope_and_restore_in_tx(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ExpandScopeInput<'_>,
) -> Result<ExpandScopeOutcome, TaskError> {
    validate_scope_delta(input.local_id, input.scope_add)?;

    let repo = TaskRepo::new(conn);
    let task_id = repo
        .container_task_id(input.project_key, input.slug, input.local_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: input.local_id.to_owned(),
        })?;
    let from_raw = repo
        .status_of(input.project_key, &task_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: input.local_id.to_owned(),
        })?;
    let from = parse_status(&from_raw)?;
    if from != TaskStatus::Blocked {
        return Err(TaskError::TaskLocked {
            task_id: input.local_id.to_owned(),
            status: from.as_str().to_owned(),
        });
    }

    assert_expand_scope_transition()?;

    let existing_json: Option<String> = conn
        .query_row(
            "SELECT scope_json FROM task_tasks WHERE id = ?1 AND project_key = ?2",
            params![task_id, input.project_key],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let existing = match existing_json.as_deref().map(str::trim) {
        None | Some("" | "null") => ScopeDelta::default(),
        Some(raw) => serde_json::from_str::<ScopeDelta>(raw)
            .map_err(|err| scope_err(input.local_id, format!("既有 scope_json 解析失败: {err}")))?,
    };

    let (merged, added_count) = merge_scope_delta(input.local_id, &existing, input.scope_add)?;
    let merged_scope_json = serde_json::to_string(&merged)
        .map_err(|err| scope_err(input.local_id, format!("scope_json 序列化失败: {err}")))?;

    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);
    conn.execute(
        "UPDATE task_tasks SET scope_json = ?1, task_status = ?2, updated_at = ?3 WHERE id = ?4 AND project_key = ?5",
        params![
            merged_scope_json,
            TaskStatus::Pending.as_str(),
            now,
            task_id,
            input.project_key
        ],
    )?;

    TaskRecordRepo::new(conn, clock).append(&AuditAppend {
        task_id: &task_id,
        verb: "expand-scope",
        from_status: Some(TaskStatus::Blocked.as_str()),
        to_status: Some(TaskStatus::Pending.as_str()),
        note: (!input.reason.trim().is_empty()).then_some(input.reason),
        payload_json: Some(&merged_scope_json),
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::Core,
        session_id: input.session_id,
    })?;

    Ok(ExpandScopeOutcome {
        task_id,
        local_id: input.local_id.to_owned(),
        merged_scope_json,
        added_count,
    })
}

fn scope_err(local_id: &str, detail: impl Into<String>) -> TaskError {
    TaskError::UpdateFieldInvalid {
        task_id: local_id.to_owned(),
        code: "ERR_SCOPE_INVALID",
        detail: detail.into(),
    }
}

fn assert_expand_scope_transition() -> Result<(), TaskError> {
    if !machines()
        .program()
        .can_transition(TaskStatus::Blocked, TaskStatus::Pending)
    {
        return Err(TaskError::InvalidTransition {
            from: TaskStatus::Blocked.as_str().to_owned(),
            to: TaskStatus::Pending.as_str().to_owned(),
            face: "program",
        });
    }
    if !machines().is_action_allowed(
        TaskStatus::Blocked,
        TaskStatus::Pending,
        TaskAction::UnblockTask,
    ) {
        return Err(TaskError::ActionNotAllowed {
            action: TaskAction::UnblockTask.as_str().to_owned(),
            from: TaskStatus::Blocked.as_str().to_owned(),
            to: TaskStatus::Pending.as_str().to_owned(),
        });
    }
    Ok(())
}

fn validate_scope_delta(local_id: &str, delta: &ScopeDelta) -> Result<(), TaskError> {
    if delta.created.is_empty() && delta.modified.is_empty() && delta.removed.is_empty() {
        return Err(scope_err(local_id, "scope_add 须至少包含一条路径"));
    }
    let mut seen: HashMap<&str, &str> = HashMap::new();
    for (key, list) in [
        ("created", &delta.created),
        ("modified", &delta.modified),
        ("removed", &delta.removed),
    ] {
        for path in list {
            validate_scope_path(path)
                .map_err(|detail| scope_err(local_id, format!("scope_add.{key} {detail}")))?;
            if let Some(&prev_key) = seen.get(path.as_str())
                && prev_key != key
            {
                return Err(scope_err(
                    local_id,
                    format!("路径 '{path}' 在 scope_add 跨数组重复 ({prev_key} / {key})"),
                ));
            }
            seen.insert(path.as_str(), key);
        }
    }
    Ok(())
}

fn merge_scope_delta(
    local_id: &str,
    existing: &ScopeDelta,
    delta: &ScopeDelta,
) -> Result<(ScopeDelta, usize), TaskError> {
    let mut existing_map: HashMap<&str, &str> = HashMap::new();
    for (key, list) in [
        ("created", &existing.created),
        ("modified", &existing.modified),
        ("removed", &existing.removed),
    ] {
        for path in list {
            existing_map.insert(path.as_str(), key);
        }
    }
    for (key, list) in [
        ("created", &delta.created),
        ("modified", &delta.modified),
        ("removed", &delta.removed),
    ] {
        for path in list {
            if let Some(&prev_key) = existing_map.get(path.as_str())
                && prev_key != key
            {
                return Err(scope_err(
                    local_id,
                    format!("路径 '{path}' 与既有 scope.{prev_key} 跨数组冲突"),
                ));
            }
        }
    }

    let (created, added_created) = merge_scope_array(&existing.created, &delta.created);
    let (modified, added_modified) = merge_scope_array(&existing.modified, &delta.modified);
    let (removed, added_removed) = merge_scope_array(&existing.removed, &delta.removed);
    Ok((
        ScopeDelta {
            created,
            modified,
            removed,
        },
        added_created + added_modified + added_removed,
    ))
}

fn merge_scope_array(existing: &[String], additions: &[String]) -> (Vec<String>, usize) {
    let mut merged = Vec::with_capacity(existing.len() + additions.len());
    let mut seen = HashSet::with_capacity(existing.len() + additions.len());
    for path in existing {
        if seen.insert(path.clone()) {
            merged.push(path.clone());
        }
    }
    let mut added = 0;
    for path in additions {
        if seen.insert(path.clone()) {
            merged.push(path.clone());
            added += 1;
        }
    }
    (merged, added)
}
