use std::collections::HashSet;

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::Connection;

use crate::errors::{SpecError, SpecErrorCode};
use crate::machines::ObjectiveStatus;
use crate::objective_lifecycle::{
    self, CreateMilestoneWrite, MoveMilestoneWrite, MoveResult, ObjectiveWrite,
};
use crate::repos::{AcEntry, MilestonePatch, MilestoneRow, Repos};
use crate::specs::TransitionActor;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcEntryInput {
    pub id: Option<String>,
    pub criterion: String,
    pub address: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CreateMilestoneInput {
    pub roadmap_id: String,
    pub title: String,
    pub brief: Option<String>,
    pub ac_entries: Option<Vec<AcEntryInput>>,
}

#[derive(Debug, Clone)]
pub struct UpdateMilestoneInput {
    pub milestone_id: String,
    pub title: Option<String>,
    pub brief: Option<String>,
    pub ac_entries: Option<Vec<AcEntryInput>>,
}

#[derive(Debug, Clone)]
pub struct TransitionMilestoneInput {
    pub milestone_id: String,
    pub to: ObjectiveStatus,
    pub note: Option<String>,
    pub actor: TransitionActor,
}

#[derive(Debug, Clone)]
pub struct MoveMilestoneInput {
    pub roadmap_id: String,
    pub milestone_id: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug)]
pub struct MilestoneService<'a> {
    conn: &'a Connection,
}

impl<'a> MilestoneService<'a> {
    #[must_use]
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn create_milestone(
        &self,
        input: &CreateMilestoneInput,
        now: DateTime<Utc>,
    ) -> Result<MilestoneRow, SpecError> {
        let ac_json = self
            .validated_ac_json(&input.roadmap_id, input.ac_entries.as_deref())?
            .unwrap_or_default();
        objective_lifecycle::create_milestone(
            self.conn,
            &CreateMilestoneWrite {
                roadmap_id: input.roadmap_id.clone(),
                title: input.title.clone(),
                brief: input.brief.clone(),
                ac_json,
            },
            now,
        )
    }

    pub fn update_milestone(
        &self,
        input: &UpdateMilestoneInput,
        now: DateTime<Utc>,
    ) -> Result<MilestoneRow, SpecError> {
        let repos = Repos::new(self.conn);
        let milestone = repos
            .milestones
            .find_by_id(&input.milestone_id)
            .map_err(|e| db(&e))?
            .ok_or_else(|| {
                SpecError::new(
                    SpecErrorCode::MilestoneUnknown,
                    format!("milestone 缺席：{}", input.milestone_id),
                )
            })?;
        let ac_json = self.validated_ac_json(&milestone.roadmap_id, input.ac_entries.as_deref())?;
        let ts = ts_str(now);
        let patch = MilestonePatch {
            title: input.title.as_deref(),
            brief: input.brief.as_deref(),
            ac_json: ac_json.as_deref(),
        };
        with_tx(self.conn, |tx| {
            Repos::new(tx)
                .milestones
                .update_fields(&milestone.id, &patch, &ts)
                .map_err(|e| db(&e))
        })?;
        repos
            .milestones
            .find_by_id(&milestone.id)
            .map_err(|e| db(&e))?
            .ok_or_else(|| milestone_lost(&milestone.id))
    }

    pub fn set_milestone_ac_met(
        &self,
        milestone_id: &str,
        ac_id: &str,
        met: bool,
        now: DateTime<Utc>,
    ) -> Result<MilestoneRow, SpecError> {
        let ts = ts_str(now);
        with_tx(self.conn, |tx| {
            let repos = Repos::new(tx);
            let mut milestone = repos
                .milestones
                .find_by_id(milestone_id)
                .map_err(|e| db(&e))?
                .ok_or_else(|| {
                    SpecError::new(
                        SpecErrorCode::MilestoneUnknown,
                        format!("milestone 缺席：{milestone_id}"),
                    )
                })?;
            let Some(entry) = milestone.ac_json.iter_mut().find(|e| e.id == ac_id) else {
                return Err(SpecError::new(
                    SpecErrorCode::AcInvalid,
                    format!("milestone AC 缺席：{ac_id}"),
                ));
            };
            entry.met = Some(met);
            let patch = MilestonePatch {
                title: None,
                brief: None,
                ac_json: Some(&milestone.ac_json),
            };
            repos
                .milestones
                .update_fields(&milestone.id, &patch, &ts)
                .map_err(|e| db(&e))
        })?;
        Repos::new(self.conn)
            .milestones
            .find_by_id(milestone_id)
            .map_err(|e| db(&e))?
            .ok_or_else(|| milestone_lost(milestone_id))
    }

    pub fn move_milestone(
        &self,
        input: &MoveMilestoneInput,
        now: DateTime<Utc>,
    ) -> Result<MoveResult, SpecError> {
        let anchor_kind = usize::from(input.before.is_some()) + usize::from(input.after.is_some());
        if anchor_kind != 1 {
            return Err(SpecError::new(
                SpecErrorCode::NotFound,
                "锚点必须且只能给 before / after 之一",
            ));
        }
        let anchor_id = input
            .before
            .as_ref()
            .or(input.after.as_ref())
            .ok_or_else(|| SpecError::new(SpecErrorCode::NotFound, "锚点缺失"))?;
        if anchor_id == &input.milestone_id {
            return Err(SpecError::new(
                SpecErrorCode::NotFound,
                "锚点不得为移动目标自身",
            ));
        }
        objective_lifecycle::move_milestone(
            self.conn,
            &MoveMilestoneWrite {
                roadmap_id: input.roadmap_id.clone(),
                milestone_id: input.milestone_id.clone(),
                before: input.before.clone(),
                after: input.after.clone(),
            },
            now,
        )
    }

    pub fn transition_milestone(
        &self,
        input: &TransitionMilestoneInput,
        now: DateTime<Utc>,
    ) -> Result<(MilestoneRow, Vec<ObjectiveWrite>), SpecError> {
        objective_lifecycle::transition_milestone(
            self.conn,
            &input.milestone_id,
            input.to,
            input.note.as_deref(),
            input.actor,
            now,
        )
    }

    pub fn get_milestone(
        &self,
        project_key: &str,
        roadmap_slug: &str,
        seq: i64,
    ) -> Result<Option<MilestoneRow>, SpecError> {
        let repos = Repos::new(self.conn);
        let roadmap = repos
            .roadmaps
            .get_by_slug(project_key, roadmap_slug)
            .map_err(|e| db(&e))?;
        Ok(match roadmap {
            None => None,
            Some(roadmap) => repos
                .milestones
                .list_by_roadmap(&roadmap.id)
                .map_err(|e| db(&e))?
                .into_iter()
                .find(|m| m.seq == seq),
        })
    }

    pub fn list_milestones(&self, roadmap_id: &str) -> Result<Vec<MilestoneRow>, SpecError> {
        Repos::new(self.conn)
            .milestones
            .list_by_roadmap(roadmap_id)
            .map_err(|e| db(&e))
    }

    fn validated_ac_json(
        &self,
        roadmap_id: &str,
        raw: Option<&[AcEntryInput]>,
    ) -> Result<Option<Vec<AcEntry>>, SpecError> {
        let Some(raw) = raw else {
            return Ok(None);
        };
        let entries = parse_ac_entries(raw)?;
        let roadmap = Repos::new(self.conn)
            .roadmaps
            .find_by_id(roadmap_id)
            .map_err(|e| db(&e))?
            .ok_or_else(|| {
                SpecError::new(
                    SpecErrorCode::RoadmapUnknown,
                    format!("roadmap 缺席：{roadmap_id}"),
                )
            })?;
        let known: HashSet<&str> = roadmap.ac_json.iter().map(|e| e.id.as_str()).collect();
        let missing: Vec<&str> = entries
            .iter()
            .filter_map(|e| e.address.as_deref())
            .filter(|a| !known.contains(a))
            .collect();
        if !missing.is_empty() {
            return Err(SpecError::new(
                SpecErrorCode::AcInvalid,
                format!("AC 承载指向的 roadmap AC 条目缺席：{}", missing.join(", ")),
            ));
        }
        Ok(Some(entries))
    }
}

fn parse_ac_entries(raw: &[AcEntryInput]) -> Result<Vec<AcEntry>, SpecError> {
    let mut seen = HashSet::new();
    raw.iter()
        .map(|item| {
            let id = item.id.clone().unwrap_or_else(crate::new_id);
            if id.trim().is_empty() {
                return Err(SpecError::new(
                    SpecErrorCode::AcInvalid,
                    "AC 条目 id 必须为非空字符串",
                ));
            }
            if !seen.insert(id.clone()) {
                return Err(SpecError::new(
                    SpecErrorCode::AcInvalid,
                    format!("AC 条目 id 数组内重复：{id}"),
                ));
            }
            if item.criterion.trim().is_empty() {
                return Err(SpecError::new(
                    SpecErrorCode::AcInvalid,
                    "AC 条目 criterion 必须为非空字符串",
                ));
            }
            if item.address.as_ref().is_some_and(|a| a.trim().is_empty()) {
                return Err(SpecError::new(
                    SpecErrorCode::AcInvalid,
                    "AC 条目 address 存在时必须为非空字符串",
                ));
            }
            Ok(AcEntry {
                id,
                criterion: item.criterion.clone(),
                address: item.address.clone(),
                met: None,
            })
        })
        .collect()
}

fn milestone_lost(id: &str) -> SpecError {
    SpecError::new(
        SpecErrorCode::MilestoneUnknown,
        format!("milestone 回读缺席：{id}"),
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
