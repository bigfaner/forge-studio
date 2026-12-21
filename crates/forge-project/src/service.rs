use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use forge_db::SharedConn;
use forge_infra::ports::{Clock, CommandRunner};
use rusqlite::Connection;
use uuid::Uuid;

use crate::errors::ProjectError;
use crate::filter::{
    BugCard, BugListPage, ListSort, bug_search_keys, matches_search, matches_status, page_window,
    sort_bugs, total_of,
};
use crate::migrations::open_project_db;
use crate::recurrence::{
    build_bug_chain_context, detect_recurrence_cycle, full_edge_count, parse_bug_ref,
};
use crate::repos::{BugRevisionRow, BugRow, BugStatus, CloseKind};
use crate::revision::{
    BUG_SUMMARY_MAX_CHARS, RecurrencePatch, append_field, recurrence_patch, replace_field,
    summary_exceeds_limit,
};
use crate::suggestions::error_type_suggestions;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BugOutcome {
    Fixed,
    Unresolved,
    Closed,
}

impl BugOutcome {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Unresolved => "unresolved",
            Self::Closed => "closed",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SessionContext {
    pub reporter_override: Option<String>,
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RecordBugInput {
    pub project_key: String,
    pub summary: String,
    pub bug_desc: String,
    pub trigger_desc: String,
    pub expected: String,
    pub actual: String,
    pub suspected: Option<String>,
    pub error_type: Option<String>,
    pub recurrence_of: Option<String>,
    pub source_task_id: Option<String>,
    pub container_slug: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RecordBugResult {
    pub card: BugCard,
    pub error_type_suggestions: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateBugInput {
    pub project_key: String,
    pub bug_id: String,
    pub note: String,
    pub summary: Option<String>,
    pub bug_desc: Option<String>,
    pub trigger_desc: Option<String>,
    pub expected: Option<String>,
    pub actual: Option<String>,
    pub suspected: Option<String>,
    pub error_type: Option<String>,
    pub recurrence_of: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ResolveBugInput {
    pub project_key: String,
    pub bug_id: String,
    pub outcome: BugOutcome,
    pub commit_hash: Option<String>,
    pub fix_approach: Option<String>,
    pub unresolved_reason: Option<String>,
    pub close_kind: Option<CloseKind>,
    pub close_reason: Option<String>,
    pub duplicate_of: Option<String>,
}

#[derive(Debug)]
pub struct ListBugsInput<'a> {
    pub project_key: &'a str,
    pub status: &'a [BugStatus],
    pub search: Option<&'a str>,
    pub error_types: &'a [String],
    pub recurrence_only: Option<bool>,
    pub sort: ListSort,
    pub offset: u64,
    pub limit: Option<u64>,
}

#[derive(Debug)]
pub struct BugStatsInput<'a> {
    pub project_key: &'a str,
    pub status: &'a [BugStatus],
    pub search: Option<&'a str>,
    pub error_types: &'a [String],
    pub recurrence_only: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct BugErrorTypeAggregate {
    pub error_type: String,
    pub total: u64,
    pub open: u64,
    pub fixed: u64,
    pub last_seen_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct RecurrenceSplit {
    pub recurrence: u64,
    pub first_occurrence: u64,
}

#[derive(Debug, Clone, Default)]
pub struct BugStats {
    pub by_status: std::collections::BTreeMap<BugStatus, u64>,
    pub by_error_type: Vec<BugErrorTypeAggregate>,
    pub recurrence: RecurrenceSplit,
}

#[derive(Debug, Clone)]
pub struct BugChainContext {
    pub entries: Vec<BugCard>,
    pub current_index: usize,
    pub length: usize,
    pub root_bug_id: String,
}

#[derive(Debug, Clone)]
pub struct BugRevision {
    pub row: BugRevisionRow,
    pub fields_changed: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct GetBugResponse {
    pub card: BugCard,
    pub chain: Option<BugChainContext>,
    pub revisions: Vec<BugRevision>,
    pub duplicate_target_closed: Option<String>,
}

pub const ERROR_TYPE_SUGGESTION_LIMIT: usize = 20;

pub const UNKNOWN_REPORTER: &str = "unknown";

impl std::fmt::Debug for BugService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BugService").finish_non_exhaustive()
    }
}

type GitSoftFailSink = Box<dyn Fn(&str) + Send + Sync>;

type TxWriteProbe = Box<dyn Fn(&str) -> Result<(), ProjectError> + Send + Sync>;

pub struct BugService {
    conn: SharedConn,
    runner: Arc<dyn CommandRunner>,
    clock: Arc<dyn Clock>,
    git_cwd: Option<PathBuf>,
    on_git_soft_fail: Option<GitSoftFailSink>,
    tx_write_probe: Option<TxWriteProbe>,
}

impl BugService {
    pub fn open(
        forge_root: &Path,
        runner: Arc<dyn CommandRunner>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, ProjectError> {
        let file = forge_root.join("db").join("forge").join("forge.db");
        let backup_date = clock.now().format("%Y-%m-%d").to_string();
        let conn = open_project_db(&file, &backup_date)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            runner,
            clock,
            git_cwd: Some(forge_root.to_path_buf()),
            on_git_soft_fail: None,
            tx_write_probe: None,
        })
    }

    pub fn from_parts(
        conn: SharedConn,
        runner: Arc<dyn CommandRunner>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            conn,
            runner,
            clock,
            git_cwd: None,
            on_git_soft_fail: None,
            tx_write_probe: None,
        }
    }

    pub fn set_on_git_soft_fail(&mut self, sink: Option<GitSoftFailSink>) {
        self.on_git_soft_fail = sink;
    }

    pub fn set_tx_write_probe(&mut self, probe: Option<TxWriteProbe>) {
        self.tx_write_probe = probe;
    }

    #[must_use]
    pub fn shared_conn(&self) -> SharedConn {
        Arc::clone(&self.conn)
    }

    fn lock_conn(&self) -> Result<MutexGuard<'_, Connection>, ProjectError> {
        self.conn.lock().map_err(|_| ProjectError::LockPoisoned)
    }

    fn now(&self) -> String {
        self.clock.now().to_rfc3339()
    }

    fn trace_git_soft_fail(&self, message: &str) {
        if let Some(sink) = &self.on_git_soft_fail {
            sink(message);
        }
    }

    fn git_config(&self, key: &str) -> Option<String> {
        let output = self.runner.run("git", &["config", key], None).ok()?;
        (output.code == 0)
            .then(|| output.stdout.trim().to_owned())
            .filter(|value| !value.is_empty())
    }

    fn resolve_reporter(&self, session: &SessionContext) -> String {
        if let Some(overridden) = session
            .reporter_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            return overridden.to_owned();
        }
        let name = self.git_config("user.name");
        let email = self.git_config("user.email");
        match (name, email) {
            (Some(name), Some(email)) => format!("{name} <{email}>"),
            (Some(name), None) => name,
            (None, Some(email)) => email,
            (None, None) => {
                self.trace_git_soft_fail(
                    "git identity absent: user.name and user.email both empty",
                );
                UNKNOWN_REPORTER.to_owned()
            }
        }
    }

    pub fn record_bug(
        &self,
        input: &RecordBugInput,
        session: &SessionContext,
    ) -> Result<RecordBugResult, ProjectError> {
        validate_record_input(input)?;
        let recurrence_of = normalized_recurrence_ref(input.recurrence_of.as_deref())?;
        let reporter = self.resolve_reporter(session);
        let mut conn = self.lock_conn()?;
        let now = self.now();
        let bug_id = Uuid::new_v4().to_string();

        let outcome = record_in_tx(
            &mut conn,
            &bug_id,
            input,
            recurrence_of.as_deref(),
            &reporter,
            session.session_id.as_deref(),
            &now,
        );
        match outcome {
            Ok(()) => conn.execute_batch("COMMIT")?,
            Err(error) => {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(error);
            }
        }

        let rows = crate::repos::list_bugs_by_project(&conn, &input.project_key)?;
        let suggestions = error_type_suggestions(&rows, ERROR_TYPE_SUGGESTION_LIMIT);
        let row = crate::repos::get_bug(&conn, &input.project_key, &bug_id)?
            .ok_or(ProjectError::BugNotFound { bug_id })?;
        Ok(RecordBugResult {
            card: BugCard { row },
            error_type_suggestions: suggestions,
        })
    }

    fn fix_evidence_for(&self, input: &ResolveBugInput) -> crate::git::FixEvidence {
        if input.outcome != BugOutcome::Fixed {
            return crate::git::FixEvidence::default();
        }
        let hash = trimmed_field(input.commit_hash.as_deref()).unwrap_or_default();
        crate::git::resolve_fix_evidence(
            self.runner.as_ref(),
            self.git_cwd.as_deref(),
            hash,
            &|message| self.trace_git_soft_fail(message),
        )
    }

    pub fn update_bug(
        &self,
        input: &UpdateBugInput,
        session: &SessionContext,
    ) -> Result<BugCard, ProjectError> {
        validate_update_input(input)?;
        let patch = recurrence_patch(input.recurrence_of.as_deref());
        if let RecurrencePatch::Repoint(raw) = &patch {
            parse_bug_ref(raw).ok_or_else(|| ProjectError::BugRefInvalid {
                field: "recurrence_of",
                value: raw.clone(),
            })?;
        }
        let mut conn = self.lock_conn()?;
        let now = self.now();

        let outcome = update_in_tx(
            &mut conn,
            input,
            &patch,
            session.session_id.as_deref(),
            &now,
            self.tx_write_probe.as_ref(),
        );
        match outcome {
            Ok(()) => conn.execute_batch("COMMIT")?,
            Err(error) => {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(error);
            }
        }

        let row = crate::repos::get_bug(&conn, &input.project_key, &input.bug_id)?.ok_or(
            ProjectError::BugNotFound {
                bug_id: input.bug_id.clone(),
            },
        )?;
        Ok(BugCard { row })
    }

    pub fn resolve_bug(
        &self,
        input: &ResolveBugInput,
        session: &SessionContext,
    ) -> Result<BugCard, ProjectError> {
        validate_resolve_input(input)?;
        let evidence = self.fix_evidence_for(input);
        let mut conn = self.lock_conn()?;
        let now = self.now();

        let outcome = resolve_in_tx(
            &mut conn,
            input,
            &evidence,
            session.session_id.as_deref(),
            session.reporter_override.as_deref(),
            &now,
            self.tx_write_probe.as_ref(),
        );
        match outcome {
            Ok(()) => conn.execute_batch("COMMIT")?,
            Err(error) => {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(error);
            }
        }

        let row = crate::repos::get_bug(&conn, &input.project_key, &input.bug_id)?.ok_or(
            ProjectError::BugNotFound {
                bug_id: input.bug_id.clone(),
            },
        )?;
        Ok(BugCard { row })
    }

    pub fn list_bugs(&self, input: &ListBugsInput) -> Result<BugListPage, ProjectError> {
        let conn = self.lock_conn()?;
        list_bugs(&conn, input)
    }

    pub fn bug_stats(&self, input: &BugStatsInput) -> Result<BugStats, ProjectError> {
        let conn = self.lock_conn()?;
        bug_stats(&conn, input)
    }

    pub fn get_bug(&self, bug_id: &str) -> Result<GetBugResponse, ProjectError> {
        let conn = self.lock_conn()?;
        get_bug(&conn, bug_id)
    }
}

/// 只读读函数（接 `&Connection`）：`BugService` 三读方法与外部读模型门面的
/// 单源实现，筛选 / 排序 / 复发链逻辑只在这里。
pub fn list_bugs(
    conn: &Connection,
    input: &ListBugsInput<'_>,
) -> Result<BugListPage, ProjectError> {
    let rows = crate::repos::list_bugs_by_status(conn, input.project_key, input.status)?;
    Ok(list_page_from_rows(&rows, input))
}

pub fn bug_stats(conn: &Connection, input: &BugStatsInput<'_>) -> Result<BugStats, ProjectError> {
    let rows = crate::repos::list_bugs_by_project(conn, input.project_key)?;
    Ok(bug_stats_from_rows(&rows, input))
}

pub fn get_bug(conn: &Connection, bug_id: &str) -> Result<GetBugResponse, ProjectError> {
    let row = crate::repos::get_bug_by_id(conn, bug_id)?.ok_or(ProjectError::BugNotFound {
        bug_id: bug_id.to_owned(),
    })?;
    let rows = crate::repos::list_bugs_by_project(conn, &row.project_key)?;
    let chain = build_bug_chain_context(&rows, &row.id).map(|ctx| BugChainContext {
        entries: ctx.entries.into_iter().map(|row| BugCard { row }).collect(),
        current_index: ctx.current_index,
        length: ctx.length,
        root_bug_id: ctx.root_bug_id,
    });
    let revisions = crate::repos::list_revisions(conn, &row.id)?
        .into_iter()
        .map(revision_from_row)
        .collect::<Result<Vec<_>, ProjectError>>()?;
    let duplicate_target_closed = duplicate_target_closed_state(conn, &row)?;
    Ok(GetBugResponse {
        card: BugCard { row },
        chain,
        revisions,
        duplicate_target_closed,
    })
}

struct ReadFilter<'a> {
    status: &'a [BugStatus],
    search: Option<&'a str>,
    error_types: &'a [String],
    recurrence_only: Option<bool>,
}

impl<'a> ReadFilter<'a> {
    fn new(
        status: &'a [BugStatus],
        search: Option<&'a str>,
        error_types: &'a [String],
        recurrence_only: Option<bool>,
    ) -> Self {
        Self {
            status,
            search,
            error_types,
            recurrence_only,
        }
    }
}

fn filtered_cards(rows: &[BugRow], filter: &ReadFilter<'_>) -> Vec<BugCard> {
    rows.iter()
        .cloned()
        .map(|row| BugCard { row })
        .filter(|card| matches_status(card.row.bug_status, filter.status))
        .filter(|card| matches_error_types(card.row.error_type.as_ref(), filter.error_types))
        .filter(|card| matches_search(filter.search, &bug_search_keys(card)))
        .filter(|card| matches_recurrence(rows, &card.row.id, filter.recurrence_only))
        .collect()
}

fn matches_error_types(error_type: Option<&String>, wanted: &[String]) -> bool {
    wanted.is_empty() || error_type.is_some_and(|label| wanted.iter().any(|w| w == label))
}

fn matches_recurrence(rows: &[BugRow], bug_id: &str, recurrence_only: Option<bool>) -> bool {
    match recurrence_only {
        None => true,
        Some(recurrence) => recurrence == (full_edge_count(rows, bug_id) > 0),
    }
}

fn list_page_from_rows(rows: &[BugRow], input: &ListBugsInput<'_>) -> BugListPage {
    let filter = ReadFilter::new(
        input.status,
        input.search,
        input.error_types,
        input.recurrence_only,
    );
    let filtered = filtered_cards(rows, &filter);
    let total = total_of(filtered.len());
    let sorted = sort_bugs(filtered, input.sort);
    let (start, count) = page_window(input.offset, input.limit, total);
    let cards = sorted.into_iter().skip(start).take(count).collect();
    BugListPage { cards, total }
}

fn bug_stats_from_rows(rows: &[BugRow], input: &BugStatsInput<'_>) -> BugStats {
    let filter = ReadFilter::new(
        input.status,
        input.search,
        input.error_types,
        input.recurrence_only,
    );
    let cards = filtered_cards(rows, &filter);

    let mut by_status = std::collections::BTreeMap::new();
    for card in &cards {
        *by_status.entry(card.row.bug_status).or_insert(0u64) += 1;
    }

    let mut labels: Vec<String> = Vec::new();
    let mut aggregates: std::collections::HashMap<&str, BugErrorTypeAggregate> =
        std::collections::HashMap::new();
    for card in &cards {
        let Some(label) = card.row.error_type.as_deref() else {
            continue;
        };
        let entry = aggregates.entry(label).or_insert_with(|| {
            labels.push(label.to_owned());
            BugErrorTypeAggregate {
                error_type: label.to_owned(),
                total: 0,
                open: 0,
                fixed: 0,
                last_seen_at: String::new(),
            }
        });
        entry.total += 1;
        if card.row.bug_status == BugStatus::Open {
            entry.open += 1;
        }
        if card.row.bug_status == BugStatus::Fixed {
            entry.fixed += 1;
        }
        if entry.last_seen_at.as_str() < card.row.updated_at.as_str() {
            entry.last_seen_at.clone_from(&card.row.updated_at);
        }
    }
    labels.sort_by(|a, b| {
        aggregates[b.as_str()]
            .total
            .cmp(&aggregates[a.as_str()].total)
            .then_with(|| a.cmp(b))
    });
    let by_error_type = labels
        .iter()
        .filter_map(|label| aggregates.get(label.as_str()).cloned())
        .collect();

    let recurrence = cards
        .iter()
        .filter(|card| full_edge_count(rows, &card.row.id) > 0)
        .count() as u64;
    let recurrence_split = RecurrenceSplit {
        recurrence,
        first_occurrence: cards.len() as u64 - recurrence,
    };

    BugStats {
        by_status,
        by_error_type,
        recurrence: recurrence_split,
    }
}

fn revision_from_row(row: BugRevisionRow) -> Result<BugRevision, ProjectError> {
    let fields_changed = serde_json::from_str(&row.fields_changed_json)?;
    Ok(BugRevision {
        row,
        fields_changed,
    })
}

fn duplicate_target_closed_state(
    conn: &Connection,
    row: &BugRow,
) -> Result<Option<String>, ProjectError> {
    if row.close_kind != Some(CloseKind::Duplicate) {
        return Ok(None);
    }
    let Some(target) = row.duplicate_of.as_deref() else {
        return Ok(None);
    };
    match crate::repos::get_bug_by_id(conn, target)? {
        Some(target_row) if target_row.bug_status == BugStatus::Closed => {
            Ok(Some(target.to_owned()))
        }
        _ => Ok(None),
    }
}

fn map_busy(error: rusqlite::Error) -> ProjectError {
    let busy = matches!(
        &error,
        rusqlite::Error::SqliteFailure(ffi, _) if ffi.code == rusqlite::ErrorCode::DatabaseBusy
    );
    if busy {
        ProjectError::Busy(error)
    } else {
        ProjectError::Sqlite(error)
    }
}

fn begin_immediate(conn: &mut Connection) -> Result<(), ProjectError> {
    conn.execute_batch("BEGIN IMMEDIATE").map_err(map_busy)
}

fn validate_record_input(input: &RecordBugInput) -> Result<(), ProjectError> {
    require_text("summary", &input.summary)?;
    if summary_exceeds_limit(&input.summary) {
        return Err(ProjectError::BugSummaryTooLong {
            max: BUG_SUMMARY_MAX_CHARS,
        });
    }
    for (field, value) in [
        ("bug_desc", &input.bug_desc),
        ("trigger_desc", &input.trigger_desc),
        ("expected", &input.expected),
        ("actual", &input.actual),
    ] {
        require_text(field, value)?;
    }
    Ok(())
}

fn require_text(field: &'static str, value: &str) -> Result<(), ProjectError> {
    if value.trim().is_empty() {
        Err(ProjectError::BugRequiredFieldMissing { field })
    } else {
        Ok(())
    }
}

fn normalized_recurrence_ref(raw: Option<&str>) -> Result<Option<String>, ProjectError> {
    let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    parse_bug_ref(raw)
        .map(Some)
        .ok_or_else(|| ProjectError::BugRefInvalid {
            field: "recurrence_of",
            value: raw.to_owned(),
        })
}

fn record_in_tx(
    conn: &mut Connection,
    bug_id: &str,
    input: &RecordBugInput,
    recurrence_of: Option<&str>,
    reporter: &str,
    session_id: Option<&str>,
    now: &str,
) -> Result<(), ProjectError> {
    begin_immediate(conn)?;
    record_in_open_transaction(
        conn,
        bug_id,
        input,
        recurrence_of,
        reporter,
        session_id,
        now,
    )
}

fn record_in_open_transaction(
    conn: &Connection,
    bug_id: &str,
    input: &RecordBugInput,
    recurrence_of: Option<&str>,
    reporter: &str,
    session_id: Option<&str>,
    now: &str,
) -> Result<(), ProjectError> {
    if !crate::repos::project_exists(conn, &input.project_key)? {
        return Err(ProjectError::ProjectKeyMissing {
            project_key: input.project_key.clone(),
        });
    }
    if let Some(target) = recurrence_of {
        check_recurrence_target(conn, &input.project_key, target)?;
        let rows = crate::repos::list_bugs_by_project(conn, &input.project_key)?;
        if detect_recurrence_cycle(&rows, bug_id, target) {
            return Err(ProjectError::RecurrenceCycle {
                path: cycle_path(&rows, bug_id, target),
            });
        }
    }
    crate::repos::insert_bug(
        conn,
        &BugRow {
            id: bug_id.to_owned(),
            project_key: input.project_key.clone(),
            summary: input.summary.clone(),
            bug_desc: input.bug_desc.clone(),
            trigger_desc: input.trigger_desc.clone(),
            expected: input.expected.clone(),
            actual: input.actual.clone(),
            suspected: normalized_optional(input.suspected.as_deref()),
            error_type: normalized_optional(input.error_type.as_deref()),
            bug_status: BugStatus::Open,
            commit_hash: None,
            worktree: None,
            branch: None,
            unresolved_reason: None,
            fix_approach: None,
            close_kind: None,
            close_reason: None,
            duplicate_of: None,
            source_task_id: input.source_task_id.clone(),
            recurrence_of: recurrence_of.map(str::to_owned),
            container_slug: input.container_slug.clone(),
            report_session_id: session_id.map(str::to_owned),
            fix_session_id: None,
            fixer: None,
            reporter: reporter.to_owned(),
            created_at: now.to_owned(),
            updated_at: now.to_owned(),
        },
    )?;
    Ok(())
}

fn check_recurrence_target(
    conn: &Connection,
    project_key: &str,
    target: &str,
) -> Result<BugRow, ProjectError> {
    let row = crate::repos::get_bug(conn, project_key, target)?.ok_or(
        ProjectError::RecurrenceTargetMissing {
            bug_id: target.to_owned(),
        },
    )?;
    if row.bug_status != BugStatus::Open {
        return Err(ProjectError::RecurrenceTargetClosed {
            bug_id: target.to_owned(),
        });
    }
    Ok(row)
}

fn cycle_path(rows: &[BugRow], self_id: &str, target: &str) -> String {
    let mut path = vec![self_id.to_owned()];
    let mut cursor = target.to_owned();
    for _ in 0..crate::recurrence::RECURRENCE_CYCLE_MAX_DEPTH {
        path.push(cursor.clone());
        if cursor == self_id {
            break;
        }
        let Some(row) = rows.iter().find(|r| r.id == cursor) else {
            break;
        };
        let Some(parent) = row.recurrence_of.as_deref() else {
            break;
        };
        cursor = parent.to_owned();
    }
    path.join(" -> ")
}

fn normalized_optional(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn validate_update_input(input: &UpdateBugInput) -> Result<(), ProjectError> {
    parse_bug_ref(&input.bug_id).ok_or_else(|| ProjectError::BugRefInvalid {
        field: "bug_id",
        value: input.bug_id.clone(),
    })?;
    require_text("note", &input.note)?;
    if let Some(summary) = &input.summary {
        require_text("summary", summary)?;
        if summary_exceeds_limit(summary) {
            return Err(ProjectError::BugSummaryTooLong {
                max: BUG_SUMMARY_MAX_CHARS,
            });
        }
    }
    for (field, value) in [
        ("bug_desc", &input.bug_desc),
        ("trigger_desc", &input.trigger_desc),
        ("expected", &input.expected),
    ] {
        if let Some(value) = value {
            require_text(field, value)?;
        }
    }
    Ok(())
}

fn update_in_tx(
    conn: &mut Connection,
    input: &UpdateBugInput,
    patch: &RecurrencePatch,
    session_id: Option<&str>,
    now: &str,
    probe: Option<&TxWriteProbe>,
) -> Result<(), ProjectError> {
    begin_immediate(conn)?;
    update_in_open_transaction(conn, input, patch, session_id, now, probe)
}

fn update_in_open_transaction(
    conn: &Connection,
    input: &UpdateBugInput,
    patch: &RecurrencePatch,
    session_id: Option<&str>,
    now: &str,
    probe: Option<&TxWriteProbe>,
) -> Result<(), ProjectError> {
    let current = crate::repos::get_bug(conn, &input.project_key, &input.bug_id)?.ok_or(
        ProjectError::BugNotFound {
            bug_id: input.bug_id.clone(),
        },
    )?;
    if current.bug_status != BugStatus::Open {
        return Err(ProjectError::BugNotOpen {
            bug_id: current.id.clone(),
            status: current.bug_status.as_str().to_owned(),
        });
    }

    let rows = crate::repos::list_bugs_by_project(conn, &input.project_key)?;
    let new_recurrence_of = match patch {
        RecurrencePatch::Unchanged => current.recurrence_of.clone(),
        RecurrencePatch::Detach => None,
        RecurrencePatch::Repoint(target) => {
            if target == &current.id {
                return Err(ProjectError::RecurrenceSelfRef);
            }
            let target_row = check_recurrence_target(conn, &input.project_key, target)?;
            if target_row.id == current.id || detect_recurrence_cycle(&rows, &current.id, target) {
                return Err(ProjectError::RecurrenceCycle {
                    path: cycle_path(&rows, &current.id, target),
                });
            }
            Some(target.clone())
        }
    };

    let mut fields_changed: Vec<String> = Vec::new();
    let mut next = current.clone();
    now.clone_into(&mut next.updated_at);
    next.recurrence_of.clone_from(&new_recurrence_of);

    for (field, new_value) in [
        (
            "summary",
            replace_field(&current.summary, input.summary.as_deref()),
        ),
        (
            "bug_desc",
            replace_field(&current.bug_desc, input.bug_desc.as_deref()),
        ),
        (
            "trigger_desc",
            replace_field(&current.trigger_desc, input.trigger_desc.as_deref()),
        ),
        (
            "expected",
            replace_field(&current.expected, input.expected.as_deref()),
        ),
    ] {
        if let Some(value) = new_value {
            fields_changed.push(field.to_owned());
            match field {
                "summary" => next.summary = value,
                "bug_desc" => next.bug_desc = value,
                "trigger_desc" => next.trigger_desc = value,
                "expected" => next.expected = value,
                other => unreachable!("untracked replace field: {other}"),
            }
        }
    }

    if let Some(value) = append_field(&current.actual, input.actual.as_deref(), now) {
        fields_changed.push("actual".to_owned());
        next.actual = value;
    }
    let current_suspected = current.suspected.clone().unwrap_or_default();
    if let Some(value) = append_field(&current_suspected, input.suspected.as_deref(), now) {
        fields_changed.push("suspected".to_owned());
        next.suspected = normalized_some(&value);
    }
    if let Some(raw) = &input.error_type {
        let new_error_type = raw.trim().to_owned();
        if new_error_type != current.error_type.clone().unwrap_or_default() {
            fields_changed.push("error_type".to_owned());
            next.error_type = (!new_error_type.is_empty()).then_some(new_error_type);
        }
    }
    if next.recurrence_of != current.recurrence_of {
        fields_changed.push("recurrence_of".to_owned());
    }

    let updated = crate::repos::update_bug_if_open(conn, &next)?;
    if updated == 0 {
        return Err(ProjectError::BugNotOpen {
            bug_id: current.id.clone(),
            status: current.bug_status.as_str().to_owned(),
        });
    }

    let revision = BugRevisionRow {
        bug_id: current.id.clone(),
        revised_at: now.to_owned(),
        revision_seq: crate::repos::next_revision_seq(conn, &current.id)?,
        fields_changed_json: serde_json::to_string(&fields_changed)?,
        note: input.note.clone(),
        session_id: session_id.map(str::to_owned),
    };
    crate::repos::insert_revision(conn, &revision)?;
    if let Some(probe) = probe {
        probe("update")?;
    }
    Ok(())
}

fn resolve_in_tx(
    conn: &mut Connection,
    input: &ResolveBugInput,
    evidence: &crate::git::FixEvidence,
    session_id: Option<&str>,
    fixer_override: Option<&str>,
    now: &str,
    probe: Option<&TxWriteProbe>,
) -> Result<(), ProjectError> {
    begin_immediate(conn)?;
    resolve_in_open_transaction(
        conn,
        input,
        evidence,
        session_id,
        fixer_override,
        now,
        probe,
    )
}

fn resolve_in_open_transaction(
    conn: &Connection,
    input: &ResolveBugInput,
    evidence: &crate::git::FixEvidence,
    session_id: Option<&str>,
    fixer_override: Option<&str>,
    now: &str,
    probe: Option<&TxWriteProbe>,
) -> Result<(), ProjectError> {
    let current = crate::repos::get_bug(conn, &input.project_key, &input.bug_id)?.ok_or(
        ProjectError::BugNotFound {
            bug_id: input.bug_id.clone(),
        },
    )?;
    if current.bug_status != BugStatus::Open {
        return Err(ProjectError::BugNotOpen {
            bug_id: current.id.clone(),
            status: current.bug_status.as_str().to_owned(),
        });
    }

    let duplicate_of = duplicate_target_in_tx(conn, &input.project_key, &current.id, input)?;

    let commit_hash = trimmed_field(input.commit_hash.as_deref());
    let fix_approach = trimmed_field(input.fix_approach.as_deref());
    let unresolved_reason = trimmed_field(input.unresolved_reason.as_deref());
    let close_reason = trimmed_field(input.close_reason.as_deref());

    let updated = crate::repos::resolve_bug_if_open(
        conn,
        &crate::repos::ResolveWrite {
            bug_id: &current.id,
            project_key: &input.project_key,
            status: terminal_status(input.outcome),
            commit_hash,
            worktree: evidence.worktree.as_deref(),
            branch: evidence.branch.as_deref(),
            unresolved_reason,
            fix_approach,
            close_kind: input.close_kind,
            close_reason,
            duplicate_of: duplicate_of.as_deref(),
            fixer: fixer_override,
            fix_session_id: session_id,
            updated_at: now,
        },
    )?;
    if updated == 0 {
        return Err(ProjectError::BugNotOpen {
            bug_id: current.id.clone(),
            status: current.bug_status.as_str().to_owned(),
        });
    }

    let mut fields_changed = vec!["bug_status".to_owned()];
    for (field, present) in [
        ("commit_hash", commit_hash.is_some()),
        ("worktree", evidence.worktree.is_some()),
        ("branch", evidence.branch.is_some()),
        ("fix_approach", fix_approach.is_some()),
        ("unresolved_reason", unresolved_reason.is_some()),
        ("close_kind", input.close_kind.is_some()),
        ("close_reason", close_reason.is_some()),
        ("duplicate_of", duplicate_of.is_some()),
    ] {
        if present {
            fields_changed.push(field.to_owned());
        }
    }

    let note = match input.outcome {
        BugOutcome::Fixed => format!("fixed: {}", fix_approach.unwrap_or_default()),
        BugOutcome::Unresolved => {
            format!("unresolved: {}", unresolved_reason.unwrap_or_default())
        }
        BugOutcome::Closed => {
            let kind_label = match input.close_kind {
                Some(kind) => kind.as_str(),
                None => "",
            };
            format!(
                "closed ({kind_label}): {}",
                close_reason.unwrap_or_default()
            )
        }
    };

    let revision = BugRevisionRow {
        bug_id: current.id.clone(),
        revised_at: now.to_owned(),
        revision_seq: crate::repos::next_revision_seq(conn, &current.id)?,
        fields_changed_json: serde_json::to_string(&fields_changed)?,
        note,
        session_id: session_id.map(str::to_owned),
    };
    crate::repos::insert_revision(conn, &revision)?;
    if let Some(probe) = probe {
        probe("resolve")?;
    }
    Ok(())
}

fn duplicate_target_in_tx(
    conn: &Connection,
    project_key: &str,
    self_id: &str,
    input: &ResolveBugInput,
) -> Result<Option<String>, ProjectError> {
    if input.outcome != BugOutcome::Closed || input.close_kind != Some(CloseKind::Duplicate) {
        return Ok(None);
    }
    let target = trimmed_field(input.duplicate_of.as_deref()).ok_or(
        ProjectError::ResolutionFieldMissing {
            outcome: input.outcome.as_str().to_owned(),
            field: "duplicate_of",
        },
    )?;
    if target == self_id {
        return Err(ProjectError::DuplicateSelfRef);
    }
    let target_row = crate::repos::get_bug(conn, project_key, target)?.ok_or(
        ProjectError::DuplicateTargetMissing {
            bug_id: target.to_owned(),
        },
    )?;
    if target_row.bug_status != BugStatus::Open {
        return Err(ProjectError::DuplicateTargetClosed {
            bug_id: target.to_owned(),
        });
    }
    Ok(Some(target.to_owned()))
}

fn terminal_status(outcome: BugOutcome) -> BugStatus {
    match outcome {
        BugOutcome::Fixed => BugStatus::Fixed,
        BugOutcome::Unresolved => BugStatus::Unresolved,
        BugOutcome::Closed => BugStatus::Closed,
    }
}

fn trimmed_field(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|value| !value.is_empty())
}

fn validate_resolve_input(input: &ResolveBugInput) -> Result<(), ProjectError> {
    parse_bug_ref(&input.bug_id).ok_or_else(|| ProjectError::BugRefInvalid {
        field: "bug_id",
        value: input.bug_id.clone(),
    })?;
    for (field, present) in foreign_resolution_fields(input) {
        if present {
            return Err(ProjectError::ResolutionFieldConflict {
                outcome: input.outcome.as_str().to_owned(),
                field,
            });
        }
    }
    match input.outcome {
        BugOutcome::Fixed => {
            let hash =
                require_resolution_field(input, "commit_hash", input.commit_hash.as_deref())?;
            crate::git::validate_commit_hash(hash)?;
            require_resolution_field(input, "fix_approach", input.fix_approach.as_deref())?;
        }
        BugOutcome::Unresolved => {
            require_resolution_field(
                input,
                "unresolved_reason",
                input.unresolved_reason.as_deref(),
            )?;
        }
        BugOutcome::Closed => {
            if input.close_kind.is_none() {
                return Err(ProjectError::ResolutionFieldMissing {
                    outcome: input.outcome.as_str().to_owned(),
                    field: "close_kind",
                });
            }
            require_resolution_field(input, "close_reason", input.close_reason.as_deref())?;
        }
    }
    Ok(())
}

fn foreign_resolution_fields(input: &ResolveBugInput) -> Vec<(&'static str, bool)> {
    match input.outcome {
        BugOutcome::Fixed => vec![
            ("unresolved_reason", input.unresolved_reason.is_some()),
            ("close_kind", input.close_kind.is_some()),
            ("close_reason", input.close_reason.is_some()),
            ("duplicate_of", input.duplicate_of.is_some()),
        ],
        BugOutcome::Unresolved => vec![
            ("commit_hash", input.commit_hash.is_some()),
            ("fix_approach", input.fix_approach.is_some()),
            ("close_kind", input.close_kind.is_some()),
            ("close_reason", input.close_reason.is_some()),
            ("duplicate_of", input.duplicate_of.is_some()),
        ],
        BugOutcome::Closed => vec![
            ("commit_hash", input.commit_hash.is_some()),
            ("fix_approach", input.fix_approach.is_some()),
            ("unresolved_reason", input.unresolved_reason.is_some()),
        ],
    }
}

fn require_resolution_field<'a>(
    input: &ResolveBugInput,
    field: &'static str,
    value: Option<&'a str>,
) -> Result<&'a str, ProjectError> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or(ProjectError::ResolutionFieldMissing {
            outcome: input.outcome.as_str().to_owned(),
            field,
        })
}

fn normalized_some(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recurrence::{build_bug_chain_context, full_edge_count};

    #[test]
    fn read_face_helpers_are_wired_to_pure_functions() {
        let rows: Vec<BugRow> = Vec::new();
        assert!(build_bug_chain_context(&rows, "x").is_none());
        assert_eq!(full_edge_count(&rows, "x"), 0);
    }
}
