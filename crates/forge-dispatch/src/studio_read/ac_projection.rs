//! AC 投影单源：spec 判据 → 命中任务 → 最新结算达标（口径同 linkage `project_criterion`：
//! 全部命中任务最新结算 success 且对应项 met 才达标）。对齐语义复用 task 内核
//! `align_settled_criterion`；批量装配、常量条数查询，命中判定在内存完成。

use std::collections::HashMap;

use forge_task::submit::{align_settled_criterion, has_proper_prefix_pair};
use rusqlite::{Connection, params_from_iter};

use crate::studio_read::types::{AcTaskRef, ReadError};
use crate::studio_read::{invalid_value, sql_placeholders};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpecAcTotals {
    pub met: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcState {
    pub id: String,
    pub criterion: String,
    pub met: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalAcs {
    pub goal_id: String,
    pub title: String,
    pub acs: Vec<AcState>,
}

#[derive(Debug, Clone, Default)]
pub struct SpecAcState {
    pub totals: SpecAcTotals,
    pub acs: Vec<AcState>,
    pub tasks: Vec<ContainerTask>,
}

#[derive(Debug, Clone, Default)]
pub struct ContainerTask {
    pub id: String,
    pub local_id: String,
    pub title: String,
    pub expert: String,
    pub status: String,
    pub criteria: Vec<String>,
    pub settlement: Option<LatestSettlement>,
}

#[derive(Debug, Clone)]
pub struct LatestSettlement {
    pub seq: u64,
    pub result: String,
    pub commit_hash: Option<String>,
    pub evidence_json: Option<String>,
    pub ac_results: Vec<(String, bool)>,
    pub ac_evidences: Vec<Option<String>>,
}

#[derive(Debug, serde::Deserialize)]
struct AcResultItem {
    criterion: String,
    met: bool,
    #[serde(default)]
    evidence: Option<String>,
}

/// 容器任务批量装载：`(project_key, slug IN (…))` 一条 SQL，按 slug 分组、组内 local_id 序。
pub(crate) fn load_tasks_for_slugs(
    conn: &Connection,
    project_key: &str,
    slugs: &[String],
) -> Result<HashMap<String, Vec<ContainerTask>>, ReadError> {
    let mut by_slug: HashMap<String, Vec<ContainerTask>> = HashMap::new();
    if slugs.is_empty() {
        return Ok(by_slug);
    }
    let sql = format!(
        "SELECT slug, id, local_id, title, IFNULL(expert, ''), task_status, IFNULL(ac_json, '[]')
         FROM task_tasks WHERE project_key = ?1 AND slug IN ({})
         ORDER BY slug, local_id",
        sql_placeholders(slugs.len()),
    );
    let mut statement = conn.prepare(&sql)?;
    let mut bind: Vec<&dyn rusqlite::ToSql> = vec![&project_key];
    bind.extend(slugs.iter().map(|slug| slug as &dyn rusqlite::ToSql));
    let rows = statement
        .query_map(bind.as_slice(), |row| {
            let slug: String = row.get(0)?;
            Ok((slug, raw_task(row)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut raw_by_slug: Vec<(String, RawTask)> = rows;
    attach_settlements(conn, &mut raw_by_slug)?;
    for (slug, raw) in raw_by_slug {
        by_slug.entry(slug).or_default().push(raw.into_task());
    }
    Ok(by_slug)
}

struct RawTask {
    id: String,
    local_id: String,
    title: String,
    expert: String,
    status: String,
    criteria_json: String,
    settlement: Option<LatestSettlement>,
}

fn raw_task(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawTask> {
    Ok(RawTask {
        id: row.get(1)?,
        local_id: row.get(2)?,
        title: row.get(3)?,
        expert: row.get(4)?,
        status: row.get(5)?,
        criteria_json: row.get(6)?,
        settlement: None,
    })
}

impl RawTask {
    fn into_task(self) -> ContainerTask {
        let criteria: Vec<String> = serde_json::from_str(&self.criteria_json).unwrap_or_default();
        ContainerTask {
            id: self.id,
            local_id: self.local_id,
            title: self.title,
            expert: self.expert,
            status: self.status,
            criteria,
            settlement: self.settlement,
        }
    }
}

/// 每任务最新结算：`(task_id, MAX(seq))` 单条 SQL（MAX 走 `uq_task_settle_seq` 索引），
/// 禁逐行相关子查询。结算行读坏即显式报错（与 linkage 同口径）。
fn attach_settlements(conn: &Connection, tasks: &mut [(String, RawTask)]) -> Result<(), ReadError> {
    let task_ids: Vec<String> = tasks.iter().map(|(_, task)| task.id.clone()).collect();
    let mut settlements = latest_settlements(conn, &task_ids)?;
    for (_, task) in tasks.iter_mut() {
        task.settlement = settlements.remove(&task.id);
    }
    Ok(())
}

pub(crate) fn latest_settlements(
    conn: &Connection,
    task_ids: &[String],
) -> Result<HashMap<String, LatestSettlement>, ReadError> {
    if task_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT s.task_id, s.seq, s.result, s.commit_hash, s.evidence_json, s.ac_results_json
         FROM task_settlements s
         JOIN (SELECT task_id, MAX(seq) AS seq FROM task_settlements
               WHERE task_id IN ({ids}) GROUP BY task_id) m
           ON m.task_id = s.task_id AND m.seq = s.seq",
        ids = sql_placeholders(task_ids.len()),
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement
        .query_map(params_from_iter(task_ids), |row| {
            Ok((
                row.get::<_, String>(0)?,
                (
                    u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, String>(5)?,
                ),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut map: HashMap<String, LatestSettlement> = rows
        .into_iter()
        .map(
            |(task_id, (seq, result, commit_hash, evidence_json, ac_results_json))| {
                let (ac_results, ac_evidences) = parse_ac_results(&ac_results_json)?;
                Ok((
                    task_id,
                    LatestSettlement {
                        seq,
                        result,
                        commit_hash,
                        evidence_json,
                        ac_results,
                        ac_evidences,
                    },
                ))
            },
        )
        .collect::<Result<_, ReadError>>()?;

    let review_ids: Vec<String> = map
        .iter()
        .filter(|(_, s)| s.result == "success" && is_review_settlement(s.evidence_json.as_deref()))
        .map(|(task_id, _)| task_id.clone())
        .collect();
    if !review_ids.is_empty() {
        for (task_id, (commit_hash, evidence_json)) in latest_worker_deliveries(conn, &review_ids)?
        {
            if let Some(latest) = map.get_mut(&task_id) {
                if latest.commit_hash.as_deref().is_none_or(str::is_empty) {
                    latest.commit_hash = commit_hash;
                }
                if evidence_json.is_some() {
                    latest.evidence_json = evidence_json;
                }
            }
        }
    }
    Ok(map)
}

fn is_review_settlement(evidence_json: Option<&str>) -> bool {
    let Some(raw) = evidence_json else {
        return false;
    };
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|value| value.get("source")?.as_str().map(|s| s == "review"))
        .unwrap_or(false)
}

type WorkerDelivery = (Option<String>, Option<String>);

fn latest_worker_deliveries(
    conn: &Connection,
    task_ids: &[String],
) -> Result<HashMap<String, WorkerDelivery>, ReadError> {
    let sql = format!(
        "SELECT s.task_id, s.commit_hash, s.evidence_json
         FROM task_settlements s
         JOIN (
             SELECT task_id, MAX(seq) AS seq
             FROM task_settlements
             WHERE task_id IN ({ids})
               AND result = 'success'
               AND COALESCE(json_extract(evidence_json, '$.source'), '') != 'review'
             GROUP BY task_id
         ) m ON m.task_id = s.task_id AND m.seq = s.seq",
        ids = sql_placeholders(task_ids.len()),
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement
        .query_map(params_from_iter(task_ids), |row| {
            Ok((
                row.get::<_, String>(0)?,
                (
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().collect())
}

type ParsedAcResults = (Vec<(String, bool)>, Vec<Option<String>>);

fn parse_ac_results(json: &str) -> Result<ParsedAcResults, ReadError> {
    serde_json::from_str::<Vec<AcResultItem>>(json)
        .map(|items| {
            let mut results = Vec::with_capacity(items.len());
            let mut evidences = Vec::with_capacity(items.len());
            for item in items {
                results.push((item.criterion, item.met));
                evidences.push(item.evidence);
            }
            (results, evidences)
        })
        .map_err(|_| invalid_value("task_settlements.ac_results_json", json))
}

/// goal → AC 清单（批量）：`(spec_id, goal sort_key, ac sort_key)` 固定呈现序。
pub(crate) fn goals_with_acs(
    conn: &Connection,
    spec_ids: &[String],
) -> Result<HashMap<String, Vec<GoalAcs>>, ReadError> {
    if spec_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT g.spec_id, g.id, g.title, a.id, a.criterion
         FROM spec_goals g JOIN spec_acs a ON a.goal_id = g.id
         WHERE g.spec_id IN ({})
         ORDER BY g.spec_id, g.sort_key, a.sort_key",
        sql_placeholders(spec_ids.len()),
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement
        .query_map(params_from_iter(spec_ids), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut by_spec: HashMap<String, Vec<GoalAcs>> = HashMap::new();
    for (spec_id, goal_id, goal_title, ac_id, criterion) in rows {
        let goals = by_spec.entry(spec_id).or_default();
        match goals.last_mut() {
            Some(goal) if goal.goal_id == goal_id => {
                goal.acs.push(AcState {
                    id: ac_id,
                    criterion,
                    met: false,
                });
            }
            _ => goals.push(GoalAcs {
                goal_id,
                title: goal_title,
                acs: vec![AcState {
                    id: ac_id,
                    criterion,
                    met: false,
                }],
            }),
        }
    }
    Ok(by_spec)
}

/// AC 状态三态聚合（纯函数单源）：命中任务全部最新结算 success 且对应项 met（含未受阻）
/// 才达标；命中非空但任一未达为未达标；零命中为无任务数据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcAggregate {
    Met,
    Unmet,
    NoTaskData,
}

pub(crate) fn aggregate(tasks: &[ContainerTask], criterion: &str) -> AcAggregate {
    let mut matched = false;
    for task in tasks {
        let Some(index) = aligned_index(task, criterion) else {
            continue;
        };
        matched = true;
        if !task_index_settled_met(task, index) {
            return AcAggregate::Unmet;
        }
    }
    if matched {
        AcAggregate::Met
    } else {
        AcAggregate::NoTaskData
    }
}

fn aligned_index(task: &ContainerTask, criterion: &str) -> Option<usize> {
    let definition: Vec<&str> = task.criteria.iter().map(String::as_str).collect();
    let allow_prefix = !has_proper_prefix_pair(&definition);
    align_settled_criterion(criterion, &definition, 0, allow_prefix)
}

fn task_index_settled_met(task: &ContainerTask, index: usize) -> bool {
    task.status != "blocked"
        && task
            .settlement
            .as_ref()
            .filter(|settlement| settlement.result == "success")
            .and_then(|settlement| settlement.ac_results.get(index).map(|(_, met)| *met))
            .unwrap_or(false)
}

/// 判据达标判定：`aggregate` 的布尔投影（三态单源，达标 = Met）。
pub(crate) fn criterion_met(tasks: &[ContainerTask], criterion: &str) -> bool {
    aggregate(tasks, criterion) == AcAggregate::Met
}

pub(crate) fn spec_ac_state_from_tasks(
    tasks: Vec<ContainerTask>,
    goals: &[GoalAcs],
) -> SpecAcState {
    let mut acs = Vec::new();
    for goal in goals {
        for ac in &goal.acs {
            let mut state = ac.clone();
            state.met = criterion_met(&tasks, &ac.criterion);
            acs.push(state);
        }
    }
    let totals = SpecAcTotals {
        met: u64::try_from(acs.iter().filter(|ac| ac.met).count()).unwrap_or(0),
        total: u64::try_from(acs.len()).unwrap_or(0),
    };
    SpecAcState { totals, acs, tasks }
}

pub(crate) fn spec_ac_totals_batch(
    conn: &Connection,
    project_key: &str,
    specs: &[(String, String)],
) -> Result<HashMap<String, SpecAcTotals>, ReadError> {
    if specs.is_empty() {
        return Ok(HashMap::new());
    }
    let spec_ids: Vec<String> = specs.iter().map(|(id, _)| id.clone()).collect();
    let slugs: Vec<String> = specs.iter().map(|(_, slug)| slug.clone()).collect();
    let goals_by_spec = goals_with_acs(conn, &spec_ids)?;
    let mut tasks_by_slug = load_tasks_for_slugs(conn, project_key, &slugs)?;
    let mut totals = HashMap::with_capacity(specs.len());
    for (spec_id, slug) in specs {
        let goals = goals_by_spec.get(spec_id).map_or(&[][..], Vec::as_slice);
        let tasks = tasks_by_slug.remove(slug).unwrap_or_default();
        let state = spec_ac_state_from_tasks(tasks, goals);
        totals.insert(spec_id.clone(), state.totals);
    }
    Ok(totals)
}

pub(crate) fn ac_evidence_projection(
    tasks: &[ContainerTask],
    criterion: &str,
) -> (AcAggregate, Vec<AcTaskRef>) {
    let mut matched = false;
    let mut all_met = true;
    let mut refs = Vec::new();
    for task in tasks {
        let Some(index) = aligned_index(task, criterion) else {
            continue;
        };
        matched = true;
        if all_met && !task_index_settled_met(task, index) {
            all_met = false;
        }
        let settlement = task.settlement.as_ref();
        refs.push(AcTaskRef {
            task_id: task.id.clone(),
            commit: settlement.and_then(|settlement| settlement.commit_hash.clone()),
            gate: settlement
                .and_then(|settlement| gate_summary(settlement.evidence_json.as_deref())),
            artifacts: settlement.map_or(Vec::new(), |settlement| {
                artifacts_of(settlement.evidence_json.as_deref())
            }),
            debt: settlement.and_then(|settlement| debt_of(settlement.evidence_json.as_deref())),
            evidence: settlement
                .and_then(|settlement| settlement.ac_evidences.get(index).cloned().flatten()),
            settlement_seq: settlement.map_or(0, |settlement| settlement.seq),
        });
    }
    let aggregate = if !matched {
        AcAggregate::NoTaskData
    } else if all_met {
        AcAggregate::Met
    } else {
        AcAggregate::Unmet
    };
    (aggregate, refs)
}

pub(crate) fn standalone_evidence_projection(
    tasks: &[ContainerTask],
    matched_task_ids: &std::collections::HashSet<String>,
) -> Vec<AcTaskRef> {
    tasks
        .iter()
        .filter(|task| !matched_task_ids.contains(&task.id))
        .filter_map(|task| {
            let settlement = task.settlement.as_ref()?;
            let artifacts = artifacts_of(settlement.evidence_json.as_deref());
            let debt = debt_of(settlement.evidence_json.as_deref());
            let has_non_source = artifacts.iter().any(|path| has_evidence_extension(path));
            if !has_non_source && debt.is_none() {
                return None;
            }
            Some(AcTaskRef {
                task_id: task.id.clone(),
                commit: settlement.commit_hash.clone(),
                gate: gate_summary(settlement.evidence_json.as_deref()),
                artifacts,
                debt,
                evidence: settlement.ac_evidences.iter().flatten().next().cloned(),
                settlement_seq: settlement.seq,
            })
        })
        .collect()
}

fn has_evidence_extension(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "mp4" | "webm" | "mov" | "log" | "md"
            )
        })
}

/// AC 证据行：命中任务一条 ref（commit / gate / artifacts / debt 只来自最新
/// settlement——未结算命中 ref 证据字段为空，但 ref 在场，AC 连线画到所有命中任务）。
#[cfg(test)]
pub(crate) fn ac_refs(tasks: &[ContainerTask], criterion: &str) -> Vec<AcTaskRef> {
    ac_evidence_projection(tasks, criterion).1
}

/// 容器任务对某判据的对齐判定（roadmap / milestone 目标 AC 的 spec 集合判定用）。
pub(crate) fn task_aligns(task: &ContainerTask, criterion: &str) -> bool {
    aligned_index(task, criterion).is_some()
}

/// 目标 AC 与 spec 判据的对齐判定（双向各验一次，语义同结算门）。
pub(crate) fn criterion_aligns(criterion: &str, target: &str) -> bool {
    align_settled_criterion(criterion, &[target], 0, true).is_some()
        || align_settled_criterion(target, &[criterion], 0, true).is_some()
}

/// 承载某目标 AC 的 spec 子集：spec 内存在对齐判据即入选。
pub(crate) fn aligned_specs(
    states: &HashMap<String, SpecAcState>,
    spec_slugs: &[String],
    criterion: &str,
) -> Vec<String> {
    spec_slugs
        .iter()
        .filter(|slug| {
            states.get(*slug).is_some_and(|state| {
                state
                    .acs
                    .iter()
                    .any(|ac| criterion_aligns(&ac.criterion, criterion))
            })
        })
        .cloned()
        .collect()
}

/// 目标 AC 现态：对齐 spec 判据集全 met 且命中非空才达标。
pub(crate) fn objective_met(
    states: &HashMap<String, SpecAcState>,
    spec_slugs: &[String],
    criterion: &str,
) -> bool {
    let aligned = aligned_specs(states, spec_slugs, criterion);
    !aligned.is_empty()
        && aligned.iter().all(|slug| {
            states.get(slug).is_some_and(|state| {
                state
                    .acs
                    .iter()
                    .filter(|ac| criterion_aligns(&ac.criterion, criterion))
                    .all(|ac| ac.met)
            })
        })
}

/// 任务对齐的 spec AC id 集（TaskXray.ac_ids 投影）。
pub(crate) fn task_aligned_ac_ids(spec_acs: &[AcState], task: &ContainerTask) -> Vec<String> {
    spec_acs
        .iter()
        .filter(|ac| task_aligns(task, &ac.criterion))
        .map(|ac| ac.id.clone())
        .collect()
}

pub(crate) fn debt_of(evidence_json: Option<&str>) -> Option<String> {
    let json = evidence_json?;
    serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|value| {
            value
                .pointer("/fields/evidenceDebt/suite")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
}

fn gate_summary(evidence_json: Option<&str>) -> Option<String> {
    let json = evidence_json?;
    let gates = serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|value| {
            value
                .get("gates")
                .and_then(serde_json::Value::as_object)
                .cloned()
        })?;
    let summary = ["compile", "fmt", "lint", "test"]
        .into_iter()
        .filter_map(|name| {
            gates
                .get(name)
                .and_then(serde_json::Value::as_bool)
                .map(|passed| format!("{name}:{}", i32::from(passed)))
        })
        .collect::<Vec<_>>()
        .join(" ");
    (!summary.is_empty()).then_some(summary)
}

fn artifacts_of(evidence_json: Option<&str>) -> Vec<String> {
    let Some(value) =
        evidence_json.and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok())
    else {
        return Vec::new();
    };
    value
        .pointer("/fields/runtimeEvidence/artifacts")
        .and_then(serde_json::Value::as_array)
        .map_or_else(Vec::new, |items| {
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evidence(gates: Option<&str>, artifacts: &[&str], debt: Option<&str>) -> String {
        let mut value = serde_json::Map::new();
        if let Some(gates) = gates {
            let mut map = serde_json::Map::new();
            map.insert("compile".into(), serde_json::json!(true));
            for name in gates.split(',') {
                map.insert(name.to_owned(), serde_json::json!(true));
            }
            value.insert("gates".into(), serde_json::Value::Object(map));
        }
        if !artifacts.is_empty() || debt.is_some() {
            let mut fields = serde_json::Map::new();
            if !artifacts.is_empty() {
                fields.insert(
                    "runtimeEvidence".into(),
                    serde_json::json!({ "artifacts": artifacts }),
                );
            }
            if let Some(suite) = debt {
                fields.insert("evidenceDebt".into(), serde_json::json!({ "suite": suite }));
            }
            value.insert("fields".into(), serde_json::Value::Object(fields));
        }
        serde_json::Value::Object(value).to_string()
    }

    #[test]
    fn gate_summary_joins_known_gates_in_order() {
        let json = evidence(Some("test"), &[], None);
        assert_eq!(
            gate_summary(Some(&json)).as_deref(),
            Some("compile:1 test:1")
        );
        assert_eq!(gate_summary(Some("not-json")), None);
        assert_eq!(gate_summary(None), None);
    }

    #[test]
    fn artifacts_and_debt_read_from_fields_pointer() {
        let json = evidence(None, &["a.png"], Some("e2e"));
        assert_eq!(artifacts_of(Some(&json)), ["a.png"]);
        assert_eq!(debt_of(Some(&json)).as_deref(), Some("e2e"));
        assert_eq!(artifacts_of(Some("not-json")), Vec::<String>::new());
        assert_eq!(debt_of(None), None);
    }

    #[test]
    fn malformed_ac_results_fail_explicitly() {
        let error = parse_ac_results("not-json").expect_err("malformed ac_results");
        assert!(matches!(error, ReadError::InvalidField { .. }));
        let (items, evidences) =
            parse_ac_results(r#"[{"criterion":"c","met":true,"evidence":"cargo test ok"}]"#)
                .expect("valid");
        assert_eq!(items, vec![("c".to_owned(), true)]);
        assert_eq!(evidences, vec![Some("cargo test ok".to_owned())]);
    }

    fn task_with(
        criteria: &[&str],
        status: &str,
        settlement: Option<LatestSettlement>,
    ) -> ContainerTask {
        ContainerTask {
            id: "t".to_owned(),
            local_id: "1.1".to_owned(),
            title: "任务".to_owned(),
            expert: String::new(),
            status: status.to_owned(),
            criteria: criteria.iter().map(|text| (*text).to_owned()).collect(),
            settlement,
        }
    }

    fn settlement(met: bool) -> LatestSettlement {
        LatestSettlement {
            seq: 1,
            result: "success".to_owned(),
            commit_hash: None,
            evidence_json: None,
            ac_results: vec![("判据".to_owned(), met)],
            ac_evidences: vec![None],
        }
    }

    #[test]
    fn criterion_needs_every_matched_task_met_and_unblocked() {
        let met_task = task_with(&["判据"], "completed", Some(settlement(true)));
        let unmet_task = task_with(&["判据"], "completed", Some(settlement(false)));
        let pending_task = task_with(&["判据"], "in_progress", None);
        let blocked_task = task_with(&["判据"], "blocked", Some(settlement(true)));

        assert!(criterion_met(std::slice::from_ref(&met_task), "判据"));
        assert!(!criterion_met(&[met_task, unmet_task], "判据"));
        assert!(!criterion_met(&[pending_task], "判据"));
        assert!(!criterion_met(&[blocked_task], "判据"));
        assert!(!criterion_met(&[], "判据"));
    }

    #[test]
    fn latest_settlement_wins_over_earlier_met() {
        let mut task = task_with(&["判据"], "completed", Some(settlement(true)));
        assert!(criterion_met(std::slice::from_ref(&task), "判据"));
        task.settlement = Some(settlement(false));
        assert!(!criterion_met(std::slice::from_ref(&task), "判据"));
    }

    fn settlement_of(seq: u64, result: &str, met: bool) -> LatestSettlement {
        LatestSettlement {
            seq,
            result: result.to_owned(),
            commit_hash: None,
            evidence_json: None,
            ac_results: vec![("判据".to_owned(), met)],
            ac_evidences: vec![None],
        }
    }

    #[test]
    fn ac_refs_passes_through_per_ac_evidence() {
        let task = task_with(
            &["判据一", "判据二"],
            "completed",
            Some(LatestSettlement {
                seq: 1,
                result: "success".to_owned(),
                commit_hash: None,
                evidence_json: None,
                ac_results: vec![("判据一".to_owned(), true), ("判据二".to_owned(), true)],
                ac_evidences: vec![Some("proof-1".to_owned()), None],
            }),
        );
        let refs_one = ac_refs(std::slice::from_ref(&task), "判据一");
        assert_eq!(refs_one.len(), 1);
        assert_eq!(refs_one[0].evidence.as_deref(), Some("proof-1"));
        let refs_two = ac_refs(std::slice::from_ref(&task), "判据二");
        assert_eq!(refs_two.len(), 1);
        assert_eq!(refs_two[0].evidence, None);
    }

    #[test]
    fn aggregate_all_success_and_met_is_met() {
        let tasks = vec![
            task_with(&["判据"], "completed", Some(settlement(true))),
            task_with(&["判据"], "completed", Some(settlement(true))),
        ];
        assert_eq!(aggregate(&tasks, "判据"), AcAggregate::Met);
    }

    #[test]
    fn aggregate_any_failed_or_unmet_settlement_is_unmet() {
        let failed = task_with(
            &["判据"],
            "completed",
            Some(settlement_of(2, "blocked", true)),
        );
        let unmet = task_with(&["判据"], "completed", Some(settlement(false)));
        let no_settlement = task_with(&["判据"], "in_progress", None);
        assert_eq!(aggregate(&[failed], "判据"), AcAggregate::Unmet);
        assert_eq!(aggregate(&[unmet], "判据"), AcAggregate::Unmet);
        assert_eq!(aggregate(&[no_settlement], "判据"), AcAggregate::Unmet);
    }

    #[test]
    fn aggregate_zero_matched_tasks_is_no_task_data() {
        let unrelated = task_with(&["别的判据"], "completed", Some(settlement(true)));
        assert_eq!(aggregate(&[], "判据"), AcAggregate::NoTaskData);
        assert_eq!(aggregate(&[unrelated], "判据"), AcAggregate::NoTaskData);
    }

    #[test]
    fn aggregate_uses_latest_settlement_only() {
        let task = task_with(
            &["判据"],
            "completed",
            Some(settlement_of(2, "blocked", true)),
        );
        assert_eq!(
            aggregate(std::slice::from_ref(&task), "判据"),
            AcAggregate::Unmet
        );
    }

    #[test]
    fn latest_settlements_merges_worker_commit_and_evidence_under_review_row() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        conn.execute_batch(
            "CREATE TABLE task_settlements (
                id TEXT PRIMARY KEY,
                task_id TEXT NOT NULL,
                seq INTEGER NOT NULL,
                result TEXT NOT NULL,
                ac_results_json TEXT NOT NULL,
                commit_hash TEXT,
                evidence_json TEXT,
                created_at TEXT NOT NULL
            );",
        )
        .expect("create table");
        let worker_evidence = evidence(Some("fmt,lint,test"), &["shots/001.png"], None);
        conn.execute(
            "INSERT INTO task_settlements VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                "s1",
                "t1",
                1,
                "success",
                r#"[{"criterion":"判据一","met":true,"evidence":"worker proof"}]"#,
                "9e09c97f6a91e5d1f3d6ea9bf6999e02c872975b",
                worker_evidence,
                "2026-12-28T11:37:49.843Z"
            ],
        )
        .expect("insert worker settlement");
        conn.execute(
            "INSERT INTO task_settlements VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                "s2",
                "t1",
                2,
                "success",
                r#"[{"criterion":"判据一","met":true,"evidence":"review proof"}]"#,
                Option::<String>::None,
                r#"{"source":"review","summary":"复核 1 条结论全部达成"}"#,
                "2026-12-28T12:00:00.000Z"
            ],
        )
        .expect("insert review settlement");

        let settlements = latest_settlements(&conn, &["t1".to_owned()]).expect("query");
        let latest = settlements.get("t1").expect("t1 settlement");
        assert_eq!(latest.seq, 2);
        assert_eq!(
            latest.commit_hash.as_deref(),
            Some("9e09c97f6a91e5d1f3d6ea9bf6999e02c872975b")
        );

        let task = task_with(&["判据一"], "completed", Some(latest.clone()));
        let refs = ac_refs(&[task], "判据一");
        assert_eq!(refs.len(), 1);
        assert_eq!(
            refs[0].commit.as_deref(),
            Some("9e09c97f6a91e5d1f3d6ea9bf6999e02c872975b")
        );
        assert_eq!(
            refs[0].gate.as_deref(),
            Some("compile:1 fmt:1 lint:1 test:1")
        );
        assert_eq!(refs[0].artifacts, vec!["shots/001.png".to_owned()]);
        assert_eq!(refs[0].evidence.as_deref(), Some("review proof"));
    }
}
