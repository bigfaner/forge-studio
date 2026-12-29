//! 概览 KPI（api-usage §2.1）：待裁决复用四行集合口径，AC 走 `ac_projection` 单源。

use rusqlite::{Connection, params};

use crate::pending;
use crate::studio_read::ac_projection;
use crate::studio_read::types::{OverviewSummary, ReadError};
use crate::studio_read::workers;
use crate::studio_read::{WORKER_SLOT_CAPACITY, awaiting_items, map_dispatch, open_bug_total};

pub fn overview_summary(
    conn: &Connection,
    project_key: &str,
) -> Result<OverviewSummary, ReadError> {
    let awaiting = awaiting_items(conn, std::slice::from_ref(&project_key.to_owned()))?
        .remove(project_key)
        .unwrap_or_default();
    let pending_decisions = u64::try_from(
        pending::pending_decisions(conn, &awaiting, project_key)
            .map_err(|error| map_dispatch(&error))?
            .len(),
    )
    .unwrap_or(u64::MAX);
    let awaiting_acceptance_specs =
        u64::try_from(awaiting.iter().filter(|item| item.kind == "spec").count())
            .unwrap_or(u64::MAX);
    let active_specs = active_spec_total(conn, project_key)?;
    let (ac_met, ac_total) = project_ac_totals(conn, project_key)?;
    Ok(OverviewSummary {
        pending_decisions,
        awaiting_acceptance_specs,
        active_specs,
        ac_met,
        ac_total,
        open_bugs: open_bug_total(conn, project_key)?,
        running_workers: u64::try_from(workers::active_workers(conn, project_key)?.len())
            .unwrap_or(u64::MAX),
        max_slots: WORKER_SLOT_CAPACITY,
    })
}

fn active_spec_total(conn: &Connection, project_key: &str) -> Result<u64, ReadError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM spec_specs WHERE project_key = ?1 AND spec_status NOT IN ('completed', 'discarded')",
        params![project_key],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(count).unwrap_or(0))
}

fn project_ac_totals(conn: &Connection, project_key: &str) -> Result<(u64, u64), ReadError> {
    let mut statement = conn.prepare("SELECT id, slug FROM spec_specs WHERE project_key = ?1")?;
    let specs = statement
        .query_map(params![project_key], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let totals = ac_projection::spec_ac_totals_batch(conn, project_key, &specs)?;
    let met = totals.values().map(|t| t.met).sum();
    let total = totals.values().map(|t| t.total).sum();
    Ok((met, total))
}
