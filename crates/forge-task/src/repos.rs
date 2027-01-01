//! 任务行仓储：建卡写入（任务行、依赖边）与状态现值读/转移更新（转移 UPDATE 与审计行同事务，见 transition.rs）。
//! 结算行仓储（settlements 只追加写径与按任务链读面）与检查点行仓储
//! （task_checkpoints 只追加写径与容器读面）见本文件下半部。

use rusqlite::{Connection, OptionalExtension, params};

use crate::errors::TaskError;
use crate::new_id;

/// 就绪判定谓词（与领取前置守卫同判定，口径沿 dsh@91a4736d `claim.ts` 的 `READY_PREDICATE`）。
const READY_PREDICATE: &str = "NOT EXISTS (\
     SELECT 1 FROM task_edges e2 JOIN task_tasks p ON p.id = e2.prerequisite_id \
     WHERE e2.task_id = t.id AND p.task_status NOT IN ('completed', 'skipped'))";

/// priority 线性序（P0 > P1 > P2 > 缺省——NULL 排末位），照 dsh `claim.ts` 的 `PRIORITY_RANK`。
const PRIORITY_RANK: &str =
    "CASE t.priority WHEN 'P0' THEN 0 WHEN 'P1' THEN 1 WHEN 'P2' THEN 2 ELSE 3 END";

/// 修复卡优先键（fix_of_task_id IS NOT NULL 即修复 / 商议卡），照 dsh `claim.ts` 的 `FIX_FIRST`。
const FIX_FIRST: &str = "(CASE WHEN t.fix_of_task_id IS NOT NULL THEN 0 ELSE 1 END)";

/// 就绪集查询 SQL（EQP 锚：project_key + slug 前缀命中 idx_task_tasks_container），
/// 供执行计划断言与 ready_pool_pick 单源共用。
#[must_use]
pub fn ready_pool_sql() -> String {
    format!(
        "SELECT t.id FROM task_tasks t \
         WHERE t.project_key = ?1 AND t.slug = ?2 \
           AND t.task_status = 'pending' AND {READY_PREDICATE} \
         ORDER BY {FIX_FIRST}, {PRIORITY_RANK}, t.created_at, t.id LIMIT 1"
    )
}

#[derive(Debug)]
pub struct NewTask<'a> {
    pub slug: &'a str,
    pub local_id: &'a str,
    pub title: &'a str,
    pub brief: Option<&'a str>,
    pub ac_json: Option<&'a str>,
    pub priority: Option<&'a str>,
    pub tiers_json: Option<&'a str>,
    pub scope_json: Option<&'a str>,
    pub context_json: Option<&'a str>,
    pub fix_of_task_id: Option<&'a str>,
}

pub struct TaskRepo<'c> {
    conn: &'c Connection,
}

impl std::fmt::Debug for TaskRepo<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskRepo").finish_non_exhaustive()
    }
}

impl<'c> TaskRepo<'c> {
    #[must_use]
    pub fn new(conn: &'c Connection) -> Self {
        Self { conn }
    }

    pub fn status_of(&self, project_key: &str, task_id: &str) -> Result<Option<String>, TaskError> {
        let mut statement = self
            .conn
            .prepare("SELECT task_status FROM task_tasks WHERE id = ?1 AND project_key = ?2")?;
        let mut rows = statement.query(params![task_id, project_key])?;
        match rows.next()? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    pub fn set_status(
        &self,
        project_key: &str,
        task_id: &str,
        status: &str,
        now: &str,
    ) -> Result<(), TaskError> {
        self.conn.execute(
            "UPDATE task_tasks SET task_status = ?1, updated_at = ?2 WHERE id = ?3 AND project_key = ?4",
            params![status, now, task_id, project_key],
        )?;
        Ok(())
    }

    pub fn set_status_and_brief(
        &self,
        project_key: &str,
        task_id: &str,
        status: &str,
        brief: &str,
        now: &str,
    ) -> Result<(), TaskError> {
        self.conn.execute(
            "UPDATE task_tasks SET task_status = ?1, brief = ?2, updated_at = ?3 \
             WHERE id = ?4 AND project_key = ?5",
            params![status, brief, now, task_id, project_key],
        )?;
        Ok(())
    }

    pub fn local_ids_in_container(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<Vec<String>, TaskError> {
        let mut statement = self
            .conn
            .prepare("SELECT local_id FROM task_tasks WHERE project_key = ?1 AND slug = ?2")?;
        let rows = statement.query_map(params![project_key, slug], |row| row.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn container_task_id(
        &self,
        project_key: &str,
        slug: &str,
        local_id: &str,
    ) -> Result<Option<String>, TaskError> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
        )?;
        let mut rows = statement.query(params![project_key, slug, local_id])?;
        match rows.next()? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    pub fn local_id_of(&self, task_id: &str) -> Result<Option<String>, TaskError> {
        let mut statement = self
            .conn
            .prepare("SELECT local_id FROM task_tasks WHERE id = ?1")?;
        statement
            .query_row(params![task_id], |row| row.get(0))
            .optional()
            .map_err(TaskError::from)
    }

    /// 出边目标（等待方 → 前置方）：可达性 DFS 的逐跳展开。
    pub fn out_edge_prerequisites(&self, task_id: &str) -> Result<Vec<String>, TaskError> {
        let mut statement = self
            .conn
            .prepare("SELECT prerequisite_id FROM task_edges WHERE task_id = ?1")?;
        let rows = statement.query_map(params![task_id], |row| row.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// 容器内全量边（两端任务均属同容器）：批量环校验的既有图部分。
    pub fn container_edges(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<Vec<(String, String)>, TaskError> {
        let mut statement = self.conn.prepare(
            "SELECT e.task_id, e.prerequisite_id FROM task_edges e \
             JOIN task_tasks a ON a.id = e.task_id \
             JOIN task_tasks b ON b.id = e.prerequisite_id \
             WHERE a.project_key = ?1 AND a.slug = ?2 \
               AND b.project_key = ?1 AND b.slug = ?2",
        )?;
        let rows = statement.query_map(params![project_key, slug], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// 容器内任务 id（created_at、local_id 序）：批量环校验的 DFS 根序（同刻行按
    /// local_id 定序，id 为随机 UUID 不可作序锚）。
    pub fn container_task_ids(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<Vec<String>, TaskError> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 \
             ORDER BY created_at, local_id, id",
        )?;
        let rows = statement.query_map(params![project_key, slug], |row| row.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn insert_task(
        &self,
        project_key: &str,
        row: &NewTask<'_>,
        now: &str,
    ) -> Result<String, TaskError> {
        if self.task_key_exists(project_key, row.slug, row.local_id)? {
            return Err(TaskError::TaskExists {
                project_key: project_key.to_owned(),
                slug: row.slug.to_owned(),
                local_id: row.local_id.to_owned(),
            });
        }
        let task_id = new_id();
        let inserted = self.conn.execute(
            "INSERT INTO task_tasks (id, slug, local_id, title, task_type, task_status, brief, \
             ac_json, priority, scope_json, context_json, tiers, fix_of_task_id, complexity, \
             project_key, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, '', 'pending', ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'medium', ?12, ?13, ?13)",
            params![
                task_id,
                row.slug,
                row.local_id,
                row.title,
                row.brief,
                row.ac_json,
                row.priority,
                row.scope_json,
                row.context_json,
                row.tiers_json,
                row.fix_of_task_id,
                project_key,
                now,
            ],
        );
        if let Err(ref err) = inserted
            && TaskError::is_task_exists_constraint(err)
        {
            return Err(TaskError::TaskExists {
                project_key: project_key.to_owned(),
                slug: row.slug.to_owned(),
                local_id: row.local_id.to_owned(),
            });
        }
        inserted?;
        Ok(task_id)
    }

    fn task_key_exists(
        &self,
        project_key: &str,
        slug: &str,
        local_id: &str,
    ) -> Result<bool, TaskError> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM task_tasks \
                 WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
                params![project_key, slug, local_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn insert_edge(
        &self,
        task_id: &str,
        prerequisite_id: &str,
        origin: &str,
        now: &str,
    ) -> Result<(), TaskError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO task_edges (task_id, prerequisite_id, origin, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![task_id, prerequisite_id, origin, now],
        )?;
        Ok(())
    }

    /// 依赖整体置换的读侧：任务现有前置边及其 origin，置换时存活边按原 origin 复插。
    pub fn edge_origins(&self, task_id: &str) -> Result<Vec<(String, String)>, TaskError> {
        let mut statement = self
            .conn
            .prepare("SELECT prerequisite_id, origin FROM task_edges WHERE task_id = ?1")?;
        let rows = statement.query_map(params![task_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn delete_edges(&self, task_id: &str) -> Result<(), TaskError> {
        self.conn.execute(
            "DELETE FROM task_edges WHERE task_id = ?1",
            params![task_id],
        )?;
        Ok(())
    }

    pub fn set_ac_json(&self, task_id: &str, ac_json: &str, now: &str) -> Result<(), TaskError> {
        self.conn.execute(
            "UPDATE task_tasks SET ac_json = ?1, updated_at = ?2 WHERE id = ?3",
            params![ac_json, now, task_id],
        )?;
        Ok(())
    }

    /// 修复任务复用候选：`fix_of_task_id = ?` 且未到终态，按 created_at、id 取最早一行。
    pub fn find_reusable_fix_task(
        &self,
        source_task_id: &str,
    ) -> Result<Option<ReusableFixTaskRow>, TaskError> {
        let mut statement = self.conn.prepare(
            "SELECT id, slug, local_id, brief, context_json, ac_json FROM task_tasks \
             WHERE fix_of_task_id = ?1 \
               AND task_status NOT IN ('completed', 'skipped', 'rejected') \
             ORDER BY created_at, id LIMIT 1",
        )?;
        let mut rows = statement.query(params![source_task_id])?;
        match rows.next()? {
            Some(row) => Ok(Some(ReusableFixTaskRow {
                id: row.get(0)?,
                slug: row.get(1)?,
                local_id: row.get(2)?,
                brief: row.get(3)?,
                context_json: row.get(4)?,
                ac_json: row.get(5)?,
            })),
            None => Ok(None),
        }
    }

    /// fix_of 链上溯（含源自身，近 → 远序）：源不在库即空链；fix_of 关系成环按数据漂移 fail-loud。
    pub fn fix_of_ancestry(&self, source_task_id: &str) -> Result<Vec<FixAncestorRow>, TaskError> {
        let mut statement = self
            .conn
            .prepare("SELECT id, local_id, fix_of_task_id FROM task_tasks WHERE id = ?1")?;
        let mut ancestors = Vec::new();
        let mut current = source_task_id.to_owned();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        loop {
            let row = statement
                .query_row(params![&current], |row| {
                    Ok(FixAncestorRow {
                        id: row.get(0)?,
                        local_id: row.get(1)?,
                        fix_of_task_id: row.get(2)?,
                    })
                })
                .optional()?;
            let Some(row) = row else {
                break;
            };
            let Some(parent) = row.fix_of_task_id.clone() else {
                ancestors.push(row);
                break;
            };
            if !seen.insert(parent.clone()) {
                return Err(TaskError::ToolArgsInvalid {
                    detail: "fix_of 修复关系成环（数据漂移）".to_owned(),
                });
            }
            ancestors.push(row);
            current = parent;
        }
        Ok(ancestors)
    }

    pub fn fix_root_id_of(&self, task_id: &str) -> Result<Option<String>, TaskError> {
        let ancestors = self.fix_of_ancestry(task_id)?;
        if ancestors.len() <= 1 {
            return Ok(None);
        }
        Ok(ancestors.last().map(|row| row.id.clone()))
    }

    /// 领取选取 ①：容器内最早中断的一张（updated_at 升序，同刻按 id 终序）。
    pub fn earliest_interrupted(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<Option<String>, TaskError> {
        self.conn
            .query_row(
                "SELECT id FROM task_tasks \
                 WHERE project_key = ?1 AND slug = ?2 AND task_status = 'interrupted' \
                 ORDER BY updated_at, id LIMIT 1",
                params![project_key, slug],
                |row| row.get(0),
            )
            .optional()
            .map_err(TaskError::from)
    }

    /// 领取选取 ②锚：容器内最近到达终态（completed / skipped）的任务，updated_at 降序。
    pub fn latest_terminal_anchor(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<Option<String>, TaskError> {
        self.conn
            .query_row(
                "SELECT id FROM task_tasks \
                 WHERE project_key = ?1 AND slug = ?2 \
                   AND task_status IN ('completed', 'skipped') \
                 ORDER BY updated_at DESC, rowid DESC LIMIT 1",
                params![project_key, slug],
                |row| row.get(0),
            )
            .optional()
            .map_err(TaskError::from)
    }

    /// 领取选取 ②：锚的直接后继里首个就绪 pending（修复卡优先 → 优先级 → 创建序）。
    pub fn ready_successor_of(
        &self,
        project_key: &str,
        slug: &str,
        anchor_id: &str,
    ) -> Result<Option<String>, TaskError> {
        let sql = format!(
            "SELECT t.id FROM task_edges e JOIN task_tasks t ON t.id = e.task_id \
             WHERE e.prerequisite_id = ?1 AND t.project_key = ?2 AND t.slug = ?3 \
               AND t.task_status = 'pending' AND {READY_PREDICATE} \
             ORDER BY {FIX_FIRST}, {PRIORITY_RANK}, t.created_at, t.id LIMIT 1"
        );
        self.conn
            .query_row(&sql, params![anchor_id, project_key, slug], |row| {
                row.get(0)
            })
            .optional()
            .map_err(TaskError::from)
    }

    /// 领取选取 ③：容器就绪 pending 池首张（修复卡优先 → 优先级 → 创建序）。
    pub fn ready_pool_pick(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<Option<String>, TaskError> {
        let sql = ready_pool_sql();
        self.conn
            .query_row(&sql, params![project_key, slug], |row| row.get(0))
            .optional()
            .map_err(TaskError::from)
    }
}

/// 任务级去重查捞行：修复请求复用判据的候选卡（同 fix_of 来源且未到终态，近 → 远取最早一行）。
#[derive(Debug)]
pub struct ReusableFixTaskRow {
    pub id: String,
    pub slug: String,
    pub local_id: String,
    pub brief: Option<String>,
    pub context_json: Option<String>,
    pub ac_json: Option<String>,
}

/// fix_of 链上溯行：链深口径沿 task_tasks.fix_of_task_id 列上溯，不读边。
#[derive(Debug)]
pub struct FixAncestorRow {
    pub id: String,
    pub local_id: String,
    pub fix_of_task_id: Option<String>,
}

#[derive(Debug, Default)]
pub struct SettlementInsert<'a> {
    pub task_id: &'a str,
    pub result: &'a str,
    pub ac_results_json: Option<&'a str>,
    pub commit_hash: Option<&'a str>,
    pub evidence_json: Option<&'a str>,
    pub fix_root_id: Option<&'a str>,
    pub created_at: &'a str,
}

#[derive(Debug, Clone)]
pub struct SettlementRow {
    pub id: String,
    pub task_id: String,
    pub seq: i64,
    pub fix_root_id: Option<String>,
    pub result: String,
    pub ac_results_json: String,
    pub commit_hash: Option<String>,
    pub evidence_json: Option<String>,
    pub created_at: String,
}

/// task_settlements 只追加仓储：append 唯一写径（seq 同 task_id 链内 max+1），
/// 排序锚 `ORDER BY created_at, seq, id`（禁按 id 单锚——UUID 无序）。
pub struct SettlementRepo<'c> {
    conn: &'c Connection,
}

impl std::fmt::Debug for SettlementRepo<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettlementRepo").finish_non_exhaustive()
    }
}

const SETTLEMENT_COLUMNS: &str = "id, task_id, seq, fix_root_id, result, ac_results_json, \
     commit_hash, evidence_json, created_at";

impl<'c> SettlementRepo<'c> {
    #[must_use]
    pub fn new(conn: &'c Connection) -> Self {
        Self { conn }
    }

    pub fn append(&self, row: &SettlementInsert<'_>) -> Result<SettlementRow, TaskError> {
        let seq: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM task_settlements WHERE task_id = ?1",
            params![row.task_id],
            |r| r.get(0),
        )?;
        let id = new_id();
        self.conn.execute(
            "INSERT INTO task_settlements (id, task_id, seq, fix_root_id, result, \
             ac_results_json, commit_hash, evidence_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                row.task_id,
                seq,
                row.fix_root_id,
                row.result,
                row.ac_results_json.unwrap_or("[]"),
                row.commit_hash,
                row.evidence_json,
                row.created_at,
            ],
        )?;
        self.find_by_id(&id)
    }

    pub fn find_by_id(&self, id: &str) -> Result<SettlementRow, TaskError> {
        self.conn
            .query_row(
                &format!("SELECT {SETTLEMENT_COLUMNS} FROM task_settlements WHERE id = ?1"),
                params![id],
                row_to_settlement,
            )
            .map_err(TaskError::from)
    }

    pub fn list_by_task(&self, task_id: &str) -> Result<Vec<SettlementRow>, TaskError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {SETTLEMENT_COLUMNS} FROM task_settlements WHERE task_id = ?1 \
             ORDER BY created_at, seq, id"
        ))?;
        let rows = statement.query_map(params![task_id], row_to_settlement)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }
}

/// task_checkpoints 只追加仓储：append 唯一写径，里程碑唯一键由调用方预检 + 部分唯一索引兜底。
pub struct CheckpointRepo<'c> {
    conn: &'c Connection,
}

impl std::fmt::Debug for CheckpointRepo<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckpointRepo").finish_non_exhaustive()
    }
}

impl<'c> CheckpointRepo<'c> {
    #[must_use]
    pub fn new(conn: &'c Connection) -> Self {
        Self { conn }
    }

    /// 快照计数为非负累计值，`i64` 装不下即入参越界拒写。
    pub fn append(
        &self,
        input: &crate::checkpoints::AppendCheckpointInput<'_>,
        wave_seq: Option<u32>,
        now: &str,
    ) -> Result<crate::checkpoints::Checkpoint, TaskError> {
        let s = input.snapshots;
        let tasks_total =
            i64::try_from(s.tasks_total).map_err(|_| snapshot_overflow(s.tasks_total))?;
        let commits_total =
            i64::try_from(s.commits_total).map_err(|_| snapshot_overflow(s.commits_total))?;
        let fixes_total =
            i64::try_from(s.fixes_total).map_err(|_| snapshot_overflow(s.fixes_total))?;
        let evidence_debts_total = i64::try_from(s.evidence_debts_total)
            .map_err(|_| snapshot_overflow(s.evidence_debts_total))?;
        let id = new_id();
        self.conn.execute(
            "INSERT INTO task_checkpoints (id, project_key, slug, mark, wave_seq, created_at, \
             base_commit_hash, tasks_total, commits_total, fixes_total, evidence_debts_total)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                id,
                input.project_key,
                input.slug,
                input.mark.as_str(),
                wave_seq.map(i64::from),
                now,
                input.base_commit_hash,
                tasks_total,
                commits_total,
                fixes_total,
                evidence_debts_total,
            ],
        )?;
        self.find_by_id(&id)
    }

    pub fn find_by_id(&self, id: &str) -> Result<crate::checkpoints::Checkpoint, TaskError> {
        let mut statement = self.conn.prepare(
            "SELECT id, project_key, slug, mark, wave_seq, created_at, base_commit_hash, \
             tasks_total, commits_total, fixes_total, evidence_debts_total \
             FROM task_checkpoints WHERE id = ?1",
        )?;
        let mut rows = statement.query(params![id])?;
        match rows.next()? {
            Some(row) => row_to_checkpoint(row),
            None => Err(rusqlite::Error::QueryReturnedNoRows.into()),
        }
    }

    /// 里程碑唯一键在场预检（wave_seq NULL 语义相等的按 NULL 圈定）。
    pub fn exists_for_milestone(
        &self,
        project_key: &str,
        slug: &str,
        mark: &str,
        wave_seq: Option<u32>,
    ) -> Result<bool, TaskError> {
        let found: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM task_checkpoints \
                 WHERE project_key = ?1 AND slug = ?2 AND mark = ?3 AND wave_seq IS ?4",
                params![project_key, slug, mark, wave_seq.map(i64::from)],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    /// 该容器该标记的当前最大波次加一（无行时首波 = 1）。
    pub fn max_wave_seq(
        &self,
        project_key: &str,
        slug: &str,
        mark: &str,
    ) -> Result<u32, TaskError> {
        let max: Option<i64> = self.conn.query_row(
            "SELECT MAX(wave_seq) FROM task_checkpoints \
             WHERE project_key = ?1 AND slug = ?2 AND mark = ?3",
            params![project_key, slug, mark],
            |row| row.get(0),
        )?;
        u32::try_from(max.unwrap_or(0) + 1).map_err(|_| TaskError::ToolArgsInvalid {
            detail: "wave_seq 越界（数据漂移）".to_owned(),
        })
    }

    pub fn list_by_container(
        &self,
        project_key: &str,
        slug: &str,
    ) -> Result<Vec<crate::checkpoints::Checkpoint>, TaskError> {
        let mut statement = self.conn.prepare(
            "SELECT id, project_key, slug, mark, wave_seq, created_at, base_commit_hash, \
             tasks_total, commits_total, fixes_total, evidence_debts_total \
             FROM task_checkpoints WHERE project_key = ?1 AND slug = ?2 \
             ORDER BY created_at, id",
        )?;
        let mut rows = statement.query(params![project_key, slug])?;
        let mut checkpoints = Vec::new();
        while let Some(row) = rows.next()? {
            checkpoints.push(row_to_checkpoint(row)?);
        }
        Ok(checkpoints)
    }
}

fn row_to_checkpoint(row: &rusqlite::Row<'_>) -> Result<crate::checkpoints::Checkpoint, TaskError> {
    use crate::checkpoints::{Checkpoint, CheckpointMark, CheckpointSnapshots};
    let mark: String = row.get(3)?;
    let mark =
        CheckpointMark::parse(&mark).ok_or_else(|| TaskError::InvalidStoredStatus(mark.clone()))?;
    Ok(Checkpoint {
        id: row.get(0)?,
        project_key: row.get(1)?,
        slug: row.get(2)?,
        mark,
        wave_seq: row
            .get::<_, Option<i64>>(4)?
            .map(|v| u32::try_from(v).unwrap_or(u32::MAX)),
        created_at: row.get(5)?,
        base_commit_hash: row.get(6)?,
        snapshots: CheckpointSnapshots {
            tasks_total: row.get::<_, i64>(7)?.max(0).cast_unsigned(),
            commits_total: row.get::<_, i64>(8)?.max(0).cast_unsigned(),
            fixes_total: row.get::<_, i64>(9)?.max(0).cast_unsigned(),
            evidence_debts_total: row.get::<_, i64>(10)?.max(0).cast_unsigned(),
        },
    })
}
fn row_to_settlement(row: &rusqlite::Row<'_>) -> rusqlite::Result<SettlementRow> {
    Ok(SettlementRow {
        id: row.get(0)?,
        task_id: row.get(1)?,
        seq: row.get(2)?,
        fix_root_id: row.get(3)?,
        result: row.get(4)?,
        ac_results_json: row.get(5)?,
        commit_hash: row.get(6)?,
        evidence_json: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn snapshot_overflow(count: u64) -> TaskError {
    TaskError::ToolArgsInvalid {
        detail: format!("snapshot count overflows i64: {count}"),
    }
}
