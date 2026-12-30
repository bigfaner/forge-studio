use forge_dispatch::settle::{self, DebtDeclaration, ReportRecoveryPaths, SettleContext};
use forge_infra::forge_dirs::{DirParams, DirSources, registry, resolve};
use forge_task::review::ReviewMatched;
use forge_task::submit::{
    BlockedInfo, ChangedFiles, EvidenceDebt, RuntimeEvidence, SettlementGates, SubmitInput,
    SubmitResult,
};
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

use crate::errors::ForgeMcpError;
use crate::render;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::claim_tools::session_context_missing;
use crate::tools::spec_tools::{ctx_route, dyn_tool_route, non_empty};
use crate::tools::task_db_call;

pub(crate) fn task_settle_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![route_submit_task()?, route_review_task_ac()?])
}

fn route_submit_task() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<SubmitTaskArgs>(
        "submit_task",
        "Settle a task (success|blocked). Hook injects session_id/cwd; never fill manually. Enforces AC, tier evidence/debt, and commit_hash gates atomically. Call with preflight=true first to get this card's skeleton (nothing is written).",
        ctx_route!(handle_submit_task),
    )
}

fn route_review_task_ac() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<ReviewTaskAcArgs>(
        "review_task_ac",
        "Reconcile completed task ACs during wrap-up (caller=main-agent; hook injects session_id/cwd). Unmet ACs move task to interrupted and derive a fix card.",
        ctx_route!(handle_review_task_ac),
    )
}

fn str_refs(values: &[String]) -> Vec<&str> {
    values.iter().map(String::as_str).collect()
}

/// 报告回收两端路径按 forge_dirs 单源解析（`task_loop.task_dir` 与
/// `spec.dossier_dir`）；解析失败 = 本次回收恒性跳过（结算后处理内 fail-soft）。
fn resolve_report_paths(
    ctx: &ServerCtx,
    address: &crate::tools::context::ProjectAddress,
    slug: &str,
    local_id: &str,
) -> Option<ReportRecoveryPaths> {
    let mut params = DirParams::new();
    params.insert("slug".to_owned(), slug.to_owned());
    params.insert("localId".to_owned(), local_id.to_owned());
    let sources = DirSources {
        forge_home: ctx.resolver.forge_home(),
        workspace_root: address.workspace_root.clone(),
        project_root: address.project_root.clone(),
    };
    let dirs = resolve(&registry(), &sources, &params).ok()?;
    let task_dir: PathBuf = dirs.get("task_loop.task_dir")?.dir.clone()?;
    let issues_dir: PathBuf = dirs.get("spec.dossier_dir")?.dir.clone()?;
    Some(ReportRecoveryPaths {
        task_dir,
        issues_dir,
    })
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SettleResultArg {
    Success,
    Blocked,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum EvidenceFaceArg {
    Ui,
    PublicApi,
}

impl EvidenceFaceArg {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ui => "ui",
            Self::PublicApi => "public-api",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum BlockKindArg {
    NewProblem,
    SameFamilyRecurrence,
    ScopeMismatch,
    EnvBlocked,
}

impl BlockKindArg {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NewProblem => "new-problem",
            Self::SameFamilyRecurrence => "same-family-recurrence",
            Self::ScopeMismatch => "scope-mismatch",
            Self::EnvBlocked => "env-blocked",
        }
    }
}

async fn preflight_receipt(
    ctx: &ServerCtx,
    args: &SubmitTaskArgs,
    address: &crate::tools::context::ProjectAddress,
) -> Result<String, ForgeMcpError> {
    let project_key = address.project_key.clone();
    let slug = args.slug.clone();
    let local_id = args.local_id.clone();
    let result = args.result;
    let blocked_given = args.blocked.clone();
    let ac_given = args.ac_results.as_ref().map_or(0, Vec::len);
    let evidence_given = args.evidence.clone();
    task_db_call!(ctx, |conn| {
        let definition = forge_task::query::query_task(
            &conn,
            &forge_task::query::QueryTaskInput {
                project_key: &project_key,
                slug: &slug,
                local_id: &local_id,
                include: forge_task::query::QueryInclude {
                    prerequisites: false,
                    waiting_on_me: false,
                    records: false,
                    sessions: false,
                },
            },
        )
        .map_err(|err| ForgeMcpError::from_task(&err))?;
        let shape = forge_task::submit::expected_shape(
            &definition.task.tiers,
            definition.task.acceptance_criteria.len(),
        );
        Ok(render_preflight_receipt(
            &slug,
            &local_id,
            &shape,
            result,
            evidence_given.as_ref(),
            ac_given,
            blocked_given.as_ref(),
        ))
    })
}

fn render_preflight_receipt(
    slug: &str,
    local_id: &str,
    shape: &forge_task::submit::ExpectedShape,
    result: Option<SettleResultArg>,
    evidence: Option<&EvidenceArg>,
    ac_given: usize,
    blocked_given: Option<&BlockedArg>,
) -> String {
    let mut lines = vec![format!("⚠ preflight：{slug}/{local_id}（未落账）")];
    let want_success = result.is_none_or(|r| matches!(r, SettleResultArg::Success));
    let want_blocked = result.is_none_or(|r| matches!(r, SettleResultArg::Blocked));
    if want_success {
        lines.push("success 形态骨架（照填判断性字段后提交）:".to_owned());
        lines.push(format!(
            "json: {}",
            json!({
                "form": "success",
                "slug": slug,
                "localId": local_id,
                "acCount": shape.ac_count,
                "tiers": shape.tiers,
                "unmet": preflight_unmet(shape, evidence, ac_given),
            })
        ));
        lines.push(preflight_skeleton(slug, local_id, shape));
    }
    if want_blocked {
        lines.push("blocked 形态骨架（照填判断性字段后提交）:".to_owned());
        lines.push(format!(
            "json: {}",
            json!({
                "form": "blocked",
                "slug": slug,
                "localId": local_id,
                "unmet": preflight_blocked_unmet(blocked_given),
            })
        ));
        lines.push(preflight_blocked_skeleton(slug, local_id));
    }
    lines.join("\n")
}

fn preflight_unmet(
    shape: &forge_task::submit::ExpectedShape,
    evidence: Option<&EvidenceArg>,
    ac_given: usize,
) -> Vec<String> {
    let mut unmet = Vec::new();
    if ac_given != shape.ac_count {
        unmet.push("ac_results".to_owned());
    }
    let face_given = evidence.and_then(|item| item.face).is_some();
    let artifacts_given = evidence
        .and_then(|item| item.artifacts.as_ref())
        .is_some_and(|paths| !paths.is_empty());
    let tiers = evidence.and_then(|item| item.tiers.as_ref());
    let integration_given = tiers
        .and_then(|tiers| tiers.integration.as_ref())
        .is_some_and(|paths| !paths.is_empty());
    let unit_given = tiers
        .and_then(|tiers| tiers.unit.as_ref())
        .is_some_and(|paths| !paths.is_empty());
    let needs_evidence = shape.face.is_some() || shape.needs_integration || shape.needs_unit;
    if shape.face.is_some() && !face_given {
        unmet.push("evidence.face".to_owned());
    }
    if needs_evidence && !artifacts_given {
        unmet.push("evidence.artifacts".to_owned());
    }
    if shape.needs_integration && !integration_given {
        unmet.push("evidence.tiers.integration".to_owned());
    }
    if shape.needs_unit && !unit_given {
        unmet.push("evidence.tiers.unit".to_owned());
    }
    unmet
}

fn preflight_blocked_unmet(blocked: Option<&BlockedArg>) -> Vec<String> {
    let mut unmet = Vec::new();
    let reason_given = blocked
        .and_then(|item| item.reason.as_ref())
        .is_some_and(|reason| !reason.trim().is_empty());
    if !reason_given {
        unmet.push("blocked.reason".to_owned());
    }
    if blocked.and_then(|item| item.kind).is_none() {
        unmet.push("blocked.kind".to_owned());
    }
    unmet
}

fn preflight_skeleton(
    slug: &str,
    local_id: &str,
    shape: &forge_task::submit::ExpectedShape,
) -> String {
    let ac_items = if shape.ac_count == 0 {
        String::new()
    } else {
        vec!["{ \"met\": true, \"evidence\": \"<一行证据>\" }"; shape.ac_count].join(", ")
    };
    let evidence_part = shape.min_evidence_json().map_or(String::new(), |evidence| {
        format!(",\n  evidence:{evidence}")
    });
    format!(
        "submit_task({{ slug:\"{slug}\", local_id:\"{local_id}\", result:\"success\",\n  summary:\"<一句话结果>\",\n  ac_results:[{ac_items}],\n  gate:{{ compile:true, fmt:true, lint:true, test:true }}{evidence_part} }})"
    )
}

fn preflight_blocked_skeleton(slug: &str, local_id: &str) -> String {
    format!(
        "submit_task({{ slug:\"{slug}\", local_id:\"{local_id}\", result:\"blocked\",\n  blocked:{{ reason:\"<受阻事项>\", kind:\"new-problem|same-family-recurrence|scope-mismatch|env-blocked\" }},\n  commit_hash:\"<已完成部分的提交 hash，如无可省>\" }})"
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "结算四道门参数的形状转换与提交是同一调用的连续装配，拆分会让 borrow 层级更难读"
)]
async fn handle_submit_task(
    ctx: &ServerCtx,
    args: SubmitTaskArgs,
) -> Result<String, ForgeMcpError> {
    let Some(session_id) = args
        .session_id
        .clone()
        .map(|session| session.trim().to_owned())
        .filter(|session| !session.is_empty())
    else {
        return Err(session_context_missing());
    };
    let cwd = args.cwd.clone().filter(|cwd| !cwd.trim().is_empty());
    let address = ctx
        .resolver
        .resolve_with_session(args.project_path.as_deref(), cwd.as_deref())?;
    if args.preflight == Some(true) {
        return preflight_receipt(ctx, &args, &address).await;
    }
    let result = match args.result {
        Some(SettleResultArg::Success) => SubmitResult::Success,
        Some(SettleResultArg::Blocked) => SubmitResult::Blocked,
        None => {
            return Err(ForgeMcpError::args_invalid(
                "result 必填——success 或 blocked；仅 preflight=true 的校验调用可省略",
            ));
        }
    };
    let blocked_owned = args
        .blocked
        .as_ref()
        .map(
            |blocked| -> Result<(String, String, Option<String>), ForgeMcpError> {
                if !matches!(result, SubmitResult::Blocked) {
                    return Err(ForgeMcpError::args_invalid(
                        "blocked 仅随 result=blocked 给出——result=success 时移除 blocked 对象",
                    ));
                }
                let reason = non_empty(blocked.reason.clone()).ok_or_else(|| {
                    ForgeMcpError::args_invalid("blocked.reason 必填非空——陈述具体受阻事项")
                })?;
                let kind = blocked.kind.ok_or_else(|| {
                    ForgeMcpError::args_invalid(
                        "blocked.kind 必填——根因归类（new-problem / same-family-recurrence / scope-mismatch / env-blocked）",
                    )
                })?;
                Ok((
                    reason,
                    kind.as_str().to_owned(),
                    non_empty(blocked.recurrence_of.clone()),
                ))
            },
        )
        .transpose()?;
    let ac_results_owned = args.ac_results.clone();
    let file_groups_owned = args.files.as_ref().map(|files| {
        let removed: Vec<&String> = files.removed.iter().collect();
        let top: Vec<String> = files
            .created
            .iter()
            .chain(files.modified.iter())
            .filter(|path| !removed.contains(path))
            .cloned()
            .collect();
        (
            files.created.clone(),
            files.modified.clone(),
            files.removed.clone(),
            top,
        )
    });
    let gates_owned = args
        .gate
        .as_ref()
        .map(|gate| (gate.compile, gate.fmt, gate.lint, gate.test, gate.coverage));
    let evidence_owned = args.evidence.as_ref().map(|evidence| {
        let tiers = evidence.tiers.clone().unwrap_or_default();
        (
            non_empty(
                evidence
                    .face
                    .map(EvidenceFaceArg::as_str)
                    .map(str::to_owned),
            )
            .unwrap_or_default(),
            evidence.artifacts.clone().unwrap_or_default(),
            tiers.integration.clone().unwrap_or_default(),
            tiers.unit.clone().unwrap_or_default(),
            non_empty(evidence.note.clone()),
        )
    });
    let debt_owned = args
        .evidence_debt
        .as_ref()
        .map(|debt| {
            let suite = non_empty(debt.suite.clone()).ok_or_else(|| {
                ForgeMcpError::args_invalid(
                    "evidence_debt.suite 必填非空——e2e 欠账套件名".to_owned(),
                )
            })?;
            if debt.specs.as_ref().is_none_or(Vec::is_empty) {
                return Err(ForgeMcpError::args_invalid(
                    "evidence_debt.specs 必填非空——欠账覆盖的规格文件清单".to_owned(),
                ));
            }
            Ok((
                suite,
                debt.specs.clone().unwrap_or_default(),
                non_empty(debt.note.clone()),
            ))
        })
        .transpose()?;
    let receipt_is_success = matches!(result, SubmitResult::Success);
    let receipt_has_debt = debt_owned.is_some();
    let blocked_skips_fix = blocked_owned
        .as_ref()
        .is_some_and(|(_, kind, _)| matches!(kind.as_str(), "scope-mismatch" | "env-blocked"));
    let summary = non_empty(args.summary.clone());
    let commit_hash = non_empty(args.commit_hash.clone());
    let key_decisions_owned = args.key_decisions.clone().unwrap_or_default();
    let notes_owned = args.notes.clone();
    let clock = Arc::clone(&ctx.clock);
    let project_key = address.project_key.clone();
    let slug = args.slug.clone();
    let local_id = args.local_id.clone();
    let checkout_root = address.project_root.to_string_lossy().into_owned();
    let report_paths = resolve_report_paths(ctx, &address, &slug, &local_id);
    let settle_ctx = SettleContext::with_clock_and_runner(
        Arc::clone(&ctx.clock),
        Arc::clone(&ctx.runner),
        project_key.clone(),
        slug.clone(),
        local_id.clone(),
        result,
        commit_hash.clone(),
        file_groups_owned
            .as_ref()
            .map_or_default(|(_, _, _, top)| top.clone()),
        debt_owned
            .as_ref()
            .map(|(suite, specs, note)| DebtDeclaration {
                suite: suite.clone(),
                specs: specs.clone(),
                note: note.clone(),
            }),
        report_paths,
        address.project_root.clone(),
        settle::shared_conn_factory(
            ctx.resolver
                .forge_home()
                .join("db")
                .join("forge")
                .join("forge.db"),
        ),
    );
    let hook = settle::settle_hook(settle_ctx);
    let outcome = task_db_call!(ctx, |conn| {
        let mut conn = conn;
        let blocked = blocked_owned
            .as_ref()
            .map(|(reason, kind, recurrence_of)| BlockedInfo {
                reason: reason.as_str(),
                kind: Some(kind.as_str()),
                recurrence_of: recurrence_of.as_deref(),
            });
        let (fg_created, fg_modified, fg_removed) = file_groups_owned.as_ref().map_or(
            (Vec::new(), Vec::new(), Vec::new()),
            |(created, modified, removed, _)| (created.clone(), modified.clone(), removed.clone()),
        );
        let fg_created_refs = str_refs(&fg_created);
        let fg_modified_refs = str_refs(&fg_modified);
        let fg_removed_refs = str_refs(&fg_removed);
        let file_groups = file_groups_owned.as_ref().map(|_| ChangedFiles {
            created: fg_created_refs.as_slice(),
            modified: fg_modified_refs.as_slice(),
            removed: fg_removed_refs.as_slice(),
        });
        let gates = gates_owned
            .as_ref()
            .map(|(compile, fmt, lint, test, coverage)| SettlementGates {
                compile: Some(*compile),
                fmt: Some(*fmt),
                lint: Some(*lint),
                test: Some(*test),
                coverage: *coverage,
            });
        let (ev_face, ev_artifacts, ev_integration, ev_unit, ev_note) =
            evidence_owned.as_ref().map_or(
                (String::new(), Vec::new(), Vec::new(), Vec::new(), None),
                |(face, artifacts, integration, unit, note)| {
                    (
                        face.clone(),
                        artifacts.clone(),
                        integration.clone(),
                        unit.clone(),
                        note.clone(),
                    )
                },
            );
        let ev_artifacts_refs = str_refs(&ev_artifacts);
        let ev_integration_refs = str_refs(&ev_integration);
        let ev_unit_refs = str_refs(&ev_unit);
        let evidence = evidence_owned.as_ref().map(|_| RuntimeEvidence {
            face: ev_face.as_str(),
            artifacts: ev_artifacts_refs.as_slice(),
            integration: ev_integration_refs.as_slice(),
            unit: ev_unit_refs.as_slice(),
            note: ev_note.as_deref(),
        });
        let (debt_suite, debt_specs, debt_note) = debt_owned
            .as_ref()
            .map_or((String::new(), Vec::new(), None), |(suite, specs, note)| {
                (suite.clone(), specs.clone(), note.clone())
            });
        let debt_specs_refs = str_refs(&debt_specs);
        let evidence_debt = debt_owned.as_ref().map(|_| EvidenceDebt {
            suite: debt_suite.as_str(),
            specs: debt_specs_refs.as_slice(),
            note: debt_note.as_deref(),
        });
        let files_top = file_groups_owned
            .as_ref()
            .map(|(_, _, _, top)| str_refs(top));
        let key_decision_refs = str_refs(&key_decisions_owned);
        let definition = forge_task::query::query_task(
            &conn,
            &forge_task::query::QueryTaskInput {
                project_key: &project_key,
                slug: &slug,
                local_id: &local_id,
                include: forge_task::query::QueryInclude {
                    prerequisites: false,
                    waiting_on_me: false,
                    records: false,
                    sessions: false,
                },
            },
        )
        .map_err(|err| ForgeMcpError::from_task(&err))?;
        let definition_criteria = &definition.task.acceptance_criteria;
        let expected_face =
            forge_task::submit::expected_shape(&definition.task.tiers, definition_criteria.len())
                .face;
        if receipt_is_success
            && let Some(expected_face) = expected_face
            && let Some((face, artifacts, ..)) = evidence_owned.as_ref()
            && (face.is_empty() || artifacts.is_empty())
        {
            return Err(ForgeMcpError::args_invalid(format!(
                "evidence.face / evidence.artifacts — expected both given together；修法：ui → face:\"ui\"；public-api → face:\"public-api\"（本卡按档位应为 face:\"{expected_face}\"）"
            )));
        }
        // Root cause: 条数校验原在 result 分支之后无差别生效，blocked 是
        // 未完成上报、可无 ac_results——只在 success 强制，blocked 已给时仍校验。
        let ac_given = ac_results_owned.as_ref().map_or(0, Vec::len);
        let enforce_ac_count = match result {
            SubmitResult::Success => true,
            SubmitResult::Blocked => ac_given > 0,
        };
        if enforce_ac_count && ac_given != definition_criteria.len() {
            let definition_count = definition_criteria.len();
            return Err(ForgeMcpError::spec_with(
                "ERR_AC_CRITERIA_MISMATCH",
                format!(
                    "ac_results 条数不符：{} 项，任务定义 {} 条判据——同数同序逐条对齐；修法：应为 ac_results:[{{met,evidence}}] × {definition_count}；一条判据拆成多条 met 时合并为一条",
                    ac_given,
                    definition_criteria.len()
                ),
                json!({ "code": "ERR_AC_CRITERIA_MISMATCH" }),
            ));
        }
        let ac_results_json = ac_results_owned.as_ref().map(|items| {
            Value::Array(
                items
                    .iter()
                    .zip(definition_criteria)
                    .map(|(item, criterion)| {
                        let mut object = serde_json::Map::new();
                        object.insert("criterion".to_owned(), json!(criterion));
                        object.insert("met".to_owned(), json!(item.met));
                        if let Some(evidence) = non_empty(item.evidence.clone()) {
                            object.insert("evidence".to_owned(), json!(evidence));
                        }
                        Value::Object(object)
                    })
                    .collect::<Vec<_>>(),
            )
            .to_string()
        });
        let input = SubmitInput {
            project_key: &project_key,
            slug: &slug,
            local_id: &local_id,
            result,
            summary: summary.as_deref(),
            blocked,
            ac_results_json: ac_results_json.as_deref(),
            commit_hash: commit_hash.as_deref(),
            files: files_top.as_deref(),
            file_groups,
            gates,
            evidence,
            evidence_debt,
            key_decisions: key_decision_refs.as_slice(),
            notes: notes_owned.as_deref(),
            checkout_root: Some(&checkout_root),
            session_id: Some(&session_id),
        };
        forge_task::submit::submit_with_hook(&mut conn, clock.as_ref(), &input, Some(&hook))
            .map_err(|err| ForgeMcpError::from_task(&err))
    })?;
    let mut lines = vec![
        format!(
            "json: {}",
            json!({
                "taskId": outcome.task_id,
                "status": outcome.status.as_str(),
                "settlementId": outcome.settlement_id,
                "seq": outcome.seq,
            })
        ),
        format!(
            "- settlement: seq {}（id {}）",
            outcome.seq, outcome.settlement_id
        ),
    ];
    for diagnostic in &outcome.hook_diagnostics {
        lines.push(format!(
            "- hook diagnostic: [{}] {}",
            diagnostic.code(),
            diagnostic
        ));
    }
    let next_steps: Vec<String> = match (receipt_is_success, receipt_has_debt) {
        (true, true) => vec![
            "欠账卡已自动派生（依赖本卡），不要手工建卡；下一轮领取会带上".to_owned(),
            "向主 agent 汇报简洁摘要并立即结束回合——不要继续领卡、不要自行建卡、不要重复结算".to_owned(),
        ],
        (true, false) => vec![
            "向主 agent 汇报简洁摘要并立即结束回合——不要继续领卡、不要自行建卡、不要重复结算".to_owned(),
        ],
        (false, _) if blocked_skips_fix => vec![
            "受阻结算已落账（未派生 fix- 卡）；后续处置由主 agent 经 claim_task 复核决定".to_owned(),
            "向主 agent 汇报受阻原因（kind 与 reason）与处置建议，然后立即结束回合".to_owned(),
        ],
        (false, _) => vec![
            "受阻结算已落账，内核已同事务创建修复卡（见 list_tasks 的 fix- 卡）；后续处置与修复卡重派归主 agent 与处置层决定".to_owned(),
            "向主 agent 汇报受阻原因（kind 与 recurrence_of）与处置建议，然后立即结束回合".to_owned(),
        ],
    };
    Ok(render::task_write_receipt(
        format!(
            "✓ 结算完成：{}/{} → {}",
            args.slug,
            args.local_id,
            outcome.status.as_str()
        ),
        lines,
        &next_steps,
    ))
}

#[expect(
    clippy::too_many_lines,
    reason = "复核结论的呈现与派生修复卡诊断同属一份回执装配"
)]
async fn handle_review_task_ac(
    ctx: &ServerCtx,
    args: ReviewTaskAcArgs,
) -> Result<String, ForgeMcpError> {
    let Some(_) = args
        .session_id
        .clone()
        .map(|session| session.trim().to_owned())
        .filter(|session| !session.is_empty())
    else {
        return Err(session_context_missing());
    };
    let cwd = args.cwd.clone().filter(|cwd| !cwd.trim().is_empty());
    let address = ctx
        .resolver
        .resolve_with_session(args.project_path.as_deref(), cwd.as_deref())?;
    let clock = Arc::clone(&ctx.clock);
    let project_key = address.project_key;
    let slug = args.slug.clone();
    let local_id = args.local_id.clone();
    let note = non_empty(args.note.clone());
    let caller = match args.caller.as_str() {
        "main-agent" => forge_task::review::ReviewCaller::MainAgent,
        "worker" => forge_task::review::ReviewCaller::Worker,
        other => {
            return Err(ForgeMcpError::args_invalid(format!(
                "caller 词表外：{other}（合法：main-agent / worker）"
            )));
        }
    };
    let results: Vec<(String, bool, String, Vec<String>)> = args
        .results
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let criterion = non_empty(item.criterion.clone()).ok_or_else(|| {
                ForgeMcpError::args_invalid(format!(
                    "results[{index}].criterion 必填非空——判据原文逐字对齐"
                ))
            })?;
            let met = item.met.ok_or_else(|| {
                ForgeMcpError::args_invalid(format!("results[{index}].met 必填布尔"))
            })?;
            let evidence = non_empty(item.evidence.clone()).ok_or_else(|| {
                ForgeMcpError::args_invalid(format!("results[{index}].evidence 必填非空——核验凭证"))
            })?;
            Ok((
                criterion,
                met,
                evidence,
                item.sources.clone().unwrap_or_default(),
            ))
        })
        .collect::<Result<Vec<_>, ForgeMcpError>>()?;
    let runner = Arc::clone(&ctx.runner);
    let project_root = address.project_root.clone();
    let (outcome, review_diagnostics) = task_db_call!(ctx, |conn| {
        let mut conn = conn;
        let source_refs: Vec<Vec<&str>> = results
            .iter()
            .map(|(_, _, _, sources)| str_refs(sources))
            .collect();
        let verdicts: Vec<forge_task::review::ReviewVerdictItem> = results
            .iter()
            .zip(&source_refs)
            .map(
                |((criterion, met, evidence, _), sources)| forge_task::review::ReviewVerdictItem {
                    criterion,
                    met: *met,
                    evidence,
                    sources,
                },
            )
            .collect();
        let input = forge_task::review::ReviewInput {
            project_key: &project_key,
            slug: &slug,
            local_id: &local_id,
            results: &verdicts,
            note: note.as_deref(),
            caller,
        };
        let outcome = forge_task::review::review_task_ac(&mut conn, clock.as_ref(), &input)
            .map_err(|err| ForgeMcpError::from_task(&err))?;
        let mut diagnostics = Vec::new();
        if !matches!(outcome.result, SubmitResult::Success) {
            let repo = forge_task::repos::TaskRepo::new(&conn);
            if let Ok(Some(task_id)) = repo.container_task_id(&project_key, &slug, &local_id) {
                match forge_dispatch::escalations::resolve_open_kinds(
                    &conn,
                    clock.as_ref(),
                    &project_key,
                    &slug,
                    &task_id,
                    &[forge_dispatch::escalations::BRANCH_CHECK_KIND],
                    "判据复核未达成，任务离开已完成态",
                ) {
                    Ok(kinds) => {
                        for kind in kinds {
                            diagnostics
                                .push(format!("[escalation.resolved] {kind}（任务离开已完成态）"));
                        }
                    }
                    Err(error) => diagnostics.push(format!("[escalation.resolved] {error}")),
                }
            }
            match settle::record_review_wave(
                &conn,
                clock.as_ref(),
                runner.as_ref(),
                &project_key,
                &slug,
                &project_root,
            ) {
                Ok(Some(wave_seq)) => diagnostics.push(format!(
                    "[review-wave] recorded review-wave-{wave_seq} for {slug}（判据复核未达成）"
                )),
                Ok(None) => {}
                Err(error) => diagnostics.push(format!("[review-wave] {error}")),
            }
        }
        Ok((outcome, diagnostics))
    })?;
    let review_success = matches!(outcome.result, SubmitResult::Success);
    let mut lines = vec![format!(
        "json: {}",
        json!({
            "result": if review_success { "success" } else { "blocked" },
            "settlementSeq": outcome.settlement_seq,
            "unaligned": outcome.unaligned,
            "absorbed": outcome.absorbed,
            "derivedFixTaskRef": outcome.derived_fix_task.as_ref().map(|fix| json!({
                "slug": fix.slug,
                "localId": fix.local_id,
            })),
        })
    )];
    for verdict in &outcome.verdicts {
        lines.push(format!(
            "- {}：{}（matched: {}）",
            verdict.criterion,
            if verdict.met { "达成" } else { "未达成" },
            if matches!(verdict.matched, ReviewMatched::Definition) {
                "definition"
            } else {
                "settlement"
            }
        ));
    }
    if !outcome.unaligned.is_empty() {
        lines.push(format!("- unaligned: {}", outcome.unaligned.join(" / ")));
    }
    for diagnostic in &review_diagnostics {
        lines.push(format!("- diagnostics: {diagnostic}"));
    }
    if !outcome.absorbed.is_empty() {
        lines.push(format!("- absorbed: {}", outcome.absorbed.len()));
    }
    if let Some(fix) = &outcome.derived_fix_task {
        lines.push(format!(
            "- derivedFixTaskRef: {}/{}",
            fix.slug, fix.local_id
        ));
    }
    if let Some(diagnostics) = outcome.diagnostics.as_deref() {
        lines.push(format!("- diagnostics: {diagnostics}"));
    }
    Ok(render::task_write_receipt(
        format!(
            "✓ 判据复核完成：{}/{}（结算行 #{}，{}）",
            args.slug,
            args.local_id,
            outcome.settlement_seq,
            if review_success {
                "全部达成"
            } else {
                "存在未达成"
            }
        ),
        lines,
        &[
            "未达成时按修复卡重新派发".to_owned(),
            "有更多待复核任务则继续逐张调用".to_owned(),
        ],
    ))
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SubmitTaskArgs {
    #[schemars(description = "Container slug, e.g. \"loop-efficiency-1\".")]
    pub slug: String,
    #[schemars(description = "Local task key, e.g. \"2.2\".")]
    pub local_id: String,
    #[schemars(
        description = "Settle verdict; required unless preflight=true (then the skeleton covers the given form, or both when omitted). e.g. \"success\"."
    )]
    #[serde(default)]
    pub result: Option<SettleResultArg>,
    #[schemars(
        with = "String",
        description = "Required for success. One-line result, e.g. \"已完成：修复 X 并过 cargo gate\"."
    )]
    #[serde(default)]
    pub summary: Option<String>,
    #[schemars(
        description = "Per-AC results, one item per AC in definition order (count = this card's AC count; no criterion text). e.g. [{\"met\":true,\"evidence\":\"cargo test -p x ok\"}]."
    )]
    #[serde(default)]
    pub ac_results: Option<Vec<AcResultArg>>,
    #[schemars(
        description = "Real-machine evidence (artifacts must exist on disk); ui/public-api cards must give face+artifacts, tier paths must also appear in artifacts. e.g. {\"face\":\"ui\",\"artifacts\":[\"shots/001.png\"]}."
    )]
    #[serde(default)]
    pub evidence: Option<EvidenceArg>,
    #[schemars(
        description = "Evidence debt (ui/public-api only), e.g. {\"suite\":\"e2e\",\"specs\":[\"spec.md\"]}."
    )]
    #[serde(default)]
    pub evidence_debt: Option<EvidenceDebtArg>,
    #[schemars(
        description = "Changed files (requires commit_hash), e.g. {\"created\":[\"src/a.rs\"]}."
    )]
    #[serde(default)]
    pub files: Option<FilesArg>,
    #[schemars(
        with = "String",
        description = "Required when files declared, e.g. \"abc1234\"."
    )]
    #[serde(default)]
    pub commit_hash: Option<String>,
    #[schemars(
        description = "Gate booleans, all-or-none; compile/fmt/lint/test required. e.g. {\"compile\":true,\"fmt\":true,\"lint\":true,\"test\":true}."
    )]
    #[serde(default)]
    pub gate: Option<GateArg>,
    #[schemars(
        description = "Required for result=blocked, e.g. {\"reason\":\"...\",\"kind\":\"new-problem\"}."
    )]
    #[serde(default)]
    pub blocked: Option<BlockedArg>,
    #[schemars(
        description = "Validate only: return this card's minimal legal skeleton and per-field check results; nothing is written."
    )]
    #[serde(default)]
    pub preflight: Option<bool>,
    #[serde(default)]
    pub key_decisions: Option<Vec<String>>,
    #[serde(default)]
    pub notes: Option<String>,
    #[schemars(with = "String", description = "Hook-injected; do not fill.")]
    #[serde(default)]
    pub session_id: Option<String>,
    #[schemars(with = "String", description = "Hook-injected; do not fill.")]
    #[serde(default)]
    pub cwd: Option<String>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct AcResultArg {
    pub met: bool,
    #[schemars(
        with = "String",
        description = "One-line proof or file path, e.g. \"cargo test -p x -- --test ok\"."
    )]
    #[serde(default)]
    pub evidence: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EvidenceArg {
    #[serde(default)]
    pub face: Option<EvidenceFaceArg>,
    #[schemars(description = "Existing file paths on disk.")]
    #[serde(default)]
    pub artifacts: Option<Vec<String>>,
    #[schemars(description = "Test paths subset of artifacts.")]
    #[serde(default)]
    pub tiers: Option<TiersArg>,
    #[schemars(with = "String")]
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct TiersArg {
    #[serde(default)]
    pub integration: Option<Vec<String>>,
    #[serde(default)]
    pub unit: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EvidenceDebtArg {
    #[serde(default)]
    pub suite: Option<String>,
    #[schemars(description = "Existing e2e journey spec paths.")]
    #[serde(default)]
    pub specs: Option<Vec<String>>,
    #[schemars(with = "String")]
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct FilesArg {
    #[serde(default)]
    pub created: Vec<String>,
    #[serde(default)]
    pub modified: Vec<String>,
    #[serde(default)]
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "gate 四布尔是 MCP 入参的既有协议形状，逐项独立必填，非状态机语义"
)]
pub struct GateArg {
    pub compile: bool,
    pub fmt: bool,
    pub lint: bool,
    pub test: bool,
    #[serde(default)]
    pub coverage: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct BlockedArg {
    #[schemars(
        with = "String",
        description = "Non-empty block reason, e.g. \"环境无 dsh 运行时，无法复现\"."
    )]
    #[serde(default)]
    pub reason: Option<String>,
    #[schemars(description = "Required when blocked is given.")]
    #[serde(default)]
    pub kind: Option<BlockKindArg>,
    #[schemars(with = "String", description = "Predecessor bug id.")]
    #[serde(default)]
    pub recurrence_of: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ReviewTaskAcArgs {
    #[schemars(description = "Container slug.")]
    pub slug: String,
    #[schemars(description = "Local task key.")]
    pub local_id: String,
    #[schemars(
        with = "String",
        description = "main-agent | worker (workers rejected)."
    )]
    pub caller: String,
    #[schemars(description = "Per-AC review verdicts.")]
    pub results: Vec<ReviewResultArg>,
    #[schemars(with = "String")]
    #[serde(default)]
    pub note: Option<String>,
    #[schemars(with = "String", description = "Hook-injected; do not fill.")]
    #[serde(default)]
    pub session_id: Option<String>,
    #[schemars(with = "String", description = "Hook-injected; do not fill.")]
    #[serde(default)]
    pub cwd: Option<String>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ReviewResultArg {
    #[schemars(description = "Verbatim AC or historical item.")]
    #[serde(default)]
    pub criterion: Option<String>,
    #[serde(default)]
    pub met: Option<bool>,
    #[serde(default)]
    pub evidence: Option<String>,
    #[schemars(description = "Absorbed unalignable historical items.")]
    #[serde(default)]
    pub sources: Option<Vec<String>>,
}
