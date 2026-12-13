use forge_infra::tiers::Tier;
use forge_task::add::{AddTaskInput, BatchAddTaskItem, BatchAddTasksInput};
use forge_task::repos::TaskRepo;
use forge_task::update::UpdateTaskInput;
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

use crate::errors::ForgeMcpError;
use crate::render;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::spec_tools::{ctx_route, dyn_tool_route, non_empty};
use crate::tools::task_db_call;

pub(crate) fn task_card_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![route_add_tasks()?, route_update_task()?])
}

fn route_add_tasks() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<AddTasksArgs>(
        "add_tasks",
        "Submit a batch of task cards to one container in a single call (single item = batch of one). The whole batch is validated before any write: any invalid item rejects the entire batch with zero rows written and every problem reported at once. Never split a batch across calls. Each item needs a batch-unique localId, non-empty title, expert key (^[a-z][a-z0-9-]*$), non-empty delivery tiers (subset of ui / public-api / internal-api / function / chore / docs when a spec with the same slug exists), and verbatim acceptance criteria (no paraphrasing when decomposing a spec). depends_on declares prerequisites by localId (batch members or existing container tasks); dangling refs or cycles reject the batch. fix_of ({localId, blockSource?}) requests a fix/discussion card: blockSource defaults to true and blocks the source task in the same transaction — the returned localId is server-allocated (fix-<n> / disc-<n>).",
        ctx_route!(handle_add_tasks),
    )
}

fn route_update_task() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<UpdateTaskArgs>(
        "update_task",
        "Update one task card's fields or adjust dependencies incrementally. Only pending / blocked / suspended cards are editable — locked statuses are rejected (use transition_task / requeue_task first). fix source and chain depth are immutable. depends_on is incremental ({add[], remove[]}); the graph is re-checked for cycles after the change and a rejected cycle leaves dependencies untouched.",
        ctx_route!(handle_update_task),
    )
}

fn expert_form_ok(expert: &str) -> bool {
    let mut chars = expert.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        }
        _ => false,
    }
}

fn batch_problem(index: usize, field: &str, code: &str, message: String, fix_hint: &str) -> Value {
    let mut object = serde_json::Map::new();
    object.insert("index".into(), json!(index));
    object.insert("field".into(), json!(field));
    object.insert("code".into(), json!(code));
    object.insert("message".into(), Value::String(message));
    object.insert("fixHint".into(), json!(fix_hint));
    Value::Object(object)
}

fn given(value: Option<&str>) -> bool {
    value.is_some_and(|v| !v.trim().is_empty())
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TierArg {
    Ui,
    PublicApi,
    InternalApi,
    Function,
    Chore,
    Docs,
}

impl TierArg {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ui => "ui",
            Self::PublicApi => "public-api",
            Self::InternalApi => "internal-api",
            Self::Function => "function",
            Self::Chore => "chore",
            Self::Docs => "docs",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub enum PriorityArg {
    P0,
    P1,
    P2,
}

impl PriorityArg {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::P0 => "P0",
            Self::P1 => "P1",
            Self::P2 => "P2",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ComplexityArg {
    Low,
    Medium,
    High,
}

impl ComplexityArg {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

fn validate_batch_fields(items: &[AddTaskItemArg]) -> Result<(), ForgeMcpError> {
    let mut problems: Vec<Value> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if !given(item.local_id.as_deref()) {
            problems.push(batch_problem(
                index,
                "local_id",
                "ERR_INPUT_CONTRACT",
                "local_id 缺席或空白".to_owned(),
                "local_id 必填——批内唯一，修复卡须为 fix-<n> / disc-<n> 形",
            ));
        }
        if !given(item.title.as_deref()) {
            problems.push(batch_problem(
                index,
                "title",
                "ERR_INPUT_CONTRACT",
                "title 缺席或空白".to_owned(),
                "title 必填非空",
            ));
        }
        match item.expert.as_deref() {
            None | Some("") => problems.push(batch_problem(
                index,
                "expert",
                "ERR_EXPERT_REQUIRED",
                "expert 缺席".to_owned(),
                "expert 必填——指派专家键",
            )),
            Some(expert) if !expert_form_ok(expert) => problems.push(batch_problem(
                index,
                "expert",
                "ERR_EXPERT_INVALID",
                format!("expert '{expert}' 形制须为 ^[a-z][a-z0-9-]*$"),
                "修正专家键形制后整批重交",
            )),
            Some(_) => {}
        }
        if let Some(context) = &item.context {
            let mut seen: Vec<&str> = Vec::new();
            for entry in context {
                let Some((key, _)) = entry.split_once('=').filter(|(key, _)| !key.is_empty())
                else {
                    problems.push(batch_problem(
                        index,
                        "context",
                        "ERR_CONTEXT_INVALID",
                        format!("context 项 '{entry}' 缺 KEY=VALUE 形"),
                        "每条 context 项写作 KEY=VALUE，键唯一非空",
                    ));
                    continue;
                };
                if seen.contains(&key) {
                    problems.push(batch_problem(
                        index,
                        "context",
                        "ERR_CONTEXT_INVALID",
                        format!("context 键 '{key}' 重复"),
                        "context 键唯一——合并同键条目后整批重交",
                    ));
                } else {
                    seen.push(key);
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(ForgeMcpError::spec_with(
            "ERR_BATCH_INVALID",
            format!("整批不合格：{} 项问题", problems.len()),
            json!({ "code": "ERR_BATCH_INVALID", "errors": problems }),
        ))
    }
}

async fn spec_tiers_for(
    ctx: &ServerCtx,
    project_key: &str,
    slug: &str,
) -> Result<Option<Vec<Tier>>, ForgeMcpError> {
    let key = project_key.to_owned();
    let slug = slug.to_owned();
    let tiers = ctx
        .db
        .call(move |service| match service.find_spec(&key, &slug) {
            Ok(Some(spec)) => Ok(Some(spec.tiers)),
            Ok(None) => Ok(None),
            Err(err) => Err(ForgeMcpError::from_spec(&err)),
        })
        .await?;
    Ok(tiers
        .filter(|tiers| !tiers.is_empty())
        .map(|tiers| tiers.iter().filter_map(|tier| Tier::parse(tier)).collect()))
}

struct AddedCard {
    local_id: String,
    task_id: String,
    reused: bool,
}

struct CardExtras {
    expert: String,
    complexity: Option<String>,
}

struct OwnedItem {
    local_id: String,
    title: String,
    brief: Option<String>,
    ac_json: Option<String>,
    priority: Option<String>,
    complexity: Option<String>,
    tiers_json: Option<String>,
    scope_json: Option<String>,
    context_json: Option<String>,
    depends_on: Vec<String>,
    fix_local_id: Option<String>,
    block_source: bool,
    expert: Option<String>,
}

fn scope_json_of(scope: &ScopeArg) -> String {
    json!({
        "created": scope.created.clone().unwrap_or_default(),
        "modified": scope.modified.clone().unwrap_or_default(),
        "removed": scope.removed.clone().unwrap_or_default(),
    })
    .to_string()
}

fn context_json_of(entries: &[String]) -> String {
    Value::Object(
        entries
            .iter()
            .filter_map(|entry| entry.split_once('='))
            .map(|(key, value)| (key.to_owned(), Value::String(value.to_owned())))
            .collect::<serde_json::Map<String, Value>>(),
    )
    .to_string()
}

fn str_refs(values: &[String]) -> Vec<&str> {
    values.iter().map(String::as_str).collect()
}

#[expect(
    clippy::too_many_lines,
    reason = "开库-校验-建卡-专家补写-回执是同一调用内的连续装配，按事务步骤拆分会把写径打散到不可读"
)]
async fn handle_add_tasks(ctx: &ServerCtx, args: AddTasksArgs) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    validate_batch_fields(&args.tasks)?;
    let spec_tiers = spec_tiers_for(ctx, &address.project_key, &args.slug).await?;
    let owned: Vec<OwnedItem> = args
        .tasks
        .iter()
        .map(|item| {
            let fix_local_id = item.fix_of.as_ref().map_or(Ok(None), |fix| {
                let Some(source_local_id) = non_empty(fix.local_id.clone()) else {
                    return Err(ForgeMcpError::args_invalid(
                        "fix_of.local_id 必填非空——修复链源任务定位键".to_owned(),
                    ));
                };
                if let Some(fix_slug) = &fix.slug
                    && fix_slug != &args.slug
                {
                    return Err(ForgeMcpError::args_invalid(format!(
                        "fix_of.slug '{fix_slug}' 与容器 slug '{}' 不一致：修复链源解析限定同容器",
                        args.slug
                    )));
                }
                Ok(Some(source_local_id))
            })?;
            Ok(OwnedItem {
                local_id: item.local_id.clone().unwrap_or_default(),
                title: item.title.clone().unwrap_or_default(),
                brief: non_empty(item.brief.clone()),
                ac_json: item
                    .acceptance_criteria
                    .as_ref()
                    .map(|ac| {
                        serde_json::to_string(ac)
                            .map_err(|err| ForgeMcpError::args_invalid(err.to_string()))
                    })
                    .transpose()?,
                priority: item.priority.map(PriorityArg::as_str).map(str::to_owned),
                complexity: item
                    .complexity
                    .map(ComplexityArg::as_str)
                    .map(str::to_owned),
                tiers_json: item
                    .tiers
                    .as_ref()
                    .map(|tiers| {
                        serde_json::to_string(tiers)
                            .map_err(|err| ForgeMcpError::args_invalid(err.to_string()))
                    })
                    .transpose()?,
                scope_json: item.scope.as_ref().map(scope_json_of),
                context_json: item
                    .context
                    .as_ref()
                    .map(|entries| context_json_of(entries)),
                depends_on: item.depends_on.clone().unwrap_or_default(),
                fix_local_id,
                block_source: item
                    .fix_of
                    .as_ref()
                    .is_some_and(|fix| fix.block_source.unwrap_or(true)),
                expert: non_empty(item.expert.clone()),
            })
        })
        .collect::<Result<Vec<_>, ForgeMcpError>>()?;
    let clock = Arc::clone(&ctx.clock);
    let project_key = address.project_key;
    let slug = args.slug.clone();
    let results = task_db_call!(ctx, |conn| {
        let mut results: Vec<(AddedCard, CardExtras)> = Vec::new();

        let regular: Vec<&OwnedItem> = owned
            .iter()
            .filter(|item| item.fix_local_id.is_none())
            .collect();
        if !regular.is_empty() {
            let dep_refs: Vec<Vec<&str>> = regular
                .iter()
                .map(|item| str_refs(&item.depends_on))
                .collect();
            let items: Vec<BatchAddTaskItem> = regular
                .iter()
                .zip(&dep_refs)
                .map(|(item, deps)| BatchAddTaskItem {
                    local_id: &item.local_id,
                    title: &item.title,
                    brief: item.brief.as_deref(),
                    acceptance_criteria_json: item.ac_json.as_deref(),
                    priority: item.priority.as_deref(),
                    tiers_json: item.tiers_json.as_deref(),
                    scope_json: item.scope_json.as_deref(),
                    context_json: item.context_json.as_deref(),
                    depends_on: deps,
                    before: &[],
                })
                .collect();
            let input = BatchAddTasksInput {
                project_key: &project_key,
                slug: &slug,
                spec_tiers: spec_tiers.as_deref(),
                tasks: &items,
            };
            for added in forge_task::add::batch_add_tasks(&conn, clock.as_ref(), &input)
                .map_err(|err| ForgeMcpError::from_task(&err))?
            {
                let extras = regular
                    .iter()
                    .find(|item| item.local_id == added.local_id)
                    .map(|item| CardExtras {
                        expert: item.expert.clone().unwrap_or_default(),
                        complexity: item.complexity.clone(),
                    })
                    .ok_or_else(|| {
                        ForgeMcpError::args_invalid(format!(
                            "批内结果 {} 无法映射回入参项",
                            added.local_id
                        ))
                    })?;
                results.push((
                    AddedCard {
                        local_id: added.local_id,
                        task_id: added.task_id,
                        reused: false,
                    },
                    extras,
                ));
            }
        }

        for item in owned.iter().filter(|item| item.fix_local_id.is_some()) {
            let deps = str_refs(&item.depends_on);
            let input = AddTaskInput {
                project_key: &project_key,
                slug: &slug,
                title: &item.title,
                brief: item.brief.as_deref(),
                acceptance_criteria_json: item.ac_json.as_deref(),
                priority: item.priority.as_deref(),
                tiers_json: item.tiers_json.as_deref(),
                scope_json: item.scope_json.as_deref(),
                context_json: item.context_json.as_deref(),
                depends_on: &deps,
                source_task: item.fix_local_id.as_deref(),
                block_source: item.block_source,
            };
            let added = forge_task::add::add_task(&conn, clock.as_ref(), &input)
                .map_err(|err| ForgeMcpError::from_task(&err))?;
            results.push((
                AddedCard {
                    local_id: added.local_id,
                    task_id: added.task_id,
                    reused: added.reused,
                },
                CardExtras {
                    expert: item.expert.clone().unwrap_or_default(),
                    complexity: item.complexity.clone(),
                },
            ));
        }

        for (card, extras) in &results {
            if card.reused {
                continue;
            }
            let input = UpdateTaskInput {
                project_key: &project_key,
                slug: &slug,
                local_id: &card.local_id,
                title: None,
                brief: None,
                expert: Some(extras.expert.as_str()),
                priority: None,
                complexity: extras.complexity.as_deref(),
                acceptance_criteria_json: None,
                tiers_json: None,
                scope_json: None,
                context_json: None,
                replace_depends_on: None,
                add_depends_on: Vec::new(),
                remove_depends_on: Vec::new(),
                fix_of: None,
                chain_depth: None,
            };
            forge_task::update::update_task(&conn, clock.as_ref(), &input)
                .map_err(|err| ForgeMcpError::from_task(&err))?;
        }
        Ok(results)
    })?;
    let added = results.iter().filter(|(card, _)| !card.reused).count();
    let reused = results.len() - added;
    let payload = json!({
        "results": results
            .iter()
            .map(|(card, _)| json!({
                "localId": card.local_id,
                "taskId": card.task_id,
                "status": if card.reused { "reused" } else { "added" },
            }))
            .collect::<Vec<_>>(),
    });
    let mut lines = vec![format!("json: {payload}")];
    for (card, _) in &results {
        lines.push(format!(
            "- {}/{} → {} ({})",
            args.slug,
            card.local_id,
            card.task_id,
            if card.reused { "reused" } else { "added" }
        ));
    }
    Ok(render::task_write_receipt(
        format!(
            "✓ 任务卡已提交：{}（新增 {added}，复用 {reused}）",
            args.slug
        ),
        lines,
        &[
            "派 task-reviewer 复核整批".to_owned(),
            "修订只经 update_task".to_owned(),
            "复核问题出在规格自身时停下呈给用户".to_owned(),
        ],
    ))
}

async fn handle_update_task(
    ctx: &ServerCtx,
    args: UpdateTaskArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let context_json = args
        .context
        .as_ref()
        .map(|entries| context_json_of(entries));
    let scope_json = args.scope.as_ref().map(scope_json_of);
    let ac_json = args
        .acceptance_criteria
        .as_ref()
        .map(|ac| {
            serde_json::to_string(ac).map_err(|err| ForgeMcpError::args_invalid(err.to_string()))
        })
        .transpose()?;
    let tiers_json = args
        .tiers
        .as_ref()
        .map(|tiers| {
            serde_json::to_string(tiers).map_err(|err| ForgeMcpError::args_invalid(err.to_string()))
        })
        .transpose()?;
    let title = non_empty(args.title.clone());
    let brief = non_empty(args.brief.clone());
    let expert = non_empty(args.expert.clone());
    let priority = args.priority.map(PriorityArg::as_str);
    let complexity = args.complexity.map(ComplexityArg::as_str);
    let clock = Arc::clone(&ctx.clock);
    let project_key = address.project_key;
    let slug = args.slug.clone();
    let local_id = args.local_id.clone();
    let depends_on = args
        .depends_on
        .clone()
        .map(|dep| (dep.add.unwrap_or_default(), dep.remove.unwrap_or_default()));
    let (result, prerequisites) = task_db_call!(ctx, |conn| {
        let input = UpdateTaskInput {
            project_key: &project_key,
            slug: &slug,
            local_id: &local_id,
            title: title.as_deref(),
            brief: brief.as_deref(),
            expert: expert.as_deref(),
            priority,
            complexity,
            acceptance_criteria_json: ac_json.as_deref(),
            tiers_json: tiers_json.as_deref(),
            scope_json: scope_json.as_deref(),
            context_json: context_json.as_deref(),
            replace_depends_on: None,
            add_depends_on: depends_on
                .as_ref()
                .map_or(Vec::new(), |(add, _)| str_refs(add)),
            remove_depends_on: depends_on
                .as_ref()
                .map_or(Vec::new(), |(_, remove)| str_refs(remove)),
            fix_of: None,
            chain_depth: None,
        };
        let result = forge_task::update::update_task(&conn, clock.as_ref(), &input)
            .map_err(|err| ForgeMcpError::from_task(&err))?;
        let repo = TaskRepo::new(&conn);
        let mut prerequisites = Vec::new();
        for (prerequisite_id, origin) in repo
            .edge_origins(&result.task_id)
            .map_err(|err| ForgeMcpError::from_task(&err))?
        {
            let local = repo
                .local_id_of(&prerequisite_id)
                .map_err(|err| ForgeMcpError::from_task(&err))?
                .unwrap_or_default();
            let status = repo
                .status_of(&project_key, &prerequisite_id)
                .map_err(|err| ForgeMcpError::from_task(&err))?
                .unwrap_or_default();
            prerequisites.push(format!("- {slug}/{local} [{status}] (origin: {origin})"));
        }
        Ok((result, prerequisites))
    })?;
    let mut lines = vec![
        format!(
            "json: {}",
            json!({
                "taskId": result.task_id,
                "localId": result.local_id,
                "status": result.status,
            })
        ),
        format!("- prerequisites: {}", prerequisites.len()),
    ];
    lines.extend(prerequisites);
    if result.restored {
        lines.push("- restored: 受阻前置补齐后同事务回到待领取".to_owned());
    }
    Ok(render::task_write_receipt(
        format!("✓ 任务卡已更新：{}/{}", args.slug, args.local_id),
        lines,
        &["改完交同一复核专家复审".to_owned()],
    ))
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct AddTasksArgs {
    #[schemars(description = "Container slug shared by every item in this batch.")]
    pub slug: String,
    #[schemars(
        description = "Task cards to add, at least one; the whole batch is validated before any write and rejected atomically."
    )]
    pub tasks: Vec<AddTaskItemArg>,
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct AddTaskItemArg {
    #[schemars(
        description = "Required; batch-unique local task key within the container (e.g. '2.1'); fix cards get a server-allocated fix-<n> / disc-<n> key."
    )]
    #[serde(default)]
    pub local_id: Option<String>,
    #[schemars(description = "Required non-empty task title.")]
    #[serde(default)]
    pub title: Option<String>,
    #[schemars(description = "Optional worker brief body.")]
    #[serde(default)]
    pub brief: Option<String>,
    #[schemars(description = "Required; expert key, form ^[a-z][a-z0-9-]*$.")]
    #[serde(default)]
    pub expert: Option<String>,
    #[schemars(
        description = "Required non-empty; delivery tiers of the deliverable (ui / public-api / internal-api / function / chore / docs); multiple tiers take the strictest interpretation."
    )]
    #[serde(default)]
    pub tiers: Option<Vec<TierArg>>,
    #[schemars(
        description = "Required non-empty; acceptance criterion list (verbatim criterion text when decomposing from a spec)."
    )]
    #[serde(default)]
    pub acceptance_criteria: Option<Vec<String>>,
    #[schemars(description = "Optional priority: P0 / P1 / P2.")]
    #[serde(default)]
    pub priority: Option<PriorityArg>,
    #[schemars(description = "Optional complexity: low / medium / high.")]
    #[serde(default)]
    pub complexity: Option<ComplexityArg>,
    #[schemars(
        description = "Optional scope {created[], modified[], removed[]}, relative forward-slash paths."
    )]
    #[serde(default)]
    pub scope: Option<ScopeArg>,
    #[schemars(
        description = "Optional context entries, each KEY=VALUE with unique non-empty keys."
    )]
    #[serde(default)]
    pub context: Option<Vec<String>>,
    #[schemars(
        description = "Optional prerequisite localIds (batch members or existing container tasks); dangling refs or cycles reject the whole batch."
    )]
    #[serde(default)]
    pub depends_on: Option<Vec<String>>,
    #[schemars(
        description = "Optional fix-chain request {slug?, localId, blockSource?}: blockSource defaults to true and blocks the source task in the same transaction; the source must be in the same container."
    )]
    #[serde(default)]
    pub fix_of: Option<FixOfArg>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ScopeArg {
    #[serde(default)]
    #[schemars(description = "Files created by this task.")]
    pub created: Option<Vec<String>>,
    #[serde(default)]
    #[schemars(description = "Files modified by this task.")]
    pub modified: Option<Vec<String>>,
    #[serde(default)]
    #[schemars(description = "Files removed by this task.")]
    pub removed: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct FixOfArg {
    #[serde(default)]
    #[schemars(
        with = "String",
        description = "Container slug of the source task; must match the batch container slug."
    )]
    pub slug: Option<String>,
    #[serde(default)]
    #[schemars(description = "Local id of the source task inside the container.")]
    pub local_id: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "Block the source task (default true): pending-wait edge + source moved to blocked in the same transaction."
    )]
    pub block_source: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct UpdateTaskArgs {
    #[schemars(description = "Container slug.")]
    pub slug: String,
    #[schemars(description = "Local task key within the container.")]
    pub local_id: String,
    #[schemars(with = "String", description = "New title (optional).")]
    #[serde(default)]
    pub title: Option<String>,
    #[schemars(with = "String", description = "New brief (optional).")]
    #[serde(default)]
    pub brief: Option<String>,
    #[schemars(
        with = "String",
        description = "New expert key, form ^[a-z][a-z0-9-]*$ (optional)."
    )]
    #[serde(default)]
    pub expert: Option<String>,
    #[schemars(description = "New priority: P0 / P1 / P2 (optional).")]
    #[serde(default)]
    pub priority: Option<PriorityArg>,
    #[schemars(description = "New complexity: low / medium / high (optional).")]
    #[serde(default)]
    pub complexity: Option<ComplexityArg>,
    #[schemars(description = "Full acceptance-criteria replacement, non-empty (optional).")]
    #[serde(default)]
    pub acceptance_criteria: Option<Vec<String>>,
    #[schemars(description = "Full tiers replacement, non-empty six-tier vocabulary (optional).")]
    #[serde(default)]
    pub tiers: Option<Vec<TierArg>>,
    #[schemars(
        description = "Full scope replacement {created[], modified[], removed[]} (optional)."
    )]
    #[serde(default)]
    pub scope: Option<ScopeArg>,
    #[schemars(description = "Full context replacement, KEY=VALUE entries (optional).")]
    #[serde(default)]
    pub context: Option<Vec<String>>,
    #[schemars(
        description = "Optional incremental dependency change {add[], remove[]}; at least one key non-empty, cycles rejected atomically."
    )]
    #[serde(default)]
    pub depends_on: Option<DependsOnArg>,
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct DependsOnArg {
    #[serde(default)]
    #[schemars(description = "Local ids to add as prerequisites.")]
    pub add: Option<Vec<String>>,
    #[serde(default)]
    #[schemars(description = "Existing prerequisite local ids to remove.")]
    pub remove: Option<Vec<String>>,
}

#[cfg(test)]
mod tests {
    use super::expert_form_ok;

    #[test]
    fn expert_form_matches_kernel_contract() {
        assert!(expert_form_ok("rust-dev"));
        assert!(expert_form_ok("a1"));
        assert!(!expert_form_ok(""));
        assert!(!expert_form_ok("Rust"));
        assert!(!expert_form_ok("1rust"));
        assert!(!expert_form_ok("rust dev"));
    }
}
