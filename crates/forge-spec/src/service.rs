//! 归属库的规格服务：连接私有持有，对外只暴露 `open` 与业务方法。
//!
//! 连接由本结构私有持有，`rusqlite` 的类型名不出 crate；调用方
//! （forge-mcp / 界面节点）只持服务对象调业务方法，不接触连接。

use std::path::Path;

use chrono::{DateTime, Utc};
use forge_db::OpenError;
use forge_infra::ports::Clock;

use crate::doc_writer::DocWriter;
use crate::errors::SpecError;
use crate::machines::SpecStatus;
use crate::migrations::{SPEC_DOMAIN, spec_migrations};
use crate::repos::SpecRow;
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
    fn write(&self, _rel_path: &str, _content: &str) -> Result<(), SpecError> {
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
        crate::repos::Repos::new(&self.conn)
            .specs
            .get_by_slug(project_key, slug)
            .map_err(|e| SpecError::new(crate::errors::SpecErrorCode::DbWrite, e.to_string()))
    }
}
