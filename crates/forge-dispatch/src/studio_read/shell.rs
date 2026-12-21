//! 壳与全局状态（api-usage §1.1）：待裁决列复用 `pending::pending_decision_counts`。

use std::collections::HashMap;

use rusqlite::Connection;

use crate::pending;
use crate::studio_read::attempts::attempt_events_for_keys;
use crate::studio_read::types::{ProjectStatus, ReadError, ShellStatus};
use crate::studio_read::workers;
use crate::studio_read::{WORKER_SLOT_CAPACITY, awaiting_items, awaiting_pairs, open_bug_counts};

pub fn shell_status(conn: &Connection, project_keys: &[String]) -> Result<ShellStatus, ReadError> {
    if project_keys.is_empty() {
        return Ok(ShellStatus {
            pending_total: 0,
            projects: Vec::new(),
            workers_running: 0,
            max_slots: WORKER_SLOT_CAPACITY,
        });
    }
    let keys: Vec<&str> = project_keys.iter().map(String::as_str).collect();
    let awaiting = awaiting_items(conn, project_keys)?;
    let pending =
        pending::pending_decision_counts(conn, &awaiting_pairs(&awaiting, project_keys), &keys)
            .map_err(|error| crate::studio_read::map_dispatch(&error))?;
    let pending_by_key: HashMap<String, u64> = pending.into_iter().collect();
    let open_bugs = open_bug_counts(conn, project_keys)?;
    let attempt_events = attempt_events_for_keys(conn, project_keys)?;
    let mut workers_running = 0u64;
    let mut projects = Vec::with_capacity(project_keys.len());
    for key in project_keys {
        let key: &str = key;
        let running = u64::try_from(
            workers::active_workers_from(
                attempt_events
                    .get(key)
                    .map_or(&[] as &[crate::events::DispatchEvent], Vec::as_slice),
                &workers::task_index(conn, key)?,
            )
            .len(),
        )
        .unwrap_or(0);
        workers_running += running;
        projects.push(ProjectStatus {
            project_key: key.to_owned(),
            pending: pending_by_key.get(key).copied().unwrap_or(0),
            open_bugs: open_bugs.get(key).copied().unwrap_or(0),
            running_workers: running,
        });
    }
    Ok(ShellStatus {
        pending_total: projects.iter().map(|project| project.pending).sum(),
        projects,
        workers_running,
        max_slots: WORKER_SLOT_CAPACITY,
    })
}
