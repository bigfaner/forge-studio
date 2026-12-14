use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::Connection;

use crate::errors::{SpecError, SpecErrorCode};
use crate::machines::{MILESTONE_MACHINE, ObjectiveStatus};
use crate::repos::{AcEntry, MilestoneRow, Repos, TransitionInsert, objective_status_to_str};
use crate::specs::TransitionActor;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectiveWrite {
    pub entity_kind: &'static str,
    pub entity_id: String,
    pub from: ObjectiveStatus,
    pub to: ObjectiveStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectiveEdgeTrigger {
    MilestoneStart { predecessors_all_completed: bool },
    RoadmapStart,
    RoadmapAccept { milestones_all_completed: bool },
}

// 机制边沿只触发开工或待验收，永不触碰 completed 终态（human-only）。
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

#[derive(Debug, Clone)]
pub struct CreateMilestoneWrite {
    pub roadmap_id: String,
    pub title: String,
    pub brief: Option<String>,
    pub ac_json: Vec<AcEntry>,
}

#[derive(Debug, Clone)]
pub struct MoveMilestoneWrite {
    pub roadmap_id: String,
    pub milestone_id: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveResult {
    pub assignments: Vec<(String, i64)>,
    pub started_writes: Vec<ObjectiveWrite>,
}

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

// 现值读取、边表校验与带旧状态条件的 UPDATE 须同事务，收口共库并发竞窗。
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

// 重排后同事务重判开工，避免前序已全完成的里程碑滞留 pending。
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

// 与 dsh 侧 JS toISOString() 保持同形（毫秒精度 Z 结尾）。
fn ts_str(now: DateTime<Utc>) -> String {
    now.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn with_tx<T>(
    conn: &Connection,
    f: impl FnOnce(&Connection) -> Result<T, SpecError>,
) -> Result<T, SpecError> {
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| db(&e))?;
    let out = f(&tx)?;
    tx.commit().map_err(|e| db(&e))?;
    Ok(out)
}

fn db(e: &rusqlite::Error) -> SpecError {
    SpecError::new(SpecErrorCode::DbWrite, e.to_string())
}
