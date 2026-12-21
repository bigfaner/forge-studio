//! 任务详情卡（api-usage §5.2）：内核 `query_task`（include 四节全开）+ `task_detail`
//! + 该任务最新一条结算；只在点开任务弹窗时调用，装配期零 `query_task`。

use forge_task::query::{QueryInclude, QueryTaskInput, TaskDetailInput};
use rusqlite::{Connection, params};

use crate::studio_read::ac_projection;
use crate::studio_read::invalid_value;
use crate::studio_read::types::{ReadError, SettlementCard, TaskDetailCard, TaskDetailCardInput};

pub fn task_detail_card(
    conn: &Connection,
    input: &TaskDetailCardInput,
) -> Result<TaskDetailCard, ReadError> {
    let project_key = resolve_project_key(conn, &input.slug)?;
    let query = forge_task::query::query_task(
        conn,
        &QueryTaskInput {
            project_key: &project_key,
            slug: &input.slug,
            local_id: &input.local_id,
            include: QueryInclude {
                prerequisites: true,
                waiting_on_me: true,
                records: true,
                sessions: true,
            },
        },
    )
    .map_err(|error| map_task_error(&error))?;
    let task_id = query.task.task_id.clone();
    let detail = forge_task::query::task_detail(
        conn,
        &TaskDetailInput {
            project_key: &project_key,
            task_id: &task_id,
        },
    )
    .map_err(|error| map_task_error(&error))?;
    let settlement = ac_projection::latest_settlements(conn, std::slice::from_ref(&task_id))?
        .remove(&task_id)
        .map(settlement_card);
    Ok(TaskDetailCard {
        query,
        detail,
        settlement,
    })
}

fn resolve_project_key(conn: &Connection, slug: &str) -> Result<String, ReadError> {
    let mut statement =
        conn.prepare("SELECT project_key FROM spec_specs WHERE slug = ?1 ORDER BY project_key")?;
    let mut rows = statement
        .query_map(params![slug], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    match rows.len() {
        1 => Ok(rows.swap_remove(0)),
        0 => Err(invalid_value("slug", format!("spec `{slug}` not found"))),
        _ => Err(invalid_value(
            "slug",
            format!("spec `{slug}` is ambiguous across projects"),
        )),
    }
}

fn map_task_error(error: &forge_task::errors::TaskError) -> ReadError {
    ReadError::InvalidField {
        on: "task_detail_card",
        detail: error.to_string(),
    }
}

fn settlement_card(settlement: ac_projection::LatestSettlement) -> SettlementCard {
    SettlementCard {
        seq: settlement.seq,
        result: settlement.result,
        commit_hash: settlement.commit_hash,
        evidence_json: settlement.evidence_json,
        ac_results: settlement.ac_results,
    }
}
