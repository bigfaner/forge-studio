use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::Connection;

use crate::errors::{SpecError, SpecErrorCode};
use crate::machines::{ObjectiveStatus, ROADMAP_MACHINE, SpecStatus};
use crate::repos::{AcEntry, Repos, RoadmapPatch, RoadmapRow, SpecRow, objective_status_to_str};
use crate::specs::TransitionActor;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcEntryInput {
    pub id: Option<String>,
    pub criterion: String,
    pub address: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CreateRoadmapInput {
    pub project_key: String,
    pub slug: String,
    pub title: String,
    pub brief: Option<String>,
    pub ac_entries: Option<Vec<AcEntryInput>>,
}

#[derive(Debug, Clone)]
pub struct UpdateRoadmapInput {
    pub project_key: String,
    pub slug: String,
    pub title: Option<String>,
    pub brief: Option<String>,
    pub ac_entries: Option<Vec<AcEntryInput>>,
}

#[derive(Debug, Clone)]
pub struct TransitionRoadmapInput {
    pub roadmap_id: String,
    pub to: ObjectiveStatus,
    pub note: Option<String>,
    pub actor: TransitionActor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerMilestoneAchievement {
    pub milestone_id: String,
    pub seq: i64,
    pub title: String,
    pub milestone_status: ObjectiveStatus,
    pub spec_count: usize,
    pub all_completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZeroCarrierWarn {
    pub ac_id: String,
    pub criterion: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoadmapAchievement {
    pub roadmap: RoadmapRow,
    pub completed: bool,
    pub per_milestone: Vec<PerMilestoneAchievement>,
    pub warns: Vec<ZeroCarrierWarn>,
}

#[derive(Debug)]
pub struct RoadmapService<'a> {
    conn: &'a Connection,
}

impl<'a> RoadmapService<'a> {
    #[must_use]
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn create_roadmap(
        &self,
        input: &CreateRoadmapInput,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRow, SpecError> {
        let ac_json = parse_ac_entries(input.ac_entries.as_deref().unwrap_or_default())?;
        let repos = Repos::new(self.conn);
        if repos
            .roadmaps
            .get_by_slug(&input.project_key, &input.slug)
            .map_err(|e| db(&e))?
            .is_some()
        {
            return Err(SpecError::new(
                SpecErrorCode::DuplicateSlug,
                format!("roadmap slug 重复：{}", input.slug),
            ));
        }
        let ts = ts_str(now);
        let row = RoadmapRow {
            id: crate::new_id(),
            project_key: input.project_key.clone(),
            slug: input.slug.clone(),
            title: input.title.clone(),
            brief: input.brief.clone(),
            ac_json,
            status: ObjectiveStatus::Pending,
            created_at: ts.clone(),
            updated_at: ts,
        };
        repos.roadmaps.insert(&row).map_err(|e| db(&e))?;
        Ok(row)
    }

    pub fn update_roadmap(
        &self,
        input: &UpdateRoadmapInput,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRow, SpecError> {
        let repos = Repos::new(self.conn);
        let roadmap = repos
            .roadmaps
            .get_by_slug(&input.project_key, &input.slug)
            .map_err(|e| db(&e))?
            .ok_or_else(|| {
                SpecError::new(
                    SpecErrorCode::RoadmapUnknown,
                    format!("roadmap 缺席：{}", input.slug),
                )
            })?;
        let ac_json = match &input.ac_entries {
            Some(entries) => Some(parse_ac_entries(entries)?),
            None => None,
        };
        let ts = ts_str(now);
        let patch = RoadmapPatch {
            title: input.title.as_deref(),
            brief: input.brief.as_deref(),
            ac_json: ac_json.as_deref(),
        };
        with_tx(self.conn, |tx| {
            Repos::new(tx)
                .roadmaps
                .update_fields(&roadmap.id, &patch, &ts)
                .map_err(|e| db(&e))
        })?;
        repos
            .roadmaps
            .find_by_id(&roadmap.id)
            .map_err(|e| db(&e))?
            .ok_or_else(|| roadmap_lost(&roadmap.id))
    }

    pub fn set_roadmap_ac_met(
        &self,
        project_key: &str,
        slug: &str,
        ac_id: &str,
        met: bool,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRow, SpecError> {
        let ts = ts_str(now);
        let roadmap_id = with_tx(self.conn, |tx| {
            let repos = Repos::new(tx);
            let mut roadmap = repos
                .roadmaps
                .get_by_slug(project_key, slug)
                .map_err(|e| db(&e))?
                .ok_or_else(|| {
                    SpecError::new(
                        SpecErrorCode::RoadmapUnknown,
                        format!("roadmap 缺席：{slug}"),
                    )
                })?;
            let Some(entry) = roadmap.ac_json.iter_mut().find(|e| e.id == ac_id) else {
                return Err(SpecError::new(
                    SpecErrorCode::AcInvalid,
                    format!("roadmap AC 缺席：{ac_id}"),
                ));
            };
            entry.met = Some(met);
            let patch = RoadmapPatch {
                title: None,
                brief: None,
                ac_json: Some(&roadmap.ac_json),
            };
            repos
                .roadmaps
                .update_fields(&roadmap.id, &patch, &ts)
                .map_err(|e| db(&e))?;
            Ok(roadmap.id)
        })?;
        Repos::new(self.conn)
            .roadmaps
            .find_by_id(&roadmap_id)
            .map_err(|e| db(&e))?
            .ok_or_else(|| roadmap_lost(&roadmap_id))
    }

    // 现值读取、边表校验与带旧状态条件的 UPDATE 须同事务，收口共库并发竞窗。
    pub fn transition_roadmap(
        &self,
        input: &TransitionRoadmapInput,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRow, SpecError> {
        let ts = ts_str(now);
        let to = input.to;
        let note = input.note.clone();
        let actor = input.actor;
        let roadmap_id = input.roadmap_id.clone();
        with_tx(self.conn, |tx| {
            let repos = Repos::new(tx);
            let roadmap = repos
                .roadmaps
                .find_by_id(&roadmap_id)
                .map_err(|e| db(&e))?
                .ok_or_else(|| {
                    SpecError::new(
                        SpecErrorCode::RoadmapUnknown,
                        format!("roadmap 缺席：{roadmap_id}"),
                    )
                })?;
            if !ROADMAP_MACHINE.can_transition(roadmap.status, to) {
                return Err(illegal_roadmap_transition(roadmap.status, to));
            }
            let note_required = ROADMAP_MACHINE
                .edge_meta(roadmap.status, to)
                .is_some_and(|m| m.note_required);
            if note_required && note.as_ref().is_none_or(|n| n.trim().is_empty()) {
                return Err(SpecError::new(
                    SpecErrorCode::RejectNoteRequired,
                    "roadmap 退回必须附理由（note 必填）",
                ));
            }
            let updated = repos
                .roadmaps
                .update_status(&roadmap.id, roadmap.status, to, &ts)
                .map_err(|e| db(&e))?;
            if !updated {
                return Err(illegal_roadmap_transition(roadmap.status, to));
            }
            repos
                .transitions
                .append(&crate::repos::TransitionInsert {
                    entity_kind: "roadmap",
                    entity_id: &roadmap.id,
                    from_status: objective_status_to_str(roadmap.status),
                    to_status: objective_status_to_str(to),
                    note: note.as_deref(),
                    actor: actor.as_str(),
                    created_at: &ts,
                })
                .map_err(|e| db(&e))
        })?;
        let repos = Repos::new(self.conn);
        repos
            .roadmaps
            .find_by_id(&roadmap_id)
            .map_err(|e| db(&e))?
            .ok_or_else(|| roadmap_lost(&roadmap_id))
    }

    pub fn get_roadmap(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<Option<RoadmapRow>, SpecError> {
        Repos::new(self.conn)
            .roadmaps
            .get_by_slug(project_key, slug)
            .map_err(|e| db(&e))
    }

    pub fn list_roadmaps(&self, project_key: &str) -> Result<Vec<RoadmapRow>, SpecError> {
        Repos::new(self.conn)
            .roadmaps
            .list_by_project(project_key)
            .map_err(|e| db(&e))
    }

    pub fn query_roadmap_achievement(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<RoadmapAchievement, SpecError> {
        let repos = Repos::new(self.conn);
        let roadmap = repos
            .roadmaps
            .get_by_slug(project_key, slug)
            .map_err(|e| db(&e))?
            .ok_or_else(|| {
                SpecError::new(
                    SpecErrorCode::RoadmapUnknown,
                    format!("roadmap 缺席：{slug}"),
                )
            })?;
        let mut aggregates = Vec::new();
        let mut per_milestone = Vec::new();
        for milestone in repos
            .milestones
            .list_by_roadmap(&roadmap.id)
            .map_err(|e| db(&e))?
        {
            let specs = repos
                .specs
                .list_by_milestone(&milestone.id)
                .map_err(|e| db(&e))?;
            let all_completed = derive_milestone_achieved(&specs);
            aggregates.push(MilestoneAggregate {
                all_completed,
                addresses: milestone
                    .ac_json
                    .iter()
                    .filter_map(|e| e.address.clone())
                    .collect(),
            });
            per_milestone.push(PerMilestoneAchievement {
                milestone_id: milestone.id,
                seq: milestone.seq,
                title: milestone.title,
                milestone_status: milestone.status,
                spec_count: specs.len(),
                all_completed,
            });
        }
        let (completed, warns) = derive_roadmap_achievement(&aggregates, &roadmap.ac_json);
        Ok(RoadmapAchievement {
            roadmap,
            completed,
            per_milestone,
            warns,
        })
    }
}

struct MilestoneAggregate {
    all_completed: bool,
    addresses: Vec<String>,
}

fn derive_milestone_achieved(specs: &[SpecRow]) -> bool {
    !specs.is_empty() && specs.iter().all(|s| s.status == SpecStatus::Completed)
}

// 零承载 AC 仅作柔性告警返回，不阻塞达成判定。
fn derive_roadmap_achievement(
    milestones: &[MilestoneAggregate],
    ac_entries: &[AcEntry],
) -> (bool, Vec<ZeroCarrierWarn>) {
    let completed = !milestones.is_empty() && milestones.iter().all(|m| m.all_completed);
    let addressed: std::collections::HashSet<&str> = milestones
        .iter()
        .flat_map(|m| m.addresses.iter().map(String::as_str))
        .collect();
    let warns = ac_entries
        .iter()
        .filter(|ac| !addressed.contains(ac.id.as_str()))
        .map(|ac| ZeroCarrierWarn {
            ac_id: ac.id.clone(),
            criterion: ac.criterion.clone(),
        })
        .collect();
    (completed, warns)
}

fn parse_ac_entries(raw: &[AcEntryInput]) -> Result<Vec<AcEntry>, SpecError> {
    let mut seen = std::collections::HashSet::new();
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
            if item.address.is_some() {
                return Err(SpecError::new(
                    SpecErrorCode::AcInvalid,
                    "roadmap 侧条目无 address（承载指向单源存 milestone 侧）",
                ));
            }
            Ok(AcEntry {
                id,
                criterion: item.criterion.clone(),
                address: None,
                met: None,
            })
        })
        .collect()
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

fn illegal_roadmap_transition(from: ObjectiveStatus, to: ObjectiveStatus) -> SpecError {
    SpecError::new(
        SpecErrorCode::IllegalTransition,
        format!(
            "非法 roadmap 状态流转：{} → {}",
            objective_status_to_str(from),
            objective_status_to_str(to)
        ),
    )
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
