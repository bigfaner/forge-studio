//! Bug 台账三面（api-usage §6）：typed 入参 → forge-project 只读读函数，
//! 筛选 / 排序 / 复发链语义单源在 forge-project，本模块只做契约转换。

use forge_project::{BugListPage, BugStats, BugStatus, GetBugResponse, ListSort, ProjectError};

use super::types::{BugIdInput, BugSort, ListBugsInput, ReadError};

pub fn bug_stats(
    conn: &rusqlite::Connection,
    input: &super::types::BugStatsInput,
) -> Result<BugStats, ReadError> {
    let statuses = parse_statuses(&input.status)?;
    let inner = forge_project::BugStatsInput {
        project_key: &input.project_key,
        status: &statuses,
        search: input.search.as_deref(),
        error_types: &input.error_types,
        recurrence_only: input.recurrence_only,
    };
    forge_project::bug_stats(conn, &inner).map_err(|error| map_bug_error("BugStatsInput", error))
}

pub fn bug_list(
    conn: &rusqlite::Connection,
    input: &ListBugsInput,
) -> Result<BugListPage, ReadError> {
    let statuses = parse_statuses(&input.status)?;
    let inner = forge_project::ListBugsInput {
        project_key: &input.project_key,
        status: &statuses,
        search: input.search.as_deref(),
        error_types: &input.error_types,
        recurrence_only: input.recurrence_only,
        sort: ListSort::from(input.sort),
        offset: input.offset,
        limit: input.limit,
    };
    forge_project::list_bugs(conn, &inner).map_err(|error| map_bug_error("ListBugsInput", error))
}

pub fn bug_detail(
    conn: &rusqlite::Connection,
    input: &BugIdInput,
) -> Result<GetBugResponse, ReadError> {
    forge_project::get_bug(conn, &input.bug_id).map_err(|error| map_bug_error("BugIdInput", error))
}

fn parse_statuses(values: &[String]) -> Result<Vec<BugStatus>, ReadError> {
    values.iter().map(|raw| parse_status(raw)).collect()
}

fn parse_status(raw: &str) -> Result<BugStatus, ReadError> {
    match raw {
        "open" => Ok(BugStatus::Open),
        "fixed" => Ok(BugStatus::Fixed),
        "unresolved" => Ok(BugStatus::Unresolved),
        "closed" => Ok(BugStatus::Closed),
        other => Err(ReadError::InvalidEnum {
            on: "status",
            detail: format!("`{other}` is not one of open|fixed|unresolved|closed"),
        }),
    }
}

impl From<BugSort> for ListSort {
    fn from(sort: BugSort) -> Self {
        match sort {
            BugSort::Active => Self::Active,
            BugSort::Created => Self::Created,
        }
    }
}

fn map_bug_error(on: &'static str, error: ProjectError) -> ReadError {
    match error {
        ProjectError::Sqlite(sqlite) | ProjectError::Busy(sqlite) => ReadError::Sqlite(sqlite),
        other => ReadError::InvalidField {
            on,
            detail: format!("{} [{}]", other, other.code()),
        },
    }
}
