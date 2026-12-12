//! Objective 链式开工作点：里程碑创建 / 流转 / 移动的机制边沿两写收口。
//!
//! 判定（`decide_objective_edge`）与写点分离：服务层动词事务尾消费判定，
//! `advance` → 目标态由族语义唯一确定（`start` → `in_progress` /
//! `accept` → `awaiting_acceptance`）；机制永不触碰 `completed` 终态
//! （human-only 基）。台账行与现值写同事务两写收口。

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::Connection;

use crate::errors::{SpecError, SpecErrorCode};
use crate::machines::{MILESTONE_MACHINE, ObjectiveStatus};
use crate::repos::{AcEntry, MilestoneRow, Repos, TransitionInsert, objective_status_to_str};
use crate::specs::TransitionActor;

/// 链式边沿一次两写的一条记录（台账行 + 现值 UPDATE 成对落库）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectiveWrite {
    /// 实体判别（台账 `entity_kind` 列）。
    pub entity_kind: &'static str,
    /// 实体行 id。
    pub entity_id: String,
    /// 流转源态。
    pub from: ObjectiveStatus,
    /// 流转目标态。
    pub to: ObjectiveStatus,
}

/// 边沿触发族（本切片用到的三族；值对象输入，零 db）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectiveEdgeTrigger {
    /// 里程碑开工：`pending` 且前序全 `completed`。
    MilestoneStart {
        /// 前序里程碑是否全 `completed`（零前序视为 true）。
        predecessors_all_completed: bool,
    },
    /// 路线图开工：首个里程碑创建信号。
    RoadmapStart,
    /// 路线图待验收：全部里程碑 `completed`。
    RoadmapAccept {
        /// 全部里程碑是否 `completed`（零里程碑恒 false）。
        milestones_all_completed: bool,
    },
}

/// 边沿判定纯函数：`true` = advance（目标态两写），`false` = hold（无变化）。
#[must_use]
pub fn decide_objective_edge(current: ObjectiveStatus, trigger: &ObjectiveEdgeTrigger) -> bool {
    match trigger {
        ObjectiveEdgeTrigger::MilestoneStart {
            predecessors_all_completed,
        } => current == ObjectiveStatus::Pending && *predecessors_all_completed,
        ObjectiveEdgeTrigger::RoadmapStart => current == ObjectiveStatus::Pending,
        ObjectiveEdgeTrigger::RoadmapAccept {
            milestones_all_completed,
        } => current == ObjectiveStatus::InProgress && *milestones_all_completed,
    }
}

/// 创建写点入参（AC 条目已由里程碑服务校验并归一）。
#[derive(Debug, Clone)]
pub struct CreateMilestoneWrite {
    /// 父 roadmap 行 id。
    pub roadmap_id: String,
    /// 标题。
    pub title: String,
    /// 目标简报；`None` = 省略。
    pub brief: Option<String>,
    /// 已归一 AC 条目清单。
    pub ac_json: Vec<AcEntry>,
}

/// 移动写点入参（锚点校验由调用方在事务外完成）。
#[derive(Debug, Clone)]
pub struct MoveMilestoneWrite {
    /// 父 roadmap 行 id。
    pub roadmap_id: String,
    /// 待移动 milestone 行 id。
    pub milestone_id: String,
    /// 锚点：置于该里程碑之前。
    pub before: Option<String>,
    /// 锚点：置于该里程碑之后。
    pub after: Option<String>,
}

/// 移动出参：全量重排赋值 + 重排重判的开工两写清单。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveResult {
    /// 新 seq 赋值清单（1 起连续）。
    pub assignments: Vec<(String, i64)>,
    /// 重排重判触发的开工两写。
    pub started_writes: Vec<ObjectiveWrite>,
}

/// 创建里程碑写点（seq 链内 max+1 赋序）：首位创建即开工（两写），事务尾 roadmap
/// `pending` → `in_progress` 两写。
///
/// # Errors
/// roadmap 缺席、库级写失败。
pub fn create_milestone(
    conn: &Connection,
    input: &CreateMilestoneWrite,
    now: DateTime<Utc>,
) -> Result<MilestoneRow, SpecError> {
    let ts = ts_str(now);
    with_tx(conn, |tx| {
        let repos = Repos::new(tx);
        let roadmap = require_roadmap(&repos, &input.roadmap_id)?;
        let seq = repos.milestones.max_seq(&roadmap.id).map_err(|e| db(&e))? + 1;
        let row = MilestoneRow {
            id: crate::new_id(),
            roadmap_id: input.roadmap_id.clone(),
            seq,
            title: input.title.clone(),
            brief: input.brief.clone(),
            ac_json: input.ac_json.clone(),
            status: ObjectiveStatus::Pending,
            created_at: ts.clone(),
            updated_at: ts.clone(),
        };
        repos.milestones.insert(&row).map_err(|e| db(&e))?;
        let mut writes = Vec::new();
        // 首位（零前序）创建即开工——台账行 from='pending' actor='plugin-tool'。
        if decide_objective_edge(
            ObjectiveStatus::Pending,
            &ObjectiveEdgeTrigger::MilestoneStart {
                predecessors_all_completed: seq == 1,
            },
        ) {
            start_milestone(
                &repos,
                &row,
                &[],
                &ts,
                TransitionActor::PluginTool,
                &mut writes,
            )?;
        }
        // roadmap 开工边沿：首个里程碑创建时 pending → in_progress 两写。
        if decide_objective_edge(roadmap.status, &ObjectiveEdgeTrigger::RoadmapStart) {
            advance(
                &repos,
                &ObjectiveWrite {
                    entity_kind: "roadmap",
                    entity_id: roadmap.id.clone(),
                    from: roadmap.status,
                    to: ObjectiveStatus::InProgress,
                },
                &ts,
                TransitionActor::PluginTool,
                &mut writes,
            )?;
        }
        repos
            .milestones
            .find_by_id(&row.id)
            .map_err(|e| db(&e))?
            .ok_or_else(|| milestone_lost(&row.id))
    })
}

/// 里程碑状态流转写点：human 验收确认两写（现值守恒 + 台账行）。现值读取与边表
/// 判定都在写事务内（共库竞窗收口），UPDATE 带旧状态条件兜底（影响行数为零报
/// 非法流转并整体回滚）；事务尾链入边沿一（后继 pending 开工）与边沿三
/// （全 completed → roadmap 待验收）。
///
/// # Errors
/// milestone 缺席、非法边、须理由边缺理由、库级写失败。
pub fn transition_milestone(
    conn: &Connection,
    milestone_id: &str,
    to: ObjectiveStatus,
    note: Option<&str>,
    actor: TransitionActor,
    now: DateTime<Utc>,
) -> Result<(MilestoneRow, Vec<ObjectiveWrite>), SpecError> {
    let ts = ts_str(now);
    let note = note.map(str::to_owned);
    let writes = with_tx(conn, |tx| {
        let repos = Repos::new(tx);
        let milestone = require_milestone(&repos, milestone_id)?;
        if !MILESTONE_MACHINE.can_transition(milestone.status, to) {
            return Err(illegal_objective_transition(
                "milestone",
                milestone.status,
                to,
            ));
        }
        assert_note_when_required(&milestone, to, note.as_deref())?;
        let updated = repos
            .milestones
            .update_status(&milestone.id, milestone.status, to, &ts)
            .map_err(|e| db(&e))?;
        if !updated {
            return Err(illegal_objective_transition(
                "milestone",
                milestone.status,
                to,
            ));
        }
        repos
            .transitions
            .append(&TransitionInsert {
                entity_kind: "milestone",
                entity_id: &milestone.id,
                from_status: objective_status_to_str(milestone.status),
                to_status: objective_status_to_str(to),
                note: note.as_deref(),
                actor: actor.as_str(),
                created_at: &ts,
            })
            .map_err(|e| db(&e))?;
        if to == ObjectiveStatus::Completed {
            return chain_on_completed(&repos, &milestone.roadmap_id, &milestone.id, &ts, actor);
        }
        Ok(Vec::new())
    })?;
    let repos = Repos::new(conn);
    let fresh = repos
        .milestones
        .find_by_id(milestone_id)
        .map_err(|e| db(&e))?
        .ok_or_else(|| milestone_lost(milestone_id))?;
    Ok((fresh, writes))
}

/// 移动里程碑写点：全量重排两步同事务 + 重排重判（重排至 pending 前序全 completed →
/// 同事务开工，零活性延迟）。
///
/// # Errors
/// roadmap/milestone 缺席、库级写失败。
pub fn move_milestone(
    conn: &Connection,
    input: &MoveMilestoneWrite,
    now: DateTime<Utc>,
) -> Result<MoveResult, SpecError> {
    let ts = ts_str(now);
    let repos = Repos::new(conn);
    let roadmap = require_roadmap(&repos, &input.roadmap_id)?;
    let moved = require_milestone(&repos, &input.milestone_id)?;
    if moved.roadmap_id != roadmap.id {
        return Err(SpecError::new(
            SpecErrorCode::MilestoneUnknown,
            format!("milestone 不属于该 roadmap：{} ∉ {}", moved.id, roadmap.id),
        ));
    }
    let ordered = repos
        .milestones
        .list_by_roadmap(&roadmap.id)
        .map_err(|e| db(&e))?;
    let anchor_id = input.before.as_ref().or(input.after.as_ref());
    let anchor_id = anchor_id.filter(|id| ordered.iter().any(|m| m.id == **id));
    let Some(anchor_id) = anchor_id else {
        return Err(SpecError::new(
            SpecErrorCode::MilestoneUnknown,
            "锚点 milestone 缺席于该 roadmap",
        ));
    };
    let others: Vec<&MilestoneRow> = ordered.iter().filter(|m| m.id != moved.id).collect();
    let anchor_index = others
        .iter()
        .position(|m| m.id == *anchor_id)
        .ok_or_else(|| {
            SpecError::new(
                SpecErrorCode::MilestoneUnknown,
                format!("锚点 milestone 缺席于该 roadmap：{anchor_id}"),
            )
        })?;
    let insert_at = if input.before.is_some() {
        anchor_index
    } else {
        anchor_index + 1
    };
    let mut ordering: Vec<MilestoneRow> = Vec::with_capacity(ordered.len());
    for (i, other) in others.iter().enumerate() {
        if i == insert_at {
            ordering.push(moved.clone());
        }
        ordering.push((*other).clone());
    }
    if insert_at >= others.len() {
        ordering.push(moved.clone());
    }
    let mut seq = 0;
    let assignments: Vec<(String, i64)> = ordering
        .iter()
        .map(|m| {
            seq += 1;
            (m.id.clone(), seq)
        })
        .collect();
    let started_writes = with_tx(conn, |tx| {
        let repos = Repos::new(tx);
        repos
            .milestones
            .reassign_seq(&roadmap.id, &assignments, &ts)
            .map_err(|e| db(&e))?;
        let mut writes = Vec::new();
        for item in &ordering {
            let fresh = fresh_milestone(&repos, item)?;
            let predecessors = ordering
                .iter()
                .take_while(|p| p.id != item.id)
                .map(|p| fresh_milestone(&repos, p))
                .collect::<Result<Vec<_>, SpecError>>()?;
            start_milestone(
                &repos,
                &fresh,
                &predecessors,
                &ts,
                TransitionActor::PluginTool,
                &mut writes,
            )?;
        }
        Ok(writes)
    })?;
    Ok(MoveResult {
        assignments,
        started_writes,
    })
}

/// 边沿一判定 + 开工两写（前序全 completed 的 pending milestone；零前序视为
/// 前序全 completed）。
fn start_milestone(
    repos: &Repos<'_>,
    milestone: &MilestoneRow,
    predecessors: &[MilestoneRow],
    ts: &str,
    actor: TransitionActor,
    writes: &mut Vec<ObjectiveWrite>,
) -> Result<(), SpecError> {
    if !decide_objective_edge(
        milestone.status,
        &ObjectiveEdgeTrigger::MilestoneStart {
            predecessors_all_completed: predecessors
                .iter()
                .all(|p| p.status == ObjectiveStatus::Completed),
        },
    ) {
        return Ok(());
    }
    advance(
        repos,
        &ObjectiveWrite {
            entity_kind: "milestone",
            entity_id: milestone.id.clone(),
            from: milestone.status,
            to: ObjectiveStatus::InProgress,
        },
        ts,
        actor,
        writes,
    )
}

/// 完成收口链：后继 `pending` 逐个重判开工（边沿一）→ 全 `completed` 且 roadmap
/// `in_progress` 时 roadmap 转待验收（边沿三）。
fn chain_on_completed(
    repos: &Repos<'_>,
    roadmap_id: &str,
    completed_id: &str,
    ts: &str,
    actor: TransitionActor,
) -> Result<Vec<ObjectiveWrite>, SpecError> {
    let ordered = repos
        .milestones
        .list_by_roadmap(roadmap_id)
        .map_err(|e| db(&e))?;
    let mut writes = Vec::new();
    for (i, item) in ordered.iter().enumerate() {
        if item.id == completed_id {
            continue;
        }
        let fresh = fresh_milestone(repos, item)?;
        let predecessors = ordered[..i]
            .iter()
            .map(|p| fresh_milestone(repos, p))
            .collect::<Result<Vec<_>, SpecError>>()?;
        start_milestone(repos, &fresh, &predecessors, ts, actor, &mut writes)?;
    }
    let roadmap = repos
        .roadmaps
        .find_by_id(roadmap_id)
        .map_err(|e| db(&e))?
        .ok_or_else(|| roadmap_lost(roadmap_id))?;
    let all_completed = !ordered.is_empty()
        && ordered
            .iter()
            .map(|m| fresh_milestone(repos, m).map(|f| f.status))
            .collect::<Result<Vec<_>, SpecError>>()?
            .iter()
            .all(|s| *s == ObjectiveStatus::Completed);
    if decide_objective_edge(
        roadmap.status,
        &ObjectiveEdgeTrigger::RoadmapAccept {
            milestones_all_completed: all_completed,
        },
    ) {
        advance(
            repos,
            &ObjectiveWrite {
                entity_kind: "roadmap",
                entity_id: roadmap.id.clone(),
                from: roadmap.status,
                to: ObjectiveStatus::AwaitingAcceptance,
            },
            ts,
            actor,
            &mut writes,
        )?;
    }
    Ok(writes)
}

/// 一次两写：现值 UPDATE（带旧状态条件）+ 台账 append，并把记录推入写出参。
fn advance(
    repos: &Repos<'_>,
    write: &ObjectiveWrite,
    ts: &str,
    actor: TransitionActor,
    writes: &mut Vec<ObjectiveWrite>,
) -> Result<(), SpecError> {
    let updated = match write.entity_kind {
        "milestone" => repos
            .milestones
            .update_status(&write.entity_id, write.from, write.to, ts)
            .map_err(|e| db(&e))?,
        _ => repos
            .roadmaps
            .update_status(&write.entity_id, write.from, write.to, ts)
            .map_err(|e| db(&e))?,
    };
    if !updated {
        return Err(illegal_objective_transition(
            write.entity_kind,
            write.from,
            write.to,
        ));
    }
    repos
        .transitions
        .append(&TransitionInsert {
            entity_kind: write.entity_kind,
            entity_id: &write.entity_id,
            from_status: objective_status_to_str(write.from),
            to_status: objective_status_to_str(write.to),
            note: None,
            actor: actor.as_str(),
            created_at: ts,
        })
        .map_err(|e| db(&e))?;
    writes.push(write.clone());
    Ok(())
}

/// 非法流转拒绝单点（边表判定与旧状态条件兜底同码归并）。
fn illegal_objective_transition(
    entity_kind: &str,
    from: ObjectiveStatus,
    to: ObjectiveStatus,
) -> SpecError {
    SpecError::new(
        SpecErrorCode::IllegalTransition,
        format!(
            "非法 {entity_kind} 状态流转：{} → {}",
            objective_status_to_str(from),
            objective_status_to_str(to)
        ),
    )
}

/// 须理由边（退回）缺理由即拒。
fn assert_note_when_required(
    milestone: &MilestoneRow,
    to: ObjectiveStatus,
    note: Option<&str>,
) -> Result<(), SpecError> {
    let note_required = MILESTONE_MACHINE
        .edge_meta(milestone.status, to)
        .is_some_and(|m| m.note_required);
    if note_required && note.is_none_or(|n| n.trim().is_empty()) {
        return Err(SpecError::new(
            SpecErrorCode::RejectNoteRequired,
            "milestone 退回必须附理由（note 必填）",
        ));
    }
    Ok(())
}

fn fresh_milestone(repos: &Repos<'_>, row: &MilestoneRow) -> Result<MilestoneRow, SpecError> {
    repos
        .milestones
        .find_by_id(&row.id)
        .map_err(|e| db(&e))?
        .map_or_else(|| Ok(row.clone()), Ok)
}

fn require_roadmap(
    repos: &Repos<'_>,
    roadmap_id: &str,
) -> Result<crate::repos::RoadmapRow, SpecError> {
    repos
        .roadmaps
        .find_by_id(roadmap_id)
        .map_err(|e| db(&e))?
        .ok_or_else(|| {
            SpecError::new(
                SpecErrorCode::RoadmapUnknown,
                format!("roadmap 缺席：{roadmap_id}"),
            )
        })
}

fn require_milestone(repos: &Repos<'_>, milestone_id: &str) -> Result<MilestoneRow, SpecError> {
    repos
        .milestones
        .find_by_id(milestone_id)
        .map_err(|e| db(&e))?
        .ok_or_else(|| {
            SpecError::new(
                SpecErrorCode::MilestoneUnknown,
                format!("milestone 缺席：{milestone_id}"),
            )
        })
}

fn milestone_lost(id: &str) -> SpecError {
    SpecError::new(
        SpecErrorCode::MilestoneUnknown,
        format!("milestone 回读缺席：{id}"),
    )
}

fn roadmap_lost(id: &str) -> SpecError {
    SpecError::new(
        SpecErrorCode::RoadmapUnknown,
        format!("roadmap 回读缺席：{id}"),
    )
}

/// 时间戳写入库内拼写：ISO-8601 毫秒精度 Z 结尾（与 JS `toISOString()` 同形）。
fn ts_str(now: DateTime<Utc>) -> String {
    now.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// 服务层写事务单点：闭包内行级写，成功 commit、失败回滚（drop 即回滚）。
fn with_tx<T>(
    conn: &Connection,
    f: impl FnOnce(&Connection) -> Result<T, SpecError>,
) -> Result<T, SpecError> {
    let tx = conn.unchecked_transaction().map_err(|e| db(&e))?;
    let out = f(&tx)?;
    tx.commit().map_err(|e| db(&e))?;
    Ok(out)
}

/// rusqlite 错误 → typed 错误（按码判据，库级失败归 `DbWrite`）。
fn db(e: &rusqlite::Error) -> SpecError {
    SpecError::new(SpecErrorCode::DbWrite, e.to_string())
}
