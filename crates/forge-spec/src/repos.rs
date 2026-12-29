//! 排序锚纪律：读面按 `created_at` / `sort_key` 索引序，禁 `ORDER BY id` 单锚。

use std::fmt::Write as _;

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::machines::{ObjectiveStatus, SpecStatus};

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecRow {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub status: SpecStatus,
    pub tiers: Vec<String>,
    pub project_key: String,
    pub milestone_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[must_use]
pub fn objective_status_to_str(status: ObjectiveStatus) -> &'static str {
    match status {
        ObjectiveStatus::Pending => "pending",
        ObjectiveStatus::InProgress => "in_progress",
        ObjectiveStatus::AwaitingAcceptance => "awaiting_acceptance",
        ObjectiveStatus::Completed => "completed",
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalRow {
    pub id: String,
    pub spec_id: String,
    pub sort_key: i64,
    pub title: String,
    pub brief: Option<String>,
    pub goal_status: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcRow {
    pub id: String,
    pub goal_id: String,
    pub sort_key: i64,
    pub criterion: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocRow {
    pub spec_id: String,
    pub rel_path: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionRow {
    pub id: String,
    pub entity_kind: String,
    pub entity_id: String,
    pub from_status: String,
    pub to_status: String,
    pub note: Option<String>,
    pub actor: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneRow {
    pub id: String,
    pub roadmap_id: String,
    pub seq: i64,
    pub title: String,
    pub brief: Option<String>,
    pub ac_json: Vec<AcEntry>,
    pub status: ObjectiveStatus,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcEntry {
    pub id: String,
    pub criterion: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub met: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoadmapRow {
    pub id: String,
    pub project_key: String,
    pub slug: String,
    pub title: String,
    pub brief: Option<String>,
    pub ac_json: Vec<AcEntry>,
    pub status: ObjectiveStatus,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct TransitionInsert<'a> {
    pub entity_kind: &'a str,
    pub entity_id: &'a str,
    pub from_status: &'a str,
    pub to_status: &'a str,
    pub note: Option<&'a str>,
    pub actor: &'a str,
    pub created_at: &'a str,
}

#[derive(Debug)]
pub struct Repos<'a> {
    pub specs: SpecRepo<'a>,
    pub docs: DocsRepo<'a>,
    pub transitions: TransitionsRepo<'a>,
    pub milestones: MilestoneRepo<'a>,
    pub roadmaps: RoadmapRepo<'a>,
}

impl<'a> Repos<'a> {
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

#[derive(Debug)]
pub struct SpecRepo<'a> {
    conn: &'a Connection,
}

impl SpecRepo<'_> {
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

    // 带旧状态条件防并发覆写，影响行数为 0 时由上层归为非法流转。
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

    // goal_status 故意省略，落 DDL DEFAULT 'pending'。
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

    pub fn delete_acs_by_spec(&self, spec_id: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "DELETE FROM spec_acs WHERE goal_id IN (SELECT id FROM spec_goals WHERE spec_id = ?1)",
            [spec_id],
        )?;
        Ok(())
    }

    pub fn delete_goals_by_spec(&self, spec_id: &str) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM spec_goals WHERE spec_id = ?1", [spec_id])?;
        Ok(())
    }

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

#[derive(Debug, Default, Clone, Copy)]
pub struct SpecPatch<'a> {
    pub title: Option<&'a str>,
    pub tiers: Option<&'a [String]>,
    /// 外层 `None` 不动，内层 `None` 摘链。
    pub milestone_id: Option<Option<&'a str>>,
}

#[derive(Debug)]
pub struct DocsRepo<'a> {
    conn: &'a Connection,
}

impl DocsRepo<'_> {
    pub fn upsert(&self, row: &DocRow) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO spec_docs (spec_id, rel_path, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(spec_id) DO UPDATE SET rel_path = excluded.rel_path, updated_at = excluded.updated_at",
            rusqlite::params![row.spec_id, row.rel_path, row.created_at, row.updated_at],
        )?;
        Ok(())
    }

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

// append-only 台账：UPDATE/DELETE 由库内双触发器 ABORT 拦截。
#[derive(Debug)]
pub struct TransitionsRepo<'a> {
    conn: &'a Connection,
}

impl TransitionsRepo<'_> {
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

#[derive(Debug)]
pub struct MilestoneRepo<'a> {
    conn: &'a Connection,
}

impl MilestoneRepo<'_> {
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

    pub fn max_seq(&self, roadmap_id: &str) -> rusqlite::Result<i64> {
        self.conn.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM spec_milestones WHERE roadmap_id = ?1",
            [roadmap_id],
            |r| r.get(0),
        )
    }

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

    // 先整体抬高 seq 腾出唯一键位，再逐行落定终值，避免原地重排触发 UNIQUE 冲突。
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

#[derive(Debug)]
pub struct RoadmapRepo<'a> {
    conn: &'a Connection,
}

impl RoadmapRepo<'_> {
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

#[derive(Debug, Default, Clone, Copy)]
pub struct RoadmapPatch<'a> {
    pub title: Option<&'a str>,
    pub brief: Option<&'a str>,
    pub ac_json: Option<&'a [AcEntry]>,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct MilestonePatch<'a> {
    pub title: Option<&'a str>,
    pub brief: Option<&'a str>,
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

// 兜底 "[]" 以满足库表 json_valid CHECK 约束。
fn ac_json_str(entries: &[AcEntry]) -> String {
    serde_json::to_string(entries).unwrap_or_else(|_| "[]".to_owned())
}
