//! `schedule` 流：项目级编排链的载荷契约、事件折叠、编排门判定与短事务写入。
//!
//! 链按项目存在（slug 恒 NULL，`entity_id` = chain_id），同一时刻至多一条开链：
//! 新建替换既有开链，链状态全部由只追加事件折叠得出，折叠语义对照
//! dsh-forge@91a4736d `host/schedule/projection.ts` 与 `chain.ts` 的门判定。

use forge_infra::ports::Clock;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::errors::DispatchError;
use crate::events::{DispatchAppend, DispatchEvent, EventLog, EventType};

/// 末节点完成自动关链时 `schedule.stopped` 记录的固定原因。
pub const CHAIN_COMPLETED_REASON: &str = "chain-completed";

/// 链状态投影：全部字段由事件折叠得出，无独立存储。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScheduleState {
    pub chain_id: Option<String>,
    pub slugs: Vec<String>,
    pub done: Vec<String>,
    pub open: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleCreatedPayload {
    pub slugs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleUpdatedPayload {
    #[serde(default)]
    pub append: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleCloseKind {
    AutoCompleted,
    ManualStopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveSchedule {
    pub chain_id: String,
    pub slugs: Vec<String>,
    pub done: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedSchedule {
    pub chain_id: String,
    pub slugs: Vec<String>,
    pub done: Vec<String>,
    pub created_at: String,
    pub stopped_at: String,
    pub reason: Option<String>,
    pub close_kind: ScheduleCloseKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MultiScheduleState {
    pub open: Vec<ActiveSchedule>,
    pub history: Vec<ClosedSchedule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleNodeDonePayload {
    pub slug: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleStoppedPayload {
    pub reason: String,
    pub auto_completed: bool,
}

/// 纯折叠：按全局 `seq` 序重放 `schedule` 流，得出链状态现值。
#[must_use]
pub fn fold(events: &[DispatchEvent]) -> ScheduleState {
    let mut state = ScheduleState::default();
    for event in events {
        apply_event(&mut state, event);
    }
    state
}

fn apply_event(state: &mut ScheduleState, event: &DispatchEvent) {
    let Some(chain_id) = event.entity_id.as_deref() else {
        return;
    };
    match event.event_type {
        EventType::ScheduleCreated => {
            let Ok(payload) = serde_json::from_str::<ScheduleCreatedPayload>(&event.payload_json)
            else {
                return;
            };
            *state = ScheduleState {
                chain_id: Some(chain_id.to_owned()),
                slugs: payload.slugs,
                done: Vec::new(),
                open: true,
            };
        }
        EventType::ScheduleNodeDone => {
            let Ok(payload) = serde_json::from_str::<ScheduleNodeDonePayload>(&event.payload_json)
            else {
                return;
            };
            if !belongs_to_open_chain(state, chain_id) {
                return;
            }
            if !state.slugs.iter().any(|slug| slug == &payload.slug)
                || state.done.iter().any(|slug| slug == &payload.slug)
            {
                return;
            }
            state.done.push(payload.slug);
        }
        EventType::ScheduleUpdated => {
            let Ok(payload) = serde_json::from_str::<ScheduleUpdatedPayload>(&event.payload_json)
            else {
                return;
            };
            if !belongs_to_open_chain(state, chain_id) {
                return;
            }
            if let Some(new_slugs) = payload.order {
                state.slugs = new_slugs;
            } else {
                state.slugs = updated_slugs(&state.slugs, &payload.append, &payload.remove);
            }
            state.done.retain(|slug| state.slugs.contains(slug));
        }
        EventType::ScheduleStopped => {
            let Ok(payload) = serde_json::from_str::<ScheduleStoppedPayload>(&event.payload_json)
            else {
                return;
            };
            if !belongs_to_open_chain(state, chain_id) {
                return;
            }
            state.open = false;
            let _ = payload;
        }
        _ => {}
    }
}

/// 与 dsh `belongsToOpenChain` 同构：链已结束或事件不属于当前链时忽略。
fn belongs_to_open_chain(state: &ScheduleState, chain_id: &str) -> bool {
    state.open && state.chain_id.as_deref() == Some(chain_id)
}

/// 更新后的节点清单：先按 `remove` 剔除，再按序追加尚不在链内的 `append`。
#[must_use]
pub fn updated_slugs(slugs: &[String], append: &[String], remove: &[String]) -> Vec<String> {
    let mut next: Vec<String> = slugs
        .iter()
        .filter(|slug| !remove.contains(slug))
        .cloned()
        .collect();
    for slug in append {
        if !next.contains(slug) {
            next.push(slug.clone());
        }
    }
    next
}

/// 链头读回：无开链或全部节点已收口为 `None`（编排门恒过）。
#[must_use]
pub fn chain_head_of(state: &ScheduleState) -> Option<&str> {
    if !state.open {
        return None;
    }
    state
        .slugs
        .iter()
        .find(|slug| !state.done.contains(slug))
        .map(String::as_str)
}

/// 编排门三拒绝：拒绝时指名链头或上一节点。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateRejection {
    NotInSchedule { head: String },
    PrevNotCompleted { prev: String, head: String },
    NotHead { head: String },
}

impl GateRejection {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotInSchedule { .. } => "not_in_schedule",
            Self::PrevNotCompleted { .. } => "prev_not_completed",
            Self::NotHead { .. } => "not_head",
        }
    }
}

#[must_use]
pub fn fold_schedules(events: &[DispatchEvent]) -> MultiScheduleState {
    let mut state = MultiScheduleState::default();
    for event in events {
        apply_multi_event(&mut state, event);
    }
    state.history.reverse();
    state
}

fn apply_multi_event(state: &mut MultiScheduleState, event: &DispatchEvent) {
    let Some(chain_id) = event.entity_id.as_deref() else {
        return;
    };
    match event.event_type {
        EventType::ScheduleCreated => {
            let Ok(payload) = serde_json::from_str::<ScheduleCreatedPayload>(&event.payload_json)
            else {
                return;
            };
            let created = ActiveSchedule {
                chain_id: chain_id.to_owned(),
                slugs: payload.slugs,
                done: Vec::new(),
                created_at: event.created_at.clone(),
            };
            if let Some(existing) = state.open.iter_mut().find(|c| c.chain_id == chain_id) {
                *existing = created;
            } else {
                state.open.push(created);
            }
        }
        EventType::ScheduleNodeDone => {
            let Ok(payload) = serde_json::from_str::<ScheduleNodeDonePayload>(&event.payload_json)
            else {
                return;
            };
            let Some(chain) = state.open.iter_mut().find(|c| c.chain_id == chain_id) else {
                return;
            };
            if chain.slugs.iter().any(|s| s == &payload.slug)
                && !chain.done.iter().any(|s| s == &payload.slug)
            {
                chain.done.push(payload.slug);
            }
        }
        EventType::ScheduleUpdated => {
            let Ok(payload) = serde_json::from_str::<ScheduleUpdatedPayload>(&event.payload_json)
            else {
                return;
            };
            let Some(chain) = state.open.iter_mut().find(|c| c.chain_id == chain_id) else {
                return;
            };
            if let Some(new_slugs) = payload.order {
                chain.slugs = new_slugs;
            } else {
                chain.slugs = updated_slugs(&chain.slugs, &payload.append, &payload.remove);
            }
            chain.done.retain(|s| chain.slugs.contains(s));
        }
        EventType::ScheduleStopped => {
            let Ok(payload) = serde_json::from_str::<ScheduleStoppedPayload>(&event.payload_json)
            else {
                return;
            };
            let Some(pos) = state.open.iter().position(|c| c.chain_id == chain_id) else {
                return;
            };
            let chain = state.open.remove(pos);
            let close_kind = if payload.auto_completed {
                ScheduleCloseKind::AutoCompleted
            } else {
                ScheduleCloseKind::ManualStopped
            };
            state.history.push(ClosedSchedule {
                chain_id: chain.chain_id,
                slugs: chain.slugs,
                done: chain.done,
                created_at: chain.created_at,
                stopped_at: event.created_at.clone(),
                reason: Some(payload.reason),
                close_kind,
            });
        }
        _ => {}
    }
}

#[must_use]
pub fn active_head_of(chain: &ActiveSchedule) -> Option<&str> {
    chain
        .slugs
        .iter()
        .find(|slug| !chain.done.contains(slug))
        .map(String::as_str)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MultiGateRejection {
    PrevNotCompleted {
        chain_id: String,
        prev: String,
        head: String,
        chain: Vec<String>,
    },
    NotHead {
        chain_id: String,
        head: String,
        chain: Vec<String>,
    },
}

impl MultiGateRejection {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::PrevNotCompleted { .. } => "prev_not_completed",
            Self::NotHead { .. } => "not_head",
        }
    }
}

pub fn check_gate_multi(state: &MultiScheduleState, slug: &str) -> Result<(), MultiGateRejection> {
    let Some(chain) = state
        .open
        .iter()
        .find(|c| c.slugs.iter().any(|s| s == slug) && !c.done.iter().any(|s| s == slug))
    else {
        return Ok(());
    };
    let Some(head) = active_head_of(chain) else {
        return Ok(());
    };
    if slug == head {
        return Ok(());
    }
    let head_index = chain.slugs.iter().position(|s| s == head);
    let slug_index = chain.slugs.iter().position(|s| s == slug);
    if let (Some(head_index), Some(slug_index)) = (head_index, slug_index)
        && slug_index == head_index + 1
        && !chain.done.iter().any(|s| s == &chain.slugs[head_index])
    {
        return Err(MultiGateRejection::PrevNotCompleted {
            chain_id: chain.chain_id.clone(),
            prev: chain.slugs[head_index].clone(),
            head: head.to_owned(),
            chain: chain.slugs.clone(),
        });
    }
    Err(MultiGateRejection::NotHead {
        chain_id: chain.chain_id.clone(),
        head: head.to_owned(),
        chain: chain.slugs.clone(),
    })
}

/// 编排门判定（纯函数）：无开链或链头缺席恒过；链头放行；不在链内、链头直接后继而
/// 上一节点未收口、其余非链头三种拒绝。
pub fn check_gate(state: &ScheduleState, slug: &str) -> Result<(), GateRejection> {
    let Some(head) = chain_head_of(state) else {
        return Ok(());
    };
    if slug == head {
        return Ok(());
    }
    let head_index = state.slugs.iter().position(|s| s == head);
    let slug_index = state.slugs.iter().position(|s| s == slug);
    let (Some(head_index), Some(slug_index)) = (head_index, slug_index) else {
        return Err(GateRejection::NotInSchedule {
            head: head.to_owned(),
        });
    };
    if slug_index == head_index + 1 {
        let prev = &state.slugs[head_index];
        if !state.done.contains(prev) {
            return Err(GateRejection::PrevNotCompleted {
                prev: prev.clone(),
                head: head.to_owned(),
            });
        }
    }
    Err(GateRejection::NotHead {
        head: head.to_owned(),
    })
}

#[derive(Debug, Clone)]
pub struct ScheduleUpdate {
    pub append: Vec<String>,
    pub remove: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeDoneOutcome {
    pub applied: bool,
    pub chain_closed: bool,
    pub state: ScheduleState,
}

/// `schedule` 流写入器：连接与时钟注入，写入路径全部 `BEGIN IMMEDIATE` 短事务。
pub struct ScheduleLog<'c> {
    conn: &'c Connection,
    clock: &'c dyn Clock,
}

impl std::fmt::Debug for ScheduleLog<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScheduleLog").finish_non_exhaustive()
    }
}

impl<'c> ScheduleLog<'c> {
    #[must_use]
    pub fn new(conn: &'c Connection, clock: &'c dyn Clock) -> Self {
        Self { conn, clock }
    }

    pub fn create_chain(
        &self,
        project_key: &str,
        slugs: &[String],
    ) -> Result<ActiveSchedule, DispatchError> {
        let slugs = normalize_chain_slugs(slugs)?;
        self.transact(|log| {
            let multi = read_multi_state(log, project_key)?;
            ensure_no_cross_chain_conflict(&multi.open, None, &slugs)?;
            let chain_id = uuid::Uuid::new_v4().to_string();
            log.append_in_open_transaction(&DispatchAppend {
                project_key: project_key.to_owned(),
                slug: None,
                event_type: EventType::ScheduleCreated,
                entity_id: Some(chain_id.clone()),
                session_id: None,
                payload: serde_json::to_value(ScheduleCreatedPayload { slugs })?,
            })?;
            let multi = read_multi_state(log, project_key)?;
            multi
                .open
                .into_iter()
                .find(|chain| chain.chain_id == chain_id)
                .ok_or(DispatchError::ScheduleClosed)
        })
    }

    pub fn update_chain(
        &self,
        project_key: &str,
        chain_id: Option<&str>,
        update: &ScheduleUpdate,
    ) -> Result<ScheduleState, DispatchError> {
        let append = normalize_slug_list(&update.append)?;
        let remove = normalize_slug_list(&update.remove)?;
        self.transact(|log| {
            let multi = read_multi_state(log, project_key)?;
            let target = resolve_target_chain(&multi.open, chain_id)?.clone();
            ensure_no_cross_chain_conflict(&multi.open, Some(&target.chain_id), &append)?;
            if updated_slugs(&target.slugs, &append, &remove).is_empty() {
                return Err(DispatchError::EmptyChain);
            }
            log.append_in_open_transaction(&DispatchAppend {
                project_key: project_key.to_owned(),
                slug: None,
                event_type: EventType::ScheduleUpdated,
                entity_id: Some(target.chain_id.clone()),
                session_id: None,
                payload: serde_json::to_value(ScheduleUpdatedPayload {
                    append,
                    remove,
                    order: None,
                })?,
            })?;
            let multi = read_multi_state(log, project_key)?;
            let updated = multi
                .open
                .iter()
                .find(|chain| chain.chain_id == target.chain_id)
                .ok_or(DispatchError::ScheduleClosed)?;
            if active_head_of(updated).is_some() {
                return Ok(active_to_state(updated));
            }
            log.append_in_open_transaction(&DispatchAppend {
                project_key: project_key.to_owned(),
                slug: None,
                event_type: EventType::ScheduleStopped,
                entity_id: Some(target.chain_id.clone()),
                session_id: None,
                payload: serde_json::to_value(ScheduleStoppedPayload {
                    reason: CHAIN_COMPLETED_REASON.to_owned(),
                    auto_completed: true,
                })?,
            })?;
            let multi = read_multi_state(log, project_key)?;
            let closed = multi
                .history
                .iter()
                .find(|chain| chain.chain_id == target.chain_id)
                .ok_or(DispatchError::ScheduleClosed)?;
            Ok(closed_to_state(closed))
        })
    }

    pub fn reorder_chain(
        &self,
        project_key: &str,
        chain_id: Option<&str>,
        slugs: &[String],
    ) -> Result<ActiveSchedule, DispatchError> {
        let slugs = normalize_chain_slugs(slugs)?;
        self.transact(|log| {
            let multi = read_multi_state(log, project_key)?;
            let target = resolve_target_chain(&multi.open, chain_id)?.clone();
            if !same_slug_set(&target.slugs, &slugs) {
                return Err(DispatchError::ScheduleReorderMismatch);
            }
            log.append_in_open_transaction(&DispatchAppend {
                project_key: project_key.to_owned(),
                slug: None,
                event_type: EventType::ScheduleUpdated,
                entity_id: Some(target.chain_id.clone()),
                session_id: None,
                payload: serde_json::to_value(ScheduleUpdatedPayload {
                    append: Vec::new(),
                    remove: Vec::new(),
                    order: Some(slugs),
                })?,
            })?;
            let multi = read_multi_state(log, project_key)?;
            multi
                .open
                .into_iter()
                .find(|chain| chain.chain_id == target.chain_id)
                .ok_or(DispatchError::ScheduleClosed)
        })
    }

    pub fn stop_chain(
        &self,
        project_key: &str,
        chain_id: Option<&str>,
        reason: &str,
        auto_completed: bool,
    ) -> Result<ClosedSchedule, DispatchError> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(DispatchError::ReasonRequired);
        }
        self.transact(|log| {
            let multi = read_multi_state(log, project_key)?;
            let target = resolve_target_chain(&multi.open, chain_id)?.clone();
            log.append_in_open_transaction(&DispatchAppend {
                project_key: project_key.to_owned(),
                slug: None,
                event_type: EventType::ScheduleStopped,
                entity_id: Some(target.chain_id.clone()),
                session_id: None,
                payload: serde_json::to_value(ScheduleStoppedPayload {
                    reason: reason.to_owned(),
                    auto_completed,
                })?,
            })?;
            let multi = read_multi_state(log, project_key)?;
            multi
                .history
                .into_iter()
                .find(|chain| chain.chain_id == target.chain_id)
                .ok_or(DispatchError::ScheduleClosed)
        })
    }

    /// 节点完成（幂等）：重复收口与链外节点零落库；末节点完成时同事务自动关链。
    pub fn mark_node_done(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<NodeDoneOutcome, DispatchError> {
        let slug = normalize_slug(slug)?;
        self.transact(|log| {
            let multi = read_multi_state(log, project_key)?;
            let Some(target) = multi
                .open
                .iter()
                .find(|chain| chain.slugs.contains(&slug) && !chain.done.contains(&slug))
                .cloned()
            else {
                let state = multi
                    .open
                    .iter()
                    .find(|chain| chain.slugs.contains(&slug))
                    .map_or_default(active_to_state);
                return Ok(NodeDoneOutcome {
                    applied: false,
                    chain_closed: false,
                    state,
                });
            };
            log.append_in_open_transaction(&DispatchAppend {
                project_key: project_key.to_owned(),
                slug: None,
                event_type: EventType::ScheduleNodeDone,
                entity_id: Some(target.chain_id.clone()),
                session_id: None,
                payload: serde_json::to_value(ScheduleNodeDonePayload { slug })?,
            })?;
            let multi = read_multi_state(log, project_key)?;
            let updated = multi
                .open
                .iter()
                .find(|chain| chain.chain_id == target.chain_id)
                .ok_or(DispatchError::ScheduleClosed)?;
            if active_head_of(updated).is_some() {
                return Ok(NodeDoneOutcome {
                    applied: true,
                    chain_closed: false,
                    state: active_to_state(updated),
                });
            }
            log.append_in_open_transaction(&DispatchAppend {
                project_key: project_key.to_owned(),
                slug: None,
                event_type: EventType::ScheduleStopped,
                entity_id: Some(target.chain_id.clone()),
                session_id: None,
                payload: serde_json::to_value(ScheduleStoppedPayload {
                    reason: CHAIN_COMPLETED_REASON.to_owned(),
                    auto_completed: true,
                })?,
            })?;
            let multi = read_multi_state(log, project_key)?;
            let closed = multi
                .history
                .iter()
                .find(|chain| chain.chain_id == target.chain_id)
                .ok_or(DispatchError::ScheduleClosed)?;
            Ok(NodeDoneOutcome {
                applied: true,
                chain_closed: true,
                state: closed_to_state(closed),
            })
        })
    }

    fn transact<T>(
        &self,
        f: impl FnOnce(&EventLog<'c>) -> Result<T, DispatchError>,
    ) -> Result<T, DispatchError> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let outcome = f(&EventLog::new(self.conn, self.clock));
        if outcome.is_ok() {
            self.conn.execute_batch("COMMIT")?;
        } else {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        outcome
    }
}

fn read_multi_state(
    log: &EventLog<'_>,
    project_key: &str,
) -> Result<MultiScheduleState, DispatchError> {
    let events = log.list_by_scope(project_key, crate::events::Stream::Schedule, None)?;
    Ok(fold_schedules(&events))
}

fn resolve_target_chain<'a>(
    open: &'a [ActiveSchedule],
    chain_id: Option<&str>,
) -> Result<&'a ActiveSchedule, DispatchError> {
    match chain_id {
        Some(id) => {
            let id = id.trim();
            open.iter()
                .find(|chain| chain.chain_id == id)
                .ok_or(DispatchError::ScheduleClosed)
        }
        None => match open {
            [] => Err(DispatchError::ScheduleClosed),
            [only] => Ok(only),
            many => {
                let active_chains = many
                    .iter()
                    .map(|chain| {
                        let head = active_head_of(chain).unwrap_or("none");
                        format!("{} (head: {head})", chain.chain_id)
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                Err(DispatchError::ScheduleAmbiguous { active_chains })
            }
        },
    }
}

fn ensure_no_cross_chain_conflict(
    open: &[ActiveSchedule],
    exclude_chain_id: Option<&str>,
    slugs: &[String],
) -> Result<(), DispatchError> {
    for slug in slugs {
        if let Some(conflict) = open.iter().find(|chain| {
            exclude_chain_id != Some(chain.chain_id.as_str())
                && chain.slugs.contains(slug)
                && !chain.done.contains(slug)
        }) {
            return Err(DispatchError::ScheduleSlugConflict {
                slug: slug.clone(),
                chain_id: conflict.chain_id.clone(),
            });
        }
    }
    Ok(())
}

fn same_slug_set(lhs: &[String], rhs: &[String]) -> bool {
    lhs.len() == rhs.len() && lhs.iter().all(|slug| rhs.contains(slug))
}

fn active_to_state(chain: &ActiveSchedule) -> ScheduleState {
    ScheduleState {
        chain_id: Some(chain.chain_id.clone()),
        slugs: chain.slugs.clone(),
        done: chain.done.clone(),
        open: true,
    }
}

fn closed_to_state(chain: &ClosedSchedule) -> ScheduleState {
    ScheduleState {
        chain_id: Some(chain.chain_id.clone()),
        slugs: chain.slugs.clone(),
        done: chain.done.clone(),
        open: false,
    }
}

fn normalize_chain_slugs(slugs: &[String]) -> Result<Vec<String>, DispatchError> {
    let normalized = normalize_slug_list(slugs)?;
    if normalized.is_empty() {
        return Err(DispatchError::EmptyChain);
    }
    Ok(normalized)
}

fn normalize_slug_list(slugs: &[String]) -> Result<Vec<String>, DispatchError> {
    let mut normalized = Vec::with_capacity(slugs.len());
    for slug in slugs {
        let slug = normalize_slug(slug)?;
        if !normalized.contains(&slug) {
            normalized.push(slug);
        }
    }
    Ok(normalized)
}

fn normalize_slug(slug: &str) -> Result<String, DispatchError> {
    let trimmed = slug.trim();
    if trimmed.is_empty() {
        return Err(DispatchError::SlugInvalid(slug.to_owned()));
    }
    Ok(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Stream;

    fn event(event_type: EventType, chain_id: &str, payload_json: &str) -> DispatchEvent {
        DispatchEvent {
            seq: 0,
            id: String::new(),
            project_key: "test-project".to_owned(),
            slug: None,
            stream: Stream::Schedule,
            event_type,
            entity_id: Some(chain_id.to_owned()),
            session_id: None,
            payload_json: payload_json.to_owned(),
            created_at: String::new(),
        }
    }

    #[test]
    fn empty_log_folds_to_closed_empty_state() {
        assert_eq!(fold(&[]), ScheduleState::default());
    }

    #[test]
    fn created_overrides_any_prior_chain() {
        let old = event(EventType::ScheduleCreated, "old", r#"{"slugs":["a","b"]}"#);
        let stop = event(
            EventType::ScheduleStopped,
            "old",
            r#"{"reason":"x","auto_completed":false}"#,
        );
        let new = event(EventType::ScheduleCreated, "new", r#"{"slugs":["c"]}"#);
        let state = fold(&[old, stop, new]);
        assert_eq!(
            state,
            ScheduleState {
                chain_id: Some("new".to_owned()),
                slugs: vec!["c".to_owned()],
                done: Vec::new(),
                open: true,
            }
        );
    }

    #[test]
    fn node_done_of_foreign_chain_is_ignored() {
        let created = event(EventType::ScheduleCreated, "new", r#"{"slugs":["c"]}"#);
        let foreign = event(EventType::ScheduleNodeDone, "old", r#"{"slug":"c"}"#);
        let state = fold(&[created, foreign]);
        assert_eq!(state.done, [] as [String; 0]);
    }

    #[test]
    fn node_done_is_idempotent_and_off_chain_slugs_are_ignored() {
        let created = event(EventType::ScheduleCreated, "c1", r#"{"slugs":["a","b"]}"#);
        let first = event(EventType::ScheduleNodeDone, "c1", r#"{"slug":"a"}"#);
        let repeat = event(EventType::ScheduleNodeDone, "c1", r#"{"slug":"a"}"#);
        let off_chain = event(EventType::ScheduleNodeDone, "c1", r#"{"slug":"x"}"#);
        let state = fold(&[created, first, repeat, off_chain]);
        assert_eq!(state.done, vec!["a".to_owned()]);
    }

    #[test]
    fn updated_converges_done_into_new_slugs() {
        let created = event(
            EventType::ScheduleCreated,
            "c1",
            r#"{"slugs":["a","b","c"]}"#,
        );
        let done = event(EventType::ScheduleNodeDone, "c1", r#"{"slug":"a"}"#);
        let updated = event(
            EventType::ScheduleUpdated,
            "c1",
            r#"{"append":["d"],"remove":["b"]}"#,
        );
        let state = fold(&[created, done, updated]);
        assert_eq!(
            state.slugs,
            vec!["a".to_owned(), "c".to_owned(), "d".to_owned()]
        );
        assert_eq!(state.done, vec!["a".to_owned()]);
        assert!(state.open);
    }

    #[test]
    fn stopped_keeps_state_but_closes() {
        let created = event(EventType::ScheduleCreated, "c1", r#"{"slugs":["a"]}"#);
        let done = event(EventType::ScheduleNodeDone, "c1", r#"{"slug":"a"}"#);
        let stopped = event(
            EventType::ScheduleStopped,
            "c1",
            r#"{"reason":"paused","auto_completed":false}"#,
        );
        let state = fold(&[created, done, stopped]);
        assert!(!state.open);
        assert_eq!(state.done, vec!["a".to_owned()]);
    }

    #[test]
    fn malformed_payloads_are_ignored() {
        let created = event(EventType::ScheduleCreated, "c1", "not-json");
        assert_eq!(fold(&[created]), ScheduleState::default());
    }

    #[test]
    fn gate_passes_without_open_chain_or_head() {
        assert_eq!(check_gate(&ScheduleState::default(), "a"), Ok(()));
        let all_done = ScheduleState {
            chain_id: Some("c1".to_owned()),
            slugs: vec!["a".to_owned()],
            done: vec!["a".to_owned()],
            open: true,
        };
        assert_eq!(check_gate(&all_done, "a"), Ok(()));
    }

    #[test]
    fn gate_passes_head_and_rejects_three_ways() {
        let state = ScheduleState {
            chain_id: Some("c1".to_owned()),
            slugs: ["a", "b", "c"].map(String::from).into(),
            done: Vec::new(),
            open: true,
        };
        assert_eq!(check_gate(&state, "a"), Ok(()));
        assert_eq!(
            check_gate(&state, "x"),
            Err(GateRejection::NotInSchedule {
                head: "a".to_owned()
            })
        );
        assert_eq!(
            check_gate(&state, "b"),
            Err(GateRejection::PrevNotCompleted {
                prev: "a".to_owned(),
                head: "a".to_owned()
            })
        );
        assert_eq!(
            check_gate(&state, "c"),
            Err(GateRejection::NotHead {
                head: "a".to_owned()
            })
        );
    }

    #[test]
    fn gate_rejection_codes_match_the_closed_vocabulary() {
        let state = ScheduleState {
            chain_id: Some("c1".to_owned()),
            slugs: ["a", "b"].map(String::from).into(),
            done: Vec::new(),
            open: true,
        };
        assert_eq!(
            check_gate(&state, "x").unwrap_err().code(),
            "not_in_schedule"
        );
        assert_eq!(
            check_gate(&state, "b").unwrap_err().code(),
            "prev_not_completed"
        );
        assert_eq!(check_gate(&state, "a"), Ok(()));
    }

    fn event_at(
        seq: i64,
        event_type: EventType,
        chain_id: &str,
        payload_json: &str,
        created_at: &str,
    ) -> DispatchEvent {
        DispatchEvent {
            seq,
            id: String::new(),
            project_key: "test-project".to_owned(),
            slug: None,
            stream: Stream::Schedule,
            event_type,
            entity_id: Some(chain_id.to_owned()),
            session_id: None,
            payload_json: payload_json.to_owned(),
            created_at: created_at.to_owned(),
        }
    }

    #[test]
    fn multi_created_adds_parallel_chains_without_overwriting() {
        let e1 = event_at(
            1,
            EventType::ScheduleCreated,
            "c1",
            r#"{"slugs":["a","b"]}"#,
            "2026-06-01T08:00:00Z",
        );
        let e2 = event_at(
            2,
            EventType::ScheduleCreated,
            "c2",
            r#"{"slugs":["c","d"]}"#,
            "2026-06-01T09:00:00Z",
        );
        let state = fold_schedules(&[e1, e2]);
        assert_eq!(state.open.len(), 2);
        assert_eq!(state.open[0].chain_id, "c1");
        assert_eq!(state.open[0].slugs, vec!["a", "b"]);
        assert_eq!(state.open[1].chain_id, "c2");
        assert_eq!(state.open[1].slugs, vec!["c", "d"]);
        assert_eq!(state.history, [] as [ClosedSchedule; 0]);
    }

    #[test]
    fn multi_events_route_by_chain_id_and_ignore_unknown_or_closed() {
        let events = [
            event_at(
                1,
                EventType::ScheduleCreated,
                "c1",
                r#"{"slugs":["a","b"]}"#,
                "t1",
            ),
            event_at(
                2,
                EventType::ScheduleCreated,
                "c2",
                r#"{"slugs":["c","d"]}"#,
                "t2",
            ),
            event_at(
                3,
                EventType::ScheduleNodeDone,
                "c1",
                r#"{"slug":"a"}"#,
                "t3",
            ),
            event_at(
                4,
                EventType::ScheduleNodeDone,
                "unknown",
                r#"{"slug":"c"}"#,
                "t4",
            ),
            event_at(
                5,
                EventType::ScheduleUpdated,
                "c1",
                r#"{"order":["a","e","b"]}"#,
                "t5",
            ),
            event_at(
                6,
                EventType::ScheduleStopped,
                "c1",
                r#"{"reason":"paused","auto_completed":false}"#,
                "t6",
            ),
            event_at(
                7,
                EventType::ScheduleNodeDone,
                "c1",
                r#"{"slug":"b"}"#,
                "t7",
            ),
        ];
        let state = fold_schedules(&events);
        assert_eq!(state.open.len(), 1);
        assert_eq!(state.open[0].chain_id, "c2");
        assert_eq!(state.open[0].done, [] as [String; 0]);
        assert_eq!(state.history.len(), 1);
        assert_eq!(state.history[0].chain_id, "c1");
        assert_eq!(state.history[0].slugs, vec!["a", "e", "b"]);
        assert_eq!(state.history[0].done, vec!["a"]);
        assert_eq!(state.history[0].reason.as_deref(), Some("paused"));
        assert_eq!(
            state.history[0].close_kind,
            ScheduleCloseKind::ManualStopped
        );
    }

    #[test]
    fn schedule_updated_payload_is_backward_compatible_and_supports_order() {
        let legacy: ScheduleUpdatedPayload =
            serde_json::from_str(r#"{"append":["d"],"remove":["b"]}"#).unwrap();
        assert_eq!(legacy.append, vec!["d"]);
        assert_eq!(legacy.remove, vec!["b"]);
        assert_eq!(legacy.order, None);

        let serialized_legacy = serde_json::to_string(&ScheduleUpdatedPayload {
            append: vec!["d".to_owned()],
            remove: vec![],
            order: None,
        })
        .unwrap();
        assert!(!serialized_legacy.contains("order"));

        let reorder: ScheduleUpdatedPayload =
            serde_json::from_str(r#"{"order":["a","c","b"]}"#).unwrap();
        assert_eq!(reorder.append, [] as [String; 0]);
        assert_eq!(reorder.remove, [] as [String; 0]);
        assert_eq!(
            reorder.order,
            Some(vec!["a".to_owned(), "c".to_owned(), "b".to_owned()])
        );

        let events = [
            event_at(
                1,
                EventType::ScheduleCreated,
                "c1",
                r#"{"slugs":["a","b","c"]}"#,
                "t1",
            ),
            event_at(
                2,
                EventType::ScheduleNodeDone,
                "c1",
                r#"{"slug":"a"}"#,
                "t2",
            ),
            event_at(
                3,
                EventType::ScheduleUpdated,
                "c1",
                r#"{"order":["a","c","b"]}"#,
                "t3",
            ),
        ];
        let state = fold_schedules(&events);
        assert_eq!(state.open[0].slugs, vec!["a", "c", "b"]);
        assert_eq!(state.open[0].done, vec!["a"]);
        assert_eq!(active_head_of(&state.open[0]), Some("c"));
    }

    #[test]
    fn multi_history_folds_in_reverse_order_and_skips_malformed() {
        let events = [
            event_at(
                1,
                EventType::ScheduleCreated,
                "c1",
                r#"{"slugs":["a"]}"#,
                "t1",
            ),
            event_at(2, EventType::ScheduleCreated, "bad", "not-json", "t1b"),
            event_at(
                3,
                EventType::ScheduleStopped,
                "c1",
                r#"{"reason":"chain-completed","auto_completed":true}"#,
                "t2",
            ),
            event_at(
                4,
                EventType::ScheduleCreated,
                "c2",
                r#"{"slugs":["b"]}"#,
                "t3",
            ),
            event_at(
                5,
                EventType::ScheduleStopped,
                "c2",
                r#"{"reason":"manual","auto_completed":false}"#,
                "t4",
            ),
            event_at(
                6,
                EventType::ScheduleCreated,
                "c3",
                r#"{"slugs":["c"]}"#,
                "t5",
            ),
        ];
        let state = fold_schedules(&events);
        assert_eq!(state.open.len(), 1);
        assert_eq!(state.open[0].chain_id, "c3");
        assert_eq!(state.history.len(), 2);
        assert_eq!(state.history[0].chain_id, "c2");
        assert_eq!(
            state.history[0].close_kind,
            ScheduleCloseKind::ManualStopped
        );
        assert_eq!(state.history[0].stopped_at, "t4");
        assert_eq!(state.history[1].chain_id, "c1");
        assert_eq!(
            state.history[1].close_kind,
            ScheduleCloseKind::AutoCompleted
        );
        assert_eq!(state.history[1].stopped_at, "t2");
    }

    #[test]
    fn check_gate_multi_allows_heads_and_free_specs_and_rejects_non_heads() {
        let state = MultiScheduleState {
            open: vec![
                ActiveSchedule {
                    chain_id: "c1".to_owned(),
                    slugs: vec!["a".to_owned(), "b".to_owned()],
                    done: Vec::new(),
                    created_at: "t1".to_owned(),
                },
                ActiveSchedule {
                    chain_id: "c2".to_owned(),
                    slugs: vec!["c".to_owned(), "d".to_owned(), "e".to_owned()],
                    done: Vec::new(),
                    created_at: "t2".to_owned(),
                },
            ],
            history: Vec::new(),
        };

        assert_eq!(check_gate_multi(&state, "a"), Ok(()));
        assert_eq!(check_gate_multi(&state, "c"), Ok(()));
        assert_eq!(check_gate_multi(&state, "free-spec"), Ok(()));

        let err_b = check_gate_multi(&state, "b").unwrap_err();
        assert_eq!(err_b.code(), "prev_not_completed");
        assert_eq!(
            err_b,
            MultiGateRejection::PrevNotCompleted {
                chain_id: "c1".to_owned(),
                prev: "a".to_owned(),
                head: "a".to_owned(),
                chain: vec!["a".to_owned(), "b".to_owned()],
            }
        );

        let err_d = check_gate_multi(&state, "d").unwrap_err();
        assert_eq!(err_d.code(), "prev_not_completed");
        assert_eq!(
            err_d,
            MultiGateRejection::PrevNotCompleted {
                chain_id: "c2".to_owned(),
                prev: "c".to_owned(),
                head: "c".to_owned(),
                chain: vec!["c".to_owned(), "d".to_owned(), "e".to_owned()],
            }
        );

        let err_e = check_gate_multi(&state, "e").unwrap_err();
        assert_eq!(err_e.code(), "not_head");
        assert_eq!(
            err_e,
            MultiGateRejection::NotHead {
                chain_id: "c2".to_owned(),
                head: "c".to_owned(),
                chain: vec!["c".to_owned(), "d".to_owned(), "e".to_owned()],
            }
        );
    }

    #[test]
    fn same_slug_set_checks_set_equality_regardless_of_order() {
        let base = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert!(same_slug_set(
            &base,
            &["c".to_owned(), "a".to_owned(), "b".to_owned()]
        ));
        assert!(!same_slug_set(&base, &["a".to_owned(), "b".to_owned()]));
        assert!(!same_slug_set(
            &base,
            &[
                "a".to_owned(),
                "b".to_owned(),
                "c".to_owned(),
                "d".to_owned()
            ]
        ));
        assert!(!same_slug_set(
            &base,
            &["a".to_owned(), "b".to_owned(), "x".to_owned()]
        ));
    }

    #[test]
    fn reorder_order_event_preserves_done_and_updates_gate_head() {
        let events = vec![
            event_at(
                1,
                EventType::ScheduleCreated,
                "c1",
                r#"{"slugs":["a","b","c"]}"#,
                "t1",
            ),
            event_at(
                2,
                EventType::ScheduleNodeDone,
                "c1",
                r#"{"slug":"a"}"#,
                "t2",
            ),
            event_at(
                3,
                EventType::ScheduleUpdated,
                "c1",
                r#"{"append":[],"remove":[],"order":["a","c","b"]}"#,
                "t3",
            ),
        ];
        let state = fold_schedules(&events);
        assert_eq!(state.open.len(), 1);
        assert_eq!(state.open[0].done, vec!["a".to_owned()]);
        assert_eq!(active_head_of(&state.open[0]), Some("c"));
        assert_eq!(check_gate_multi(&state, "c"), Ok(()));
        assert_eq!(
            check_gate_multi(&state, "b"),
            Err(MultiGateRejection::PrevNotCompleted {
                chain_id: "c1".to_owned(),
                prev: "c".to_owned(),
                head: "c".to_owned(),
                chain: vec!["a".to_owned(), "c".to_owned(), "b".to_owned()],
            })
        );
    }
}
