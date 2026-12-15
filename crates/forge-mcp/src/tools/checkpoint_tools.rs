use std::collections::BTreeSet;
use std::sync::Arc;

use forge_task::checkpoints::{
    AppendCheckpointInput, Checkpoint, CheckpointMark, CheckpointSnapshots, MetricsSettlement,
    compute_container_metrics,
};
use forge_task::list::{ListSort, ListTasksInput, TaskStatsInput};
use forge_task::repos::SettlementRepo;
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::errors::ForgeMcpError;
use crate::render;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::spec_tools::{ctx_route, dyn_tool_route};
use crate::tools::task_db_call;

pub(crate) fn checkpoint_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![
        route_record_impl_checkpoint()?,
        route_query_impl_checkpoints()?,
    ])
}

fn route_record_impl_checkpoint() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<RecordImplCheckpointArgs>(
        "record_impl_checkpoint",
        "Append one append-only implementation checkpoint for a container: the flywheel four counts (tasks / commits / fixes / evidence debts), the base commit, and the review wave are computed server-side — do not pass them. Use first-pass-complete when all tasks passed the first time, review-wave-<n> after a rework wave (wave = max + 1 when the ordinal is omitted), retro-done at container wrap-up, otherwise stabilized / merged / derived-to-child as needed. The same milestone key (container + mark + wave) is rejected on repeat; derived-to-child is outside the unique key and may repeat.",
        ctx_route!(handle_record_impl_checkpoint),
    )
}

fn route_query_impl_checkpoints() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<QueryImplCheckpointsArgs>(
        "query_impl_checkpoints",
        "Query the checkpoint ledger and the four flywheel metrics (first-pass rate, rework ratio, review waves, fix density; zero denominators resolve to 0; review-sourced settlement rows are excluded). With slug: one container's chronological timeline + metrics. Without slug: the cross-container checklist; a container that fails to read is listed under failedContainers without affecting the others. Optional marks filter (closed vocabulary).",
        ctx_route!(handle_query_impl_checkpoints),
    )
}

fn parse_mark(mark: &str) -> Result<(CheckpointMark, Option<u32>), ForgeMcpError> {
    if let Some(rest) = mark.strip_prefix("review-wave-") {
        if rest == "N" {
            return Ok((CheckpointMark::ReviewWaveN, None));
        }
        let wave: u32 = rest.parse().map_err(|_| {
            ForgeMcpError::args_invalid(format!(
                "mark 词表外：{mark}（review-wave-<n> 的 n 须为正整数）"
            ))
        })?;
        if wave == 0 {
            return Err(ForgeMcpError::args_invalid(
                "review-wave 序数从 1 起".to_owned(),
            ));
        }
        return Ok((CheckpointMark::ReviewWaveN, Some(wave)));
    }
    let parsed = CheckpointMark::parse(mark).ok_or_else(|| {
        ForgeMcpError::args_invalid(format!(
            "mark 词表外：{mark}（合法：first-pass-complete / retro-done / stabilized / merged / derived-to-child / review-wave-<n>）"
        ))
    })?;
    Ok((parsed, None))
}

fn base_commit_hash_of(
    ctx: &ServerCtx,
    project_root: &std::path::Path,
) -> Result<String, ForgeMcpError> {
    let run = ctx
        .runner
        .run("git", &["rev-parse", "HEAD"], Some(project_root))
        .map_err(|err| {
            ForgeMcpError::spec_with(
                "ERR_MCP_BASE_COMMIT_UNAVAILABLE",
                format!("基准提交读取失败：{}", err.message),
                json!({}),
            )
        })?;
    if run.code != 0 {
        return Err(ForgeMcpError::spec_with(
            "ERR_MCP_BASE_COMMIT_UNAVAILABLE",
            format!("git rev-parse HEAD 失败：{}", run.stderr.trim()),
            json!({}),
        ));
    }
    Ok(run.stdout.trim().to_owned())
}

fn metrics_lines_of(
    rows: &[forge_task::repos::SettlementRow],
    checkpoints: &[Checkpoint],
) -> Vec<String> {
    let settlements: Vec<MetricsSettlement> = rows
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
    let review_waves = checkpoints
        .iter()
        .filter(|checkpoint| matches!(checkpoint.mark, CheckpointMark::ReviewWaveN))
        .count();
    let metrics = compute_container_metrics(&settlements, u64::try_from(review_waves).unwrap_or(0));
    vec![format!(
        "- metrics: firstPassRate={:.2} reworkRatio={:.2} reviewWaves={} fixDensity={:.2}",
        metrics.first_pass_rate, metrics.rework_ratio, metrics.review_waves, metrics.fix_density
    )]
}

async fn handle_record_impl_checkpoint(
    ctx: &ServerCtx,
    args: RecordImplCheckpointArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let (mark, wave_seq) = parse_mark(&args.mark)?;
    let base_commit_hash = base_commit_hash_of(ctx, &address.project_root)?;
    let clock = Arc::clone(&ctx.clock);
    let project_key = address.project_key;
    let slug = args.slug.clone();
    let (checkpoint, retro_lines) = task_db_call!(ctx, |conn| {
        let stats = forge_task::list::task_stats(
            &conn,
            &TaskStatsInput {
                project_key: &project_key,
                slug: Some(&slug),
            },
        )
        .map_err(|err| ForgeMcpError::from_task(&err))?;
        let cards = forge_task::list::list_tasks(
            &conn,
            &ListTasksInput {
                project_key: &project_key,
                slug: Some(&slug),
                status_filter: &[],
                search: None,
                sort: ListSort::Active,
            },
        )
        .map_err(|err| ForgeMcpError::from_task(&err))?;
        let fixes_total = cards
            .iter()
            .filter(|card| card.local_id.starts_with("fix-"))
            .count();
        let settlements = forge_task::list::task_settlements(&conn, &project_key, &slug)
            .map_err(|err| ForgeMcpError::from_task(&err))?;
        let commits_total: usize = settlements.iter().map(|row| row.commit_hashes.len()).sum();
        let debts_total: u64 = settlements.iter().map(|row| row.evidence_debt_count).sum();
        let input = AppendCheckpointInput {
            project_key: &project_key,
            slug: &slug,
            mark,
            wave_seq,
            base_commit_hash: &base_commit_hash,
            snapshots: CheckpointSnapshots {
                tasks_total: stats.total,
                commits_total: u64::try_from(commits_total).unwrap_or(u64::MAX),
                fixes_total: u64::try_from(fixes_total).unwrap_or(u64::MAX),
                evidence_debts_total: debts_total,
            },
        };
        let checkpoint = forge_task::checkpoints::append_checkpoint(&conn, clock.as_ref(), &input)
            .map_err(|err| ForgeMcpError::from_task(&err))?;
        let retro_lines = if matches!(mark, CheckpointMark::RetroDone) {
            forge_dispatch::progress::on_retro_done(&conn, clock.as_ref(), &project_key, &slug)
        } else {
            Vec::new()
        };
        Ok((checkpoint, retro_lines))
    })?;
    Ok(render::task_write_receipt(
        format!(
            "✓ 检查点已登记：{}/{}{}",
            args.slug,
            checkpoint.mark.as_str(),
            wave_suffix(checkpoint.wave_seq)
        ),
        checkpoint_receipt_lines(&checkpoint, &retro_lines),
        &checkpoint_next_steps(&checkpoint),
    ))
}

fn wave_suffix(wave_seq: Option<u32>) -> String {
    wave_seq.map_or(String::new(), |wave| format!("（波次 {wave}）"))
}

fn checkpoint_receipt_lines(checkpoint: &Checkpoint, retro_lines: &[String]) -> Vec<String> {
    let mut lines = vec![
        format!(
            "json: {}",
            json!({
                "mark": checkpoint.mark.as_str(),
                "waveSeq": checkpoint.wave_seq,
                "baseCommitHash": checkpoint.base_commit_hash,
                "tasksTotal": checkpoint.snapshots.tasks_total,
                "commitsTotal": checkpoint.snapshots.commits_total,
                "fixesTotal": checkpoint.snapshots.fixes_total,
                "evidenceDebtsTotal": checkpoint.snapshots.evidence_debts_total,
            })
        ),
        format!("- baseCommitHash: {}", checkpoint.base_commit_hash),
        format!(
            "- counts: tasks={} commits={} fixes={} evidenceDebts={}",
            checkpoint.snapshots.tasks_total,
            checkpoint.snapshots.commits_total,
            checkpoint.snapshots.fixes_total,
            checkpoint.snapshots.evidence_debts_total
        ),
    ];
    for line in retro_lines {
        lines.push(format!("- retroDone: {line}"));
    }
    lines
}

fn checkpoint_next_steps(checkpoint: &Checkpoint) -> Vec<String> {
    if matches!(checkpoint.mark, CheckpointMark::RetroDone) {
        vec!["该容器收口完成，可按编排链推进下一容器".to_owned()]
    } else {
        vec!["继续推进容器任务；容器收口时记 retro-done".to_owned()]
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
pub enum CheckpointMarkArg {
    #[serde(rename = "first-pass-complete")]
    FirstPassComplete,
    #[serde(rename = "retro-done")]
    RetroDone,
    #[serde(rename = "review-wave-N")]
    ReviewWaveN,
    #[serde(rename = "stabilized")]
    Stabilized,
    #[serde(rename = "merged")]
    Merged,
    #[serde(rename = "derived-to-child")]
    DerivedToChild,
}

impl CheckpointMarkArg {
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
}

fn mark_filter_of(marks: &[CheckpointMarkArg]) -> Vec<&'static str> {
    marks.iter().map(|mark| mark.as_str()).collect()
}

#[expect(
    clippy::too_many_lines,
    reason = "跨容器清单与单容器指标共用一次读库装配，拆分会把 failedContainers 语义打散"
)]
async fn handle_query_impl_checkpoints(
    ctx: &ServerCtx,
    args: QueryImplCheckpointsArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let marks = args.marks.as_deref().map(mark_filter_of);
    let project_key = address.project_key;
    let slug = args.slug.clone();
    let (rows, failed_containers, metrics_lines) = task_db_call!(ctx, |conn| {
        let mut rows: Vec<(String, Checkpoint)> = Vec::new();
        let mut failed_containers: Vec<Value> = Vec::new();
        let mut metrics_lines: Vec<String> = Vec::new();
        let containers: Vec<String> = if let Some(slug) = &slug {
            vec![slug.clone()]
        } else {
            let cards = forge_task::list::list_tasks(
                &conn,
                &ListTasksInput {
                    project_key: &project_key,
                    slug: None,
                    status_filter: &[],
                    search: None,
                    sort: ListSort::Active,
                },
            )
            .map_err(|err| ForgeMcpError::from_task(&err))?;
            cards
                .iter()
                .map(|card| card.slug.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        };
        for container in &containers {
            let checkpoints =
                match forge_task::checkpoints::list_checkpoints(&conn, &project_key, container) {
                    Ok(checkpoints) => checkpoints,
                    Err(err) => {
                        failed_containers.push(json!({
                            "slug": container,
                            "message": err.to_string(),
                        }));
                        continue;
                    }
                };
            if slug.is_none() && checkpoints.is_empty() {
                continue;
            }
            let mut settlement_rows: Vec<forge_task::repos::SettlementRow> = Vec::new();
            let repo = SettlementRepo::new(&conn);
            for card in forge_task::list::list_tasks(
                &conn,
                &ListTasksInput {
                    project_key: &project_key,
                    slug: Some(container),
                    status_filter: &[],
                    search: None,
                    sort: ListSort::Active,
                },
            )
            .map_err(|err| ForgeMcpError::from_task(&err))?
            {
                settlement_rows.extend(
                    repo.list_by_task(&card.task_id)
                        .map_err(|err| ForgeMcpError::from_task(&err))?,
                );
            }
            if slug.is_some() {
                metrics_lines = metrics_lines_of(&settlement_rows, &checkpoints);
            }
            for checkpoint in checkpoints {
                if let Some(marks) = &marks
                    && !marks.contains(&checkpoint.mark.as_str())
                {
                    continue;
                }
                rows.push((container.clone(), checkpoint));
            }
        }
        Ok((rows, failed_containers, metrics_lines))
    })?;
    let mut lines = Vec::with_capacity(rows.len() + 2);
    for (container, checkpoint) in &rows {
        let wave = checkpoint
            .wave_seq
            .map_or(String::new(), |wave| format!("（波次 {wave}）"));
        lines.push(format!(
            "- {container} {}{} @ {} base={}",
            checkpoint.mark.as_str(),
            wave,
            checkpoint.created_at,
            checkpoint.base_commit_hash
        ));
    }
    lines.extend(metrics_lines);
    if !failed_containers.is_empty() {
        lines.push(format!(
            "- failedContainers: {}",
            serde_json::to_string(&failed_containers).unwrap_or_default()
        ));
    }
    if let Some(scope) = &args.slug {
        return Ok(render::task_read_receipt(
            format!("✓ 检查点流水：{scope}（{} 行）", rows.len()),
            lines,
            Some("收口复盘看四项指标；跨容器盘点去掉 slug 再查".to_owned()),
        ));
    }
    let containers = rows
        .iter()
        .map(|(container, _)| container.as_str())
        .collect::<BTreeSet<_>>();
    Ok(render::task_read_receipt(
        format!(
            "✓ 检查点清单：{} 行（{} 容器）",
            rows.len(),
            containers.len()
        ),
        lines,
        Some("单容器时间线与指标带上 slug 再查".to_owned()),
    ))
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RecordImplCheckpointArgs {
    #[schemars(description = "Container slug.")]
    pub slug: String,
    #[schemars(
        with = "String",
        description = "One of first-pass-complete / retro-done / stabilized / merged / derived-to-child, or review-wave-<n> (stored as review-wave-N with that ordinal; without the ordinal the wave is max + 1)."
    )]
    pub mark: String,
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct QueryImplCheckpointsArgs {
    #[schemars(
        description = "Optional container slug: given = one container's timeline + metrics; omitted = cross-container checklist."
    )]
    #[serde(default)]
    pub slug: Option<String>,
    #[schemars(
        description = "Optional mark filter (closed vocabulary: first-pass-complete / retro-done / review-wave-N / stabilized / merged / derived-to-child)."
    )]
    #[serde(default)]
    pub marks: Option<Vec<CheckpointMarkArg>>,
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}
