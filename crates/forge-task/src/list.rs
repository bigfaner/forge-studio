//! 任务域读面·列表族：list_tasks（状态与关键词过滤、active/created 排序、副行水化）与
//! task_settlements（容器结算记录读面）。行为正本：dsh-forge@91a4736d
//! `host/domain/tasks/list.ts`；双语状态标签键随 lib-api 词表层分批，本切片按原始码过滤。

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use rusqlite::{Connection, params, params_from_iter};
use serde_json::Value;

use crate::errors::TaskError;
use crate::machines::TaskStatus;
use crate::query::{
    PrerequisiteSummary, TASK_COLUMNS, TaskStorageRow, parse_status, read_task_row, task_type_label,
};

/// active 排序活跃度权重（in_progress → blocked → interrupted → pending → suspended →
/// skipped → rejected → completed），照 dsh `ACTIVE_STATUS_WEIGHT`。
const fn active_status_weight(status: TaskStatus) -> u8 {
    match status {
        TaskStatus::InProgress => 0,
        TaskStatus::Blocked => 1,
        TaskStatus::Interrupted => 2,
        TaskStatus::Pending => 3,
        TaskStatus::Suspended => 4,
        TaskStatus::Skipped => 5,
        TaskStatus::Rejected => 6,
        TaskStatus::Completed => 7,
    }
}

/// 列表扫描 SQL（EQP 锚：project_key + slug 前缀命中 idx_task_tasks_container）。
/// 占位参数序：project_key、slug（scoped 时）、status_filter 逐项。
#[must_use]
pub fn task_rows_sql(slug_scoped: bool, status_filter_len: usize) -> String {
    let mut clauses = vec!["t.project_key = ?1".to_owned()];
    let mut next = 2;
    if slug_scoped {
        clauses.push(format!("t.slug = ?{next}"));
        next += 1;
    }
    if status_filter_len > 0 {
        let placeholders: Vec<String> = (next..next + status_filter_len)
            .map(|index| format!("?{index}"))
            .collect();
        clauses.push(format!("t.task_status IN ({})", placeholders.join(", ")));
    }
    format!(
        "SELECT {TASK_COLUMNS} FROM task_tasks t WHERE {}",
        clauses.join(" AND ")
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSort {
    Active,
    Created,
}

#[derive(Debug)]
pub struct ListTasksInput<'a> {
    pub project_key: &'a str,
    pub slug: Option<&'a str>,
    pub status_filter: &'a [TaskStatus],
    pub search: Option<&'a str>,
    pub sort: ListSort,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRefLite {
    pub slug: String,
    pub local_id: String,
}

#[derive(Debug, Clone)]
pub struct TaskCard {
    pub task_id: String,
    pub slug: String,
    pub local_id: String,
    pub title: String,
    pub task_type: String,
    pub task_status: TaskStatus,
    pub priority: Option<String>,
    pub actual_duration_ms: Option<i64>,
    pub prerequisites: Vec<PrerequisiteSummary>,
    pub session_count: u64,
    pub source_task: Option<TaskRefLite>,
    pub container_slug: String,
}

/// search 匹配键集（标题/自然键/复合键 + 类型标签位/状态原始码）。
fn task_search_keys(row: &TaskStorageRow) -> Vec<String> {
    vec![
        row.title.clone(),
        row.slug.clone(),
        row.local_id.clone(),
        format!("{}/{}", row.slug, row.local_id),
        task_type_label(row),
        row.task_status.clone(),
    ]
}

fn matches_search(search: Option<&str>, row: &TaskStorageRow) -> bool {
    let Some(search) = search else {
        return true;
    };
    let needle = search.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    task_search_keys(row)
        .iter()
        .any(|key| key.to_lowercase().contains(&needle))
}

fn created_desc_then_id(a: &TaskStorageRow, b: &TaskStorageRow) -> std::cmp::Ordering {
    b.created_at
        .cmp(&a.created_at)
        .then_with(|| a.id.cmp(&b.id))
}

pub(crate) fn sort_rows(mut rows: Vec<TaskStorageRow>, sort: ListSort) -> Vec<TaskStorageRow> {
    rows.sort_by(|a, b| match sort {
        ListSort::Created => created_desc_then_id(a, b),
        ListSort::Active => {
            let (wa, wb) = (
                parse_status(&a.task_status).map(active_status_weight),
                parse_status(&b.task_status).map(active_status_weight),
            );
            match (wa, wb) {
                (Ok(wa), Ok(wb)) => wa.cmp(&wb).then_with(|| created_desc_then_id(a, b)),
                _ => created_desc_then_id(a, b),
            }
        }
    });
    rows
}

fn parse_timestamp(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|instant| instant.with_timezone(&Utc))
}

/// 首 claim → 末 submit 时差（毫秒；记录缺时间/时差 ≤ 0 → 缺席）。
fn duration_ms(first_claim: &str, last_submit: &str) -> Option<i64> {
    let first = parse_timestamp(first_claim)?;
    let last = parse_timestamp(last_submit)?;
    let ms = (last - first).num_milliseconds();
    (ms > 0).then_some(ms)
}

fn in_clause_params(ids: &[&str]) -> String {
    ids.iter()
        .enumerate()
        .map(|(index, _)| format!("?{}", index + 1))
        .collect::<Vec<_>>()
        .join(", ")
}

fn duration_ms_by_task(conn: &Connection, ids: &[&str]) -> Result<HashMap<String, i64>, TaskError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT task_id, \
           MIN(CASE WHEN verb = 'claim' THEN created_at END) AS first_claim, \
           MAX(CASE WHEN verb = 'submit' THEN created_at END) AS last_submit \
         FROM task_records WHERE verb IN ('claim', 'submit') AND task_id IN ({}) \
         GROUP BY task_id",
        in_clause_params(ids)
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(ids.iter()), |row| {
        let task_id: String = row.get(0)?;
        let first: Option<String> = row.get(1)?;
        let last: Option<String> = row.get(2)?;
        let duration = first
            .zip(last)
            .and_then(|(first, last)| duration_ms(&first, &last));
        Ok((task_id, duration))
    })?;
    Ok(rows
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter_map(|(task_id, duration)| duration.map(|ms| (task_id, ms)))
        .collect())
}

fn summaries_by_task(
    conn: &Connection,
    edge_column: &str,
    ids: &[&str],
) -> Result<HashMap<String, Vec<PrerequisiteSummary>>, TaskError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT e.task_id, t.slug, t.local_id, t.task_status \
         FROM task_edges e JOIN task_tasks t ON t.id = e.{edge_column} \
         WHERE e.task_id IN ({}) ORDER BY e.task_id, t.slug, t.local_id",
        in_clause_params(ids)
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(ids.iter()), |row| {
        Ok((
            row.get::<_, String>(0)?,
            PrerequisiteSummary {
                slug: row.get(1)?,
                local_id: row.get(2)?,
                task_status: row.get(3)?,
            },
        ))
    })?;
    let mut map: HashMap<String, Vec<PrerequisiteSummary>> = HashMap::new();
    for (task_id, summary) in rows.collect::<Result<Vec<_>, _>>()? {
        map.entry(task_id).or_default().push(summary);
    }
    Ok(map)
}

/// 卡片副行水化（耗时 / 前置摘要 / 挂接计数双源 UNION 去重 / fix 源自然键），行序保持。
pub(crate) fn hydrate_task_cards(
    conn: &Connection,
    rows: &[TaskStorageRow],
) -> Result<Vec<TaskCard>, TaskError> {
    let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    let durations = duration_ms_by_task(conn, &ids)?;
    let prerequisites = summaries_by_task(conn, "prerequisite_id", &ids)?;
    let session_counts = session_counts_by_task(conn, &ids)?;
    let source_refs = source_refs(conn, rows)?;

    Ok(rows
        .iter()
        .map(|row| {
            let status = parse_status(&row.task_status);
            let completed = matches!(status, Ok(TaskStatus::Completed));
            TaskCard {
                task_id: row.id.clone(),
                slug: row.slug.clone(),
                local_id: row.local_id.clone(),
                title: row.title.clone(),
                task_type: task_type_label(row),
                task_status: status.unwrap_or(TaskStatus::Pending),
                priority: row.priority.clone(),
                actual_duration_ms: if completed {
                    durations.get(&row.id).copied()
                } else {
                    None
                },
                prerequisites: prerequisites.get(&row.id).cloned().unwrap_or_default(),
                session_count: session_counts.get(&row.id).copied().unwrap_or(0),
                source_task: row
                    .fix_of_task_id
                    .as_ref()
                    .and_then(|id| source_refs.get(id).cloned()),
                container_slug: row.slug.clone(),
            }
        })
        .collect())
}

fn session_counts_by_task(
    conn: &Connection,
    ids: &[&str],
) -> Result<HashMap<String, u64>, TaskError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT task_id, COUNT(*) AS n FROM ( \
           SELECT task_id, session_id FROM task_session_links WHERE task_id IN ({ids}) \
           UNION \
           SELECT task_id, session_id FROM task_records WHERE task_id IN ({ids}) \
             AND session_id IS NOT NULL \
         ) GROUP BY task_id",
        ids = in_clause_params(ids)
    );
    count_pairs(conn, &sql, ids)
}

fn source_refs(
    conn: &Connection,
    rows: &[TaskStorageRow],
) -> Result<HashMap<String, TaskRefLite>, TaskError> {
    let source_ids: Vec<&str> = rows
        .iter()
        .filter_map(|row| row.fix_of_task_id.as_deref())
        .collect();
    if source_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT id, slug, local_id FROM task_tasks WHERE id IN ({})",
        in_clause_params(&source_ids)
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(source_ids.iter()), |row| {
        Ok((
            row.get::<_, String>(0)?,
            TaskRefLite {
                slug: row.get(1)?,
                local_id: row.get(2)?,
            },
        ))
    })?;
    Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
}

fn count_pairs(
    conn: &Connection,
    sql: &str,
    ids: &[&str],
) -> Result<HashMap<String, u64>, TaskError> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map(params_from_iter(ids.iter()), |row| {
        Ok((
            row.get::<_, String>(0)?,
            u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
        ))
    })?;
    Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
}

/// 容器作用域八态分布 SQL（EQP 锚：project_key + slug 命中 idx_task_tasks_container）。
#[must_use]
pub fn stats_rows_sql(slug_scoped: bool) -> String {
    let scope = if slug_scoped { " AND slug = ?2" } else { "" };
    format!(
        "SELECT task_status, COUNT(*) AS n FROM task_tasks WHERE project_key = ?1{scope} GROUP BY task_status"
    )
}

/// unmetPending 计数 SQL（pending 且存在未终态前置——EXISTS 半连接；口径照 dsh
/// `countUnmetPending@91a4736d list.ts`）。
#[must_use]
pub fn unmet_pending_sql(slug_scoped: bool) -> String {
    let scope = if slug_scoped { " AND t.slug = ?2" } else { "" };
    format!(
        "SELECT COUNT(*) AS n FROM task_tasks t \
         WHERE t.project_key = ?1 AND t.task_status = 'pending'{scope} \
           AND EXISTS ( \
             SELECT 1 FROM task_edges e JOIN task_tasks p ON p.id = e.prerequisite_id \
             WHERE e.task_id = t.id AND p.task_status NOT IN ('completed', 'skipped'))"
    )
}

#[derive(Debug, Clone, Copy)]
pub struct TaskStatsInput<'a> {
    pub project_key: &'a str,
    pub slug: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskStats {
    pub total: u64,
    pub by_status: BTreeMap<String, u64>,
    pub unmet_pending: u64,
}

/// 统计读面：总数 + 八态分布（零计数态含 0 键）+ 未满足前置的待领取数（裁决 20：
/// 响应面其余部分随调度 spec 分期加，任务域不含调度查询）。
pub fn task_stats(conn: &Connection, input: &TaskStatsInput<'_>) -> Result<TaskStats, TaskError> {
    let mut by_status: BTreeMap<String, u64> = TaskStatus::all()
        .into_iter()
        .map(|status| (status.as_str().to_owned(), 0))
        .collect();
    let mut total = 0_u64;

    let sql = stats_rows_sql(input.slug.is_some());
    let mut bind: Vec<&str> = vec![input.project_key];
    if let Some(slug) = input.slug {
        bind.push(slug);
    }
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(bind.iter()), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    for (status, count) in rows.collect::<Result<Vec<_>, _>>()? {
        *by_status.entry(status).or_insert(0) += u64::try_from(count).unwrap_or(0);
        total += u64::try_from(count).unwrap_or(0);
    }

    let sql = unmet_pending_sql(input.slug.is_some());
    let unmet_pending: i64 =
        conn.query_row(&sql, params_from_iter(bind.iter()), |row| row.get(0))?;
    Ok(TaskStats {
        total,
        by_status,
        unmet_pending: u64::try_from(unmet_pending).unwrap_or(0),
    })
}

/// 列表：状态与关键词过滤 + 排序 + 副行水化。
pub fn list_tasks(
    conn: &Connection,
    input: &ListTasksInput<'_>,
) -> Result<Vec<TaskCard>, TaskError> {
    let sql = task_rows_sql(input.slug.is_some(), input.status_filter.len());
    let mut bind: Vec<String> = vec![input.project_key.to_owned()];
    if let Some(slug) = input.slug {
        bind.push(slug.to_owned());
    }
    for status in input.status_filter {
        bind.push(status.as_str().to_owned());
    }
    let mut statement = conn.prepare(&sql)?;
    let rows: Vec<TaskStorageRow> = statement
        .query_map(params_from_iter(bind.iter()), read_task_row)?
        .collect::<Result<_, _>>()?;
    let matched: Vec<_> = rows
        .into_iter()
        .filter(|row| matches_search(input.search, row))
        .collect();
    hydrate_task_cards(conn, &sort_rows(matched, input.sort))
}

#[derive(Debug, Clone)]
pub struct ContainerSettlementRow {
    pub slug: String,
    pub local_id: String,
    pub task_type: String,
    pub fix_derived: bool,
    pub commit_hashes: Vec<String>,
    pub evidence_debt_count: u64,
    pub key_decisions: Vec<String>,
    pub notes: Option<String>,
}

/// evidence_json → 欠账计数位（顶层 evidenceDebt 或 fields.evidenceDebt 在场即计 1；
/// 畸形负载计 0——降级不炸读面）。
fn evidence_debt_count(raw: Option<&str>) -> u64 {
    let Some(raw) = raw else {
        return 0;
    };
    serde_json::from_str::<Value>(raw)
        .ok()
        .map_or(0, |evidence| {
            let debt = evidence.get("evidenceDebt").or_else(|| {
                evidence
                    .get("fields")
                    .and_then(|fields| fields.get("evidenceDebt"))
            });
            u64::from(debt.is_some())
        })
}

/// evidence_json fields → 结算关键决策与补充说明（keyDecisions/notes；畸形负载按空值
/// 收敛——降级不炸读面）。key_decisions 跨结算行按提交序拼接，notes 取最后非空一行。
fn decision_notes_of(raw: Option<&str>) -> (Vec<String>, Option<String>) {
    let Some(raw) = raw else {
        return (Vec::new(), None);
    };
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return (Vec::new(), None);
    };
    let fields = value.get("fields");
    let decisions = fields
        .and_then(|fields| fields.get("keyDecisions"))
        .and_then(Value::as_array)
        .map_or(Vec::new(), |items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        });
    let notes = fields
        .and_then(|fields| fields.get("notes"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    (decisions, notes)
}

/// 结算记录读面：容器 completed 任务按 task_settlements 各行列出（success 结算 commit 去重；
/// 欠账计数；fix 派生判别 = fix_of_task_id），任务序按创建序。
pub fn task_settlements(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<Vec<ContainerSettlementRow>, TaskError> {
    let mut statement = conn.prepare(
        "SELECT t.slug, t.local_id, t.task_type, t.expert, t.fix_of_task_id, \
           s.commit_hash, s.evidence_json \
         FROM task_tasks t LEFT JOIN task_settlements s ON s.task_id = t.id AND s.result = 'success' \
         WHERE t.project_key = ?1 AND t.slug = ?2 AND t.task_status = 'completed' \
         ORDER BY t.created_at, t.id, s.created_at, s.seq",
    )?;
    let rows = statement.query_map(params![project_key, slug], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, Option<String>>(6)?,
        ))
    })?;

    let mut order: Vec<String> = Vec::new();
    let mut by_local_id: HashMap<String, ContainerSettlementRow> = HashMap::new();
    for (slug, local_id, task_type, expert, fix_of, commit_hash, evidence_json) in
        rows.collect::<Result<Vec<_>, _>>()?
    {
        let entry = by_local_id.entry(local_id.clone()).or_insert_with(|| {
            order.push(local_id.clone());
            ContainerSettlementRow {
                slug,
                task_type: match expert.as_deref() {
                    Some(expert) if !expert.is_empty() => expert.to_owned(),
                    _ => task_type,
                },
                fix_derived: fix_of.is_some(),
                commit_hashes: Vec::new(),
                evidence_debt_count: 0,
                key_decisions: Vec::new(),
                notes: None,
                local_id,
            }
        });
        if let Some(commit_hash) = commit_hash
            .filter(|hash| !hash.is_empty())
            .filter(|hash| !entry.commit_hashes.contains(hash))
        {
            entry.commit_hashes.push(commit_hash);
        }
        entry.evidence_debt_count += evidence_debt_count(evidence_json.as_deref());
        let (row_decisions, row_notes) = decision_notes_of(evidence_json.as_deref());
        entry.key_decisions.extend(row_decisions);
        if row_notes.is_some() {
            entry.notes = row_notes;
        }
    }
    Ok(order
        .into_iter()
        .filter_map(|local_id| by_local_id.remove(&local_id))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::decision_notes_of;

    #[test]
    fn decision_notes_reads_fields_payload() {
        let raw = r#"{"summary":"done","fields":{"keyDecisions":["决策一","决策二"],"notes":"补充说明"}}"#;
        let (decisions, notes) = decision_notes_of(Some(raw));
        assert_eq!(decisions, vec!["决策一".to_owned(), "决策二".to_owned()]);
        assert_eq!(notes.as_deref(), Some("补充说明"));
    }

    #[test]
    fn decision_notes_converges_missing_and_malformed_payloads_to_empty() {
        assert_eq!(decision_notes_of(None), (Vec::new(), None));
        assert_eq!(decision_notes_of(Some("")), (Vec::new(), None));
        assert_eq!(decision_notes_of(Some("不是 JSON")), (Vec::new(), None));
        assert_eq!(
            decision_notes_of(Some(r#"{"summary":"旧格式无 fields"}"#)),
            (Vec::new(), None)
        );
    }
}
