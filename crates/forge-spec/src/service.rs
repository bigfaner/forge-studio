//! 归属库的规格服务外观：私有持有连接，不向 crate 外暴露 `rusqlite` 类型。

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{DateTime, Utc};
use forge_db::{OpenError, SharedConn};
use forge_infra::ports::Clock;

use crate::doc_writer::DocWriter;
use crate::errors::{SpecError, SpecErrorCode};
use crate::machines::SpecStatus;
use crate::migrations::{SPEC_DOMAIN, spec_migrations};
use crate::milestone::{
    CreateMilestoneInput, MilestoneService, MoveMilestoneInput, TransitionMilestoneInput,
    UpdateMilestoneInput,
};
use crate::objective_lifecycle::{MoveResult, ObjectiveWrite};
use crate::repos::{MilestoneRow, Repos, RoadmapRow, SpecRow};
use crate::roadmap::{
    CreateRoadmapInput, RoadmapAchievement, RoadmapService, TransitionRoadmapInput,
    UpdateRoadmapInput,
};
use crate::specs::{
    CreateSpecInput, ReplaceGoalsInput, SpecDetail, SpecService as CoreSpecService,
    TransitionSpecInput, UpdateSpecInput,
};

pub struct SpecService {
    conn: SharedConn,
}

impl std::fmt::Debug for SpecService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpecService").finish_non_exhaustive()
    }
}

// 读路径占位写缝，不会被写操作触达。
struct NoopDocWriter;

impl DocWriter for NoopDocWriter {
    fn stage(&self, _rel_path: &str, _content: &str) -> Result<(), SpecError> {
        Ok(())
    }

    fn publish(&self, _rel_path: &str) -> Result<(), SpecError> {
        Ok(())
    }

    fn discard(&self, _rel_path: &str) -> Result<(), SpecError> {
        Ok(())
    }

    fn remove(&self, _rel_path: &str) -> Result<(), SpecError> {
        Ok(())
    }
}

impl SpecService {
    pub fn open(forge_root: &Path, clock: &dyn Clock) -> Result<Self, OpenError> {
        let file = forge_root.join("db").join("forge").join("forge.db");
        let backup_date = clock.now().format("%Y-%m-%d").to_string();
        let conn = forge_db::open_database(&file, SPEC_DOMAIN, &spec_migrations(), &backup_date)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn from_shared(conn: SharedConn) -> Self {
        Self { conn }
    }

    #[must_use]
    pub fn shared_conn(&self) -> SharedConn {
        Arc::clone(&self.conn)
    }

    fn lock_conn(&self) -> Result<MutexGuard<'_, rusqlite::Connection>, SpecError> {
        self.conn.lock().map_err(|_| {
            SpecError::new(
                SpecErrorCode::DbWrite,
                "连接锁中毒：内部连接在 panic 后不可信，本次调用不执行",
            )
        })
    }

    pub fn create_spec(
        &self,
        input: &CreateSpecInput,
        doc_writer: &dyn DocWriter,
        now: DateTime<Utc>,
    ) -> Result<SpecRow, SpecError> {
        core(&*self.lock_conn()?, doc_writer).create_spec(input, now)
    }

    pub fn update_spec(
        &self,
        input: &UpdateSpecInput,
        doc_writer: &dyn DocWriter,
        now: DateTime<Utc>,
    ) -> Result<SpecRow, SpecError> {
        core(&*self.lock_conn()?, doc_writer).update_spec(input, now)
    }

    pub fn replace_goals(
        &self,
        input: &ReplaceGoalsInput,
        doc_writer: &dyn DocWriter,
        now: DateTime<Utc>,
    ) -> Result<SpecRow, SpecError> {
        core(&*self.lock_conn()?, doc_writer).replace_goals(input, now)
    }

    pub fn transition_spec(
        &self,
        input: &TransitionSpecInput,
        doc_writer: &dyn DocWriter,
        now: DateTime<Utc>,
    ) -> Result<SpecRow, SpecError> {
        core(&*self.lock_conn()?, doc_writer).transition_spec(input, now)
    }

    pub fn get_spec(&self, project_key: &str, slug: &str) -> Result<Option<SpecDetail>, SpecError> {
        core(&*self.lock_conn()?, &NoopDocWriter).get_spec(project_key, slug)
    }

    pub fn list_specs(
        &self,
        project_key: &str,
        status_filter: Option<&[SpecStatus]>,
    ) -> Result<Vec<SpecRow>, SpecError> {
        core(&*self.lock_conn()?, &NoopDocWriter).list_specs(project_key, status_filter)
    }

    pub fn find_spec(&self, project_key: &str, slug: &str) -> Result<Option<SpecRow>, SpecError> {
        Repos::new(&*self.lock_conn()?)
            .specs
            .get_by_slug(project_key, slug)
            .map_err(|e| SpecError::new(SpecErrorCode::DbWrite, e.to_string()))
    }

    pub fn restore_context(
        &self,
        project_key: &str,
        slug: &str,
        project_root: &Path,
    ) -> Result<Option<crate::restore::RestoreContext>, SpecError> {
        crate::restore::restore_context(&*self.lock_conn()?, project_key, slug, project_root)
    }

    pub fn create_roadmap(
        &self,
        input: &CreateRoadmapInput,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRow, SpecError> {
        RoadmapService::new(&*self.lock_conn()?).create_roadmap(input, now)
    }

    pub fn update_roadmap(
        &self,
        input: &UpdateRoadmapInput,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRow, SpecError> {
        RoadmapService::new(&*self.lock_conn()?).update_roadmap(input, now)
    }

    pub fn set_roadmap_ac_met(
        &self,
        project_key: &str,
        slug: &str,
        ac_id: &str,
        met: bool,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRow, SpecError> {
        RoadmapService::new(&*self.lock_conn()?).set_roadmap_ac_met(
            project_key,
            slug,
            ac_id,
            met,
            now,
        )
    }

    pub fn transition_roadmap(
        &self,
        input: &TransitionRoadmapInput,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRow, SpecError> {
        RoadmapService::new(&*self.lock_conn()?).transition_roadmap(input, now)
    }

    pub fn get_roadmap(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<Option<RoadmapRow>, SpecError> {
        RoadmapService::new(&*self.lock_conn()?).get_roadmap(project_key, slug)
    }

    pub fn list_roadmaps(&self, project_key: &str) -> Result<Vec<RoadmapRow>, SpecError> {
        RoadmapService::new(&*self.lock_conn()?).list_roadmaps(project_key)
    }

    pub fn query_roadmap_achievement(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<RoadmapAchievement, SpecError> {
        RoadmapService::new(&*self.lock_conn()?).query_roadmap_achievement(project_key, slug)
    }

    pub fn create_milestone(
        &self,
        input: &CreateMilestoneInput,
        now: DateTime<Utc>,
    ) -> Result<MilestoneRow, SpecError> {
        MilestoneService::new(&*self.lock_conn()?).create_milestone(input, now)
    }

    pub fn update_milestone(
        &self,
        input: &UpdateMilestoneInput,
        now: DateTime<Utc>,
    ) -> Result<MilestoneRow, SpecError> {
        MilestoneService::new(&*self.lock_conn()?).update_milestone(input, now)
    }

    pub fn set_milestone_ac_met(
        &self,
        milestone_id: &str,
        ac_id: &str,
        met: bool,
        now: DateTime<Utc>,
    ) -> Result<MilestoneRow, SpecError> {
        MilestoneService::new(&*self.lock_conn()?).set_milestone_ac_met(
            milestone_id,
            ac_id,
            met,
            now,
        )
    }

    pub fn move_milestone(
        &self,
        input: &MoveMilestoneInput,
        now: DateTime<Utc>,
    ) -> Result<MoveResult, SpecError> {
        MilestoneService::new(&*self.lock_conn()?).move_milestone(input, now)
    }

    pub fn transition_milestone(
        &self,
        input: &TransitionMilestoneInput,
        now: DateTime<Utc>,
    ) -> Result<(MilestoneRow, Vec<ObjectiveWrite>), SpecError> {
        MilestoneService::new(&*self.lock_conn()?).transition_milestone(input, now)
    }

    pub fn list_milestones(&self, roadmap_id: &str) -> Result<Vec<MilestoneRow>, SpecError> {
        MilestoneService::new(&*self.lock_conn()?).list_milestones(roadmap_id)
    }

    pub fn find_milestone(&self, milestone_id: &str) -> Result<Option<MilestoneRow>, SpecError> {
        Repos::new(&*self.lock_conn()?)
            .milestones
            .find_by_id(milestone_id)
            .map_err(|e| SpecError::new(SpecErrorCode::DbWrite, e.to_string()))
    }

    pub fn list_milestone_specs(&self, milestone_id: &str) -> Result<Vec<SpecRow>, SpecError> {
        Repos::new(&*self.lock_conn()?)
            .specs
            .list_by_milestone(milestone_id)
            .map_err(|e| SpecError::new(SpecErrorCode::DbWrite, e.to_string()))
    }
}

fn core<'a>(conn: &'a rusqlite::Connection, doc_writer: &'a dyn DocWriter) -> CoreSpecService<'a> {
    CoreSpecService::new(conn, doc_writer)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectTransitionRow {
    pub id: String,
    pub entity_kind: String,
    pub entity_id: String,
    pub title: String,
    pub from_status: String,
    pub to_status: String,
    pub note: String,
    pub actor: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwaitingItem {
    pub kind: &'static str,
    pub id: String,
    pub title: String,
    pub created_at: String,
}

const PROJECT_TRANSITIONS_SQL: &str = "
SELECT t.id, t.entity_kind, t.entity_id, COALESCE(s.title, m.title, r.title) AS title,
       t.from_status, t.to_status, t.actor, t.created_at, COALESCE(t.note, '') AS note
FROM spec_transitions t
LEFT JOIN spec_specs s ON t.entity_kind = 'spec' AND s.id = t.entity_id
LEFT JOIN spec_milestones m ON t.entity_kind = 'milestone' AND m.id = t.entity_id
LEFT JOIN spec_roadmaps rm ON rm.id = m.roadmap_id
LEFT JOIN spec_roadmaps r ON t.entity_kind = 'roadmap' AND r.id = t.entity_id
WHERE COALESCE(s.project_key, rm.project_key, r.project_key) = ?1
ORDER BY t.created_at DESC, t.rowid DESC
LIMIT ?2 OFFSET ?3";

const AWAITING_ACCEPTANCE_SQL: &str = "
SELECT 'spec' AS kind, s.id, s.title, s.created_at, s.rowid AS ord
FROM spec_specs s
WHERE s.project_key = ?1 AND s.spec_status = 'awaiting_acceptance'
UNION ALL
SELECT 'milestone', m.id, m.title, m.created_at, m.rowid
FROM spec_milestones m
JOIN spec_roadmaps rm ON rm.id = m.roadmap_id
WHERE rm.project_key = ?1 AND m.milestone_status = 'awaiting_acceptance'
UNION ALL
SELECT 'roadmap', r.id, r.title, r.created_at, r.rowid
FROM spec_roadmaps r
WHERE r.project_key = ?1 AND r.roadmap_status = 'awaiting_acceptance'
ORDER BY created_at DESC, ord DESC";

const AWAITING_APPROVAL_SQL: &str = "
SELECT 'spec' AS kind, s.id, s.title, s.created_at, s.rowid AS ord
FROM spec_specs s
WHERE s.project_key = ?1 AND s.spec_status = 'awaiting_approval'
ORDER BY created_at DESC, ord DESC";

impl SpecService {
    pub fn list_project_transitions(
        &self,
        project_key: &str,
        offset: u64,
        limit: u64,
    ) -> Result<Vec<ProjectTransitionRow>, SpecError> {
        let conn = &*self.lock_conn()?;
        let mut stmt = conn
            .prepare(PROJECT_TRANSITIONS_SQL)
            .map_err(|e| SpecError::new(SpecErrorCode::DbWrite, e.to_string()))?;
        let rows = stmt
            .query_map(
                rusqlite::params![project_key, limit.cast_signed(), offset.cast_signed()],
                |r| {
                    Ok(ProjectTransitionRow {
                        id: r.get(0)?,
                        entity_kind: r.get(1)?,
                        entity_id: r.get(2)?,
                        title: r.get(3)?,
                        from_status: r.get(4)?,
                        to_status: r.get(5)?,
                        note: r.get(8)?,
                        actor: r.get(6)?,
                        created_at: r.get(7)?,
                    })
                },
            )
            .map_err(|e| SpecError::new(SpecErrorCode::DbWrite, e.to_string()))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| SpecError::new(SpecErrorCode::DbWrite, e.to_string()))?;
        Ok(rows)
    }

    pub fn list_awaiting_acceptance(
        &self,
        project_key: &str,
    ) -> Result<Vec<AwaitingItem>, SpecError> {
        self.query_awaiting_items(AWAITING_ACCEPTANCE_SQL, project_key)
    }

    pub fn list_awaiting_approval(
        &self,
        project_key: &str,
    ) -> Result<Vec<AwaitingItem>, SpecError> {
        self.query_awaiting_items(AWAITING_APPROVAL_SQL, project_key)
    }

    fn query_awaiting_items(
        &self,
        sql: &str,
        project_key: &str,
    ) -> Result<Vec<AwaitingItem>, SpecError> {
        let conn = &*self.lock_conn()?;
        let mut stmt = conn
            .prepare(sql)
            .map_err(|e| SpecError::new(SpecErrorCode::DbWrite, e.to_string()))?;
        let rows = stmt
            .query_map([project_key], |r| {
                Ok(AwaitingItem {
                    kind: match r.get::<_, String>(0)?.as_str() {
                        "milestone" => "milestone",
                        "roadmap" => "roadmap",
                        _ => "spec",
                    },
                    id: r.get(1)?,
                    title: r.get(2)?,
                    created_at: r.get(3)?,
                })
            })
            .map_err(|e| SpecError::new(SpecErrorCode::DbWrite, e.to_string()))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| SpecError::new(SpecErrorCode::DbWrite, e.to_string()))?;
        Ok(rows)
    }
}
