//! UI 面读模型门面（spec G5）：trait 十四方法，每方法一次调用装配一个区块。
//! `SqliteStudioReader` 为生产组合根：独立只读连接池（不与写事务共用 SharedConn），
//! 页面经构造参数注入 `Arc<dyn StudioReader>`。

pub mod ac_projection;
pub mod attempts;
pub mod bugs;
pub mod milestone;
pub mod overview;
pub mod roadmap;
pub mod schedule;
pub mod shell;
pub mod spec_cards;
pub mod spec_detail;
pub mod task_detail;
pub mod tree;
pub mod types;
pub mod workers;

pub use crate::schedule::ScheduleCloseKind;
pub use forge_project::{BugListPage, BugStats, GetBugResponse};
pub use types::{
    AcEvidence, AcNode, AcTaskRef, AttemptPage, AttemptPageInput, AttemptRow, BugCard, BugIdInput,
    BugSort, BugStatsInput, CheckpointMetrics, CheckpointSnapshot, ClosedScheduleSummary, DocRef,
    GoalNode, HistoryRow, Inspector, ListBugsInput, MilestoneHead, MilestoneModuleAc,
    MilestoneNode, MilestoneView, MilestoneViewInput, MilestoneXray, ModuleAc, OpenScheduleView,
    OverviewInput, OverviewSummary, PageCursor, PageCursorScope, ProjectInput, ProjectPaths,
    ProjectScheduleView, ProjectStatus, ProjectTree, ProjectTreeInput, ReadError, RoadmapHead,
    RoadmapNode, RoadmapXray, RoadmapXrayInput, SchedulableSpecRow, ScheduleNodeView,
    SettlementCard, ShellStatus, ShellStatusInput, SpecCard, SpecCardPage, SpecCardsInput,
    SpecDetailCard, SpecDetailHead, SpecDetailInput, SpecKpi, SpecNode, SpecProgress, SpecXray,
    StudioReadInput, TaskCard, TaskDetailCard, TaskDetailCardInput, TaskXray, TraceEvent,
    WorkerCard, WorkerDetail, WorkerDetailInput, XrayCounts, parse_input,
};

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use forge_spec::service::AwaitingItem;
use rusqlite::{Connection, params, params_from_iter};

/// 工人槽位上限：与 forge-ui `SHELL_SLOT_CAPACITY` 同值的内核侧单源。
pub const WORKER_SLOT_CAPACITY: u64 = 4;

/// 区块 Bug 卡首页条数（spec_detail / milestone 的「首页」口径）。
pub const BUG_FIRST_PAGE: u64 = 20;

pub trait StudioReader {
    fn shell_status(&self, input: &ShellStatusInput) -> Result<ShellStatus, ReadError>;
    fn overview_summary(&self, input: &OverviewInput) -> Result<OverviewSummary, ReadError>;
    fn spec_cards(&self, input: &SpecCardsInput) -> Result<SpecCardPage, ReadError>;
    fn project_tree(&self, input: &ProjectTreeInput) -> Result<ProjectTree, ReadError>;
    fn roadmap_xray(&self, input: &RoadmapXrayInput) -> Result<RoadmapXray, ReadError>;
    fn milestone_view(&self, input: &MilestoneViewInput) -> Result<MilestoneView, ReadError>;
    fn spec_detail_card(&self, input: &SpecDetailInput) -> Result<SpecDetailCard, ReadError>;
    fn task_detail_card(&self, input: &TaskDetailCardInput) -> Result<TaskDetailCard, ReadError>;
    fn active_workers(&self, input: &ProjectInput) -> Result<Vec<WorkerCard>, ReadError>;
    fn worker_detail(&self, input: &WorkerDetailInput) -> Result<WorkerDetail, ReadError>;
    fn list_attempts(&self, input: &AttemptPageInput) -> Result<AttemptPage, ReadError>;
    fn bug_stats(&self, input: &BugStatsInput) -> Result<BugStats, ReadError>;
    fn bug_list(&self, input: &ListBugsInput) -> Result<BugListPage, ReadError>;
    fn bug_detail(&self, input: &BugIdInput) -> Result<GetBugResponse, ReadError>;
    fn project_paths(&self, _input: &ProjectInput) -> Result<Option<ProjectPaths>, ReadError> {
        Ok(None)
    }
    fn project_schedule(&self, _input: &ProjectInput) -> Result<ProjectScheduleView, ReadError> {
        Ok(ProjectScheduleView::default())
    }
    fn schedulable_specs(
        &self,
        _input: &ProjectInput,
    ) -> Result<Vec<SchedulableSpecRow>, ReadError> {
        Ok(Vec::new())
    }
    fn data_version(&self) -> Result<i64, ReadError> {
        Ok(0)
    }
    fn page_cursor(&self, _scope: &PageCursorScope) -> Result<PageCursor, ReadError> {
        Ok(PageCursor::default())
    }
}

pub struct SqliteStudioReader {
    db_path: PathBuf,
    pool: Mutex<Vec<forge_db::SharedConn>>,
    watch_conn: Mutex<Option<forge_db::SharedConn>>,
    max_connections: usize,
}

impl std::fmt::Debug for SqliteStudioReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteStudioReader")
            .field("db_path", &self.db_path)
            .finish_non_exhaustive()
    }
}

impl SqliteStudioReader {
    #[must_use]
    pub fn new(db_path: impl Into<PathBuf>) -> Self {
        Self {
            db_path: db_path.into(),
            pool: Mutex::new(Vec::new()),
            watch_conn: Mutex::new(None),
            max_connections: 4,
        }
    }

    fn open_readonly_conn(&self) -> Result<forge_db::SharedConn, ReadError> {
        let raw =
            forge_db::open_readonly(&self.db_path).map_err(|error| ReadError::InvalidField {
                on: "db_path",
                detail: error.to_string(),
            })?;
        let conn: forge_db::SharedConn = Arc::new(Mutex::new(raw));
        lock_conn(&conn)?.busy_timeout(Duration::from_millis(forge_db::BUSY_TIMEOUT_MS))?;
        Ok(conn)
    }

    fn with_watch_conn<T>(
        &self,
        read: impl FnOnce(&Connection) -> Result<T, ReadError>,
    ) -> Result<T, ReadError> {
        let conn = {
            let mut slot = self.watch_conn.lock().map_err(|_| poisoned_conn())?;
            if let Some(existing) = slot.as_ref() {
                Arc::clone(existing)
            } else {
                let opened = self.open_readonly_conn()?;
                *slot = Some(Arc::clone(&opened));
                opened
            }
        };
        let guard = lock_conn(&conn)?;
        read(&guard)
    }

    fn with_conn<T>(
        &self,
        read: impl FnOnce(&Connection) -> Result<T, ReadError>,
    ) -> Result<T, ReadError> {
        let conn = self.acquire()?;
        let guard = lock_conn(&conn)?;
        let outcome = read(&guard);
        drop(guard);
        self.release(conn);
        outcome
    }

    fn acquire(&self) -> Result<forge_db::SharedConn, ReadError> {
        if let Some(conn) = self.pop_pooled()? {
            return Ok(conn);
        }
        self.open_readonly_conn()
    }

    fn pop_pooled(&self) -> Result<Option<forge_db::SharedConn>, ReadError> {
        self.pool
            .lock()
            .map(|mut guard| guard.pop())
            .map_err(|_| poisoned_conn())
    }

    fn release(&self, conn: forge_db::SharedConn) {
        if let Ok(mut pool) = self.pool.lock()
            && pool.len() < self.max_connections
        {
            pool.push(conn);
        }
    }
}

impl StudioReader for SqliteStudioReader {
    fn shell_status(&self, input: &ShellStatusInput) -> Result<ShellStatus, ReadError> {
        self.with_conn(|conn| shell::shell_status(conn, &input.project_keys))
    }

    fn overview_summary(&self, input: &OverviewInput) -> Result<OverviewSummary, ReadError> {
        self.with_conn(|conn| overview::overview_summary(conn, &input.project_key))
    }

    fn spec_cards(&self, input: &SpecCardsInput) -> Result<SpecCardPage, ReadError> {
        self.with_conn(|conn| {
            spec_cards::spec_cards(
                conn,
                &input.project_key,
                input.milestone_id.as_deref(),
                input.offset,
                input.limit,
            )
        })
    }

    fn project_tree(&self, input: &ProjectTreeInput) -> Result<ProjectTree, ReadError> {
        self.with_conn(|conn| tree::project_tree(conn, &input.project_key))
    }

    fn roadmap_xray(&self, input: &RoadmapXrayInput) -> Result<RoadmapXray, ReadError> {
        self.with_conn(|conn| roadmap::roadmap_xray(conn, &input.roadmap_slug))
    }

    fn milestone_view(&self, input: &MilestoneViewInput) -> Result<MilestoneView, ReadError> {
        self.with_conn(|conn| milestone::milestone_view(conn, &input.milestone_id))
    }

    fn spec_detail_card(&self, input: &SpecDetailInput) -> Result<SpecDetailCard, ReadError> {
        self.with_conn(|conn| spec_detail::spec_detail_card(conn, &input.slug))
    }

    fn task_detail_card(&self, input: &TaskDetailCardInput) -> Result<TaskDetailCard, ReadError> {
        self.with_conn(|conn| task_detail::task_detail_card(conn, input))
    }

    fn active_workers(&self, input: &ProjectInput) -> Result<Vec<WorkerCard>, ReadError> {
        self.with_conn(|conn| workers::active_workers(conn, &input.project_key))
    }

    fn worker_detail(&self, input: &WorkerDetailInput) -> Result<WorkerDetail, ReadError> {
        self.with_conn(|conn| workers::worker_detail(conn, &input.session_id))
    }

    fn list_attempts(&self, input: &AttemptPageInput) -> Result<AttemptPage, ReadError> {
        self.with_conn(|conn| {
            attempts::list_attempts(conn, &input.project_key, input.offset, input.limit)
        })
    }

    fn bug_stats(&self, input: &BugStatsInput) -> Result<BugStats, ReadError> {
        self.with_conn(|conn| bugs::bug_stats(conn, input))
    }

    fn bug_list(&self, input: &ListBugsInput) -> Result<BugListPage, ReadError> {
        self.with_conn(|conn| bugs::bug_list(conn, input))
    }

    fn bug_detail(&self, input: &BugIdInput) -> Result<GetBugResponse, ReadError> {
        self.with_conn(|conn| bugs::bug_detail(conn, input))
    }

    fn project_paths(&self, input: &ProjectInput) -> Result<Option<ProjectPaths>, ReadError> {
        self.with_conn(|conn| Ok(forge_project::project_paths(conn, &input.project_key)?))
    }

    fn project_schedule(&self, input: &ProjectInput) -> Result<ProjectScheduleView, ReadError> {
        self.with_conn(|conn| schedule::project_schedule(conn, &input.project_key))
    }

    fn schedulable_specs(
        &self,
        input: &ProjectInput,
    ) -> Result<Vec<SchedulableSpecRow>, ReadError> {
        self.with_conn(|conn| schedule::schedulable_specs(conn, &input.project_key))
    }

    fn data_version(&self) -> Result<i64, ReadError> {
        self.with_watch_conn(|conn| {
            let version: i64 = conn.query_row("PRAGMA data_version", [], |row| row.get(0))?;
            Ok(version)
        })
    }

    fn page_cursor(&self, scope: &PageCursorScope) -> Result<PageCursor, ReadError> {
        self.with_conn(|conn| query_page_cursor(conn, scope))
    }
}

fn query_page_cursor(conn: &Connection, scope: &PageCursorScope) -> Result<PageCursor, ReadError> {
    let (primary, secondary): (String, i64) = match scope {
        PageCursorScope::Overview { project_key } => conn.query_row(
            "SELECT
                COALESCE((SELECT MAX(updated_at) FROM spec_specs WHERE project_key = ?1), '')
                || '|' ||
                COALESCE((SELECT MAX(updated_at) FROM task_tasks WHERE project_key = ?1), '')
                || '|' ||
                COALESCE((SELECT MAX(updated_at) FROM project_bugs WHERE project_key = ?1), ''),
                COALESCE((SELECT MAX(seq) FROM dispatch_events WHERE project_key = ?1), 0)",
            params![project_key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?,
        PageCursorScope::SpecDetail { project_key, slug } => conn.query_row(
            "SELECT
                COALESCE((SELECT updated_at || ':' || spec_status FROM spec_specs WHERE project_key = ?1 AND slug = ?2), '')
                || '|' ||
                COALESCE((SELECT COUNT(*) || ':' || COALESCE(MAX(updated_at), '') FROM task_tasks WHERE project_key = ?1 AND slug = ?2), '')
                || '|' ||
                COALESCE((SELECT COUNT(*) FROM spec_acs a JOIN spec_goals g ON a.goal_id = g.id JOIN spec_specs s ON g.spec_id = s.id WHERE s.project_key = ?1 AND s.slug = ?2), 0),
                COALESCE((SELECT MAX(seq) FROM dispatch_events WHERE project_key = ?1 AND slug = ?2), 0)",
            params![project_key, slug],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?,
        PageCursorScope::Ledger { project_key } => conn.query_row(
            "SELECT COALESCE(MAX(updated_at), ''), COUNT(*) FROM project_bugs WHERE project_key = ?1",
            params![project_key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?,
        PageCursorScope::Milestone {
            project_key,
            roadmap_slug: _,
            milestone_id,
        } => conn.query_row(
            "SELECT
                COALESCE((SELECT updated_at || ':' || milestone_status FROM spec_milestones WHERE id = ?2), '')
                || '|' ||
                COALESCE((SELECT MAX(updated_at) FROM spec_specs WHERE project_key = ?1 AND milestone_id = ?2), ''),
                COALESCE((SELECT COUNT(*) FROM spec_specs WHERE project_key = ?1 AND milestone_id = ?2), 0)",
            params![project_key, milestone_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?,
        PageCursorScope::RoadmapXray {
            project_key,
            roadmap_slug,
        } => conn.query_row(
            "SELECT
                COALESCE((SELECT updated_at || ':' || roadmap_status FROM spec_roadmaps WHERE project_key = ?1 AND slug = ?2), '')
                || '|' ||
                COALESCE((SELECT MAX(updated_at) FROM spec_specs WHERE project_key = ?1), '')
                || '|' ||
                COALESCE((SELECT MAX(updated_at) FROM task_tasks WHERE project_key = ?1), ''),
                COALESCE((SELECT COUNT(*) FROM spec_milestones m JOIN spec_roadmaps r ON m.roadmap_id = r.id WHERE r.project_key = ?1 AND r.slug = ?2), 0)",
            params![project_key, roadmap_slug],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?,
    };
    Ok(PageCursor {
        primary,
        secondary: u64::try_from(secondary).unwrap_or(0),
    })
}

pub(crate) fn lock_conn(
    shared: &forge_db::SharedConn,
) -> Result<MutexGuard<'_, Connection>, ReadError> {
    shared.lock().map_err(|_| poisoned_conn())
}

fn poisoned_conn() -> ReadError {
    ReadError::Sqlite(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_INTERNAL),
        Some("connection lock poisoned".into()),
    ))
}

pub(crate) fn map_dispatch(error: &crate::errors::DispatchError) -> ReadError {
    ReadError::InvalidField {
        on: "dispatch_events",
        detail: error.to_string(),
    }
}

pub(crate) fn invalid_value(on: &'static str, detail: impl Into<String>) -> ReadError {
    ReadError::InvalidField {
        on,
        detail: detail.into(),
    }
}

/// 分页窗口与 bug-ledger `page_window` 同口径：offset 夹界、超界 = 空页。
pub(crate) fn page_window(total: usize, offset: u64, limit: u64) -> (usize, usize) {
    let total = u64::try_from(total).unwrap_or(u64::MAX);
    let start = offset.min(total);
    let count = limit.min(total - start);
    (
        usize::try_from(start).unwrap_or(usize::MAX),
        usize::try_from(count).unwrap_or(usize::MAX),
    )
}

pub(crate) fn sql_placeholders(count: usize) -> String {
    vec!["?"; count].join(", ")
}

/// 规格状态排序秩：未完成在前（进行中 → 待验收 → 待评审 → 已批准 → 草稿 → 完成 → 废弃）。
pub(crate) fn spec_rank(status: &str) -> u8 {
    match status {
        "in_progress" => 0,
        "awaiting_acceptance" => 1,
        "awaiting_approval" => 2,
        "approved" => 3,
        "draft" => 4,
        "completed" => 5,
        "discarded" => 6,
        _ => 7,
    }
}

/// 目标实体（roadmap / milestone）状态排序秩：同上口径。
pub(crate) fn objective_rank(status: &str) -> u8 {
    match status {
        "in_progress" => 0,
        "awaiting_acceptance" => 1,
        "pending" => 2,
        "completed" => 3,
        _ => 4,
    }
}

/// 任务状态排序秩：未完成在前。
pub(crate) fn task_rank(status: &str) -> u8 {
    match status {
        "in_progress" => 0,
        "blocked" => 1,
        "pending" => 2,
        "interrupted" => 3,
        "suspended" => 4,
        "rejected" => 5,
        "skipped" => 6,
        "completed" => 7,
        _ => 8,
    }
}

/// 等待验收行集（批量）：镜像 forge-spec `AWAITING_ACCEPTANCE_SQL` 的三实体谓词，
/// 一条 SQL 覆盖全部 project_key；集成测断言与 `SpecService::list_awaiting_acceptance` 同值。
pub fn awaiting_items(
    conn: &Connection,
    project_keys: &[String],
) -> Result<HashMap<String, Vec<AwaitingItem>>, ReadError> {
    if project_keys.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT s.project_key, 'spec', s.id, s.title, s.created_at, s.rowid AS ord
         FROM spec_specs s
         WHERE s.project_key IN ({keys}) AND s.spec_status = 'awaiting_acceptance'
         UNION ALL
         SELECT rm.project_key, 'milestone', m.id, m.title, m.created_at, m.rowid
         FROM spec_milestones m
         JOIN spec_roadmaps rm ON rm.id = m.roadmap_id
         WHERE rm.project_key IN ({keys}) AND m.milestone_status = 'awaiting_acceptance'
         UNION ALL
         SELECT r.project_key, 'roadmap', r.id, r.title, r.created_at, r.rowid
         FROM spec_roadmaps r
         WHERE r.project_key IN ({keys}) AND r.roadmap_status = 'awaiting_acceptance'
         ORDER BY created_at DESC, ord DESC",
        keys = sql_placeholders(project_keys.len()),
    );
    let mut statement = conn.prepare(&sql)?;
    let bind: Vec<&str> = project_keys
        .iter()
        .chain(project_keys.iter())
        .chain(project_keys.iter())
        .map(String::as_str)
        .collect();
    let rows = statement
        .query_map(params_from_iter(bind), |row| {
            Ok((
                row.get::<_, String>(0)?,
                AwaitingItem {
                    kind: match row.get::<_, String>(1)?.as_str() {
                        "milestone" => "milestone",
                        "roadmap" => "roadmap",
                        _ => "spec",
                    },
                    id: row.get(2)?,
                    title: row.get(3)?,
                    created_at: row.get(4)?,
                },
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut by_key: HashMap<String, Vec<AwaitingItem>> = HashMap::new();
    for (project_key, item) in rows {
        by_key.entry(project_key).or_default().push(item);
    }
    Ok(by_key)
}

pub(crate) fn awaiting_pairs(
    by_key: &HashMap<String, Vec<AwaitingItem>>,
    project_keys: &[String],
) -> Vec<(String, Vec<AwaitingItem>)> {
    project_keys
        .iter()
        .map(|key| (key.clone(), by_key.get(key).cloned().unwrap_or_default()))
        .collect()
}

pub(crate) fn open_bug_counts(
    conn: &Connection,
    project_keys: &[String],
) -> Result<HashMap<String, u64>, ReadError> {
    if project_keys.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT project_key, COUNT(*) FROM project_bugs
         WHERE bug_status = 'open' AND project_key IN ({}) GROUP BY project_key",
        sql_placeholders(project_keys.len()),
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement
        .query_map(params_from_iter(project_keys), |row| {
            Ok((
                row.get::<_, String>(0)?,
                u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
            ))
        })?
        .collect::<Result<HashMap<_, _>, _>>()?;
    Ok(rows)
}

/// 容器 slug 维度的 Bug 卡首页（open 优先，`(created_at DESC, rowid DESC)` 固定排序）。
pub(crate) fn bug_cards(
    conn: &Connection,
    project_key: &str,
    container_slugs: &[String],
    limit: u64,
) -> Result<Vec<BugCard>, ReadError> {
    if container_slugs.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT {BUG_COLUMNS} FROM project_bugs
         WHERE project_key = ?1 AND container_slug IN ({slugs})
         ORDER BY (bug_status = 'open') DESC, created_at DESC, rowid DESC LIMIT ?{limit_slot}",
        slugs = sql_placeholders(container_slugs.len()),
        limit_slot = container_slugs.len() + 2,
    );
    let mut bind: Vec<&dyn rusqlite::ToSql> = vec![&project_key];
    bind.extend(
        container_slugs
            .iter()
            .map(|slug| slug as &dyn rusqlite::ToSql),
    );
    let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
    bind.push(&limit_i64);
    let mut statement = conn.prepare(&sql)?;
    let rows = statement
        .query_map(bind.as_slice(), map_bug_row)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub(crate) fn open_bug_total(conn: &Connection, project_key: &str) -> Result<u64, ReadError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM project_bugs WHERE project_key = ?1 AND bug_status = 'open'",
        params![project_key],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(count).unwrap_or(0))
}

const BUG_COLUMNS: &str = "id, project_key, summary, bug_desc, trigger_desc, expected, actual, \
    suspected, error_type, bug_status, commit_hash, worktree, branch, unresolved_reason, \
    fix_approach, close_kind, close_reason, duplicate_of, source_task_id, recurrence_of, \
    container_slug, report_session_id, fix_session_id, fixer, reporter, created_at, updated_at";

fn map_bug_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<BugCard> {
    Ok(BugCard {
        id: row.get(0)?,
        project_key: row.get(1)?,
        summary: row.get(2)?,
        bug_desc: row.get(3)?,
        trigger_desc: row.get(4)?,
        expected: row.get(5)?,
        actual: row.get(6)?,
        suspected: row.get(7)?,
        error_type: row.get(8)?,
        bug_status: row.get(9)?,
        commit_hash: row.get(10)?,
        worktree: row.get(11)?,
        branch: row.get(12)?,
        unresolved_reason: row.get(13)?,
        fix_approach: row.get(14)?,
        close_kind: row.get(15)?,
        close_reason: row.get(16)?,
        duplicate_of: row.get(17)?,
        source_task_id: row.get(18)?,
        recurrence_of: row.get(19)?,
        container_slug: row.get(20)?,
        report_session_id: row.get(21)?,
        fix_session_id: row.get(22)?,
        fixer: row.get(23)?,
        reporter: row.get(24)?,
        created_at: row.get(25)?,
        updated_at: row.get(26)?,
    })
}

/// 规格域流转史（仅 roadmap 本级）：连线归属经实体表 JOIN 传导，单条 SQL。
pub(crate) fn roadmap_history(
    conn: &Connection,
    roadmap_id: &str,
) -> Result<Vec<HistoryRow>, ReadError> {
    history_rows(
        conn,
        "SELECT t.id, t.entity_kind, t.entity_id, COALESCE(r.title, '') AS title, \
         t.from_status, t.to_status, t.actor, t.created_at, COALESCE(t.note, '') AS note
         FROM spec_transitions t
         LEFT JOIN spec_roadmaps r ON t.entity_kind = 'roadmap' AND r.id = t.entity_id
         WHERE t.entity_kind = 'roadmap' AND t.entity_id = ?1
         ORDER BY t.created_at DESC, t.rowid DESC",
        params![roadmap_id],
    )
}

pub(crate) fn milestone_history(
    conn: &Connection,
    milestone_id: &str,
) -> Result<Vec<HistoryRow>, ReadError> {
    history_rows(
        conn,
        "SELECT t.id, t.entity_kind, t.entity_id, COALESCE(m.title, '') AS title, \
         t.from_status, t.to_status, t.actor, t.created_at, COALESCE(t.note, '') AS note
         FROM spec_transitions t
         LEFT JOIN spec_milestones m ON t.entity_kind = 'milestone' AND m.id = t.entity_id
         WHERE t.entity_kind = 'milestone' AND t.entity_id = ?1
         ORDER BY t.created_at DESC, t.rowid DESC",
        params![milestone_id],
    )
}

pub(crate) fn spec_history(conn: &Connection, spec_id: &str) -> Result<Vec<HistoryRow>, ReadError> {
    history_rows(
        conn,
        "SELECT t.id, t.entity_kind, t.entity_id, COALESCE(s.title, m.title, r.title) AS title, \
         t.from_status, t.to_status, t.actor, t.created_at, COALESCE(t.note, '') AS note
         FROM spec_transitions t
         LEFT JOIN spec_specs s ON t.entity_kind = 'spec' AND s.id = t.entity_id
         LEFT JOIN spec_milestones m ON t.entity_kind = 'milestone' AND m.id = t.entity_id
         LEFT JOIN spec_roadmaps r ON t.entity_kind = 'roadmap' AND r.id = t.entity_id
         WHERE t.entity_kind = 'spec' AND t.entity_id = ?1
         ORDER BY t.created_at DESC, t.rowid DESC",
        params![spec_id],
    )
}

fn history_rows(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<HistoryRow>, ReadError> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement
        .query_map(params, |row| {
            Ok(HistoryRow {
                id: row.get(0)?,
                entity_kind: row.get(1)?,
                entity_id: row.get(2)?,
                title: row.get(3)?,
                from_status: row.get(4)?,
                to_status: row.get(5)?,
                note: row.get(8)?,
                actor: row.get(6)?,
                created_at: row.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_window_clamps_offset_and_limit() {
        assert_eq!(page_window(5, 0, 10), (0, 5));
        assert_eq!(page_window(5, 2, 2), (2, 2));
        assert_eq!(page_window(5, 5, 3), (5, 0));
        assert_eq!(page_window(5, 9, 3), (5, 0));
    }

    #[test]
    fn status_ranks_put_unfinished_first() {
        assert!(spec_rank("in_progress") < spec_rank("awaiting_acceptance"));
        assert!(spec_rank("awaiting_acceptance") < spec_rank("completed"));
        assert!(task_rank("in_progress") < task_rank("pending"));
        assert!(task_rank("blocked") < task_rank("completed"));
        assert!(objective_rank("in_progress") < objective_rank("completed"));
    }

    #[test]
    fn data_version_and_page_cursor_filter_unrelated_writes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_file = dir.path().join("forge.db");
        let spec_migrations = forge_spec::migrations::spec_migrations();
        let task_migrations = forge_task::migrations::task_migrations();
        let dispatch_migrations = crate::migrations::dispatch_migrations();
        let project_migrations = forge_project::migrations::project_migrations();
        let domains = [
            (
                forge_spec::migrations::SPEC_DOMAIN,
                spec_migrations.as_slice(),
            ),
            (
                forge_task::migrations::TASK_DOMAIN,
                task_migrations.as_slice(),
            ),
            (
                crate::migrations::STUDIO_DOMAIN,
                dispatch_migrations.as_slice(),
            ),
            (
                forge_project::migrations::PROJECT_DOMAIN,
                project_migrations.as_slice(),
            ),
        ];
        let writer = forge_db::open_shared(&db_file, &domains, "2026-12-30").expect("open db");

        let reader = SqliteStudioReader::new(&db_file);
        let v1 = reader.data_version().expect("initial data_version");
        let v1_again = reader.data_version().expect("stable data_version");
        assert_eq!(v1, v1_again, "无外部写入时 data_version 不应变化");

        let scope = PageCursorScope::SpecDetail {
            project_key: "proj-a".to_owned(),
            slug: "spec-dag".to_owned(),
        };
        let c1 = reader.page_cursor(&scope).expect("initial cursor");

        {
            let conn = writer.lock().expect("lock");
            conn.execute(
                "INSERT INTO spec_roadmaps (id, project_key, slug, title, roadmap_status, created_at, updated_at)
                 VALUES ('rm-1', 'proj-a', 'rm-a', 'Roadmap', 'pending', '2026-12-30T00:00:00Z', '2026-12-30T00:00:00Z')",
                [],
            )
            .expect("insert unrelated roadmap");
        }
        let v2 = reader.data_version().expect("after roadmap write");
        assert!(v2 > v1, "外部写库后 data_version 应递增：{v1} -> {v2}");
        let c2 = reader.page_cursor(&scope).expect("cursor after roadmap");
        assert_eq!(c2, c1, "仅改 Roadmap 时 SpecDetail 局部游标不得变化");

        {
            let conn = writer.lock().expect("lock");
            conn.execute(
                "INSERT INTO spec_specs (id, slug, title, spec_status, tiers_json, project_key, created_at, updated_at)
                 VALUES ('sp-1', 'spec-dag', 'DAG Spec', 'in_progress', '[]', 'proj-a', '2026-12-30T00:00:00Z', '2026-12-30T00:01:00Z')",
                [],
            )
            .expect("insert target spec");
        }
        let v3 = reader.data_version().expect("after spec write");
        assert!(v3 > v2);
        let c3 = reader.page_cursor(&scope).expect("cursor after spec");
        assert_ne!(c3, c1, "目标 Spec 变化后局部游标必须变化");
    }
}
