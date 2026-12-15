//! Spec 联动（spec 2.10 第 5 步，裁决 28）：调度域直接依赖规格域。
//!
//! 两个写入口各自 `BEGIN IMMEDIATE` 短事务，失败由调用方折叠进结构化诊断、
//! 不回滚已落账的领取或结算：
//! - `ensure_spec_in_progress`：容器任务首次被领取时，规格 approved → in_progress；
//! - `advance_on_settlement`：任务结算后按 AC 投影推进目标（pending → in_progress →
//!   auto_reviewing，回退 auto_reviewing/awaiting_confirmation → in_progress），
//!   全部目标 completed 时规格 in_progress → awaiting_acceptance（链式收口）。
//!
//! 判定与写入分离：`decide_goal_advance` 与 `CriterionProjection` 是纯函数，时钟与
//! 库不进入判定表；对齐语义复用 task-kernel 的 `align_settled_criterion`（归一化
//! 相等优先、短边 ≥ 六成的互为前缀），与 dsh `goal-advance.ts@91a4736d` 同判。

use std::fmt;

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use forge_spec::machines::{GOAL_MACHINE, GoalStatus, SPEC_MACHINE, SpecStatus};
use forge_spec::repos::{Repos, TransitionInsert, spec_status_to_str};
use forge_task::submit::{align_settled_criterion, has_proper_prefix_pair};
use rusqlite::{Connection, OptionalExtension, params};

use crate::errors::DispatchError;

const ACTOR: &str = "plugin-tool";

/// 单个目标的流转（诊断与测试观测用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalMove {
    pub goal_id: String,
    pub from: GoalStatus,
    pub to: GoalStatus,
}

/// 单条规格判据的投影作面（纯聚合，零 IO）。
#[expect(
    clippy::struct_excessive_bools,
    reason = "判策表的四个独立布尔信号与 dsh GoalAcProjection 同形，改枚举会让判定表更难读"
)]
#[derive(Debug)]
pub struct CriterionProjection {
    pub ac_count: usize,
    pub any_no_task_data: bool,
    pub has_activity: bool,
    pub all_met: bool,
    pub any_unmet_or_unmatched: bool,
}

impl CriterionProjection {
    #[must_use]
    pub fn of(states: &[CriterionState]) -> Self {
        Self {
            ac_count: states.len(),
            any_no_task_data: states.contains(&CriterionState::NoTaskData),
            has_activity: states
                .iter()
                .any(|s| matches!(s, CriterionState::Met | CriterionState::Unmet)),
            all_met: !states.is_empty() && states.iter().all(|s| *s == CriterionState::Met),
            any_unmet_or_unmatched: states.contains(&CriterionState::Unmet),
        }
    }
}

/// 单条规格判据的投影态（dsh `AcProjectionState` 四值封闭）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CriterionState {
    Met,
    Unmet,
    NoTaskData,
}

/// 推进判策（dsh `decideAdvance` 六分支平铺）：completed 终态与无据不判恒 hold。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvanceDecision {
    Start,
    Advance,
    Revert,
    Hold,
}

impl fmt::Display for AdvanceDecision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Start => "start",
            Self::Advance => "advance",
            Self::Revert => "revert",
            Self::Hold => "hold",
        })
    }
}

#[must_use]
pub fn decide_goal_advance(
    current: GoalStatus,
    projection: &CriterionProjection,
    spec_status: SpecStatus,
) -> AdvanceDecision {
    if current == GoalStatus::Completed {
        return AdvanceDecision::Hold;
    }
    if projection.ac_count == 0 || projection.any_no_task_data {
        return AdvanceDecision::Hold;
    }
    match current {
        GoalStatus::Pending => {
            if spec_status == SpecStatus::InProgress && projection.has_activity {
                AdvanceDecision::Start
            } else {
                AdvanceDecision::Hold
            }
        }
        GoalStatus::InProgress => {
            if projection.all_met && spec_status == SpecStatus::InProgress {
                AdvanceDecision::Advance
            } else {
                AdvanceDecision::Hold
            }
        }
        GoalStatus::AutoReviewing | GoalStatus::AwaitingConfirmation => {
            if projection.any_unmet_or_unmatched
                && matches!(
                    spec_status,
                    SpecStatus::InProgress | SpecStatus::AwaitingAcceptance
                )
            {
                AdvanceDecision::Revert
            } else {
                AdvanceDecision::Hold
            }
        }
        GoalStatus::Completed => AdvanceDecision::Hold,
    }
}

fn goal_status_of(value: &str) -> Option<GoalStatus> {
    match value {
        "pending" => Some(GoalStatus::Pending),
        "in_progress" => Some(GoalStatus::InProgress),
        "auto_reviewing" => Some(GoalStatus::AutoReviewing),
        "awaiting_confirmation" => Some(GoalStatus::AwaitingConfirmation),
        "completed" => Some(GoalStatus::Completed),
        _ => None,
    }
}

fn now_of(clock: &dyn Clock) -> String {
    clock.now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// 容器任务首次被领取时的规格开工：approved → in_progress；spec 缺席（容器不是
/// 规格）或已流转过时零写入，返回 None。
pub fn ensure_spec_in_progress(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<Option<(String, String)>, DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = ensure_spec_in_progress_in_open_transaction(conn, clock, project_key, slug);
    match outcome {
        Ok(hop) => {
            conn.execute_batch("COMMIT")?;
            Ok(hop)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

fn ensure_spec_in_progress_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<Option<(String, String)>, DispatchError> {
    let repos = Repos::new(conn);
    let Some(spec) = repos
        .specs
        .get_by_slug(project_key, slug)
        .map_err(DispatchError::from)?
    else {
        return Ok(None);
    };
    if spec.status != SpecStatus::Approved {
        return Ok(None);
    }
    hop_spec(conn, clock, &spec.id, spec.status, SpecStatus::InProgress)?;
    Ok(Some((
        spec_status_to_str(spec.status).to_owned(),
        spec_status_to_str(SpecStatus::InProgress).to_owned(),
    )))
}

fn hop_spec(
    conn: &Connection,
    clock: &dyn Clock,
    spec_id: &str,
    from: SpecStatus,
    to: SpecStatus,
) -> Result<(), DispatchError> {
    let updated = Repos::new(conn)
        .specs
        .update_status(spec_id, from, to, &now_of(clock))
        .map_err(DispatchError::from)?;
    if !updated {
        return Err(illegal_spec_transition(from, to));
    }
    Repos::new(conn)
        .transitions
        .append(&TransitionInsert {
            entity_kind: "spec",
            entity_id: spec_id,
            from_status: spec_status_to_str(from),
            to_status: spec_status_to_str(to),
            note: None,
            actor: ACTOR,
            created_at: &now_of(clock),
        })
        .map_err(DispatchError::from)?;
    Ok(())
}

fn illegal_spec_transition(from: SpecStatus, to: SpecStatus) -> DispatchError {
    DispatchError::InvalidStoredValue {
        field: "spec_transition",
        value: format!("{} → {}", spec_status_to_str(from), spec_status_to_str(to)),
    }
}

/// 结算后的目标推进（成功与受阻结算都跑）：投影现算 → 逐 goal 判定与写入 →
/// 全部目标 completed 且规格 in_progress 时的链式收口。返回流转行（信息级）。
pub fn advance_on_settlement(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<Vec<String>, DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = advance_on_settlement_in_open_transaction(conn, clock, project_key, slug);
    match outcome {
        Ok(lines) => {
            conn.execute_batch("COMMIT")?;
            Ok(lines)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

fn advance_on_settlement_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<Vec<String>, DispatchError> {
    let repos = Repos::new(conn);
    let Some(spec) = repos
        .specs
        .get_by_slug(project_key, slug)
        .map_err(DispatchError::from)?
    else {
        return Ok(Vec::new());
    };
    let goals = repos
        .specs
        .list_goals_by_spec(&spec.id)
        .map_err(DispatchError::from)?;
    if goals.is_empty() {
        return Ok(Vec::new());
    }

    let tasks = container_task_criteria(conn, project_key, slug)?;
    let mut lines = Vec::new();
    let mut statuses: Vec<GoalStatus> = Vec::with_capacity(goals.len());
    for goal in &goals {
        let current =
            goal_status_of(&goal.goal_status).ok_or_else(|| DispatchError::InvalidStoredValue {
                field: "goal_status",
                value: goal.goal_status.clone(),
            })?;
        statuses.push(current);
        let acs = repos
            .specs
            .list_acs_by_goal(&goal.id)
            .map_err(DispatchError::from)?;
        let states: Vec<CriterionState> = acs
            .iter()
            .map(|ac| project_criterion(conn, &tasks, &ac.criterion))
            .collect::<Result<Vec<_>, DispatchError>>()?;
        let projection = CriterionProjection::of(&states);
        let mut current = current;
        loop {
            let decision = decide_goal_advance(current, &projection, spec.status);
            if decision == AdvanceDecision::Hold {
                break;
            }
            let to = match decision {
                AdvanceDecision::Advance => GoalStatus::AutoReviewing,
                _ => GoalStatus::InProgress,
            };
            if !GOAL_MACHINE.can_transition(current, to) {
                break;
            }
            update_goal_status(conn, &goal.id, current, to, &now_of(clock))?;
            lines.push(format!(
                "goal #{} [{}] {} → {}（{decision}）",
                goal.sort_key,
                goal.title,
                goal_status_of_to_str(current),
                goal_status_of_to_str(to)
            ));
            if let Some(latest) = statuses.last_mut() {
                *latest = to;
            }
            current = to;
        }
    }

    if statuses.iter().all(|s| *s == GoalStatus::Completed)
        && spec.status == SpecStatus::InProgress
        && SPEC_MACHINE.can_transition(spec.status, SpecStatus::AwaitingAcceptance)
    {
        hop_spec(
            conn,
            clock,
            &spec.id,
            spec.status,
            SpecStatus::AwaitingAcceptance,
        )?;
        lines.push(format!(
            "spec {} → {}（goals 全部完成）",
            spec_status_to_str(spec.status),
            spec_status_to_str(SpecStatus::AwaitingAcceptance)
        ));
    }
    Ok(lines)
}

/// retro-done 收口（spec 2.10 第 5 步）：待确认且复核通过（投影全 met）的目标自动完成。
/// 幂等：仅 `awaiting_confirmation` 且投影全 `met` 的目标流转到 `completed`。
pub fn auto_complete_goals_on_retro_done(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<Vec<String>, DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = auto_complete_goals_in_open_transaction(conn, clock, project_key, slug);
    match outcome {
        Ok(lines) => {
            conn.execute_batch("COMMIT")?;
            Ok(lines)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

fn auto_complete_goals_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<Vec<String>, DispatchError> {
    let repos = Repos::new(conn);
    let Some(spec) = repos
        .specs
        .get_by_slug(project_key, slug)
        .map_err(DispatchError::from)?
    else {
        return Ok(Vec::new());
    };
    let goals = repos
        .specs
        .list_goals_by_spec(&spec.id)
        .map_err(DispatchError::from)?;
    if goals.is_empty() {
        return Ok(Vec::new());
    }
    let tasks = container_task_criteria(conn, project_key, slug)?;
    let mut lines = Vec::new();
    for goal in &goals {
        let current =
            goal_status_of(&goal.goal_status).ok_or_else(|| DispatchError::InvalidStoredValue {
                field: "goal_status",
                value: goal.goal_status.clone(),
            })?;
        if current != GoalStatus::AwaitingConfirmation {
            continue;
        }
        let acs = repos
            .specs
            .list_acs_by_goal(&goal.id)
            .map_err(DispatchError::from)?;
        let states: Vec<CriterionState> = acs
            .iter()
            .map(|ac| project_criterion(conn, &tasks, &ac.criterion))
            .collect::<Result<Vec<_>, DispatchError>>()?;
        if !CriterionProjection::of(&states).all_met {
            continue;
        }
        if !GOAL_MACHINE.can_transition(current, GoalStatus::Completed) {
            continue;
        }
        update_goal_status(
            conn,
            &goal.id,
            current,
            GoalStatus::Completed,
            &now_of(clock),
        )?;
        lines.push(format!(
            "goal #{} [{}] awaiting_confirmation → completed（retro-done 自动确认）",
            goal.sort_key, goal.title
        ));
    }
    Ok(lines)
}

fn update_goal_status(
    conn: &Connection,
    goal_id: &str,
    from: GoalStatus,
    to: GoalStatus,
    ts: &str,
) -> Result<(), DispatchError> {
    let from_str = goal_status_of_to_str(from);
    let to_str = goal_status_of_to_str(to);
    let changed = conn.execute(
        "UPDATE spec_goals SET goal_status = ?1, updated_at = ?2 \
         WHERE id = ?3 AND goal_status = ?4",
        params![to_str, ts, goal_id, from_str],
    )?;
    if changed != 1 {
        return Err(DispatchError::InvalidStoredValue {
            field: "goal_status",
            value: format!("{from_str} → {to_str}"),
        });
    }
    Repos::new(conn)
        .transitions
        .append(&TransitionInsert {
            entity_kind: "goal",
            entity_id: goal_id,
            from_status: from_str,
            to_status: to_str,
            note: None,
            actor: ACTOR,
            created_at: ts,
        })
        .map_err(DispatchError::from)?;
    Ok(())
}

fn goal_status_of_to_str(status: GoalStatus) -> &'static str {
    match status {
        GoalStatus::Pending => "pending",
        GoalStatus::InProgress => "in_progress",
        GoalStatus::AutoReviewing => "auto_reviewing",
        GoalStatus::AwaitingConfirmation => "awaiting_confirmation",
        GoalStatus::Completed => "completed",
    }
}

/// 容器任务的定义判据集（`(task_id, definition_criteria)` 清单，ac_json 缺省为空）。
fn container_task_criteria(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<Vec<(String, Vec<String>)>, DispatchError> {
    let mut statement = conn.prepare(
        "SELECT id, IFNULL(ac_json, '[]') FROM task_tasks \
         WHERE project_key = ?1 AND slug = ?2 ORDER BY local_id",
    )?;
    let rows = statement
        .query_map(params![project_key, slug], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, json)| {
            let criteria: Vec<String> =
                serde_json::from_str(&json).map_err(|_| DispatchError::InvalidStoredValue {
                    field: "ac_json",
                    value: json,
                })?;
            Ok((id, criteria))
        })
        .collect()
}

/// 每张任务的最新结算行（result 与按序 ac_results），无结算为 None。
#[derive(Debug)]
struct LatestSettlement {
    result: String,
    items: Vec<(String, bool)>,
}

/// `ac_results_json` 条目形状（对象形，与结算门写入一致）。
#[derive(Debug, serde::Deserialize)]
struct AcResultItem {
    criterion: String,
    met: bool,
}

fn latest_settlement(
    conn: &Connection,
    task_id: &str,
) -> Result<Option<LatestSettlement>, DispatchError> {
    let row: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT result, ac_results_json FROM task_settlements \
             WHERE task_id = ?1 ORDER BY seq DESC LIMIT 1",
            params![task_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((result, json)) = row else {
        return Ok(None);
    };
    let items = match json {
        Some(json) => serde_json::from_str::<Vec<AcResultItem>>(&json)
            .map_err(|_| DispatchError::InvalidStoredValue {
                field: "ac_results_json",
                value: json,
            })?
            .into_iter()
            .map(|item| (item.criterion, item.met))
            .collect(),
        None => Vec::new(),
    };
    Ok(Some(LatestSettlement { result, items }))
}

/// 单条规格判据的投影现算：命中 = 容器内定义判据与之对齐（对齐语义同结算门）的
/// 任务；全部命中任务的最新结算都为 success 且该条 met 才记 met，任一命中任务
/// 无结算或未达成即 unmet，零命中即 no-task-data。结算行读坏即显式报错。
fn project_criterion(
    conn: &Connection,
    tasks: &[(String, Vec<String>)],
    criterion: &str,
) -> Result<CriterionState, DispatchError> {
    let mut matched = 0usize;
    for (task_id, definition) in tasks {
        let definition_refs: Vec<&str> = definition.iter().map(String::as_str).collect();
        let allow_prefix = !has_proper_prefix_pair(&definition_refs);
        let Some(index) = align_settled_criterion(criterion, &definition_refs, 0, allow_prefix)
        else {
            continue;
        };
        matched += 1;
        let met = latest_settlement(conn, task_id)?
            .filter(|settlement| settlement.result == "success")
            .and_then(|settled| settled.items.get(index).map(|(_, met)| *met))
            .unwrap_or(false);
        if !met {
            return Ok(CriterionState::Unmet);
        }
    }
    Ok(if matched == 0 {
        CriterionState::NoTaskData
    } else {
        CriterionState::Met
    })
}

#[cfg(test)]
mod tests {
    use super::{AdvanceDecision, CriterionProjection, CriterionState, decide_goal_advance};
    use forge_spec::machines::{GoalStatus, SpecStatus};

    fn projection(states: &[CriterionState]) -> CriterionProjection {
        CriterionProjection::of(states)
    }

    #[test]
    fn completed_goal_and_empty_or_taskless_projections_hold() {
        let taskless = projection(&[CriterionState::NoTaskData]);
        assert_eq!(
            decide_goal_advance(
                GoalStatus::Completed,
                &projection(&[CriterionState::Met]),
                SpecStatus::InProgress
            ),
            AdvanceDecision::Hold
        );
        assert_eq!(
            decide_goal_advance(GoalStatus::Pending, &taskless, SpecStatus::InProgress),
            AdvanceDecision::Hold
        );
        assert_eq!(
            decide_goal_advance(
                GoalStatus::Pending,
                &projection(&[]),
                SpecStatus::InProgress
            ),
            AdvanceDecision::Hold
        );
    }

    #[test]
    fn pending_goal_starts_only_when_spec_is_in_progress_with_activity() {
        let active = projection(&[CriterionState::Unmet]);
        assert_eq!(
            decide_goal_advance(GoalStatus::Pending, &active, SpecStatus::InProgress),
            AdvanceDecision::Start
        );
        assert_eq!(
            decide_goal_advance(GoalStatus::Pending, &active, SpecStatus::Approved),
            AdvanceDecision::Hold
        );
    }

    #[test]
    fn in_progress_goal_advances_when_all_met_and_spec_in_progress() {
        let all_met = projection(&[CriterionState::Met, CriterionState::Met]);
        assert_eq!(
            decide_goal_advance(GoalStatus::InProgress, &all_met, SpecStatus::InProgress),
            AdvanceDecision::Advance
        );
        assert_eq!(
            decide_goal_advance(
                GoalStatus::InProgress,
                &all_met,
                SpecStatus::AwaitingAcceptance
            ),
            AdvanceDecision::Hold
        );
        let partial = projection(&[CriterionState::Met, CriterionState::Unmet]);
        assert_eq!(
            decide_goal_advance(GoalStatus::InProgress, &partial, SpecStatus::InProgress),
            AdvanceDecision::Hold
        );
    }

    #[test]
    fn reviewing_goal_reverts_on_unmet_signal() {
        let unmet = projection(&[CriterionState::Unmet]);
        for current in [GoalStatus::AutoReviewing, GoalStatus::AwaitingConfirmation] {
            assert_eq!(
                decide_goal_advance(current, &unmet, SpecStatus::InProgress),
                AdvanceDecision::Revert
            );
            assert_eq!(
                decide_goal_advance(current, &unmet, SpecStatus::AwaitingAcceptance),
                AdvanceDecision::Revert
            );
        }
        assert_eq!(
            decide_goal_advance(GoalStatus::AutoReviewing, &unmet, SpecStatus::Approved),
            AdvanceDecision::Hold
        );
    }

    #[test]
    fn zero_ac_projection_holds_even_when_pending() {
        assert_eq!(
            decide_goal_advance(
                GoalStatus::Pending,
                &projection(&[]),
                SpecStatus::InProgress
            ),
            AdvanceDecision::Hold
        );
    }
}
