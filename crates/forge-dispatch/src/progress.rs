//! `progress` 流写入、`attempt.stalled` 超时告警写入口与 retro-done 收口路由后处理
//! （spec 2.11）。场景码封闭词表在 [`crate::events::ProgressScenario`] 单源；
//! 执行超时只写告警不改任务状态（同 `attempt_id` + `kind` 去重，hook 管线接入另行挂载）；
//! 收口后处理依次做链节点完成、待确认目标自动确认、收口进度行与四项飞轮指标，
//! 各步 fail-soft 折进结构化诊断行。

use forge_infra::ports::Clock;
use forge_task::checkpoints::{
    CheckpointMark, MetricsSettlement, compute_container_metrics, list_checkpoints,
};
use forge_task::list::{ListSort, ListTasksInput, list_tasks};
use forge_task::repos::SettlementRepo;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::claim::{ProgressPayload, container_counts};
use crate::errors::DispatchError;
use crate::events::{DispatchAppend, EventLog, EventType, ProgressScenario, Stream};
use crate::schedule::ScheduleLog;

/// 进度行入参：场景码取封闭词表，载荷契约见 design §2 流 5。
#[derive(Debug)]
pub struct ProgressEntry<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub scenario: ProgressScenario,
    pub status: &'a str,
    pub local_id: Option<&'a str>,
    pub task_id: Option<&'a str>,
    pub session_id: Option<&'a str>,
}

/// 独立短事务追加一行进度事件。
pub fn record_progress(
    conn: &Connection,
    clock: &dyn Clock,
    entry: &ProgressEntry<'_>,
) -> Result<(), DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = record_progress_in_open_transaction(conn, clock, entry);
    if outcome.is_ok() {
        conn.execute_batch("COMMIT")?;
    } else {
        let _ = conn.execute_batch("ROLLBACK");
    }
    outcome
}

/// 在调用方已开启的写事务内追加进度行（与领取/结算/处置事件同事务原子落盘时复用）。
pub fn record_progress_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    entry: &ProgressEntry<'_>,
) -> Result<(), DispatchError> {
    EventLog::new(conn, clock).append_in_open_transaction(&DispatchAppend {
        project_key: entry.project_key.to_owned(),
        slug: Some(entry.slug.to_owned()),
        event_type: EventType::Progress(entry.scenario),
        entity_id: entry.task_id.map(str::to_owned),
        session_id: entry.session_id.map(str::to_owned),
        payload: serde_json::to_value(ProgressPayload {
            verb: entry.scenario.as_str().to_owned(),
            status: entry.status.to_owned(),
            local_id: entry.local_id.map(str::to_owned),
            counts: container_counts(conn, entry.project_key, entry.slug)?,
        })?,
    })?;
    Ok(())
}

/// 超时告警种类（design §2 流 2 的 `kind` 封闭两值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StalledKind {
    DispatchTimeout,
    ExecutionTimeout,
}

impl StalledKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DispatchTimeout => "dispatch_timeout",
            Self::ExecutionTimeout => "execution_timeout",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttemptStalledPayload {
    pub task_id: String,
    pub kind: String,
    pub elapsed_secs: u64,
}

#[derive(Debug)]
pub struct StalledInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub attempt_id: &'a str,
    pub task_id: &'a str,
    pub kind: StalledKind,
    pub elapsed_secs: u64,
}

/// 执行超时告警（同 `attempt_id` + `kind` 去重仅记一次，不改任务状态、不记待裁决）。
/// 返回是否写入。
pub fn record_attempt_stalled(
    conn: &Connection,
    clock: &dyn Clock,
    input: &StalledInput<'_>,
) -> Result<bool, DispatchError> {
    let events = EventLog::new(conn, clock).list_by_entity(
        input.project_key,
        Stream::Attempt,
        input.attempt_id,
    )?;
    let already_stalled = events.iter().any(|event| {
        event.event_type == EventType::AttemptStalled
            && serde_json::from_str::<AttemptStalledPayload>(&event.payload_json)
                .is_ok_and(|payload| payload.kind == input.kind.as_str())
    });
    if already_stalled {
        return Ok(false);
    }
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = stalled_in_open_transaction(conn, clock, input);
    if outcome.is_ok() {
        conn.execute_batch("COMMIT")?;
    } else {
        let _ = conn.execute_batch("ROLLBACK");
    }
    outcome
}

fn stalled_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    input: &StalledInput<'_>,
) -> Result<bool, DispatchError> {
    EventLog::new(conn, clock).append_in_open_transaction(&DispatchAppend {
        project_key: input.project_key.to_owned(),
        slug: Some(input.slug.to_owned()),
        event_type: EventType::AttemptStalled,
        entity_id: Some(input.attempt_id.to_owned()),
        session_id: None,
        payload: serde_json::to_value(AttemptStalledPayload {
            task_id: input.task_id.to_owned(),
            kind: input.kind.as_str().to_owned(),
            elapsed_secs: input.elapsed_secs,
        })?,
    })?;
    Ok(true)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlywheelPayload {
    pub first_pass_rate: f64,
    pub rework_ratio: f64,
    pub review_waves: u32,
    pub fix_density: f64,
}

/// 四项飞轮指标现算（复用内核 `compute_container_metrics`，复核来源行不计）。
pub fn flywheel_metrics(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<FlywheelPayload, DispatchError> {
    let repo = SettlementRepo::new(conn);
    let mut settlements: Vec<(forge_task::repos::SettlementRow, String)> = Vec::new();
    for card in list_tasks(
        conn,
        &ListTasksInput {
            project_key,
            slug: Some(slug),
            status_filter: &[],
            search: None,
            sort: ListSort::Active,
        },
    )
    .map_err(DispatchError::from)?
    {
        for row in repo.list_by_task(&card.task_id)? {
            let task_id = row.task_id.clone();
            settlements.push((row, task_id));
        }
    }
    let review_waves = u64::try_from(
        list_checkpoints(conn, project_key, slug)
            .map_err(DispatchError::from)?
            .iter()
            .filter(|checkpoint| matches!(checkpoint.mark, CheckpointMark::ReviewWaveN))
            .count(),
    )
    .unwrap_or(u64::MAX);
    let rows: Vec<MetricsSettlement<'_>> = settlements
        .iter()
        .map(|(row, task_id)| MetricsSettlement {
            task_id,
            seq: row.seq,
            created_at: &row.created_at,
            result: &row.result,
            fix_root_id: row.fix_root_id.as_deref(),
            commit_hash: row.commit_hash.as_deref(),
            evidence_json: row.evidence_json.as_deref(),
        })
        .collect();
    let metrics = compute_container_metrics(&rows, review_waves);
    Ok(FlywheelPayload {
        first_pass_rate: metrics.first_pass_rate,
        rework_ratio: metrics.rework_ratio,
        review_waves: u32::try_from(metrics.review_waves).unwrap_or(u32::MAX),
        fix_density: metrics.fix_density,
    })
}

/// 飞轮指标的 `entity_id` 锚：当前运行，已结束取最近一次开启；从未开启返回 `None`。
fn flywheel_run_id(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<Option<String>, DispatchError> {
    let events = EventLog::new(conn, clock).list_by_scope(project_key, Stream::Run, Some(slug))?;
    let folded = crate::runs::fold(&events).run_id.or_else(|| {
        events
            .iter()
            .rev()
            .find(|event| event.event_type == EventType::RunOpened)
            .and_then(|event| event.entity_id.clone())
    });
    Ok(folded)
}

/// 独立短事务落 `run.flywheel_recorded`；容器从未开启运行时零写入。
pub fn record_flywheel(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<Option<FlywheelPayload>, DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = flywheel_in_open_transaction(conn, clock, project_key, slug);
    if outcome.is_ok() {
        conn.execute_batch("COMMIT")?;
    } else {
        let _ = conn.execute_batch("ROLLBACK");
    }
    outcome
}

fn flywheel_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<Option<FlywheelPayload>, DispatchError> {
    let Some(run_id) = flywheel_run_id(conn, clock, project_key, slug)? else {
        return Ok(None);
    };
    let payload = flywheel_metrics(conn, project_key, slug)?;
    EventLog::new(conn, clock).append_in_open_transaction(&DispatchAppend {
        project_key: project_key.to_owned(),
        slug: Some(slug.to_owned()),
        event_type: EventType::RunFlywheelRecorded,
        entity_id: Some(run_id),
        session_id: None,
        payload: serde_json::to_value(&payload)?,
    })?;
    Ok(Some(payload))
}

/// retro-done 收口路由后处理（design §4）：链节点完成（幂等，链外零写入）、
/// 待确认且复核通过的目标自动完成、收口进度行（`loop/finish-all`）与四项飞轮指标。
/// 各步 fail-soft：失败折进结构化诊断行，不影响已落账的检查点。
pub fn on_retro_done(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Vec<String> {
    let mut lines = Vec::new();
    match ScheduleLog::new(conn, clock).mark_node_done(project_key, slug) {
        Ok(outcome) if outcome.applied => lines.push(format!(
            "[schedule] node_done {slug}（chain_closed={}）",
            outcome.chain_closed
        )),
        Ok(_) => {}
        Err(error) => lines.push(format!(
            "[{}] schedule node_done failed：{error}",
            error.code()
        )),
    }
    match crate::linkage::auto_complete_goals_on_retro_done(conn, clock, project_key, slug) {
        Ok(moves) => {
            for goal_move in moves {
                lines.push(format!("[spec-linkage] {goal_move}"));
            }
        }
        Err(error) => lines.push(format!(
            "[{}] goal auto-confirm failed：{error}",
            error.code()
        )),
    }
    let entry = ProgressEntry {
        project_key,
        slug,
        scenario: ProgressScenario::LoopFinishAll,
        status: "completed",
        local_id: None,
        task_id: None,
        session_id: None,
    };
    if let Err(error) = record_progress(conn, clock, &entry) {
        lines.push(format!(
            "[{0}] progress loop/finish-all failed：{error}",
            error.code()
        ));
    }
    match record_flywheel(conn, clock, project_key, slug) {
        Ok(Some(payload)) => lines.push(format!(
            "[flywheel] firstPassRate={:.2} reworkRatio={:.2} reviewWaves={} fixDensity={:.2}",
            payload.first_pass_rate,
            payload.rework_ratio,
            payload.review_waves,
            payload.fix_density
        )),
        Ok(None) => {}
        Err(error) => lines.push(format!("[{}] flywheel failed：{error}", error.code())),
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::ProgressScenario;

    #[test]
    fn stalled_kind_is_the_closed_two_value_vocabulary() {
        assert_eq!(StalledKind::DispatchTimeout.as_str(), "dispatch_timeout");
        assert_eq!(StalledKind::ExecutionTimeout.as_str(), "execution_timeout");
    }

    #[test]
    fn progress_scenario_table_is_closed_and_round_trips() {
        const ALL: [ProgressScenario; 16] = [
            ProgressScenario::ClaimNew,
            ProgressScenario::ClaimSpawned,
            ProgressScenario::ClaimInterrupted,
            ProgressScenario::TaskComplete,
            ProgressScenario::SettleOutOfBand,
            ProgressScenario::BlockedWithFix,
            ProgressScenario::BlockedAutoFixed,
            ProgressScenario::BlockedSplit,
            ProgressScenario::BlockedWaitExternal,
            ProgressScenario::BlockedAskUser,
            ProgressScenario::LoopBlockedPool,
            ProgressScenario::LoopFinishAll,
            ProgressScenario::LoopTriage,
            ProgressScenario::SuspendLandingRejected,
            ProgressScenario::SuspendRecurrenceEscalation,
            ProgressScenario::PoolPending,
        ];
        let mut codes: Vec<&str> = ALL.iter().map(|scenario| scenario.as_str()).collect();
        codes.sort_unstable();
        let unique = codes.len()
            == codes
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len();
        assert!(unique, "场景码词表内不得出现重复取值");
        for scenario in ALL {
            assert_eq!(
                ProgressScenario::parse(scenario.as_str()),
                Some(scenario),
                "{} 必须可回解析",
                scenario.as_str()
            );
        }
    }
}
