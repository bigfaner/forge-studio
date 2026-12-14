use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::Connection;

use crate::doc_writer::{DocWriter, assert_doc_rel_path, spec_doc_rel_path};
use crate::errors::{SpecError, SpecErrorCode};
use crate::machines::{SPEC_MACHINE, SpecStatus};
use crate::repos::{
    AcRow, DocRow, GoalRow, Repos, SpecPatch, SpecRow, TransitionInsert, TransitionRow,
    spec_status_to_str,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalInput {
    pub title: String,
    pub brief: Option<String>,
    pub acs: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CreateSpecInput {
    pub project_key: String,
    pub slug: String,
    pub title: String,
    pub tiers: Option<Vec<String>>,
    pub goals: Vec<GoalInput>,
    pub doc_rel_path: Option<String>,
    pub doc_content: Option<String>,
    pub milestone_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MilestoneLink {
    Keep,
    Unlink,
    Set(String),
}

#[derive(Debug, Clone)]
pub struct UpdateSpecInput {
    pub project_key: String,
    pub slug: String,
    pub title: Option<String>,
    pub tiers: Option<Vec<String>>,
    pub doc_rel_path: Option<String>,
    pub milestone_id: MilestoneLink,
}

#[derive(Debug, Clone)]
pub struct ReplaceGoalsInput {
    pub project_key: String,
    pub slug: String,
    pub goals: Vec<GoalInput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionActor {
    PluginTool,
    Ui,
}

impl TransitionActor {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PluginTool => "plugin-tool",
            Self::Ui => "ui",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TransitionSpecInput {
    pub project_key: String,
    pub slug: String,
    pub to: SpecStatus,
    pub note: Option<String>,
    pub actor: TransitionActor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalWithAcs {
    pub goal: GoalRow,
    pub acs: Vec<AcRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecDetail {
    pub spec: SpecRow,
    pub goals: Vec<GoalWithAcs>,
    pub doc: Option<DocRow>,
    pub transitions: Vec<TransitionRow>,
}

pub struct SpecService<'a> {
    conn: &'a Connection,
    doc_writer: &'a dyn DocWriter,
}

impl std::fmt::Debug for SpecService<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpecService")
            .field("conn", &self.conn)
            .finish_non_exhaustive()
    }
}

impl<'a> SpecService<'a> {
    #[must_use]
    pub fn new(conn: &'a Connection, doc_writer: &'a dyn DocWriter) -> Self {
        Self { conn, doc_writer }
    }

    pub fn create_spec(
        &self,
        input: &CreateSpecInput,
        now: DateTime<Utc>,
    ) -> Result<SpecRow, SpecError> {
        assert_goals_valid(&input.goals)?;
        let tiers = normalize_tiers_create(input.tiers.as_ref())?;
        let doc_rel_path = match &input.doc_rel_path {
            Some(p) => {
                assert_doc_rel_path(p)?;
                p.clone()
            }
            None => spec_doc_rel_path(&input.slug)?,
        };
        let repos = Repos::new(self.conn);
        if repos
            .specs
            .get_by_slug(&input.project_key, &input.slug)
            .map_err(|e| db(&e))?
            .is_some()
        {
            return Err(SpecError::new(
                SpecErrorCode::DuplicateSlug,
                format!("slug 重复：{}", input.slug),
            ));
        }
        if repos
            .docs
            .rel_path_taken(&doc_rel_path, &input.project_key, None)
            .map_err(|e| db(&e))?
        {
            return Err(SpecError::new(
                SpecErrorCode::DuplicateDocPath,
                format!("文档路径已登记：{doc_rel_path}"),
            ));
        }
        if let Some(milestone_id) = &input.milestone_id {
            assert_milestone_linkable(&repos, &input.project_key, milestone_id)?;
        }
        let ts = ts_str(now);
        let id = crate::new_id();
        let content = input
            .doc_content
            .clone()
            .unwrap_or_else(|| render_default_doc(&input.title, &input.goals));
        let row = SpecRow {
            id: id.clone(),
            slug: input.slug.clone(),
            title: input.title.clone(),
            status: SpecStatus::Draft,
            tiers: tiers.clone(),
            project_key: input.project_key.clone(),
            milestone_id: input.milestone_id.clone(),
            created_at: ts.clone(),
            updated_at: ts.clone(),
        };
        // 两段式落盘：事务前暂存临时文件，提交后改名发布，确保写事务内零文件 IO 且失败零残留。
        if let Err(e) = self.doc_writer.stage(&doc_rel_path, &content) {
            let _ = self.doc_writer.discard(&doc_rel_path);
            return Err(e);
        }
        let tx = rusqlite::Transaction::new_unchecked(
            self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|e| db(&e))?;
        let outcome = (|| {
            let repos = Repos::new(&tx);
            repos.specs.insert(&row).map_err(|e| db(&e))?;
            insert_goal_tree(&repos, &id, &input.goals, &ts)?;
            repos
                .docs
                .upsert(&DocRow {
                    spec_id: id.clone(),
                    rel_path: doc_rel_path.clone(),
                    created_at: ts.clone(),
                    updated_at: ts.clone(),
                })
                .map_err(|e| db(&e))?;
            Ok(())
        })();
        match outcome {
            Ok(()) => match tx.commit() {
                Ok(()) => match self.doc_writer.publish(&doc_rel_path) {
                    Ok(()) => Ok(row),
                    Err(e) => {
                        let _ = self.doc_writer.discard(&doc_rel_path);
                        Err(e)
                    }
                },
                Err(e) => {
                    let _ = self.doc_writer.discard(&doc_rel_path);
                    Err(db(&e))
                }
            },
            Err(e) => {
                let _ = self.doc_writer.discard(&doc_rel_path);
                Err(e)
            }
        }
    }

    pub fn update_spec(
        &self,
        input: &UpdateSpecInput,
        now: DateTime<Utc>,
    ) -> Result<SpecRow, SpecError> {
        let spec = self.locate(&input.project_key, &input.slug)?;
        assert_spec_writable(&spec)?;
        let repos = Repos::new(self.conn);
        if let Some(doc_rel_path) = &input.doc_rel_path {
            assert_doc_rel_path(doc_rel_path)?;
            if repos
                .docs
                .rel_path_taken(doc_rel_path, &input.project_key, Some(&spec.id))
                .map_err(|e| db(&e))?
            {
                return Err(SpecError::new(
                    SpecErrorCode::DuplicateDocPath,
                    format!("文档路径已登记：{doc_rel_path}"),
                ));
            }
        }
        if let MilestoneLink::Set(milestone_id) = &input.milestone_id {
            assert_milestone_linkable(&repos, &input.project_key, milestone_id)?;
        }
        let tiers = match &input.tiers {
            Some(t) => Some(validate_and_normalize(t)?),
            None => None,
        };
        let ts = ts_str(now);
        let patch = SpecPatch {
            title: input.title.as_deref(),
            tiers: tiers.as_deref(),
            milestone_id: match &input.milestone_id {
                MilestoneLink::Keep => None,
                MilestoneLink::Unlink => Some(None),
                MilestoneLink::Set(id) => Some(Some(id.as_str())),
            },
        };
        with_tx(self.conn, |tx| {
            let repos = Repos::new(tx);
            repos
                .specs
                .update_fields(&spec.id, &patch, &ts)
                .map_err(|e| db(&e))?;
            if let Some(doc_rel_path) = &input.doc_rel_path {
                repos
                    .docs
                    .upsert(&DocRow {
                        spec_id: spec.id.clone(),
                        rel_path: doc_rel_path.clone(),
                        created_at: spec.created_at.clone(),
                        updated_at: ts.clone(),
                    })
                    .map_err(|e| db(&e))?;
            }
            Ok(())
        })?;
        self.locate(&input.project_key, &input.slug)
    }

    pub fn replace_goals(
        &self,
        input: &ReplaceGoalsInput,
        now: DateTime<Utc>,
    ) -> Result<SpecRow, SpecError> {
        let spec = self.locate(&input.project_key, &input.slug)?;
        assert_spec_writable(&spec)?;
        assert_goals_valid(&input.goals)?;
        let ts = ts_str(now);
        let spec_id = spec.id.clone();
        let goals = input.goals.clone();
        with_tx(self.conn, |tx| {
            let repos = Repos::new(tx);
            repos
                .specs
                .delete_acs_by_spec(&spec_id)
                .map_err(|e| db(&e))?;
            repos
                .specs
                .delete_goals_by_spec(&spec_id)
                .map_err(|e| db(&e))?;
            insert_goal_tree(&repos, &spec_id, &goals, &ts)?;
            repos
                .specs
                .update_fields(&spec_id, &SpecPatch::default(), &ts)
                .map_err(|e| db(&e))?;
            Ok(())
        })?;
        self.locate(&input.project_key, &input.slug)
    }

    // 现值读取、边表校验与带旧状态条件的 UPDATE 同事务收口共库竞窗；废弃摘链与批准连跳同事务完成。
    pub fn transition_spec(
        &self,
        input: &TransitionSpecInput,
        now: DateTime<Utc>,
    ) -> Result<SpecRow, SpecError> {
        let ts = ts_str(now);
        let to = input.to;
        let note = input.note.clone();
        let actor = input.actor;
        let project_key = input.project_key.clone();
        let slug = input.slug.clone();
        with_tx(self.conn, |tx| {
            let repos = Repos::new(tx);
            let spec = repos
                .specs
                .get_by_slug(&project_key, &slug)
                .map_err(|e| db(&e))?
                .ok_or_else(|| {
                    SpecError::new(SpecErrorCode::NotFound, format!("spec 不存在：{slug}"))
                })?;
            if !SPEC_MACHINE.can_transition(spec.status, to) {
                return Err(illegal_spec_transition(spec.status, to));
            }
            let note_required = SPEC_MACHINE
                .edge_meta(spec.status, to)
                .is_some_and(|m| m.note_required);
            if note_required && note.as_ref().is_none_or(|n| n.trim().is_empty()) {
                return Err(SpecError::new(
                    SpecErrorCode::RejectNoteRequired,
                    "驳回/退回/废弃/恢复必须附理由（note 必填）",
                ));
            }
            let updated = repos
                .specs
                .update_status(&spec.id, spec.status, to, &ts)
                .map_err(|e| db(&e))?;
            if !updated {
                return Err(illegal_spec_transition(spec.status, to));
            }
            repos
                .transitions
                .append(&TransitionInsert {
                    entity_kind: "spec",
                    entity_id: &spec.id,
                    from_status: spec_status_to_str(spec.status),
                    to_status: spec_status_to_str(to),
                    note: note.as_deref(),
                    actor: actor.as_str(),
                    created_at: &ts,
                })
                .map_err(|e| db(&e))?;
            if to == SpecStatus::Discarded && spec.milestone_id.is_some() {
                repos
                    .specs
                    .update_fields(
                        &spec.id,
                        &SpecPatch {
                            milestone_id: Some(None),
                            ..SpecPatch::default()
                        },
                        &ts,
                    )
                    .map_err(|e| db(&e))?;
            }
            if to == SpecStatus::Approved {
                let goals = repos
                    .specs
                    .list_goals_by_spec(&spec.id)
                    .map_err(|e| db(&e))?;
                if goals.iter().all(|g| g.goal_status == "completed") {
                    write_spec_hop(
                        &repos,
                        &spec.id,
                        SpecStatus::Approved,
                        SpecStatus::InProgress,
                        &ts,
                        actor,
                    )?;
                    write_spec_hop(
                        &repos,
                        &spec.id,
                        SpecStatus::InProgress,
                        SpecStatus::AwaitingAcceptance,
                        &ts,
                        actor,
                    )?;
                }
            }
            Ok(())
        })?;
        self.locate(&input.project_key, &input.slug)
    }

    pub fn get_spec(&self, project_key: &str, slug: &str) -> Result<Option<SpecDetail>, SpecError> {
        let repos = Repos::new(self.conn);
        let Some(spec) = repos
            .specs
            .get_by_slug(project_key, slug)
            .map_err(|e| db(&e))?
        else {
            return Ok(None);
        };
        let mut goals = Vec::new();
        for goal in repos
            .specs
            .list_goals_by_spec(&spec.id)
            .map_err(|e| db(&e))?
        {
            let acs = repos.specs.list_acs_by_goal(&goal.id).map_err(|e| db(&e))?;
            goals.push(GoalWithAcs { goal, acs });
        }
        let doc = repos.docs.get_by_spec(&spec.id).map_err(|e| db(&e))?;
        let transitions = repos
            .transitions
            .list_by_spec(&spec.id)
            .map_err(|e| db(&e))?;
        Ok(Some(SpecDetail {
            spec,
            goals,
            doc,
            transitions,
        }))
    }

    pub fn list_specs(
        &self,
        project_key: &str,
        status_filter: Option<&[SpecStatus]>,
    ) -> Result<Vec<SpecRow>, SpecError> {
        let effective: Vec<SpecStatus> = match status_filter {
            Some(f) if !f.is_empty() => f.to_vec(),
            _ => SpecStatus::ALL
                .into_iter()
                .filter(|s| *s != SpecStatus::Discarded)
                .collect(),
        };
        let repos = Repos::new(self.conn);
        let mut rows = repos
            .specs
            .list(project_key, &effective)
            .map_err(|e| db(&e))?;
        rows.sort_by(compare_spec_listing);
        Ok(rows)
    }

    fn locate(&self, project_key: &str, slug: &str) -> Result<SpecRow, SpecError> {
        Repos::new(self.conn)
            .specs
            .get_by_slug(project_key, slug)
            .map_err(|e| db(&e))?
            .ok_or_else(|| SpecError::new(SpecErrorCode::NotFound, format!("spec 不存在：{slug}")))
    }
}

fn illegal_spec_transition(from: SpecStatus, to: SpecStatus) -> SpecError {
    SpecError::new(
        SpecErrorCode::IllegalTransition,
        format!(
            "非法状态流转：{} → {}",
            spec_status_to_str(from),
            spec_status_to_str(to)
        ),
    )
}

fn write_spec_hop(
    repos: &Repos<'_>,
    spec_id: &str,
    from: SpecStatus,
    to: SpecStatus,
    ts: &str,
    actor: TransitionActor,
) -> Result<(), SpecError> {
    let updated = repos
        .specs
        .update_status(spec_id, from, to, ts)
        .map_err(|e| db(&e))?;
    if !updated {
        return Err(illegal_spec_transition(from, to));
    }
    repos
        .transitions
        .append(&TransitionInsert {
            entity_kind: "spec",
            entity_id: spec_id,
            from_status: spec_status_to_str(from),
            to_status: spec_status_to_str(to),
            note: None,
            actor: actor.as_str(),
            created_at: ts,
        })
        .map_err(|e| db(&e))
}

fn assert_milestone_linkable(
    repos: &Repos<'_>,
    project_key: &str,
    milestone_id: &str,
) -> Result<(), SpecError> {
    let milestone = repos
        .milestones
        .find_by_id(milestone_id)
        .map_err(|e| db(&e))?
        .ok_or_else(|| {
            SpecError::new(
                SpecErrorCode::MilestoneUnknown,
                format!("milestone 缺席：{milestone_id}"),
            )
        })?;
    let roadmap = repos
        .roadmaps
        .find_by_id(&milestone.roadmap_id)
        .map_err(|e| db(&e))?;
    match roadmap {
        Some(r) if r.project_key == project_key => Ok(()),
        _ => Err(SpecError::new(
            SpecErrorCode::MilestoneProjectMismatch,
            format!("milestone 不属于本项目：{milestone_id}"),
        )),
    }
}

fn assert_spec_writable(spec: &SpecRow) -> Result<(), SpecError> {
    if matches!(spec.status, SpecStatus::Completed | SpecStatus::Discarded) {
        return Err(SpecError::new(
            SpecErrorCode::ArchivedFrozen,
            format!(
                "冻结态（{}）写面拒绝：{}",
                spec_status_to_str(spec.status),
                spec.slug
            ),
        ));
    }
    Ok(())
}

fn assert_goals_valid(goals: &[GoalInput]) -> Result<(), SpecError> {
    if goals.is_empty() {
        return Err(SpecError::new(
            SpecErrorCode::GoalsEmpty,
            "Spec 必含至少一个 Goal",
        ));
    }
    for goal in goals {
        if goal.title.trim().is_empty() {
            return Err(SpecError::new(SpecErrorCode::GoalsEmpty, "Goal title 缺失"));
        }
        for criterion in &goal.acs {
            if criterion.trim().is_empty() {
                return Err(SpecError::new(
                    SpecErrorCode::CriterionEmpty,
                    "AC 判据文本缺失",
                ));
            }
        }
    }
    Ok(())
}

fn normalize_tiers_create(tiers: Option<&Vec<String>>) -> Result<Vec<String>, SpecError> {
    let value = tiers.cloned().unwrap_or_default();
    validate_members(&value)?;
    Ok(normalize(&value))
}

fn validate_and_normalize(tiers: &[String]) -> Result<Vec<String>, SpecError> {
    validate_members(tiers)?;
    Ok(normalize(tiers))
}

fn validate_members(tiers: &[String]) -> Result<(), SpecError> {
    for tier in tiers {
        let known = forge_infra::tiers::Tier::parse(tier).is_some()
            || forge_infra::tiers::legacy_tier_to_tier(tier).is_some();
        if !known {
            return Err(SpecError::new(
                SpecErrorCode::TiersInvalid,
                format!("tiers 越界值：{tier}"),
            ));
        }
    }
    Ok(())
}

fn normalize(tiers: &[String]) -> Vec<String> {
    forge_infra::tiers::normalize_tiers(tiers)
        .into_iter()
        .map(|t| t.as_str().to_owned())
        .collect()
}

fn insert_goal_tree(
    repos: &Repos<'_>,
    spec_id: &str,
    goals: &[GoalInput],
    ts: &str,
) -> Result<(), SpecError> {
    for (idx, goal) in goals.iter().enumerate() {
        let goal_id = crate::new_id();
        let sort_key = i64::try_from(idx + 1).unwrap_or(i64::MAX);
        repos
            .specs
            .insert_goal(&GoalRow {
                id: goal_id.clone(),
                spec_id: spec_id.to_owned(),
                sort_key,
                title: goal.title.clone(),
                brief: goal.brief.clone(),
                goal_status: "pending".to_owned(),
                created_at: ts.to_owned(),
                updated_at: ts.to_owned(),
            })
            .map_err(|e| db(&e))?;
        for (ac_idx, criterion) in goal.acs.iter().enumerate() {
            let ac_sort_key = i64::try_from(ac_idx + 1).unwrap_or(i64::MAX);
            repos
                .specs
                .insert_ac(&AcRow {
                    id: crate::new_id(),
                    goal_id: goal_id.clone(),
                    sort_key: ac_sort_key,
                    criterion: criterion.clone(),
                    created_at: ts.to_owned(),
                    updated_at: ts.to_owned(),
                })
                .map_err(|e| db(&e))?;
        }
    }
    Ok(())
}

// 渲染格式须与 dsh 侧默认 spec.md 骨架逐字一致。
fn render_default_doc(title: &str, goals: &[GoalInput]) -> String {
    let mut lines = vec![
        format!("# {title}"),
        String::new(),
        "## Goals".to_owned(),
        String::new(),
    ];
    for (i, goal) in goals.iter().enumerate() {
        lines.push(format!("{}. {}", i + 1, goal.title));
        for criterion in &goal.acs {
            lines.push(format!("   - AC: {criterion}"));
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn compare_spec_listing(a: &SpecRow, b: &SpecRow) -> std::cmp::Ordering {
    let rank = |s: SpecStatus| {
        SpecStatus::ALL
            .iter()
            .position(|c| *c == s)
            .unwrap_or(SpecStatus::ALL.len())
    };
    let by_status = rank(a.status).cmp(&rank(b.status));
    if by_status != std::cmp::Ordering::Equal {
        return by_status;
    }
    let by_time = b.updated_at.cmp(&a.updated_at);
    if by_time != std::cmp::Ordering::Equal {
        return by_time;
    }
    a.slug.cmp(&b.slug)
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
