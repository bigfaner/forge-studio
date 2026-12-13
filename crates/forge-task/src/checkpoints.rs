//! 检查点：task_checkpoints 只追加流水唯一写径。
//! 语义对齐 dsh `plugins/task-loop/host/domain/checkpoints/service.ts@91a4736d`：
//! 五类里程碑标记受唯一键 (project_key, slug, mark, wave_seq) 约束，derived-to-child 豁免；
//! review-wave-N 缺省波次取当前最大波次加一（首波 = 1），显式传入优先；快照计数与基线提交由调用方传入。

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use rusqlite::Connection;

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
    let tx = conn.unchecked_transaction()?;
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
