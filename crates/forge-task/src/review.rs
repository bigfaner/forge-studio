//! 判据复核（2.8）：容器收口时的对账关口，语义对齐 dsh-forge 的 task-loop 域
//! `reviewTaskAc`（钉在提交 `91a4736d`）。三道拒收面：
//! 1. 调用者身份由调用方作参数传入，worker 一律拒（内核侧实现，MCP 侧拒答由工具层承接）；
//! 2. 每条结论的 criterion 必须命中定义侧判据或历史结算项的原文（归一化后精确键，容忍
//!    全半角与首尾空白漂移）；
//! 3. 全部结论的 `sources` 并集须覆盖最新结算行里与定义侧不可对齐的各项，且每个 source
//!    必须逐字引自该结算行——违者拒收并列出未覆盖项，零落库。
//!
//! 落库：追加一行来源为复核（evidence_json `source` = `review`）的结算记录，不改旧行；
//! 结论未达成时终态任务同事务转已中断（程序面双键校验 `reviewTaskAc` 动作），随后按修复链
//! 派生修复卡（占链深）；派生失败不回滚复核行，失败写进复核回执的诊断字段。

use std::collections::{HashMap, HashSet};

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::json;

use crate::add::{AddTaskInput, add_task};
use crate::audit::{AuditActor, AuditAppend, TaskRecordRepo};
use crate::errors::TaskError;
use crate::machines::{TaskAction, TaskStatus, machines};
use crate::repos::{SettlementInsert, SettlementRepo, TaskRepo};
use crate::submit::{
    SubmitResult, align_settled_criterion, has_proper_prefix_pair, normalize_criterion,
};

/// 调用者身份缝（spec 3.3）：主 agent 与 worker 两种角色，内核按参数拒绝 worker。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewCaller {
    MainAgent,
    Worker,
}

/// 结论命中的键面：定义侧判据或历史结算项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewMatched {
    Definition,
    Settlement,
}

/// 回执预演：结论 → 定义侧判据的对齐面（与结算门同一对齐函数）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewAlignment {
    Exact,
    Prefix,
}

#[derive(Debug)]
pub struct ReviewVerdictItem<'a> {
    pub criterion: &'a str,
    pub met: bool,
    pub evidence: &'a str,
    /// 本条吸收的历史结算项原文（须逐字引自最新结算行，容忍归一化漂移）。
    pub sources: &'a [&'a str],
}

#[derive(Debug)]
pub struct ReviewInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub local_id: &'a str,
    pub results: &'a [ReviewVerdictItem<'a>],
    pub note: Option<&'a str>,
    pub caller: ReviewCaller,
}

#[derive(Debug)]
pub struct ReviewVerdict {
    pub criterion: String,
    pub matched: ReviewMatched,
    pub met: bool,
    pub evidence: String,
    pub aligned_to: Option<String>,
    pub alignment: Option<ReviewAlignment>,
    pub sources: Vec<String>,
}

#[derive(Debug)]
pub struct DerivedFixTask {
    pub task_id: String,
    pub slug: String,
    pub local_id: String,
}

#[derive(Debug)]
pub struct ReviewOutcome {
    pub task_id: String,
    pub settlement_seq: i64,
    pub result: SubmitResult,
    pub verdicts: Vec<ReviewVerdict>,
    pub unaligned: Vec<String>,
    pub absorbed: Vec<String>,
    pub derived_fix_task: Option<DerivedFixTask>,
    /// 修复卡派生失败的诊断（复核行已落库不回滚，待裁决事项由调度域按回执落库）。
    pub diagnostics: Option<String>,
}

pub fn review_task_ac(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &ReviewInput<'_>,
) -> Result<ReviewOutcome, TaskError> {
    if input.caller == ReviewCaller::Worker {
        return Err(TaskError::ReviewCallerForbidden);
    }

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let repo = TaskRepo::new(&tx);
    let task_id = repo
        .container_task_id(input.project_key, input.slug, input.local_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: input.local_id.to_owned(),
        })?;
    let (definition_json, stored_status, title): (String, String, String) = tx.query_row(
        "SELECT IFNULL(ac_json, '[]'), task_status, title FROM task_tasks WHERE id = ?1",
        params![task_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let definition: Vec<String> = serde_json::from_str(&definition_json)
        .map_err(|_| TaskError::InvalidStoredStatus(definition_json.clone()))?;
    let from = parse_status(&stored_status)?;

    let verdicts = validate_verdicts(&tx, &task_id, &definition, input)?;
    let absorbed = enforce_sources_coverage(&tx, &task_id, &definition, input)?;
    let review_result = if verdicts.iter().all(|verdict| verdict.met) {
        SubmitResult::Success
    } else {
        SubmitResult::Blocked
    };
    let unmet: Vec<&str> = verdicts
        .iter()
        .filter(|verdict| !verdict.met)
        .map(|verdict| verdict.criterion.as_str())
        .collect();
    let unaligned = unaligned_definition_criteria(&definition, &verdicts);

    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);
    let settlements = SettlementRepo::new(&tx);
    let row = settlements.append(&SettlementInsert {
        task_id: &task_id,
        result: review_result.as_str(),
        ac_results_json: Some(&verdicts_ac_json(&verdicts)),
        commit_hash: None,
        evidence_json: Some(&review_evidence_json(review_result, input, &unmet)),
        fix_root_id: None,
        created_at: &now,
    })?;

    if review_result == SubmitResult::Blocked {
        transition_to_interrupted(&tx, clock, input.project_key, &task_id, from, &unmet)?;
    }
    tx.commit()?;

    let mut outcome = ReviewOutcome {
        task_id,
        settlement_seq: row.seq,
        result: review_result,
        verdicts,
        unaligned,
        absorbed,
        derived_fix_task: None,
        diagnostics: None,
    };
    if review_result == SubmitResult::Blocked {
        derive_fix_card(conn, clock, input, &title, &mut outcome);
    }
    Ok(outcome)
}

/// 逐条结论校验与回执预演；对齐面与结算门共用同一对齐函数。
fn validate_verdicts(
    conn: &Connection,
    task_id: &str,
    definition: &[String],
    input: &ReviewInput<'_>,
) -> Result<Vec<ReviewVerdict>, TaskError> {
    let definition_refs: Vec<&str> = definition.iter().map(String::as_str).collect();
    let mut source_by_key: HashMap<String, ReviewMatched> = HashMap::new();
    for criterion in definition {
        let key = normalize_criterion(criterion);
        if !key.is_empty() {
            source_by_key.insert(key, ReviewMatched::Definition);
        }
    }
    let history = SettlementRepo::new(conn).list_by_task(task_id)?;
    for row in &history {
        for criterion in settlement_criteria(&row.ac_results_json) {
            let key = normalize_criterion(&criterion);
            if !key.is_empty() {
                source_by_key
                    .entry(key)
                    .or_insert(ReviewMatched::Settlement);
            }
        }
    }

    let allow_prefix = !has_proper_prefix_pair(&definition_refs);
    let mut verdicts = Vec::with_capacity(input.results.len());
    for (index, item) in input.results.iter().enumerate() {
        if item.evidence.trim().is_empty() {
            return Err(TaskError::ToolArgsInvalid {
                detail: "each review result needs non-blank evidence".to_owned(),
            });
        }
        let key = normalize_criterion(item.criterion);
        if key.is_empty() {
            return Err(TaskError::ToolArgsInvalid {
                detail: "each review result needs a non-blank criterion".to_owned(),
            });
        }
        let matched = *source_by_key.get(&key).ok_or_else(|| {
            let available = definition
                .iter()
                .enumerate()
                .map(|(i, c)| format!("[{}] {c}", i + 1))
                .collect::<Vec<_>>()
                .join(" | ");
            TaskError::AcCriteriaMismatch {
                detail: format!(
                    "criterion '{}' matches neither a task definition criterion nor any \
                     historical settlement item; available definition criteria: {available}",
                    item.criterion
                ),
            }
        })?;
        let mut sources = Vec::with_capacity(item.sources.len());
        for source in item.sources {
            if normalize_criterion(source).is_empty() {
                return Err(TaskError::ToolArgsInvalid {
                    detail: "sources must be non-blank settlement item texts".to_owned(),
                });
            }
            sources.push((*source).to_owned());
        }
        let aligned_to =
            align_settled_criterion(item.criterion, &definition_refs, index, allow_prefix)
                .map(|idx| definition[idx].clone());
        let alignment = aligned_to.as_ref().map(|aligned| {
            if normalize_criterion(item.criterion) == normalize_criterion(aligned) {
                ReviewAlignment::Exact
            } else {
                ReviewAlignment::Prefix
            }
        });
        verdicts.push(ReviewVerdict {
            criterion: item.criterion.to_owned(),
            matched,
            met: item.met,
            evidence: item.evidence.to_owned(),
            aligned_to,
            alignment,
            sources,
        });
    }
    Ok(verdicts)
}

/// sources 覆盖闸：每个 source 须逐字引自最新结算行（排序锚末位），该行与定义侧
/// 不可对齐的各项必须被全部 sources 的并集覆盖，未覆盖即拒并列出。返回 absorbed 面。
fn enforce_sources_coverage(
    conn: &Connection,
    task_id: &str,
    definition: &[String],
    input: &ReviewInput<'_>,
) -> Result<Vec<String>, TaskError> {
    let definition_refs: Vec<&str> = definition.iter().map(String::as_str).collect();
    let allow_prefix = !has_proper_prefix_pair(&definition_refs);
    let history = SettlementRepo::new(conn).list_by_task(task_id)?;
    let latest_items = match history.last() {
        Some(row) => settlement_criteria(&row.ac_results_json),
        None => Vec::new(),
    };
    let unalignable: Vec<String> = latest_items
        .iter()
        .enumerate()
        .filter(|(index, criterion)| {
            align_settled_criterion(criterion, &definition_refs, *index, allow_prefix).is_none()
        })
        .map(|(_, criterion)| criterion.clone())
        .collect();
    let settlement_texts: HashSet<String> = latest_items
        .iter()
        .map(|criterion| normalize_criterion(criterion))
        .collect();
    let mut absorbed_keys = HashSet::new();
    for item in input.results {
        for source in item.sources {
            let key = normalize_criterion(source);
            if !settlement_texts.contains(&key) {
                return Err(TaskError::ToolArgsInvalid {
                    detail: format!(
                        "source '{source}' is not a settlement item of this task's latest \
                         settlement — sources must quote the absorbed worker settlement item \
                         text verbatim"
                    ),
                });
            }
            absorbed_keys.insert(key);
        }
    }
    let uncovered: Vec<String> = unalignable
        .iter()
        .filter(|criterion| !absorbed_keys.contains(&normalize_criterion(criterion)))
        .cloned()
        .collect();
    if !uncovered.is_empty() {
        return Err(TaskError::EvidenceTierNotInArtifacts { paths: uncovered });
    }
    Ok(unalignable)
}

/// 历史结算行的判据原文快照：只收字符串 criterion 条目，非法 JSON 视为空。
fn settlement_criteria(ac_results_json: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(ac_results_json) else {
        return Vec::new();
    };
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            item.get("criterion")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

fn verdicts_ac_json(verdicts: &[ReviewVerdict]) -> String {
    serde_json::Value::Array(
        verdicts
            .iter()
            .map(|verdict| {
                json!({
                    "criterion": verdict.criterion,
                    "met": verdict.met,
                    "evidence": verdict.evidence,
                })
            })
            .collect(),
    )
    .to_string()
}

fn review_evidence_json(result: SubmitResult, input: &ReviewInput<'_>, unmet: &[&str]) -> String {
    let payload = match (input.note, result) {
        (Some(note), _) => note.to_owned(),
        (None, SubmitResult::Success) => format!("复核 {} 条结论全部达成", input.results.len()),
        (None, SubmitResult::Blocked) => format!("复核未达成：{}", unmet.join("；")),
    };
    match result {
        SubmitResult::Success => json!({ "source": "review", "summary": payload }),
        SubmitResult::Blocked => json!({ "source": "review", "reason": payload }),
    }
    .to_string()
}

/// 回执的 unaligned 面：定义侧判据里未被任何结论对齐到的项。
fn unaligned_definition_criteria(definition: &[String], verdicts: &[ReviewVerdict]) -> Vec<String> {
    let aligned_keys: HashSet<String> = verdicts
        .iter()
        .filter_map(|verdict| verdict.aligned_to.as_ref())
        .map(|aligned| normalize_criterion(aligned))
        .collect();
    definition
        .iter()
        .filter(|criterion| !aligned_keys.contains(&normalize_criterion(criterion)))
        .cloned()
        .collect()
}

/// 复核未达成时终态任务转已中断（程序面边 + `reviewTaskAc` 动作双键校验）；其余状态不动。
fn transition_to_interrupted(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    task_id: &str,
    from: TaskStatus,
    unmet: &[&str],
) -> Result<(), TaskError> {
    if !matches!(
        from,
        TaskStatus::Completed | TaskStatus::Skipped | TaskStatus::Rejected
    ) {
        return Ok(());
    }
    if !machines()
        .program()
        .can_transition(from, TaskStatus::Interrupted)
    {
        return Err(TaskError::InvalidTransition {
            from: from.as_str().to_owned(),
            to: TaskStatus::Interrupted.as_str().to_owned(),
            face: "program",
        });
    }
    if !machines().is_action_allowed(from, TaskStatus::Interrupted, TaskAction::ReviewTaskAc) {
        return Err(TaskError::ActionNotAllowed {
            action: TaskAction::ReviewTaskAc.as_str().to_owned(),
            from: from.as_str().to_owned(),
            to: TaskStatus::Interrupted.as_str().to_owned(),
        });
    }
    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);
    TaskRepo::new(conn).set_status(project_key, task_id, TaskStatus::Interrupted.as_str(), &now)?;
    TaskRecordRepo::new(conn, clock).append(&AuditAppend {
        task_id,
        verb: "transition",
        from_status: Some(from.as_str()),
        to_status: Some(TaskStatus::Interrupted.as_str()),
        note: Some(&format!("AC 复核未达成：{}", unmet.join("；"))),
        payload_json: None,
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::Core,
        session_id: None,
    })
}

/// 修复卡派生（复用修复链 block_source 径，占链深）；派生失败 fail-soft——诊断写回执。
fn derive_fix_card(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ReviewInput<'_>,
    title: &str,
    outcome: &mut ReviewOutcome,
) {
    let unmet: Vec<&str> = outcome
        .verdicts
        .iter()
        .filter(|verdict| !verdict.met)
        .map(|verdict| verdict.criterion.as_str())
        .collect();
    let unmet_json = serde_json::to_string(&unmet).unwrap_or_else(|_| "[]".to_owned());
    let brief = compose_fix_brief(input);
    match add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: input.project_key,
            slug: input.slug,
            title: &format!("Fix: {title}"),
            brief: Some(&brief),
            acceptance_criteria_json: Some(&unmet_json),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: Some(input.local_id),
            block_source: true,
        },
    ) {
        Ok(fix) => {
            outcome.derived_fix_task = Some(DerivedFixTask {
                task_id: fix.task_id,
                slug: fix.slug,
                local_id: fix.local_id,
            });
        }
        Err(error) => {
            outcome.diagnostics = Some(format!("{}: {error}", error.code()));
        }
    }
}

fn compose_fix_brief(input: &ReviewInput<'_>) -> String {
    let mut lines = vec![format!(
        "任务 {}/{}/{} 经主会话 AC 复核未达成，派生修复卡（修复完成源任务自动恢复并重派）。",
        input.project_key, input.slug, input.local_id
    )];
    for verdict in input.results.iter().filter(|verdict| !verdict.met) {
        lines.push(format!(
            "- 未达成判据：{}\n  复核证据：{}",
            verdict.criterion, verdict.evidence
        ));
    }
    if let Some(note) = input.note {
        lines.push(format!("复核备注：{note}"));
    }
    lines.join("\n")
}

fn parse_status(value: &str) -> Result<TaskStatus, TaskError> {
    TaskStatus::all()
        .into_iter()
        .find(|status| status.as_str() == value)
        .ok_or_else(|| TaskError::InvalidStoredStatus(value.to_owned()))
}
