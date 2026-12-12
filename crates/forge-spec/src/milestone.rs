//! 里程碑服务：创建、更新、移动、流转、查询与列出——AC 条目结构 + address 指向校验
//! 后写点单源委托 `objective_lifecycle`。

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

/// AC 条目入参（milestone 侧：条目可携 address 指向父 roadmap 的 AC 条目 id）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcEntryInput {
    /// 条目 id；`None` = 服务层生成。
    pub id: Option<String>,
    /// 判据原文（必为非空白）。
    pub criterion: String,
    /// 承载指向的 roadmap AC 条目 id；`None` = 无指向。
    pub address: Option<String>,
}

/// 创建入参。
#[derive(Debug, Clone)]
pub struct CreateMilestoneInput {
    /// 父 roadmap 行 id。
    pub roadmap_id: String,
    /// 标题。
    pub title: String,
    /// 目标简报；`None` = 省略。
    pub brief: Option<String>,
    /// AC 条目清单；`None` = 空 AC。
    pub ac_entries: Option<Vec<AcEntryInput>>,
}

/// 更新入参（`None` 字段不动；`ac_entries` 全量替换）。
#[derive(Debug, Clone)]
pub struct UpdateMilestoneInput {
    /// milestone 行 id。
    pub milestone_id: String,
    /// 新标题（`None` 不动）。
    pub title: Option<String>,
    /// 新简报（`None` 不动）。
    pub brief: Option<String>,
    /// 新 AC 条目全集（`None` 不动）。
    pub ac_entries: Option<Vec<AcEntryInput>>,
}

/// 流转入参。
#[derive(Debug, Clone)]
pub struct TransitionMilestoneInput {
    /// milestone 行 id。
    pub milestone_id: String,
    /// 目标态。
    pub to: ObjectiveStatus,
    /// 退回必填理由；其余流转可空。
    pub note: Option<String>,
    /// 操作者通道。
    pub actor: TransitionActor,
}

/// 移动入参（`before` / `after` 必且只给其一，且不得为移动目标自身）。
#[derive(Debug, Clone)]
pub struct MoveMilestoneInput {
    /// 父 roadmap 行 id。
    pub roadmap_id: String,
    /// 待移动 milestone 行 id。
    pub milestone_id: String,
    /// 锚点：置于该里程碑之前。
    pub before: Option<String>,
    /// 锚点：置于该里程碑之后。
    pub after: Option<String>,
}

/// 里程碑服务：持连接，不自开连接。
#[derive(Debug)]
pub struct MilestoneService<'a> {
    conn: &'a Connection,
}

impl<'a> MilestoneService<'a> {
    /// 组装服务。
    #[must_use]
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// 创建里程碑：AC 条目结构 + address 指向校验（事务外拒收，零落库），seq 取链内
    /// max+1；首位创建即开工并带动路线图开工（链式收口在 `objective_lifecycle`）。
    ///
    /// # Errors
    /// roadmap 缺席、AC 条目非法、address 指向缺席、库级写失败。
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

    /// 更新标题、简报、AC 条目全集（全量替换）。
    ///
    /// # Errors
    /// milestone 缺席、AC 条目非法、address 指向缺席、库级写失败。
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

    /// 移动顺序：锚点校验（必且只给其一、非自身、缺席拒）→ 全量重排 → 重排重判开工。
    ///
    /// # Errors
    /// roadmap/milestone 缺席、锚点非法、库级写失败。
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

    /// 状态流转：边表校验 + 须理由边缺理由拒 + 链式收口（后继开工 / roadmap 待验收）。
    ///
    /// # Errors
    /// milestone 缺席、非法边、须理由边缺理由、库级写失败。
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

    /// 寻径 = 父 roadmap `(project_key, slug)` + seq（seq 重排后位置偏移可接受）。
    ///
    /// # Errors
    /// SQL 失败。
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

    /// 按父 roadmap 列出（seq 序）。
    ///
    /// # Errors
    /// SQL 失败。
    pub fn list_milestones(&self, roadmap_id: &str) -> Result<Vec<MilestoneRow>, SpecError> {
        Repos::new(self.conn)
            .milestones
            .list_by_roadmap(roadmap_id)
            .map_err(|e| db(&e))
    }

    /// AC 条目校验单门（milestone 侧）：结构五规则 + address 全集 ⊆ 父 roadmap AC id
    /// 全集；`None` 入参 = 不动（返回 `None`）。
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

/// AC 条目结构校验单点（milestone 侧）：id 非空且数组内唯一（缺席生成）、criterion
/// 非空白、address 存在时非空白——违反任一即 `AcInvalid`。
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

/// 时间戳写入库内拼写：ISO-8601 毫秒精度 Z 结尾。
fn ts_str(now: DateTime<Utc>) -> String {
    now.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn with_tx<T>(
    conn: &Connection,
    f: impl FnOnce(&Connection) -> Result<T, SpecError>,
) -> Result<T, SpecError> {
    let tx = conn.unchecked_transaction().map_err(|e| db(&e))?;
    let out = f(&tx)?;
    tx.commit().map_err(|e| db(&e))?;
    Ok(out)
}

fn db(e: &rusqlite::Error) -> SpecError {
    SpecError::new(SpecErrorCode::DbWrite, e.to_string())
}
