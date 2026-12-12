//! 路线图服务：创建、更新、流转、查询、列出与达成派生读面。
//!
//! 校验门在事务外拒收（零落库）；流转写事务（现值 UPDATE + 台账 INSERT）集中在服务层
//! （`unchecked_transaction`）；达成 = 聚合派生查询期现算（零写点、零状态列），达成态
//! 确认是 human-only 状态流转，拒绝面归 forge-mcp 策略门。

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::Connection;

use crate::errors::{SpecError, SpecErrorCode};
use crate::machines::{ObjectiveStatus, ROADMAP_MACHINE, SpecStatus};
use crate::repos::{AcEntry, Repos, RoadmapPatch, RoadmapRow, SpecRow, objective_status_to_str};
use crate::specs::TransitionActor;

/// AC 条目入参（结构校验单点 `parse_ac_entries` 逐项裁定）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcEntryInput {
    /// 条目 id；`None` = 服务层生成。
    pub id: Option<String>,
    /// 判据原文（必为非空白）。
    pub criterion: String,
    /// roadmap 侧条目无 address（承载指向单源存 milestone 侧）——带值即结构非法。
    pub address: Option<String>,
}

/// 创建入参（归属键 `project_key` 由上层经项目键派生传入）。
#[derive(Debug, Clone)]
pub struct CreateRoadmapInput {
    /// 项目归属键。
    pub project_key: String,
    /// 路线图逻辑键。
    pub slug: String,
    /// 标题。
    pub title: String,
    /// 目标简报；`None` = 省略。
    pub brief: Option<String>,
    /// AC 条目清单；`None` = 空 AC。
    pub ac_entries: Option<Vec<AcEntryInput>>,
}

/// 更新入参（`None` 字段不动；`ac_entries` 全量替换）。
#[derive(Debug, Clone)]
pub struct UpdateRoadmapInput {
    /// 项目归属键。
    pub project_key: String,
    /// 路线图逻辑键。
    pub slug: String,
    /// 新标题（`None` 不动）。
    pub title: Option<String>,
    /// 新简报（`None` 不动）。
    pub brief: Option<String>,
    /// 新 AC 条目全集（`None` 不动）。
    pub ac_entries: Option<Vec<AcEntryInput>>,
}

/// 流转入参（按 roadmap id 定位——流转面与参照同径）。
#[derive(Debug, Clone)]
pub struct TransitionRoadmapInput {
    /// roadmap 行 id。
    pub roadmap_id: String,
    /// 目标态。
    pub to: ObjectiveStatus,
    /// 退回必填理由；其余流转可空。
    pub note: Option<String>,
    /// 操作者通道。
    pub actor: TransitionActor,
}

/// 单里程碑达成情况（读面下钻列）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerMilestoneAchievement {
    /// milestone 行 id。
    pub milestone_id: String,
    /// 推进序。
    pub seq: i64,
    /// 标题。
    pub title: String,
    /// milestone 状态现值。
    pub milestone_status: ObjectiveStatus,
    /// 挂链 specs 数（0 = 未挂链缺席态）。
    pub spec_count: usize,
    /// 挂链 specs 全 completed（零挂链恒 false）。
    pub all_completed: bool,
}

/// 零承载 warn（roadmap AC 条目 id 未被任何 milestone 条目 address 指向——柔性不阻塞）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZeroCarrierWarn {
    /// AC 条目 id。
    pub ac_id: String,
    /// 判据原文。
    pub criterion: String,
}

/// 达成派生读面出参（逐里程碑下钻 + 聚合派生）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoadmapAchievement {
    /// roadmap 行。
    pub roadmap: RoadmapRow,
    /// 聚合派生达成（全 milestone 达成 → true）。
    pub completed: bool,
    /// 逐里程碑达成情况（seq 序）。
    pub per_milestone: Vec<PerMilestoneAchievement>,
    /// 零承载 warns。
    pub warns: Vec<ZeroCarrierWarn>,
}

/// 路线图服务：持连接，不自开连接。
#[derive(Debug)]
pub struct RoadmapService<'a> {
    conn: &'a Connection,
}

impl<'a> RoadmapService<'a> {
    /// 组装服务。
    #[must_use]
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// 创建路线图：slug 项目内唯一，AC 条目结构校验，落 `pending` 初态。
    ///
    /// # Errors
    /// AC 条目结构非法、slug 重复、库级写失败。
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

    /// 更新标题、简报、AC 条目全集（全量替换）。
    ///
    /// # Errors
    /// roadmap 缺席、AC 条目结构非法、库级写失败。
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

    /// 状态流转：边表校验 + 现值 UPDATE 与台账 append 同事务两写。
    /// 现值读取与边表判定都在写事务内（共库竞窗收口），UPDATE 带旧状态条件兜底
    /// （影响行数为零报非法流转并整体回滚）。
    ///
    /// # Errors
    /// roadmap 缺席、非法边、须理由边缺理由、库级写失败。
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

    /// 按 slug 点查；缺席返回 `None`。
    ///
    /// # Errors
    /// SQL 失败。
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

    /// 项目内列出（`created_at` 索引序）。
    ///
    /// # Errors
    /// SQL 失败。
    pub fn list_roadmaps(&self, project_key: &str) -> Result<Vec<RoadmapRow>, SpecError> {
        Repos::new(self.conn)
            .roadmaps
            .list_by_project(project_key)
            .map_err(|e| db(&e))
    }

    /// 达成派生读面：milestones seq 序圈行 → 挂链 specs 判定列 → 聚合派生（零写点、
    /// 零状态列；零承载 warns 随 DTO 出口，由上层留痕）。
    ///
    /// # Errors
    /// roadmap 缺席、SQL 失败。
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

/// milestone 聚合值对象（读面装配裁剪列）。
struct MilestoneAggregate {
    /// 挂链 specs 全 completed。
    all_completed: bool,
    /// 本 milestone `ac_json` 条目的承载指向全集（零承载判定扫描面）。
    addresses: Vec<String>,
}

/// Milestone 达成单列判定：挂链 specs 全 completed → true；零挂链/任何非 completed → false。
fn derive_milestone_achieved(specs: &[SpecRow]) -> bool {
    !specs.is_empty() && specs.iter().all(|s| s.status == SpecStatus::Completed)
}

/// Roadmap 聚合派生：全 milestone 达成 → completed；零承载 AC → warns（柔和，不阻塞）。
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

/// AC 条目结构校验单点（roadmap 侧）：id 非空且数组内唯一（缺席生成）、criterion 非空白、
/// 条目无 address——违反任一即 `AcInvalid`。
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

/// 时间戳写入库内拼写：ISO-8601 毫秒精度 Z 结尾（与 JS `toISOString()` 同形）。
fn ts_str(now: DateTime<Utc>) -> String {
    now.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// 非法流转拒绝单点（边表判定与旧状态条件兜底同码归并）。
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
