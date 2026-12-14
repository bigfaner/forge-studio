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
