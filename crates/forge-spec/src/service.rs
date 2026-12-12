//! 归属库的规格服务：连接私有持有，对外只暴露 `open` 与业务方法。
//!
//! 连接由本结构私有持有，`rusqlite` 的类型名不出 crate；调用方
//! （forge-mcp / 界面节点）只持服务对象调业务方法，不接触连接。

use std::path::Path;

use chrono::{DateTime, Utc};
use forge_db::OpenError;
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

/// 规格服务：进程内一个连接（服务对象非 `Sync`，并发形态由持有方决定）。
pub struct SpecService {
    conn: rusqlite::Connection,
}

impl std::fmt::Debug for SpecService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpecService").finish_non_exhaustive()
    }
}

/// 读路径占位写缝：读工具不落文档，写缝不会被触达。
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
    /// 开库装配：forge 根定位库文件 `{root}/db/forge/forge.db`，
    /// 内部调 [`forge_db::open_database`] 走迁移与指纹校验；
    /// 迁移前备份日期经 [`Clock`] 取 UTC。
    ///
    /// # Errors
    /// 开库失败（版本差、版本超前、备份失败、库文件 IO）原样上抛。
    pub fn open(forge_root: &Path, clock: &dyn Clock) -> Result<Self, OpenError> {
        let file = forge_root.join("db").join("forge").join("forge.db");
        let backup_date = clock.now().format("%Y-%m-%d").to_string();
        Ok(Self {
            conn: forge_db::open_database(&file, SPEC_DOMAIN, &spec_migrations(), &backup_date)?,
        })
    }

    fn core<'a>(&'a self, doc_writer: &'a dyn DocWriter) -> CoreSpecService<'a> {
        CoreSpecService::new(&self.conn, doc_writer)
    }

    /// 创建规格（spec 行 + goals + acs + docs 登记 + spec.md 文件，零半态）。
    ///
    /// # Errors
    /// 同 [`CoreSpecService::create_spec`]。
    pub fn create_spec(
        &self,
        input: &CreateSpecInput,
        doc_writer: &dyn DocWriter,
        now: DateTime<Utc>,
    ) -> Result<SpecRow, SpecError> {
        self.core(doc_writer).create_spec(input, now)
    }

    /// 更新标题、档位、文档路径、挂链。已完成与已废弃态拒绝。
    ///
    /// # Errors
    /// 同 [`CoreSpecService::update_spec`]。
    pub fn update_spec(
        &self,
        input: &UpdateSpecInput,
        doc_writer: &dyn DocWriter,
        now: DateTime<Utc>,
    ) -> Result<SpecRow, SpecError> {
        self.core(doc_writer).update_spec(input, now)
    }

    /// 目标判据整体替换（删插同事务）。
    ///
    /// # Errors
    /// 同 [`CoreSpecService::replace_goals`]。
    pub fn replace_goals(
        &self,
        input: &ReplaceGoalsInput,
        doc_writer: &dyn DocWriter,
        now: DateTime<Utc>,
    ) -> Result<SpecRow, SpecError> {
        self.core(doc_writer).replace_goals(input, now)
    }

    /// 状态流转（边表校验 + 现值 UPDATE 与台账 append 同事务）。
    ///
    /// # Errors
    /// 同 [`CoreSpecService::transition_spec`]。
    pub fn transition_spec(
        &self,
        input: &TransitionSpecInput,
        doc_writer: &dyn DocWriter,
        now: DateTime<Utc>,
    ) -> Result<SpecRow, SpecError> {
        self.core(doc_writer).transition_spec(input, now)
    }

    /// 按 slug 查询详情；缺席返回 `None`。
    ///
    /// # Errors
    /// SQL 失败。
    pub fn get_spec(&self, project_key: &str, slug: &str) -> Result<Option<SpecDetail>, SpecError> {
        self.core(&NoopDocWriter).get_spec(project_key, slug)
    }

    /// 按状态过滤列出（缺省不含已废弃）。
    ///
    /// # Errors
    /// SQL 失败。
    pub fn list_specs(
        &self,
        project_key: &str,
        status_filter: Option<&[SpecStatus]>,
    ) -> Result<Vec<SpecRow>, SpecError> {
        self.core(&NoopDocWriter)
            .list_specs(project_key, status_filter)
    }

    /// 轻量定位：按 slug 取 spec 行；缺席返回 `None`（策略门查现值用）。
    ///
    /// # Errors
    /// SQL 失败。
    pub fn find_spec(&self, project_key: &str, slug: &str) -> Result<Option<SpecRow>, SpecError> {
        Repos::new(&self.conn)
            .specs
            .get_by_slug(project_key, slug)
            .map_err(|e| SpecError::new(SpecErrorCode::DbWrite, e.to_string()))
    }

    /// restore_context 装配读面（只读；装配单源在 [`crate::restore`]）。
    ///
    /// # Errors
    /// spec 缺席返回 `Ok(None)`；SQL 失败或登记文档读盘失败上抛。
    pub fn restore_context(
        &self,
        project_key: &str,
        slug: &str,
        project_root: &Path,
    ) -> Result<Option<crate::restore::RestoreContext>, SpecError> {
        crate::restore::restore_context(&self.conn, project_key, slug, project_root)
    }

    // ── 路线图与里程碑：业务方法委托领域服务（连接不出 crate）──

    /// 创建路线图（落 `pending` 初态）。
    ///
    /// # Errors
    /// 同 [`RoadmapService::create_roadmap`]。
    pub fn create_roadmap(
        &self,
        input: &CreateRoadmapInput,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRow, SpecError> {
        RoadmapService::new(&self.conn).create_roadmap(input, now)
    }

    /// 更新路线图标题、简报与 AC 全集。
    ///
    /// # Errors
    /// 同 [`RoadmapService::update_roadmap`]。
    pub fn update_roadmap(
        &self,
        input: &UpdateRoadmapInput,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRow, SpecError> {
        RoadmapService::new(&self.conn).update_roadmap(input, now)
    }

    /// 路线图状态流转（边表校验 + 两写同事务）。
    ///
    /// # Errors
    /// 同 [`RoadmapService::transition_roadmap`]。
    pub fn transition_roadmap(
        &self,
        input: &TransitionRoadmapInput,
        now: DateTime<Utc>,
    ) -> Result<RoadmapRow, SpecError> {
        RoadmapService::new(&self.conn).transition_roadmap(input, now)
    }

    /// 按 slug 查路线图；缺席返回 `None`。
    ///
    /// # Errors
    /// SQL 失败。
    pub fn get_roadmap(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<Option<RoadmapRow>, SpecError> {
        RoadmapService::new(&self.conn).get_roadmap(project_key, slug)
    }

    /// 项目内列出路线图。
    ///
    /// # Errors
    /// SQL 失败。
    pub fn list_roadmaps(&self, project_key: &str) -> Result<Vec<RoadmapRow>, SpecError> {
        RoadmapService::new(&self.conn).list_roadmaps(project_key)
    }

    /// 路线图达成派生读面。
    ///
    /// # Errors
    /// 同 [`RoadmapService::query_roadmap_achievement`]。
    pub fn query_roadmap_achievement(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<RoadmapAchievement, SpecError> {
        RoadmapService::new(&self.conn).query_roadmap_achievement(project_key, slug)
    }

    /// 创建里程碑（seq 服务端分配；首位创建即开工并带动路线图开工）。
    ///
    /// # Errors
    /// 同 [`MilestoneService::create_milestone`]。
    pub fn create_milestone(
        &self,
        input: &CreateMilestoneInput,
        now: DateTime<Utc>,
    ) -> Result<MilestoneRow, SpecError> {
        MilestoneService::new(&self.conn).create_milestone(input, now)
    }

    /// 更新里程碑标题、简报与 AC 全集。
    ///
    /// # Errors
    /// 同 [`MilestoneService::update_milestone`]。
    pub fn update_milestone(
        &self,
        input: &UpdateMilestoneInput,
        now: DateTime<Utc>,
    ) -> Result<MilestoneRow, SpecError> {
        MilestoneService::new(&self.conn).update_milestone(input, now)
    }

    /// 移动里程碑（锚点校验 + 全量重排 + 重排重判开工）。
    ///
    /// # Errors
    /// 同 [`MilestoneService::move_milestone`]。
    pub fn move_milestone(
        &self,
        input: &MoveMilestoneInput,
        now: DateTime<Utc>,
    ) -> Result<MoveResult, SpecError> {
        MilestoneService::new(&self.conn).move_milestone(input, now)
    }

    /// 里程碑状态流转（边表校验 + 链式收口同事务）。
    ///
    /// # Errors
    /// 同 [`MilestoneService::transition_milestone`]。
    pub fn transition_milestone(
        &self,
        input: &TransitionMilestoneInput,
        now: DateTime<Utc>,
    ) -> Result<(MilestoneRow, Vec<ObjectiveWrite>), SpecError> {
        MilestoneService::new(&self.conn).transition_milestone(input, now)
    }

    /// 按 roadmap 行 id 列里程碑（seq 序）。
    ///
    /// # Errors
    /// SQL 失败。
    pub fn list_milestones(&self, roadmap_id: &str) -> Result<Vec<MilestoneRow>, SpecError> {
        MilestoneService::new(&self.conn).list_milestones(roadmap_id)
    }

    /// 按行 id 点查里程碑；缺席返回 `None`。
    ///
    /// # Errors
    /// SQL 失败。
    pub fn find_milestone(&self, milestone_id: &str) -> Result<Option<MilestoneRow>, SpecError> {
        Repos::new(&self.conn)
            .milestones
            .find_by_id(milestone_id)
            .map_err(|e| SpecError::new(SpecErrorCode::DbWrite, e.to_string()))
    }

    /// 列挂链里程碑的规格（创建时间序）。
    ///
    /// # Errors
    /// SQL 失败。
    pub fn list_milestone_specs(&self, milestone_id: &str) -> Result<Vec<SpecRow>, SpecError> {
        Repos::new(&self.conn)
            .specs
            .list_by_milestone(milestone_id)
            .map_err(|e| SpecError::new(SpecErrorCode::DbWrite, e.to_string()))
    }
}
