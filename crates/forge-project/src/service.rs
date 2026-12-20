use std::collections::BTreeMap;

use crate::filter::{BugCard, ListSort};
use crate::repos::{BugRevisionRow, BugStatus, CloseKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BugOutcome {
    Fixed,
    Unresolved,
    Closed,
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
    pub by_status: BTreeMap<BugStatus, u64>,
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

#[derive(Debug, Clone, Copy, Default)]
pub struct BugService;
