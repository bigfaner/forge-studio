//! 结算判据同序对齐：语义对齐 dsh-forge `plugins/task-loop/host/domain/tasks/ac-match.ts`（钉在 dsh-forge@91a4736d）。
//! 归一化两步（trim + 全半角折叠，折叠后再 trim）后相等即对齐；否则互为前缀且短边 ≥ 长边归一化后长度的六成（含等于）。
//! 结算门按裁决收紧为「同条数同序」逐条对齐、条数不符与对齐不符即拒；定义侧判据集含真前缀对时整体只走相等对齐（任务级，照 dsh `hasProperPrefixPair`）。
//!
//! 结算主体（本文件下半部）语义对齐 dsh `submit.ts` + `settlement-repo.ts`（同钉住提交）：
//! 结果只有成功、受阻两种；成功 = 任务终态迁移 + 结算行 append + submit 轨迹行同一事务；
//! gate 四项同给同缺（裁决 16，不设门）；指向 bug 台账的受阻参数照收不校验、不持久化（裁决 17）。

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::{Map, Value, json};

use crate::audit::{AuditActor, AuditAppend, TaskRecordRepo};
use crate::errors::TaskError;
use crate::fixchain::RestoredTaskRef;
use crate::machines::{TaskAction, TaskStatus, machines, parse_status};
use crate::repos::{SettlementInsert, SettlementRepo, TaskRepo};

/// 短边 ≥ 长边的 60%（含等于），以整数五分之三表达，避免浮点误差。
const PREFIX_RATIO_NUMERATOR: usize = 3;
const PREFIX_RATIO_DENOMINATOR: usize = 5;

/// 判据归一化：① trim 去首尾空白；② 全半角折叠——FF01–FF5E 全角 ASCII 折半角、
/// U+3000 表意空格折半角空格——折叠后再次去首尾空白，内部空白不动。
#[must_use]
pub fn normalize_criterion(text: &str) -> String {
    let folded: String = text
        .trim()
        .chars()
        .map(|ch| match ch as u32 {
            code @ 0xff01..=0xff5e => char::from_u32(code - 0xfee0).unwrap_or(ch),
            0x3000 => ' ',
            _ => ch,
        })
        .collect();
    folded.trim().to_owned()
}

/// 定义侧判据集是否含互为前缀对（真前缀，长度不等且前缀成立）→ 整体只启用相等对齐。
#[must_use]
pub fn has_proper_prefix_pair(criteria: &[&str]) -> bool {
    let keys: Vec<String> = criteria.iter().map(|c| normalize_criterion(c)).collect();
    for (i, a) in keys.iter().enumerate() {
        for (j, b) in keys.iter().enumerate() {
            if i != j
                && a.len() != b.len()
                && (a.starts_with(b.as_str()) || b.starts_with(a.as_str()))
            {
                return true;
            }
        }
    }
    false
}

/// 单条提交判据 → 定义侧判据的下标对齐：相等优先于前缀；归一化后为空不可对齐；
/// `allow_prefix` 为否时只走相等对齐。
#[must_use]
pub fn align_settled_criterion(
    item: &str,
    definition_criteria: &[&str],
    item_index: usize,
    allow_prefix: bool,
) -> Option<usize> {
    let ni = normalize_criterion(item);
    if ni.is_empty() {
        return None;
    }
    let keys: Vec<String> = definition_criteria
        .iter()
        .map(|c| normalize_criterion(c))
        .collect();
    if let Some(eq) = keys.iter().position(|k| *k == ni) {
        return Some(eq);
    }
    if !allow_prefix {
        return None;
    }
    let prefix_len_of = |key: &str| -> usize {
        let (shorter, longer) = if ni.len() <= key.len() {
            (ni.as_str(), key)
        } else {
            (key, ni.as_str())
        };
        if longer.starts_with(shorter) && short_side_covers_sixty_percent(shorter, longer) {
            shorter.len()
        } else {
            0
        }
    };
    let mut best_idx = None;
    let mut best_len = 0;
    for (i, key) in keys.iter().enumerate() {
        let len = prefix_len_of(key);
        if len > best_len {
            best_len = len;
            best_idx = Some(i);
        }
    }
    let best_idx = best_idx?;
    let tie_idx = keys
        .get(item_index)
        .filter(|tie| prefix_len_of(tie) == best_len)
        .map(|_| item_index);
    Some(tie_idx.unwrap_or(best_idx))
}

fn short_side_covers_sixty_percent(shorter: &str, longer: &str) -> bool {
    shorter.len() * PREFIX_RATIO_DENOMINATOR >= longer.len() * PREFIX_RATIO_NUMERATOR
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitResult {
    Success,
    Blocked,
}

impl SubmitResult {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Blocked => "blocked",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettlementGates {
    pub compile: Option<bool>,
    pub fmt: Option<bool>,
    pub lint: Option<bool>,
    pub test: Option<bool>,
    pub coverage: Option<f64>,
}

/// 指向 bug 台账的受阻参数：照收不校验（kind 无词表门）、不持久化（裁决 17）。
#[derive(Debug)]
pub struct BlockedInfo<'a> {
    pub reason: &'a str,
    pub kind: Option<&'a str>,
    pub recurrence_of: Option<&'a str>,
}

/// 真机证据：产物路径列表 + 测试路径两组（测试路径是模块路径列表，须是产物路径的子集）。
#[derive(Debug)]
pub struct RuntimeEvidence<'a> {
    pub face: &'a str,
    pub artifacts: &'a [&'a str],
    pub integration: &'a [&'a str],
    pub unit: &'a [&'a str],
    pub note: Option<&'a str>,
}

/// 欠账申报：只对 ui / public-api 两档开放（开放面归结算门三，此处只承在场性）。
#[derive(Debug)]
pub struct EvidenceDebt<'a> {
    pub suite: &'a str,
    pub specs: &'a [&'a str],
    pub note: Option<&'a str>,
}

/// e2e 可观察的两档：真机证据或欠账申报任一在场即满足。
const E2E_TIERS: [&str; 2] = ["ui", "public-api"];

/// 分组改动文件：顶层清单（`files`）须等于分组并集减删除项（结算门四）。
#[derive(Debug)]
pub struct ChangedFiles<'a> {
    pub created: &'a [&'a str],
    pub modified: &'a [&'a str],
    pub removed: &'a [&'a str],
}

#[must_use]
pub fn is_e2e_journey_spec_path(spec: &str) -> bool {
    normalize_debt_spec_path(spec).ends_with(".spec.ts")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DebtCarrierKind {
    E2eJourneySpec,
    VisualWalkthroughScenario,
    SpecUiUsageDesign,
}

fn normalize_debt_spec_path(spec: &str) -> String {
    spec.trim().replace('\\', "/")
}

fn is_visual_walkthrough_scenario_path(normalized: &str) -> bool {
    let segments: Vec<&str> = normalized.split('/').collect();
    if segments.len() < 4 || segments.iter().any(|s| s.is_empty() || *s == "..") {
        return false;
    }
    let Some((file_name, dirs)) = segments.split_last() else {
        return false;
    };
    let has_valid_file = file_name
        .strip_suffix(".rs")
        .is_some_and(|stem| !stem.is_empty());
    has_valid_file && dirs.ends_with(&["tests", "visual", "scenarios"])
}

fn spec_ui_usage_design_slug(normalized: &str) -> Option<&str> {
    let segments: Vec<&str> = normalized.split('/').collect();
    match segments.as_slice() {
        [".forge", "specs", spec_slug, "design", "ui-usage.md"]
            if !spec_slug.is_empty() && *spec_slug != "." && *spec_slug != ".." =>
        {
            Some(spec_slug)
        }
        _ => None,
    }
}

fn classify_debt_carrier(normalized: &str) -> Option<DebtCarrierKind> {
    if normalized.ends_with(".spec.ts") {
        Some(DebtCarrierKind::E2eJourneySpec)
    } else if is_visual_walkthrough_scenario_path(normalized) {
        Some(DebtCarrierKind::VisualWalkthroughScenario)
    } else if spec_ui_usage_design_slug(normalized).is_some() {
        Some(DebtCarrierKind::SpecUiUsageDesign)
    } else {
        None
    }
}

fn debt_carrier_matches_slug(kind: DebtCarrierKind, normalized: &str, slug: &str) -> bool {
    match kind {
        DebtCarrierKind::VisualWalkthroughScenario => true,
        DebtCarrierKind::E2eJourneySpec => normalized.split('/').any(|segment| segment == slug),
        DebtCarrierKind::SpecUiUsageDesign => spec_ui_usage_design_slug(normalized) == Some(slug),
    }
}

fn debt_spec_violations(
    specs: &[&str],
    slug: &str,
    root: &std::path::Path,
) -> Vec<DebtSpecViolation> {
    specs
        .iter()
        .filter_map(|spec| {
            let normalized = normalize_debt_spec_path(spec);
            let mut reasons = Vec::new();
            if !root.join(&normalized).exists() {
                reasons.push("missing");
            }
            let slug_ok = classify_debt_carrier(&normalized)
                .is_some_and(|kind| debt_carrier_matches_slug(kind, &normalized, slug));
            if !slug_ok {
                reasons.push("slug-segment-miss");
            }
            if reasons.is_empty() {
                None
            } else {
                Some(DebtSpecViolation {
                    spec: normalized,
                    reasons,
                })
            }
        })
        .collect()
}

/// 欠账单文件结论 reason ∈ {missing, slug-segment-miss}，照 dsh `DebtSpecViolation`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebtSpecViolation {
    pub spec: String,
    pub reasons: Vec<&'static str>,
}

/// 结算门三·欠账申报（照 dsh submit.ts ②a'/②a'' 与盘面校验段）：success 结算专属。
/// 顺序不变量：本门先于门二的一切盘面校验——档位不合规的申报永远以本门错误码报出，
/// 即使检出根缝同时缺席也不被抢先。
fn enforce_debt_gate(
    conn: &Connection,
    input: &SubmitInput<'_>,
    task_id: &str,
) -> Result<(), TaskError> {
    if input.result != SubmitResult::Success {
        return Ok(());
    }
    let Some(debt) = input.evidence_debt.as_ref() else {
        return Ok(());
    };
    let not_e2e: Vec<String> = debt
        .specs
        .iter()
        .filter(|spec| classify_debt_carrier(&normalize_debt_spec_path(spec)).is_none())
        .map(|spec| (*spec).to_owned())
        .collect();
    if !not_e2e.is_empty() {
        return Err(TaskError::EvidenceDebtSpecNotE2e { specs: not_e2e });
    }
    let definition_tiers = task_tiers(conn, task_id)?;
    if !definition_tiers.is_empty()
        && !definition_tiers
            .iter()
            .any(|tier| E2E_TIERS.contains(&tier.as_str()))
    {
        return Err(TaskError::EvidenceDebtNotE2eObservable {
            faces: definition_tiers,
        });
    }
    let root = input
        .checkout_root
        .map(str::trim)
        .filter(|root| !root.is_empty())
        .ok_or(TaskError::EvidenceDebtCheckoutRootUnavailable)?;
    let violations = debt_spec_violations(debt.specs, input.slug, std::path::Path::new(root));
    if !violations.is_empty() {
        return Err(TaskError::EvidenceDebtSpecFileInvalid { violations });
    }
    Ok(())
}

#[derive(Debug)]
pub struct SubmitInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub local_id: &'a str,
    pub result: SubmitResult,
    pub summary: Option<&'a str>,
    pub blocked: Option<BlockedInfo<'a>>,
    /// 判据核销快照原文（worker 提交的 `[{criterion, met, evidence?}]` JSON）——对齐门归结算门一。
    pub ac_results_json: Option<&'a str>,
    pub commit_hash: Option<&'a str>,
    pub files: Option<&'a [&'a str]>,
    pub file_groups: Option<ChangedFiles<'a>>,
    pub gates: Option<SettlementGates>,
    pub evidence: Option<RuntimeEvidence<'a>>,
    pub evidence_debt: Option<EvidenceDebt<'a>>,
    pub checkout_root: Option<&'a str>,
    pub session_id: Option<&'a str>,
    /// 结算关键决策与补充说明：原样透传进 evidence_json.fields（keyDecisions/notes），
    /// 不参与任何结算门——入参声明面即真契约，缺消费即缺陷。
    pub key_decisions: &'a [&'a str],
    pub notes: Option<&'a str>,
}

/// 结算门一·判据逐项闭环（照 dsh submit.ts ②c–②e，success 结算专属，裁决 9 收紧）：
/// 有判据的任务必须逐条给出结论——ac_results 与定义侧同条数同序对齐，条数不符或
/// 对齐不符即拒；任一条 met=false 拒；修复卡有判据必须核销（无 ac_results 用专用码）。
fn enforce_ac_gate(
    conn: &Connection,
    input: &SubmitInput<'_>,
    task_id: &str,
) -> Result<(), TaskError> {
    if input.result != SubmitResult::Success {
        return Ok(());
    }
    let (definition, fix_of_task_id) = task_criteria_and_fix(conn, task_id)?;
    if definition.is_empty() {
        return Ok(());
    }
    let submitted = match input.ac_results_json {
        Some(json) => parse_ac_results(json)?,
        None => {
            return Err(if fix_of_task_id.is_some() {
                TaskError::FixTaskAcRequired {
                    task_id: task_id.to_owned(),
                }
            } else {
                TaskError::AcRequired {
                    task_id: task_id.to_owned(),
                }
            });
        }
    };
    let definition_refs: Vec<&str> = definition.iter().map(String::as_str).collect();
    let submitted_refs: Vec<&str> = submitted.iter().map(|(c, _)| c.as_str()).collect();
    align_submit_criteria(&definition_refs, &submitted_refs).map_err(|error| {
        TaskError::AcCriteriaMismatch {
            detail: match error {
                AcAlignmentError::CountMismatch { expected, actual } => {
                    format!("expected {expected} criteria, got {actual} conclusions")
                }
                AcAlignmentError::Unaligned { index } => {
                    format!("conclusion #{index} does not align with the definition side")
                }
            },
        }
    })?;
    if let Some((index, _)) = submitted.iter().enumerate().find(|(_, (_, met))| !met) {
        return Err(TaskError::AcNotMet {
            detail: format!("conclusion #{index} has met=false"),
        });
    }
    Ok(())
}

/// 定义侧判据集与修复链前驱：读任务行的 ac_json（缺省空）与 fix_of_task_id。
fn task_criteria_and_fix(
    conn: &Connection,
    task_id: &str,
) -> Result<(Vec<String>, Option<String>), TaskError> {
    let (json, fix_of_task_id): (String, Option<String>) = conn.query_row(
        "SELECT IFNULL(ac_json, '[]'), fix_of_task_id FROM task_tasks WHERE id = ?1",
        params![task_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let definition: Vec<String> =
        serde_json::from_str(&json).map_err(|_| TaskError::InvalidStoredStatus(json.clone()))?;
    Ok((definition, fix_of_task_id))
}

/// ac_results 快照形状：`[{criterion, met, evidence?}]`，criterion 非空字符串、met 布尔。
fn parse_ac_results(json: &str) -> Result<Vec<(String, bool)>, TaskError> {
    let value: Value = serde_json::from_str(json).map_err(|error| TaskError::ToolArgsInvalid {
        detail: format!("ac_results is not valid JSON: {error}"),
    })?;
    let items = value.as_array().ok_or(TaskError::ToolArgsInvalid {
        detail: "ac_results must be an array".to_owned(),
    })?;
    items
        .iter()
        .map(|item| {
            let object = item.as_object().ok_or(TaskError::ToolArgsInvalid {
                detail: "each ac_results entry must be an object".to_owned(),
            })?;
            let criterion = object
                .get("criterion")
                .and_then(Value::as_str)
                .filter(|criterion| !criterion.trim().is_empty())
                .ok_or(TaskError::ToolArgsInvalid {
                    detail: "each ac_results entry needs a non-blank criterion".to_owned(),
                })?;
            let met =
                object
                    .get("met")
                    .and_then(Value::as_bool)
                    .ok_or(TaskError::ToolArgsInvalid {
                        detail: "each ac_results entry needs a boolean met".to_owned(),
                    })?;
            Ok((criterion.to_owned(), met))
        })
        .collect()
}

#[derive(Debug)]
pub struct SubmitOutcome {
    pub task_id: String,
    pub status: TaskStatus,
    pub settlement_id: String,
    pub seq: i64,
    pub restored: Vec<RestoredTaskRef>,
    pub hook_diagnostics: Vec<TaskError>,
}

/// 结算后处理挂点（调度域装配）：事务提交之后、每次成功结算恰调用一次。
pub type SettleHook = std::sync::Arc<dyn Fn(&SubmitOutcome) -> Result<(), TaskError> + Send + Sync>;

#[expect(
    clippy::struct_excessive_bools,
    reason = "gate 四布尔与 dsh submit.ts 的 gate 参数同形，缺一即校验拒绝"
)]
struct GateValues {
    compile: bool,
    fmt: bool,
    lint: bool,
    test: bool,
    coverage: Option<f64>,
}

/// gate 四布尔同给同缺校验（照 dsh `gateOf`：1–3 项即拒；coverage 孤行即拒；四项齐给放行）。
fn normalized_gates(gates: &SettlementGates) -> Result<Option<GateValues>, TaskError> {
    let four = [gates.compile, gates.fmt, gates.lint, gates.test];
    let given = four.iter().filter(|v| v.is_some()).count();
    let all_or_none = || TaskError::ToolArgsInvalid {
        detail: "gate.compile/gate.fmt/gate.lint/gate.test must be given together (all-or-none)"
            .to_owned(),
    };
    if given == 0 {
        if gates.coverage.is_some() {
            return Err(TaskError::ToolArgsInvalid {
                detail: "gate.coverage requires the four gate booleans".to_owned(),
            });
        }
        return Ok(None);
    }
    if given != 4 {
        return Err(all_or_none());
    }
    let Ok([compile, fmt, lint, test]): Result<[bool; 4], _> =
        four.into_iter().flatten().collect::<Vec<_>>().try_into()
    else {
        return Err(all_or_none());
    };
    Ok(Some(GateValues {
        compile,
        fmt,
        lint,
        test,
        coverage: gates.coverage,
    }))
}

/// 结算关键决策与补充说明的聚合入参：合并承载以控制 evidence_json 的参数个数。
#[derive(Clone, Copy)]
struct DecisionNotes<'a> {
    key_decisions: &'a [&'a str],
    notes: Option<&'a str>,
}

fn decision_notes_of_input<'a>(input: &SubmitInput<'a>) -> DecisionNotes<'a> {
    DecisionNotes {
        key_decisions: input.key_decisions,
        notes: input.notes,
    }
}

/// evidence_json 两形聚合（照 dsh `buildEvidence` 本卡子集）：fields 承载真机证据与欠账申报全文。
fn evidence_json(
    result: SubmitResult,
    payload: &str,
    gates: Option<&GateValues>,
    files: Option<&[&str]>,
    evidence: Option<&RuntimeEvidence<'_>>,
    debt: Option<&EvidenceDebt<'_>>,
    decisions: DecisionNotes<'_>,
) -> String {
    let mut object = Map::new();
    object.insert(
        match result {
            SubmitResult::Success => "summary",
            SubmitResult::Blocked => "reason",
        }
        .to_owned(),
        json!(payload),
    );
    if let Some(gates) = gates {
        let mut gates_object = Map::new();
        gates_object.insert("compile".to_owned(), json!(gates.compile));
        gates_object.insert("fmt".to_owned(), json!(gates.fmt));
        gates_object.insert("lint".to_owned(), json!(gates.lint));
        gates_object.insert("test".to_owned(), json!(gates.test));
        if let Some(coverage) = gates.coverage {
            gates_object.insert("coverage".to_owned(), json!(coverage));
        }
        object.insert("gates".to_owned(), Value::Object(gates_object));
    }
    if let Some(files) = files {
        object.insert("files".to_owned(), json!(files));
    }
    if evidence.is_some()
        || debt.is_some()
        || !decisions.key_decisions.is_empty()
        || decisions.notes.is_some()
    {
        let mut fields = Map::new();
        if !decisions.key_decisions.is_empty() {
            fields.insert("keyDecisions".to_owned(), json!(decisions.key_decisions));
        }
        if let Some(notes) = decisions.notes {
            fields.insert("notes".to_owned(), json!(notes));
        }
        if let Some(evidence) = evidence {
            fields.insert(
                "runtimeEvidence".to_owned(),
                runtime_evidence_json(evidence),
            );
        }
        if let Some(debt) = debt {
            let mut debt_object = Map::new();
            debt_object.insert("suite".to_owned(), json!(debt.suite));
            debt_object.insert("specs".to_owned(), json!(debt.specs));
            if let Some(note) = debt.note {
                debt_object.insert("note".to_owned(), json!(note));
            }
            fields.insert("evidenceDebt".to_owned(), Value::Object(debt_object));
        }
        object.insert("fields".to_owned(), Value::Object(fields));
    }
    Value::Object(object).to_string()
}

fn runtime_evidence_json(evidence: &RuntimeEvidence<'_>) -> Value {
    let mut tiers = Map::new();
    tiers.insert("integration".to_owned(), json!(evidence.integration));
    tiers.insert("unit".to_owned(), json!(evidence.unit));
    let mut object = Map::new();
    object.insert("face".to_owned(), json!(evidence.face));
    object.insert("artifacts".to_owned(), json!(evidence.artifacts));
    object.insert("tiers".to_owned(), Value::Object(tiers));
    if let Some(note) = evidence.note {
        object.insert("note".to_owned(), json!(note));
    }
    Value::Object(object)
}

/// 本卡按定义档位推出的最小合法 evidence 期望形状：preflight 骨架生成与
/// 结算拒修法回显共用此单一来源，不得另写第二份形状定义。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedShape {
    pub ac_count: usize,
    pub tiers: Vec<String>,
    pub face: Option<&'static str>,
    pub needs_integration: bool,
    pub needs_unit: bool,
}

#[must_use]
pub fn expected_shape(tiers: &[String], ac_count: usize) -> ExpectedShape {
    ExpectedShape {
        ac_count,
        tiers: tiers.to_vec(),
        face: tiers.iter().find_map(|tier| match tier.as_str() {
            "ui" => Some("ui"),
            "public-api" => Some("public-api"),
            _ => None,
        }),
        needs_integration: tiers.iter().any(|tier| tier == "internal-api"),
        needs_unit: tiers.iter().any(|tier| tier == "function"),
    }
}

impl ExpectedShape {
    /// 本卡最小合法 evidence 形态；仅 chore / docs（无档）返回 None（省略 evidence）。
    /// 多档合并：face + artifacts，tiers 测试路径同时列入 artifacts。
    #[must_use]
    pub fn min_evidence_json(&self) -> Option<Value> {
        if self.face.is_none() && !self.needs_integration && !self.needs_unit {
            return None;
        }
        let mut artifacts: Vec<Value> = Vec::new();
        let mut tiers = Map::new();
        if self.face.is_some() {
            artifacts.push(json!("<截图/报告路径>"));
        }
        if self.needs_integration {
            artifacts.push(json!("<集成测试路径>"));
            tiers.insert("integration".to_owned(), json!(["<集成测试路径>"]));
        }
        if self.needs_unit {
            artifacts.push(json!("<单测路径>"));
            tiers.insert("unit".to_owned(), json!(["<单测路径>"]));
        }
        let mut object = Map::new();
        if let Some(face) = self.face {
            object.insert("face".to_owned(), json!(face));
        }
        object.insert("artifacts".to_owned(), Value::Array(artifacts));
        if !tiers.is_empty() {
            object.insert("tiers".to_owned(), Value::Object(tiers));
        }
        Some(Value::Object(object))
    }
}

/// 定义侧档位集：读任务行的 tiers JSON 数组，缺省视为空（无档不设门，照 dsh `taskTiersOf`）。
fn task_tiers(conn: &Connection, task_id: &str) -> Result<Vec<String>, TaskError> {
    let json: String = conn.query_row(
        "SELECT IFNULL(tiers, '[]') FROM task_tasks WHERE id = ?1",
        params![task_id],
        |row| row.get(0),
    )?;
    serde_json::from_str::<Vec<String>>(&json).map_err(|_| TaskError::InvalidStoredStatus(json))
}

/// 结算门二·逐档核对（照 dsh submit.ts ②G，success 结算专属，多档取且）。
fn enforce_tier_gate(
    conn: &Connection,
    input: &SubmitInput<'_>,
    task_id: &str,
) -> Result<(), TaskError> {
    if input.result != SubmitResult::Success {
        return Ok(());
    }
    if let Some(evidence) = input.evidence.as_ref() {
        let outside = tier_paths_outside_artifacts(evidence);
        if !outside.is_empty() {
            return Err(TaskError::EvidenceTierNotInArtifacts { paths: outside });
        }
    }
    let definition_tiers = task_tiers(conn, task_id)?;
    let unmet = unmet_tiers(
        &definition_tiers,
        input.evidence.as_ref(),
        input.evidence_debt.as_ref(),
    );
    if !unmet.is_empty() {
        return Err(TaskError::RuntimeEvidenceRequired { faces: unmet });
    }
    let Some(evidence) = input.evidence.as_ref() else {
        return Ok(());
    };
    let missing = artifacts_missing_from_disk(evidence.artifacts, input.checkout_root)?;
    if !missing.is_empty() {
        return Err(TaskError::EvidenceArtifactMissing { paths: missing });
    }
    Ok(())
}

fn unmet_tiers(
    definition_tiers: &[String],
    evidence: Option<&RuntimeEvidence<'_>>,
    debt: Option<&EvidenceDebt<'_>>,
) -> Vec<String> {
    definition_tiers
        .iter()
        .filter(|tier| match tier.as_str() {
            tier if E2E_TIERS.contains(&tier) => evidence.is_none() && debt.is_none(),
            "internal-api" => evidence.is_none_or(|e| e.integration.is_empty()),
            "function" => evidence.is_none_or(|e| e.unit.is_empty()),
            _ => false,
        })
        .cloned()
        .collect()
}

/// 结算门二·子集核（照 dsh submit.ts ②A）：tiers 两组测试路径必须全部出现在产物路径列表里。
fn tier_paths_outside_artifacts(evidence: &RuntimeEvidence<'_>) -> Vec<String> {
    let listed: std::collections::HashSet<&str> = evidence.artifacts.iter().copied().collect();
    evidence
        .integration
        .iter()
        .chain(evidence.unit.iter())
        .filter(|path| !listed.contains(*path))
        .map(|path| (*path).to_owned())
        .collect()
}

/// 产物路径在盘上的存在性随证据产物一并核验：反斜杠归一后按检出根解析。
fn artifacts_missing_from_disk(
    artifacts: &[&str],
    checkout_root: Option<&str>,
) -> Result<Vec<String>, TaskError> {
    if artifacts.is_empty() {
        return Ok(Vec::new());
    }
    let root = checkout_root
        .map(str::trim)
        .filter(|root| !root.is_empty())
        .ok_or(TaskError::EvidenceCheckoutRootUnavailable)?;
    let root_path = std::path::Path::new(root);
    let missing = artifacts
        .iter()
        .filter(|artifact| !root_path.join(artifact.replace('\\', "/")).exists())
        .map(|artifact| (*artifact).to_owned())
        .collect();
    Ok(missing)
}

/// 结算门四·提交物一致性：申报了改动文件必须有提交哈希；
/// 顶层文件清单须等于分组清单的并集减去删除项（按集合相等，与声明顺序无关）。
fn enforce_delivery_gate(input: &SubmitInput<'_>) -> Result<(), TaskError> {
    if input.files.is_none() && input.file_groups.is_none() {
        return Ok(());
    }
    let commit_hash = input
        .commit_hash
        .map(str::trim)
        .filter(|hash| !hash.is_empty());
    if commit_hash.is_none() {
        return Err(TaskError::DeliveryCommitRequired);
    }
    let Some(groups) = input.file_groups.as_ref() else {
        return Ok(());
    };
    let removed: std::collections::HashSet<&str> = groups.removed.iter().copied().collect();
    let expected: std::collections::HashSet<&str> = groups
        .created
        .iter()
        .chain(groups.modified.iter())
        .copied()
        .filter(|path| !removed.contains(*path))
        .collect();
    let actual: std::collections::HashSet<&str> = input
        .files
        .map_or_default(|files| files.iter().copied().collect());
    if actual != expected {
        let missing = expected
            .difference(&actual)
            .map(|p| (*p).to_owned())
            .collect();
        let unexpected = actual
            .difference(&expected)
            .map(|p| (*p).to_owned())
            .collect();
        return Err(TaskError::FilesUnionMismatch {
            missing,
            unexpected,
        });
    }
    Ok(())
}

/// `submit_task` 结算主体：行解析 → 输入面校验 → 程序面双键校验 → 条件更新 →
/// 结算行 append → submit 轨迹行（同一事务全成全败）；受阻分支留修复卡同事务挂点。
pub fn submit(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &SubmitInput<'_>,
) -> Result<SubmitOutcome, TaskError> {
    submit_with_hook(conn, clock, input, None)
}

/// 带 `SettleHook` 的结算主体：挂点在 `tx.commit()` 之后调用，失败折叠进 `hook_diagnostics`。
pub fn submit_with_hook(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &SubmitInput<'_>,
    hook: Option<&SettleHook>,
) -> Result<SubmitOutcome, TaskError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let repo = TaskRepo::new(&tx);
    let task_id = repo
        .container_task_id(input.project_key, input.slug, input.local_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: input.local_id.to_owned(),
        })?;

    let blocked_reason = validate_input_shape(input)?;
    let gates = input
        .gates
        .as_ref()
        .map(normalized_gates)
        .transpose()?
        .flatten();

    enforce_submit_gates(&tx, input, &task_id)?;

    let stored = repo
        .status_of(input.project_key, &task_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: task_id.clone(),
        })?;
    let from = parse_status(&stored)?;
    let to = match input.result {
        SubmitResult::Success => TaskStatus::Completed,
        SubmitResult::Blocked => TaskStatus::Blocked,
    };
    assert_submit_transition(from, to)?;

    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);
    let changed = tx.execute(
        "UPDATE task_tasks SET task_status = ?1, updated_at = ?2 \
         WHERE id = ?3 AND project_key = ?4 AND task_status = ?5",
        params![to.as_str(), now, task_id, input.project_key, from.as_str()],
    )?;
    if changed == 0 {
        return Err(TaskError::InvalidTransition {
            from: from.as_str().to_owned(),
            to: to.as_str().to_owned(),
            face: "program",
        });
    }

    let evidence = evidence_json(
        input.result,
        blocked_reason.unwrap_or(input.summary.unwrap_or_default()),
        gates.as_ref(),
        input.files,
        input.evidence.as_ref(),
        input.evidence_debt.as_ref(),
        decision_notes_of_input(input),
    );
    let fix_root_id = TaskRepo::new(&tx).fix_root_id_of(&task_id)?;
    let settlements = SettlementRepo::new(&tx);
    let row = settlements.append(&SettlementInsert {
        task_id: &task_id,
        result: input.result.as_str(),
        ac_results_json: input.ac_results_json,
        commit_hash: input.commit_hash,
        evidence_json: Some(&evidence),
        fix_root_id: fix_root_id.as_deref(),
        created_at: &now,
    })?;

    maybe_create_blocked_fix_card(&tx, clock, input, blocked_reason)?;

    TaskRecordRepo::new(&tx, clock).append(&AuditAppend {
        task_id: &task_id,
        verb: "submit",
        from_status: Some(from.as_str()),
        to_status: Some(to.as_str()),
        note: None,
        payload_json: None,
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::PluginTool,
        session_id: input.session_id,
    })?;
    let restored = if matches!(to, TaskStatus::Completed | TaskStatus::Skipped) {
        crate::fixchain::run_restore_hook(&tx, clock, &task_id)?
    } else {
        Vec::new()
    };
    tx.commit()?;

    let settled = SubmitOutcome {
        task_id,
        status: to,
        settlement_id: row.id,
        seq: row.seq,
        restored,
        hook_diagnostics: Vec::new(),
    };
    Ok(apply_settle_hook(settled, hook))
}

fn enforce_submit_gates(
    conn: &Connection,
    input: &SubmitInput<'_>,
    task_id: &str,
) -> Result<(), TaskError> {
    enforce_debt_gate(conn, input, task_id)?;
    enforce_ac_gate(conn, input, task_id)?;
    enforce_tier_gate(conn, input, task_id)?;
    enforce_delivery_gate(input)
}

/// 挂点只在结算事务提交之后进入；失败不回滚结算，错误折叠进回执诊断（spec 2.7，裁决 14）。
fn apply_settle_hook(settled: SubmitOutcome, hook: Option<&SettleHook>) -> SubmitOutcome {
    let hook_diagnostics = match hook {
        Some(hook) => hook(&settled).err().into_iter().collect(),
        None => Vec::new(),
    };
    SubmitOutcome {
        hook_diagnostics,
        ..settled
    }
}

/// 结算落点的程序面双键校验：边合法且 `submitTask` 动作已登记。
fn maybe_create_blocked_fix_card(
    tx: &rusqlite::Transaction<'_>,
    clock: &dyn Clock,
    input: &SubmitInput<'_>,
    blocked_reason: Option<&str>,
) -> Result<(), TaskError> {
    if input.result != SubmitResult::Blocked
        || skips_auto_fix_card(input.blocked.as_ref().and_then(|b| b.kind))
    {
        return Ok(());
    }
    crate::fixchain::create_blocked_fix_card(
        tx,
        clock,
        &crate::fixchain::BlockedFixCardInput {
            project_key: input.project_key,
            slug: input.slug,
            source_local_id: input.local_id,
            blocked_reason: blocked_reason.unwrap_or_default().trim(),
        },
    )?;
    Ok(())
}

fn skips_auto_fix_card(kind: Option<&str>) -> bool {
    matches!(kind, Some("scope-mismatch" | "env-blocked"))
}

fn assert_submit_transition(from: TaskStatus, to: TaskStatus) -> Result<(), TaskError> {
    if !machines().program().can_transition(from, to) {
        return Err(TaskError::InvalidTransition {
            from: from.as_str().to_owned(),
            to: to.as_str().to_owned(),
            face: "program",
        });
    }
    if !machines().is_action_allowed(from, to, TaskAction::SubmitTask) {
        return Err(TaskError::ActionNotAllowed {
            action: TaskAction::SubmitTask.as_str().to_owned(),
            from: from.as_str().to_owned(),
            to: to.as_str().to_owned(),
        });
    }
    Ok(())
}

/// 输入面校验先于转移校验（照 dsh submit.ts ② 节顺序）。
fn validate_input_shape<'a>(input: &SubmitInput<'a>) -> Result<Option<&'a str>, TaskError> {
    match input.result {
        SubmitResult::Success => {
            if input.blocked.is_some() {
                return Err(TaskError::ToolArgsInvalid {
                    detail: "blocked info is only valid with result=blocked".to_owned(),
                });
            }
            let summary = input.summary.unwrap_or_default().trim();
            if summary.is_empty() {
                return Err(TaskError::SummaryRequired);
            }
            Ok(None)
        }
        SubmitResult::Blocked => {
            let reason = match input.blocked.as_ref() {
                Some(blocked) => blocked.reason.trim(),
                None => "",
            };
            if reason.is_empty() {
                return Err(TaskError::ReasonRequired);
            }
            Ok(input.blocked.as_ref().map(|blocked| blocked.reason))
        }
    }
}

/// 同序对齐核的失败形态：条数不符，或第 `index` 条与定义侧同下标判据对齐不上。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcAlignmentError {
    CountMismatch { expected: usize, actual: usize },
    Unaligned { index: usize },
}

/// 结算判据同序对齐核：同条数、逐条与同下标定义判据对齐（相等或短边 ≥ 六成的互为前缀）。
pub fn align_submit_criteria(
    definition: &[&str],
    submitted: &[&str],
) -> Result<(), AcAlignmentError> {
    if definition.len() != submitted.len() {
        return Err(AcAlignmentError::CountMismatch {
            expected: definition.len(),
            actual: submitted.len(),
        });
    }
    let allow_prefix = !has_proper_prefix_pair(definition);
    for (index, item) in submitted.iter().enumerate() {
        let single = std::slice::from_ref(&definition[index]);
        if align_settled_criterion(item, single, 0, allow_prefix).is_none() {
            return Err(AcAlignmentError::Unaligned { index });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        AcAlignmentError, align_settled_criterion, align_submit_criteria, expected_shape,
        has_proper_prefix_pair, normalize_criterion,
    };
    // min_evidence_json 键序随 preserve_order 特性漂移属合法，按 Value 相等（键序无关）断言
    use serde_json::json;

    #[test]
    fn evidence_json_writes_key_decisions_and_notes_into_fields() {
        let raw = super::evidence_json(
            super::SubmitResult::Success,
            "done",
            None,
            None,
            None,
            None,
            super::DecisionNotes {
                key_decisions: &["决策一", "决策二"],
                notes: Some("补充说明"),
            },
        );
        let value: serde_json::Value = serde_json::from_str(&raw).expect("evidence JSON");
        assert_eq!(value["fields"]["keyDecisions"], json!(["决策一", "决策二"]));
        assert_eq!(value["fields"]["notes"], json!("补充说明"));
    }

    #[test]
    fn evidence_json_omits_fields_without_key_decisions_and_notes() {
        let raw = super::evidence_json(
            super::SubmitResult::Success,
            "done",
            None,
            None,
            None,
            None,
            super::DecisionNotes {
                key_decisions: &[],
                notes: None,
            },
        );
        let value: serde_json::Value = serde_json::from_str(&raw).expect("evidence JSON");
        assert!(value.get("fields").is_none(), "无值时不应出现 fields");
    }

    #[test]
    fn normalize_trims_and_folds_fullwidth() {
        let cases: [(&str, &str); 5] = [
            ("  平平 ", "平平"),
            ("ａｂｃ１２３", "abc123"),
            ("Ａ！？：", "A!?:"),
            ("\u{3000}判据\u{3000}", "判据"),
            ("全角Ａ半角A", "全角A半角A"),
        ];
        for (input, expected) in cases {
            assert_eq!(normalize_criterion(input), expected, "input = {input:?}");
        }
    }

    #[test]
    fn expected_shape_per_tier_min_evidence() {
        let tiers = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        let shape = expected_shape(&tiers(&["ui"]), 1);
        assert_eq!(shape.face, Some("ui"));
        assert_eq!(
            shape.min_evidence_json().unwrap(),
            json!({"artifacts": ["<截图/报告路径>"], "face": "ui"})
        );
        let shape = expected_shape(&tiers(&["public-api"]), 1);
        assert_eq!(shape.face, Some("public-api"));
        assert_eq!(
            shape.min_evidence_json().unwrap(),
            json!({"artifacts": ["<截图/报告路径>"], "face": "public-api"})
        );
        let shape = expected_shape(&tiers(&["internal-api"]), 2);
        assert_eq!(shape.face, None);
        assert!(shape.needs_integration);
        assert_eq!(
            shape.min_evidence_json().unwrap(),
            json!({"artifacts": ["<集成测试路径>"], "tiers": {"integration": ["<集成测试路径>"]}})
        );
        let shape = expected_shape(&tiers(&["function"]), 1);
        assert_eq!(shape.face, None);
        assert!(shape.needs_unit);
        assert_eq!(
            shape.min_evidence_json().unwrap(),
            json!({"artifacts": ["<单测路径>"], "tiers": {"unit": ["<单测路径>"]}})
        );
        let shape = expected_shape(&tiers(&["chore"]), 0);
        assert_eq!(shape.face, None);
        assert_eq!(shape.min_evidence_json(), None);
        let shape = expected_shape(&[], 0);
        assert_eq!(shape.min_evidence_json(), None);
    }

    #[test]
    fn expected_shape_merges_multi_tiers_into_one_evidence() {
        let tiers: Vec<String> = ["ui", "function"]
            .iter()
            .map(|name| (*name).to_owned())
            .collect();
        let shape = expected_shape(&tiers, 2);
        assert_eq!(shape.face, Some("ui"));
        assert!(shape.needs_unit);
        assert_eq!(
            shape.min_evidence_json().unwrap(),
            json!({"artifacts": ["<截图/报告路径>", "<单测路径>"], "face": "ui", "tiers": {"unit": ["<单测路径>"]}})
        );
    }

    #[test]
    fn normalize_keeps_internal_whitespace_verbatim() {
        assert_eq!(normalize_criterion("a  b"), "a  b");
        assert_eq!(normalize_criterion("首 中 尾 "), "首 中 尾");
    }

    #[test]
    fn whitespace_and_fullwidth_only_diff_aligns() {
        let cases: [(&str, &str); 3] = [
            ("判据一", "  判据一\t"),
            ("AC 1", "ＡＣ\u{3000}１"),
            ("混合Ａb", "混合Ab"),
        ];
        for (definition, submitted) in cases {
            assert_eq!(
                align_submit_criteria(&[definition], &[submitted]),
                Ok(()),
                "definition = {definition:?}, submitted = {submitted:?}"
            );
        }
    }

    #[test]
    fn mutual_prefix_with_short_side_at_or_above_sixty_percent_aligns() {
        let long = "完整判据文本带后缀细节";
        for keep in [7, 9] {
            let short: String = long.chars().take(keep).collect();
            assert_eq!(align_submit_criteria(&[long], &[&short]), Ok(()));
        }
    }

    #[test]
    fn short_side_below_sixty_percent_rejects() {
        let long = "十二个字的定义侧判据文本";
        assert_eq!(long.chars().count(), 12);
        let short: String = long.chars().take(7).collect();
        assert_eq!(
            align_submit_criteria(&[long], &[&short]),
            Err(AcAlignmentError::Unaligned { index: 0 })
        );
    }

    #[test]
    fn short_side_exactly_sixty_percent_aligns() {
        let long = "十个字的定义侧判据哦";
        assert_eq!(long.chars().count(), 10);
        let short: String = long.chars().take(6).collect();
        assert_eq!(align_submit_criteria(&[long], &[&short]), Ok(()));
    }

    #[test]
    fn prefix_alignment_works_in_both_directions() {
        let submitted_long = "定义侧判据文本补尾";
        let definition = "定义侧判据文本";
        assert_eq!(
            align_submit_criteria(&[definition], &[submitted_long]),
            Ok(())
        );
    }

    #[test]
    fn count_mismatch_rejects() {
        assert_eq!(
            align_submit_criteria(&["甲", "乙"], &["甲"]),
            Err(AcAlignmentError::CountMismatch {
                expected: 2,
                actual: 1
            })
        );
    }

    #[test]
    fn per_index_alignment_is_enforced() {
        assert_eq!(
            align_submit_criteria(&["判据甲", "判据乙"], &["判据乙", "判据甲"]),
            Err(AcAlignmentError::Unaligned { index: 0 })
        );
    }

    #[test]
    fn empty_normalized_submitted_criterion_rejects() {
        assert_eq!(
            align_submit_criteria(&["判据"], &["\u{3000}"]),
            Err(AcAlignmentError::Unaligned { index: 0 })
        );
    }

    #[test]
    fn proper_prefix_pair_in_definition_disables_prefix_alignment() {
        assert!(has_proper_prefix_pair(&["判据甲", "判据甲之补充"]));
        assert_eq!(
            align_submit_criteria(&["判据甲", "判据甲之补充"], &["判据甲之", "判据甲之补充"]),
            Err(AcAlignmentError::Unaligned { index: 0 })
        );
        assert_eq!(
            align_submit_criteria(&["判据甲", "判据甲之补充"], &["判据甲", "判据甲之补充"]),
            Ok(())
        );
    }

    #[test]
    fn align_settled_criterion_prefers_equality_and_index_tiebreak() {
        assert_eq!(
            align_settled_criterion("乙", &["甲", "乙"], 0, true),
            Some(1)
        );
        assert_eq!(
            align_settled_criterion("共同前缀甲", &["共同前缀甲之补充", "共同前缀乙"], 0, true),
            Some(0)
        );
        assert_eq!(align_settled_criterion("", &["甲"], 0, true), None);
        assert_eq!(
            align_settled_criterion("共同前缀甲", &["共同前缀甲之补充"], 0, false),
            None
        );
    }

    #[test]
    fn debt_carrier_classification_handles_windows_separators_and_boundaries() {
        use super::{DebtCarrierKind, classify_debt_carrier, normalize_debt_spec_path};

        assert_eq!(
            classify_debt_carrier(&normalize_debt_spec_path(
                r"crates\forge-ui\tests\visual\scenarios\settings.rs"
            )),
            Some(DebtCarrierKind::VisualWalkthroughScenario)
        );
        assert_eq!(
            classify_debt_carrier(&normalize_debt_spec_path(
                r" .forge\specs\demo\design\ui-usage.md "
            )),
            Some(DebtCarrierKind::SpecUiUsageDesign)
        );
        assert_eq!(
            classify_debt_carrier("crates/forge-ui/tests/visual/scenarios/.rs"),
            None
        );
        assert_eq!(
            classify_debt_carrier("../tests/visual/scenarios/settings.rs"),
            None
        );
        assert_eq!(
            classify_debt_carrier(".forge/specs//design/ui-usage.md"),
            None
        );
        assert_eq!(
            classify_debt_carrier(".forge/specs/../design/ui-usage.md"),
            None
        );
    }
}
