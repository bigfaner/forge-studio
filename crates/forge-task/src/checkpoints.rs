//! 检查点：task_checkpoints 只追加流水唯一写径；四项指标纯函数口径对齐
//! dsh `plugins/task-loop/host/domain/checkpoints/metrics.ts@91a4736d`（波次缺省 = 最大波次 + 1）。

use std::cmp::Reverse;
use std::collections::HashSet;

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::Value;

use crate::errors::TaskError;
use crate::repos::CheckpointRepo;

const MILESTONE_MARKS: [CheckpointMark; 5] = [
    CheckpointMark::FirstPassComplete,
    CheckpointMark::RetroDone,
    CheckpointMark::ReviewWaveN,
    CheckpointMark::Stabilized,
    CheckpointMark::Merged,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointMark {
    FirstPassComplete,
    RetroDone,
    ReviewWaveN,
    Stabilized,
    Merged,
    DerivedToChild,
}

impl CheckpointMark {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FirstPassComplete => "first-pass-complete",
            Self::RetroDone => "retro-done",
            Self::ReviewWaveN => "review-wave-N",
            Self::Stabilized => "stabilized",
            Self::Merged => "merged",
            Self::DerivedToChild => "derived-to-child",
        }
    }

    #[must_use]
    pub fn parse(mark: &str) -> Option<Self> {
        Some(match mark {
            "first-pass-complete" => Self::FirstPassComplete,
            "retro-done" => Self::RetroDone,
            "review-wave-N" => Self::ReviewWaveN,
            "stabilized" => Self::Stabilized,
            "merged" => Self::Merged,
            "derived-to-child" => Self::DerivedToChild,
            _ => return None,
        })
    }

    fn is_milestone(self) -> bool {
        MILESTONE_MARKS.contains(&self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointSnapshots {
    pub tasks_total: u64,
    pub commits_total: u64,
    pub fixes_total: u64,
    pub evidence_debts_total: u64,
}

#[derive(Debug)]
pub struct AppendCheckpointInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub mark: CheckpointMark,
    pub wave_seq: Option<u32>,
    pub base_commit_hash: &'a str,
    pub snapshots: CheckpointSnapshots,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Checkpoint {
    pub id: String,
    pub project_key: String,
    pub slug: String,
    pub mark: CheckpointMark,
    pub wave_seq: Option<u32>,
    pub created_at: String,
    pub base_commit_hash: String,
    pub snapshots: CheckpointSnapshots,
}

/// 追加检查点行：波次校验与现算 → 里程碑唯一预检 → 单事务插入并回读。
pub fn append_checkpoint(
    conn: &Connection,
    clock: &dyn Clock,
    input: &AppendCheckpointInput<'_>,
) -> Result<Checkpoint, TaskError> {
    let wave_seq = resolve_wave_seq(conn, input)?;
    let repo = CheckpointRepo::new(conn);
    if input.mark.is_milestone()
        && repo.exists_for_milestone(
            input.project_key,
            input.slug,
            input.mark.as_str(),
            wave_seq,
        )?
    {
        return Err(TaskError::CheckpointAlreadyExists {
            project_key: input.project_key.to_owned(),
            slug: input.slug.to_owned(),
            mark: input.mark.as_str().to_owned(),
            wave_seq,
        });
    }
    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let checkpoint = CheckpointRepo::new(&tx).append(input, wave_seq, &now_of(clock))?;
    tx.commit()?;
    Ok(checkpoint)
}

/// 按容器时序查询：created_at 升序，同刻 id 稳定。
pub fn list_checkpoints(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<Vec<Checkpoint>, TaskError> {
    CheckpointRepo::new(conn).list_by_container(project_key, slug)
}

fn now_of(clock: &dyn Clock) -> String {
    clock.now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// 波次解析：仅 review-wave-N 携带且须 ≥1；缺省取当前最大波次加一（首波 = 1）。
fn resolve_wave_seq(
    conn: &Connection,
    input: &AppendCheckpointInput<'_>,
) -> Result<Option<u32>, TaskError> {
    if input.mark != CheckpointMark::ReviewWaveN {
        if input.wave_seq.is_some() {
            return Err(wave_seq_invalid(input.mark));
        }
        return Ok(None);
    }
    match input.wave_seq {
        Some(0) => Err(wave_seq_invalid(input.mark)),
        Some(seq) => Ok(Some(seq)),
        None => {
            let max = CheckpointRepo::new(conn).max_wave_seq(
                input.project_key,
                input.slug,
                input.mark.as_str(),
            )?;
            Ok(Some(max))
        }
    }
}

fn wave_seq_invalid(mark: CheckpointMark) -> TaskError {
    TaskError::CheckpointWaveSeqInvalid {
        mark: mark.as_str().to_owned(),
    }
}

pub const EVIDENCE_SOURCE_KEY: &str = "source";
pub const EVIDENCE_SOURCE_REVIEW: &str = "review";

const RESULT_SUCCESS: &str = "success";
const RESULT_BLOCKED: &str = "blocked";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContainerMetrics {
    pub first_pass_rate: f64,
    pub rework_ratio: f64,
    pub review_waves: u64,
    pub fix_density: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct MetricsSettlement<'a> {
    pub task_id: &'a str,
    pub seq: i64,
    pub created_at: &'a str,
    pub result: &'a str,
    pub fix_root_id: Option<&'a str>,
    pub commit_hash: Option<&'a str>,
    pub evidence_json: Option<&'a str>,
}

struct OwnedSettlementRow {
    task_id: String,
    seq: i64,
    created_at: String,
    result: String,
    fix_root_id: Option<String>,
    commit_hash: Option<String>,
    evidence_json: Option<String>,
}

const CONTAINER_METRICS_SQL: &str = "
WITH RECURSIVE chain(task_id, root_id, parent_id, depth) AS (
    SELECT id, id, fix_of_task_id, 0
    FROM task_tasks
    WHERE project_key = ?1 AND slug = ?2
    UNION ALL
    SELECT c.task_id, t.id, t.fix_of_task_id, c.depth + 1
    FROM chain c
    JOIN task_tasks t ON t.id = c.parent_id
    WHERE c.parent_id IS NOT NULL AND c.depth < 32
),
roots(task_id, derived_fix_root_id) AS (
    SELECT task_id,
           CASE WHEN depth > 0 THEN root_id ELSE NULL END
    FROM chain
    WHERE parent_id IS NULL OR depth = 32
)
SELECT s.task_id,
       s.seq,
       s.created_at,
       s.result,
       COALESCE(s.fix_root_id, r.derived_fix_root_id) AS fix_root_id,
       s.commit_hash,
       s.evidence_json
FROM task_settlements s
JOIN roots r ON r.task_id = s.task_id
ORDER BY s.created_at, s.seq, s.rowid
";

pub fn container_metrics(
    conn: &Connection,
    project_key: &str,
    slug: &str,
    review_waves: u64,
) -> Result<ContainerMetrics, TaskError> {
    let mut statement = conn.prepare(CONTAINER_METRICS_SQL)?;
    let rows = statement
        .query_map(params![project_key, slug], |row| {
            Ok(OwnedSettlementRow {
                task_id: row.get(0)?,
                seq: row.get(1)?,
                created_at: row.get(2)?,
                result: row.get(3)?,
                fix_root_id: row.get(4)?,
                commit_hash: row.get(5)?,
                evidence_json: row.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let settlements: Vec<MetricsSettlement<'_>> = rows
        .iter()
        .map(|row| MetricsSettlement {
            task_id: &row.task_id,
            seq: row.seq,
            created_at: &row.created_at,
            result: &row.result,
            fix_root_id: row.fix_root_id.as_deref(),
            commit_hash: row.commit_hash.as_deref(),
            evidence_json: row.evidence_json.as_deref(),
        })
        .collect();
    Ok(compute_container_metrics(&settlements, review_waves))
}

/// 四指标按容器现算的纯函数（正本 `metrics.ts@91a4736d`）：全部比率 0–1，分母为零取 0；
/// 复核来源（evidence_json `source` = `review`）的结算行不计入任何一项；
/// fix_density = fix 链去重 × 每链最新 success 的 commit_hash 去重 ÷ 已结算任务数。
#[must_use]
pub fn compute_container_metrics(
    settlements: &[MetricsSettlement<'_>],
    review_waves: u64,
) -> ContainerMetrics {
    let mut rows: Vec<&MetricsSettlement<'_>> = settlements
        .iter()
        .filter(|row| !is_review_row(row.evidence_json))
        .collect();
    rows.sort_by(|a, b| (a.created_at, a.seq).cmp(&(b.created_at, b.seq)));

    let (settled_tasks, first_pass_tasks) = first_settlement_totals(&rows);
    let total_rows = rows.len() as u64;
    let root_blocked_rows = rows
        .iter()
        .filter(|row| row.fix_root_id.is_none() && row.result == RESULT_BLOCKED)
        .count() as u64;
    let fix_chain_commits = latest_success_commits_by_chain(&rows).len() as u64;

    ContainerMetrics {
        first_pass_rate: ratio(first_pass_tasks, settled_tasks),
        rework_ratio: ratio(root_blocked_rows, total_rows),
        review_waves,
        fix_density: ratio(fix_chain_commits, settled_tasks),
    }
}

/// 首结算判定：排序锚 created_at, seq（对齐正本 ORDER BY；UUID 无序禁按 id），每任务最早一行定首过。
fn first_settlement_totals(rows: &[&MetricsSettlement<'_>]) -> (u64, u64) {
    let mut settled_tasks = 0u64;
    let mut first_pass_tasks = 0u64;
    let mut seen: HashSet<&str> = HashSet::new();
    for row in rows {
        if seen.insert(row.task_id) {
            settled_tasks += 1;
            if row.result == RESULT_SUCCESS {
                first_pass_tasks += 1;
            }
        }
    }
    (settled_tasks, first_pass_tasks)
}

fn latest_success_commits_by_chain<'a>(rows: &[&MetricsSettlement<'a>]) -> HashSet<&'a str> {
    let mut chain_rows: Vec<(&str, &MetricsSettlement<'a>)> = rows
        .iter()
        .copied()
        .filter_map(|row| {
            row.fix_root_id
                .filter(|_| row.result == RESULT_SUCCESS)
                .map(|root| (root, row))
        })
        .collect();
    chain_rows.sort_by(|a, b| {
        (a.0, Reverse(a.1.created_at), Reverse(a.1.seq)).cmp(&(
            b.0,
            Reverse(b.1.created_at),
            Reverse(b.1.seq),
        ))
    });

    let mut resolved_chains: HashSet<&str> = HashSet::new();
    let mut commits: HashSet<&str> = HashSet::new();
    for (root, row) in chain_rows {
        if resolved_chains.contains(root) {
            continue;
        }
        if let Some(hash) = row.commit_hash {
            commits.insert(hash);
            resolved_chains.insert(root);
        }
    }
    commits
}

#[expect(
    clippy::cast_precision_loss,
    reason = "计数级分子分母远小于 f64 精度上限"
)]
fn ratio(numerator: u64, denominator: u64) -> f64 {
    if denominator == 0 {
        0.0
    } else {
        numerator as f64 / denominator as f64
    }
}

/// 与 dsh `json_extract(evidence_json, '$.source')` 同语义：NULL 或非法 JSON 视为非复核行。
fn is_review_row(evidence_json: Option<&str>) -> bool {
    evidence_json
        .and_then(|json| serde_json::from_str::<Value>(json).ok())
        .and_then(|value| value.get(EVIDENCE_SOURCE_KEY)?.as_str().map(str::to_owned))
        .is_some_and(|source| source == EVIDENCE_SOURCE_REVIEW)
}
