//! 八张表的行级仓储：spec 域全部行级 SQL 的唯一落点。
//!
//! 排序锚纪律：读面 `ORDER BY created_at`/`sort_key` 索引序，禁 `ORDER BY id` 单锚。

use std::fmt::Write as _;

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::machines::{ObjectiveStatus, SpecStatus};

/// Spec `状态机值域的库内拼写（snake_case，与` DDL CHECK 对读锁定）。
#[must_use]
pub fn spec_status_to_str(status: SpecStatus) -> &'static str {
    match status {
        SpecStatus::Draft => "draft",
        SpecStatus::AwaitingApproval => "awaiting_approval",
        SpecStatus::Approved => "approved",
        SpecStatus::InProgress => "in_progress",
        SpecStatus::AwaitingAcceptance => "awaiting_acceptance",
        SpecStatus::Completed => "completed",
        SpecStatus::Discarded => "discarded",
    }
}

/// 库内拼写 → Spec 状态（DDL CHECK 之外出现的值返回 `None`）。
#[must_use]
pub fn spec_status_from_str(v: &str) -> Option<SpecStatus> {
    match v {
        "draft" => Some(SpecStatus::Draft),
        "awaiting_approval" => Some(SpecStatus::AwaitingApproval),
        "approved" => Some(SpecStatus::Approved),
        "in_progress" => Some(SpecStatus::InProgress),
        "awaiting_acceptance" => Some(SpecStatus::AwaitingAcceptance),
        "completed" => Some(SpecStatus::Completed),
        "discarded" => Some(SpecStatus::Discarded),
        _ => None,
    }
}

/// `spec_specs` 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecRow {
    /// 行 id（纯 UUID）。
    pub id: String,
    /// 规格逻辑键。
    pub slug: String,
    /// 标题。
    pub title: String,
    /// 状态现值。
    pub status: SpecStatus,
    /// 交付档位（归一后的六值词表串，落库前归一；`[]` = 未声明）。
    pub tiers: Vec<String>,
    /// 行级归属键。
    pub project_key: String,
    /// 挂链 milestone；`None` = 未挂链。
    pub milestone_id: Option<String>,
    /// 创建时间。
    pub created_at: String,
    /// 最近更新时间。
    pub updated_at: String,
}

/// Objective（milestone 与 roadmap 共享）状态机值域的库内拼写（`snake_case`，与 DDL CHECK 对读锁定）。
#[must_use]
pub fn objective_status_to_str(status: ObjectiveStatus) -> &'static str {
    match status {
        ObjectiveStatus::Pending => "pending",
        ObjectiveStatus::InProgress => "in_progress",
        ObjectiveStatus::AwaitingAcceptance => "awaiting_acceptance",
        ObjectiveStatus::Completed => "completed",
    }
}

/// 库内拼写 → Objective 状态（DDL CHECK 之外出现的值返回 `None`）。
#[must_use]
pub fn objective_status_from_str(v: &str) -> Option<ObjectiveStatus> {
    match v {
        "pending" => Some(ObjectiveStatus::Pending),
        "in_progress" => Some(ObjectiveStatus::InProgress),
        "awaiting_acceptance" => Some(ObjectiveStatus::AwaitingAcceptance),
        "completed" => Some(ObjectiveStatus::Completed),
        _ => None,
    }
}

/// `spec_goals` 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalRow {
    /// 行 id（纯 UUID）。
    pub id: String,
    /// 所属 spec 行 id。
    pub spec_id: String,
    /// 呈现序（1 起）。
    pub sort_key: i64,
    /// Goal 标题。
    pub title: String,
    /// Goal 简报（可空）。
    pub brief: Option<String>,
    /// Goal 终审状态（五态词表串，落 DDL DEFAULT 'pending'）。
    pub goal_status: String,
    /// 创建时间。
    pub created_at: String,
    /// 最近更新时间。
    pub updated_at: String,
}

/// `spec_acs` 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcRow {
    /// 行 id（纯 UUID）。
    pub id: String,
    /// 所属 goal 行 id。
    pub goal_id: String,
    /// 呈现序（1 起）。
    pub sort_key: i64,
    /// 判据原文（逐字精确）。
    pub criterion: String,
    /// 创建时间。
    pub created_at: String,
    /// 最近更新时间。
    pub updated_at: String,
}

/// `spec_docs` 1:1 登记行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocRow {
    /// 所属 spec 行 id（自然键 PK）。
    pub spec_id: String,
    /// 相对项目根路径。
    pub rel_path: String,
    /// 创建时间。
    pub created_at: String,
    /// 最近更新时间。
    pub updated_at: String,
}

/// `spec_transitions` 台账行（spec 径形态）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionRow {
    /// 行 id（纯 UUID）。
    pub id: String,
    /// 实体判别（统一台账四级）。
    pub entity_kind: String,
    /// 实体行 id。
    pub entity_id: String,
    /// 流转源态。
    pub from_status: String,
    /// 流转目标态。
    pub to_status: String,
    /// 理由留痕（驳回/退回/废弃/恢复行非空）。
    pub note: Option<String>,
    /// 操作者通道。
    pub actor: String,
    /// 流转时间。
    pub created_at: String,
}

/// `spec_milestones` 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneRow {
    /// 行 id（纯 UUID）。
    pub id: String,
    /// 所属 roadmap 行 id。
    pub roadmap_id: String,
    /// 推进序。
    pub seq: i64,
    /// 标题。
    pub title: String,
    /// 目标简报（可空）。
    pub brief: Option<String>,
    /// AC 条目清单（milestone 侧条目可携 address 承载指向）。
    pub ac_json: Vec<AcEntry>,
    /// 状态现值。
    pub status: ObjectiveStatus,
    /// 创建时间。
    pub created_at: String,
    /// 最近更新时间。
    pub updated_at: String,
}

/// AC 条目（roadmap/milestone `ac_json` 行内值对象；address 为 milestone 侧承载指向）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcEntry {
    /// 条目 id（roadmap 侧数组内唯一）。
    pub id: String,
    /// 判据原文（逐字精确）。
    pub criterion: String,
    /// 承载指向的 roadmap AC 条目 id（仅 milestone 侧；缺席 = 无指向）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
}

/// `spec_roadmaps` 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoadmapRow {
    /// 行 id（纯 UUID）。
    pub id: String,
    /// 行级归属键。
    pub project_key: String,
    /// 路线图逻辑键。
    pub slug: String,
    /// 标题。
    pub title: String,
    /// 目标简报（可空）。
    pub brief: Option<String>,
    /// AC 条目清单（roadmap 侧条目无 address）。
    pub ac_json: Vec<AcEntry>,
    /// 状态现值。
    pub status: ObjectiveStatus,
    /// 创建时间。
    pub created_at: String,
    /// 最近更新时间。
    pub updated_at: String,
}

/// 台账追加入参（统一台账四级形态）。
#[derive(Debug, Clone)]
pub struct TransitionInsert<'a> {
    /// 实体判别（统一台账四级）。
    pub entity_kind: &'a str,
    /// 实体行 id。
    pub entity_id: &'a str,
    /// 流转源态。
    pub from_status: &'a str,
    /// 流转目标态。
    pub to_status: &'a str,
    /// 理由留痕。
    pub note: Option<&'a str>,
    /// 操作者通道。
    pub actor: &'a str,
    /// 流转时间。
    pub created_at: &'a str,
}

/// 八张表仓储集合：全部借用同一连接，随连接生命周期。
#[derive(Debug)]
pub struct Repos<'a> {
    /// specs / goals / acs 三表。
    pub specs: SpecRepo<'a>,
    /// docs 登记表。
    pub docs: DocsRepo<'a>,
    /// append-only 台账。
    pub transitions: TransitionsRepo<'a>,
    /// 里程碑（挂链守卫查询面）。
    pub milestones: MilestoneRepo<'a>,
    /// 路线图（挂链守卫查询面）。
    pub roadmaps: RoadmapRepo<'a>,
}

impl<'a> Repos<'a> {
    /// 按连接组装仓储集合。
    #[must_use]
    pub fn new(conn: &'a Connection) -> Self {
        Self {
            specs: SpecRepo { conn },
            docs: DocsRepo { conn },
            transitions: TransitionsRepo { conn },
            milestones: MilestoneRepo { conn },
            roadmaps: RoadmapRepo { conn },
        }
    }
}

/// specs / goals / acs 三表 DAO 单源。
#[derive(Debug)]
pub struct SpecRepo<'a> {
    conn: &'a Connection,
}

impl SpecRepo<'_> {
    /// 插入 spec `行（milestone_id` `None` 落 NULL）。
    ///
    /// # Errors
    /// SQL 失败原样上抛（含 `uq(project_key`, slug) 冲突）。
    pub fn insert(&self, row: &SpecRow) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO spec_specs
             (id, slug, title, spec_status, tiers_json, project_key, milestone_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                row.id,
                row.slug,
                row.title,
                spec_status_to_str(row.status),
                serde_json::to_string(&row.tiers).unwrap_or_default(),
                row.project_key,
                row.milestone_id,
                row.created_at,
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    /// `(project_key, slug)` 点查。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn get_by_slug(&self, project_key: &str, slug: &str) -> rusqlite::Result<Option<SpecRow>> {
        self.conn
            .query_row(
                "SELECT id, slug, title, spec_status, tiers_json, project_key, milestone_id, created_at, updated_at
                 FROM spec_specs WHERE project_key = ?1 AND slug = ?2",
                [project_key, slug],
                map_spec_row,
            )
            .optional()
    }

    /// id 点查。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn get_by_id(&self, id: &str) -> rusqlite::Result<Option<SpecRow>> {
        self.conn
            .query_row(
                "SELECT id, slug, title, spec_status, tiers_json, project_key, milestone_id, created_at, updated_at
                 FROM spec_specs WHERE id = ?1",
                [id],
                map_spec_row,
            )
            .optional()
    }

    /// listing `索引序（project_key` 等值前缀 + status 集合 IN 过滤 + `created_at` 序；
    /// 过滤集合为空 = 不过滤）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn list(
        &self,
        project_key: &str,
        status_filter: &[SpecStatus],
    ) -> rusqlite::Result<Vec<SpecRow>> {
        let mut sql = String::from(
            "SELECT id, slug, title, spec_status, tiers_json, project_key, milestone_id, created_at, updated_at
             FROM spec_specs WHERE project_key = ?1",
        );
        let mut params: Vec<String> = vec![project_key.to_owned()];
        if !status_filter.is_empty() {
            let placeholders = status_filter
                .iter()
                .map(|_| "?")
                .collect::<Vec<_>>()
                .join(", ");
            let _ = write!(sql, " AND spec_status IN ({placeholders})");
            for status in status_filter {
                params.push(spec_status_to_str(*status).to_owned());
            }
        }
        sql.push_str(" ORDER BY created_at, id");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(params), map_spec_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 按挂链 milestone 列 spec（`created_at` 序——达成派生读面的圈行口径）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn list_by_milestone(&self, milestone_id: &str) -> rusqlite::Result<Vec<SpecRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, title, spec_status, tiers_json, project_key, milestone_id, created_at, updated_at
             FROM spec_specs WHERE milestone_id = ?1 ORDER BY created_at, id",
        )?;
        let rows = stmt
            .query_map([milestone_id], map_spec_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 字段级修订（title / `tiers_json` / `milestone_id`——`None` 成员不动）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn update_fields(
        &self,
        id: &str,
        patch: &SpecPatch<'_>,
        updated_at: &str,
    ) -> rusqlite::Result<()> {
        let mut sets: Vec<&str> = vec!["updated_at = ?1"];
        let mut args: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Text(updated_at.to_owned())];
        if let Some(title) = patch.title {
            sets.push("title = ?");
            args.push(rusqlite::types::Value::Text((*title).to_owned()));
        }
        if let Some(tiers) = patch.tiers {
            sets.push("tiers_json = ?");
            let tiers_json = serde_json::to_string(tiers).unwrap_or_else(|_| "[]".to_owned());
            args.push(rusqlite::types::Value::Text(tiers_json));
        }
        if let Some(milestone_id) = patch.milestone_id {
            sets.push("milestone_id = ?");
            args.push(milestone_id.map(str::to_owned).into());
        }
        args.push(rusqlite::types::Value::Text(id.to_owned()));
        let sql = format!("UPDATE spec_specs SET {} WHERE id = ?", sets.join(", "));
        self.conn
            .execute(&sql, rusqlite::params_from_iter(args.iter()))?;
        Ok(())
    }

    /// `spec_status` 现值改写（带旧状态条件——影响行数为零返回 `Ok(false)`，
    /// 调用方归非法流转）：唯一合法写径 = 状态流转动词事务闭包内调用。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn update_status(
        &self,
        id: &str,
        from: SpecStatus,
        to: SpecStatus,
        updated_at: &str,
    ) -> rusqlite::Result<bool> {
        let n = self.conn.execute(
            "UPDATE spec_specs SET spec_status = ?1, updated_at = ?2 WHERE id = ?3 AND spec_status = ?4",
            rusqlite::params![
                spec_status_to_str(to),
                updated_at,
                id,
                spec_status_to_str(from)
            ],
        )?;
        Ok(n == 1)
    }

    /// `spec_status` 无条件改写：仅测试种子使用，正式写径走 [`Self::update_status`]。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn seed_status(
        &self,
        id: &str,
        status: SpecStatus,
        updated_at: &str,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE spec_specs SET spec_status = ?1, updated_at = ?2 WHERE id = ?3",
            rusqlite::params![spec_status_to_str(status), updated_at, id],
        )?;
        Ok(())
    }

    /// 插入 goal `行（goal_status` 落 DDL DEFAULT 'pending'——插入面零携带）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn insert_goal(&self, row: &GoalRow) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO spec_goals (id, spec_id, sort_key, title, brief, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                row.id,
                row.spec_id,
                row.sort_key,
                row.title,
                row.brief,
                row.created_at,
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    /// 按 spec 删全部 AC（替换前清空——子表先行）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn delete_acs_by_spec(&self, spec_id: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "DELETE FROM spec_acs WHERE goal_id IN (SELECT id FROM spec_goals WHERE spec_id = ?1)",
            [spec_id],
        )?;
        Ok(())
    }

    /// 按 spec 删全部 goal。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn delete_goals_by_spec(&self, spec_id: &str) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM spec_goals WHERE spec_id = ?1", [spec_id])?;
        Ok(())
    }

    /// 按 spec 列 `goal（sort_key` 序）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn list_goals_by_spec(&self, spec_id: &str) -> rusqlite::Result<Vec<GoalRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, spec_id, sort_key, title, brief, goal_status, created_at, updated_at
             FROM spec_goals WHERE spec_id = ?1 ORDER BY sort_key",
        )?;
        let rows = stmt
            .query_map([spec_id], |r| {
                Ok(GoalRow {
                    id: r.get(0)?,
                    spec_id: r.get(1)?,
                    sort_key: r.get(2)?,
                    title: r.get(3)?,
                    brief: r.get(4)?,
                    goal_status: r.get(5)?,
                    created_at: r.get(6)?,
                    updated_at: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 插入 AC 行。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn insert_ac(&self, row: &AcRow) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO spec_acs (id, goal_id, sort_key, criterion, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                row.id,
                row.goal_id,
                row.sort_key,
                row.criterion,
                row.created_at,
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    /// 按 goal 列 `AC（sort_key` 序，criterion 逐字出库）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn list_acs_by_goal(&self, goal_id: &str) -> rusqlite::Result<Vec<AcRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, goal_id, sort_key, criterion, created_at, updated_at
             FROM spec_acs WHERE goal_id = ?1 ORDER BY sort_key",
        )?;
        let rows = stmt
            .query_map([goal_id], |r| {
                Ok(AcRow {
                    id: r.get(0)?,
                    goal_id: r.get(1)?,
                    sort_key: r.get(2)?,
                    criterion: r.get(3)?,
                    created_at: r.get(4)?,
                    updated_at: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// spec 行字段级修订入参（`None` 成员不动）。
#[derive(Debug, Default, Clone, Copy)]
pub struct SpecPatch<'a> {
    /// 新标题（`None` 不动）。
    pub title: Option<&'a str>,
    /// 新档位（`None` 不动）。
    pub tiers: Option<&'a [String]>,
    /// 新挂链（外层 `None` 不动；内层 `None` = 摘链）。
    pub milestone_id: Option<Option<&'a str>>,
}

/// `spec_docs` 1:1 登记行 DAO。
#[derive(Debug)]
pub struct DocsRepo<'a> {
    conn: &'a Connection,
}

impl DocsRepo<'_> {
    /// 插入或按 `spec_id` 更新登记行。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn upsert(&self, row: &DocRow) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO spec_docs (spec_id, rel_path, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(spec_id) DO UPDATE SET rel_path = excluded.rel_path, updated_at = excluded.updated_at",
            rusqlite::params![row.spec_id, row.rel_path, row.created_at, row.updated_at],
        )?;
        Ok(())
    }

    /// 按 `spec_id` 取登记行。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn get_by_spec(&self, spec_id: &str) -> rusqlite::Result<Option<DocRow>> {
        self.conn
            .query_row(
                "SELECT spec_id, rel_path, created_at, updated_at FROM spec_docs WHERE spec_id = ?1",
                [spec_id],
                |r| {
                    Ok(DocRow {
                        spec_id: r.get(0)?,
                        rel_path: r.get(1)?,
                        created_at: r.get(2)?,
                        updated_at: r.get(3)?,
                    })
                },
            )
            .optional()
    }

    /// 跨 spec `rel_path` 重复守卫查询面（同一 project 归属域内判定；
    /// `exclude_spec_id` 用于改路径时排除自身）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn rel_path_taken(
        &self,
        rel_path: &str,
        project_key: &str,
        exclude_spec_id: Option<&str>,
    ) -> rusqlite::Result<bool> {
        let hit = match exclude_spec_id {
            Some(exclude) => self
                .conn
                .query_row(
                    "SELECT 1 FROM spec_docs d JOIN spec_specs s ON s.id = d.spec_id
                     WHERE d.rel_path = ?1 AND s.project_key = ?2 AND d.spec_id != ?3 LIMIT 1",
                    rusqlite::params![rel_path, project_key, exclude],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?,
            None => self
                .conn
                .query_row(
                    "SELECT 1 FROM spec_docs d JOIN spec_specs s ON s.id = d.spec_id
                     WHERE d.rel_path = ?1 AND s.project_key = ?2 LIMIT 1",
                    rusqlite::params![rel_path, project_key],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?,
        };
        Ok(hit.is_some())
    }
}

/// `spec_transitions` append-only 台账 DAO：唯一写径 append + 按 spec 读。
/// UPDATE/DELETE 由双触发器 ABORT 兜底。
#[derive(Debug)]
pub struct TransitionsRepo<'a> {
    conn: &'a Connection,
}

impl TransitionsRepo<'_> {
    /// 统一台账唯一写径（四级 `entity_kind/entity_id`）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn append(&self, row: &TransitionInsert<'_>) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO spec_transitions
             (id, entity_kind, entity_id, from_status, to_status, note, actor, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                crate::new_id(),
                row.entity_kind,
                row.entity_id,
                row.from_status,
                row.to_status,
                row.note,
                row.actor,
                row.created_at,
            ],
        )?;
        Ok(())
    }

    /// `(entity_kind='spec', entity_id)` `索引序（created_at` 序）读台账。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn list_by_spec(&self, spec_id: &str) -> rusqlite::Result<Vec<TransitionRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, entity_kind, entity_id, from_status, to_status, note, actor, created_at
             FROM spec_transitions WHERE entity_kind = 'spec' AND entity_id = ?1
             ORDER BY created_at, id",
        )?;
        let rows = stmt
            .query_map([spec_id], |r| {
                Ok(TransitionRow {
                    id: r.get(0)?,
                    entity_kind: r.get(1)?,
                    entity_id: r.get(2)?,
                    from_status: r.get(3)?,
                    to_status: r.get(4)?,
                    note: r.get(5)?,
                    actor: r.get(6)?,
                    created_at: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// `spec_milestones` DAO（挂链守卫查询面、达成派生读面圈行与测试种子插入）。
#[derive(Debug)]
pub struct MilestoneRepo<'a> {
    conn: &'a Connection,
}

impl MilestoneRepo<'_> {
    /// id 点查。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn find_by_id(&self, id: &str) -> rusqlite::Result<Option<MilestoneRow>> {
        self.conn
            .query_row(
                "SELECT id, roadmap_id, seq, title, brief, ac_json, milestone_status, created_at, updated_at
                 FROM spec_milestones WHERE id = ?1",
                [id],
                map_milestone_row,
            )
            .optional()
    }

    /// 按 roadmap 列 milestone（seq 序——达成派生读面的圈行口径）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn list_by_roadmap(&self, roadmap_id: &str) -> rusqlite::Result<Vec<MilestoneRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, roadmap_id, seq, title, brief, ac_json, milestone_status, created_at, updated_at
             FROM spec_milestones WHERE roadmap_id = ?1 ORDER BY seq",
        )?;
        let rows = stmt
            .query_map([roadmap_id], map_milestone_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 插入 milestone 行（`milestone_status` 由调用方携带，创建径落 `pending`）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn insert(&self, row: &MilestoneRow) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO spec_milestones
             (id, roadmap_id, seq, title, brief, ac_json, milestone_status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                row.id,
                row.roadmap_id,
                row.seq,
                row.title,
                row.brief,
                ac_json_str(&row.ac_json),
                objective_status_to_str(row.status),
                row.created_at,
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    /// 链内最大 seq（空链返回 0——创建径 seq = max + 1 的赋序单源）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn max_seq(&self, roadmap_id: &str) -> rusqlite::Result<i64> {
        self.conn.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM spec_milestones WHERE roadmap_id = ?1",
            [roadmap_id],
            |r| r.get(0),
        )
    }

    /// `milestone_status` 现值改写（带旧状态条件——影响行数为零返回 `Ok(false)`，
    /// 调用方归非法流转）：唯一合法写径 = 状态流转动词事务闭包内调用。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn update_status(
        &self,
        id: &str,
        from: ObjectiveStatus,
        to: ObjectiveStatus,
        updated_at: &str,
    ) -> rusqlite::Result<bool> {
        let n = self.conn.execute(
            "UPDATE spec_milestones SET milestone_status = ?1, updated_at = ?2 WHERE id = ?3 AND milestone_status = ?4",
            rusqlite::params![
                objective_status_to_str(to),
                updated_at,
                id,
                objective_status_to_str(from)
            ],
        )?;
        Ok(n == 1)
    }

    /// 字段级修订（title / brief / `ac_json`——`None` 成员不动）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn update_fields(
        &self,
        id: &str,
        patch: &MilestonePatch<'_>,
        updated_at: &str,
    ) -> rusqlite::Result<()> {
        let mut sets: Vec<&str> = vec!["updated_at = ?1"];
        let mut args: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Text(updated_at.to_owned())];
        if let Some(title) = patch.title {
            sets.push("title = ?");
            args.push(rusqlite::types::Value::Text((*title).to_owned()));
        }
        if let Some(brief) = patch.brief {
            sets.push("brief = ?");
            args.push(rusqlite::types::Value::Text((*brief).to_owned()));
        }
        if let Some(ac_json) = patch.ac_json {
            sets.push("ac_json = ?");
            args.push(rusqlite::types::Value::Text(ac_json_str(ac_json)));
        }
        args.push(rusqlite::types::Value::Text(id.to_owned()));
        let sql = format!(
            "UPDATE spec_milestones SET {} WHERE id = ?",
            sets.join(", ")
        );
        self.conn
            .execute(&sql, rusqlite::params_from_iter(args.iter()))?;
        Ok(())
    }

    /// seq 全量重排（移动事务内两步收口的写径）：先全链整体抬离目标区间腾出唯一键位，
    /// 再按调用方算好的 assignments 逐行落定终值。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn reassign_seq(
        &self,
        roadmap_id: &str,
        assignments: &[(String, i64)],
        updated_at: &str,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE spec_milestones SET seq = seq + 1000000 WHERE roadmap_id = ?1",
            [roadmap_id],
        )?;
        for (id, seq) in assignments {
            self.conn.execute(
                "UPDATE spec_milestones SET seq = ?1, updated_at = ?2 WHERE id = ?3",
                rusqlite::params![seq, updated_at, id],
            )?;
        }
        Ok(())
    }

    /// 测试种子插入（正式创建径属里程碑服务任务，另有终态守卫）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn insert_seed(
        &self,
        id: &str,
        roadmap_id: &str,
        seq: i64,
        title: &str,
        created_at: &str,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO spec_milestones (id, roadmap_id, seq, title, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            rusqlite::params![id, roadmap_id, seq, title, created_at],
        )?;
        Ok(())
    }
}

/// `spec_roadmaps` DAO（路线图服务 CRUD 与流转现值写径）。
#[derive(Debug)]
pub struct RoadmapRepo<'a> {
    conn: &'a Connection,
}

impl RoadmapRepo<'_> {
    /// id 点查。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn find_by_id(&self, id: &str) -> rusqlite::Result<Option<RoadmapRow>> {
        self.conn
            .query_row(
                "SELECT id, project_key, slug, title, brief, ac_json, roadmap_status, created_at, updated_at
                 FROM spec_roadmaps WHERE id = ?1",
                [id],
                map_roadmap_row,
            )
            .optional()
    }

    /// `(project_key, slug)` 点查。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn get_by_slug(
        &self,
        project_key: &str,
        slug: &str,
    ) -> rusqlite::Result<Option<RoadmapRow>> {
        self.conn
            .query_row(
                "SELECT id, project_key, slug, title, brief, ac_json, roadmap_status, created_at, updated_at
                 FROM spec_roadmaps WHERE project_key = ?1 AND slug = ?2",
                [project_key, slug],
                map_roadmap_row,
            )
            .optional()
    }

    /// 项目内列出（`created_at` 索引序）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn list_by_project(&self, project_key: &str) -> rusqlite::Result<Vec<RoadmapRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_key, slug, title, brief, ac_json, roadmap_status, created_at, updated_at
             FROM spec_roadmaps WHERE project_key = ?1 ORDER BY created_at, id",
        )?;
        let rows = stmt
            .query_map([project_key], map_roadmap_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// 插入 roadmap 行（`roadmap_status` 由调用方携带，创建径落 `pending`）。
    ///
    /// # Errors
    /// SQL 失败原样上抛（含 `uq_spec_roadmaps_project_slug` 冲突）。
    pub fn insert(&self, row: &RoadmapRow) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO spec_roadmaps
             (id, project_key, slug, title, brief, ac_json, roadmap_status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                row.id,
                row.project_key,
                row.slug,
                row.title,
                row.brief,
                ac_json_str(&row.ac_json),
                objective_status_to_str(row.status),
                row.created_at,
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    /// 字段级修订（title / brief / `ac_json`——`None` 成员不动）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn update_fields(
        &self,
        id: &str,
        patch: &RoadmapPatch<'_>,
        updated_at: &str,
    ) -> rusqlite::Result<()> {
        let mut sets: Vec<&str> = vec!["updated_at = ?1"];
        let mut args: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Text(updated_at.to_owned())];
        if let Some(title) = patch.title {
            sets.push("title = ?");
            args.push(rusqlite::types::Value::Text((*title).to_owned()));
        }
        if let Some(brief) = patch.brief {
            sets.push("brief = ?");
            args.push(rusqlite::types::Value::Text(brief.to_owned()));
        }
        if let Some(ac_json) = patch.ac_json {
            sets.push("ac_json = ?");
            args.push(rusqlite::types::Value::Text(ac_json_str(ac_json)));
        }
        args.push(rusqlite::types::Value::Text(id.to_owned()));
        let sql = format!("UPDATE spec_roadmaps SET {} WHERE id = ?", sets.join(", "));
        self.conn
            .execute(&sql, rusqlite::params_from_iter(args.iter()))?;
        Ok(())
    }

    /// `roadmap_status` 现值改写（带旧状态条件——影响行数为零返回 `Ok(false)`，
    /// 调用方归非法流转）：唯一合法写径 = 状态流转动词事务闭包内调用。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn update_status(
        &self,
        id: &str,
        from: ObjectiveStatus,
        to: ObjectiveStatus,
        updated_at: &str,
    ) -> rusqlite::Result<bool> {
        let n = self.conn.execute(
            "UPDATE spec_roadmaps SET roadmap_status = ?1, updated_at = ?2 WHERE id = ?3 AND roadmap_status = ?4",
            rusqlite::params![
                objective_status_to_str(to),
                updated_at,
                id,
                objective_status_to_str(from)
            ],
        )?;
        Ok(n == 1)
    }

    /// 测试种子插入（正式创建径属路线图服务任务）。
    ///
    /// # Errors
    /// SQL 失败原样上抛。
    pub fn insert_seed(
        &self,
        id: &str,
        project_key: &str,
        slug: &str,
        title: &str,
        created_at: &str,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO spec_roadmaps (id, project_key, slug, title, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            rusqlite::params![id, project_key, slug, title, created_at],
        )?;
        Ok(())
    }
}

/// roadmap 行字段级修订入参（`None` 成员不动）。
#[derive(Debug, Default, Clone, Copy)]
pub struct RoadmapPatch<'a> {
    /// 新标题（`None` 不动）。
    pub title: Option<&'a str>,
    /// 新简报（`None` 不动）。
    pub brief: Option<&'a str>,
    /// 新 AC 条目全集（全量替换；`None` 不动）。
    pub ac_json: Option<&'a [AcEntry]>,
}

/// milestone 行字段级修订入参（`None` 成员不动）。
#[derive(Debug, Default, Clone, Copy)]
pub struct MilestonePatch<'a> {
    /// 新标题（`None` 不动）。
    pub title: Option<&'a str>,
    /// 新简报（`None` 不动）。
    pub brief: Option<&'a str>,
    /// 新 AC 条目全集（全量替换；`None` 不动）。
    pub ac_json: Option<&'a [AcEntry]>,
}

fn map_spec_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<SpecRow> {
    let status_str: String = r.get(3)?;
    let status = spec_status_from_str(&status_str).unwrap_or(SpecStatus::Draft);
    let tiers_json: String = r.get(4)?;
    Ok(SpecRow {
        id: r.get(0)?,
        slug: r.get(1)?,
        title: r.get(2)?,
        status,
        tiers: serde_json::from_str(&tiers_json).unwrap_or_default(),
        project_key: r.get(5)?,
        milestone_id: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

fn map_milestone_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MilestoneRow> {
    let status_str: String = r.get(6)?;
    let status = objective_status_from_str(&status_str).unwrap_or(ObjectiveStatus::Pending);
    let ac_json: String = r.get(5)?;
    Ok(MilestoneRow {
        id: r.get(0)?,
        roadmap_id: r.get(1)?,
        seq: r.get(2)?,
        title: r.get(3)?,
        brief: r.get(4)?,
        ac_json: serde_json::from_str(&ac_json).unwrap_or_default(),
        status,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

fn map_roadmap_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RoadmapRow> {
    let status_str: String = r.get(6)?;
    let status = objective_status_from_str(&status_str).unwrap_or(ObjectiveStatus::Pending);
    let ac_json: String = r.get(5)?;
    Ok(RoadmapRow {
        id: r.get(0)?,
        project_key: r.get(1)?,
        slug: r.get(2)?,
        title: r.get(3)?,
        brief: r.get(4)?,
        ac_json: serde_json::from_str(&ac_json).unwrap_or_default(),
        status,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

/// AC 条目清单 → `ac_json` 列串（`[]` 兜底，`json_valid` CHECK 保持良构）。
fn ac_json_str(entries: &[AcEntry]) -> String {
    serde_json::to_string(entries).unwrap_or_else(|_| "[]".to_owned())
}
