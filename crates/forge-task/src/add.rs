//! 建卡写动词：单张与批量、先校验后落库。
//!
//! 语义对齐 dsh `plugins/task-loop/host/domain/tasks/add.ts@91a4736d`：
//! 批量 = 收集制校验（任一项不合格整批拒绝、零落库）→ 全过后单事务两遍式写入
//! （①全量任务行 ②同事务连依赖边）；单张 = 事务内解析依赖后写入。
//! 校验项的逐条拒收：标题、判据、档位词表与规格档位子集按 dsh 正本落在批量收集制校验
//! （`collectItemErrors`，add_tasks 工具为批量薄壳）；专家键、环、修复链由后续任务承接。
//!
//! 修复链径：带 `source_task` 的请求按修复卡处理——
//! 去重（同源 + 未终态 + brief 相等 + context 键序无关相等 → 复用既有卡并按需补写判据）、
//! `block_source` 径建 `fix-<n>` 卡并在同一事务把源任务置为受阻、挂 fix-chain 等待边、
//! 写 auto-block 审计行；不带 `block_source` 的走 `disc-<n>` 商议径，源任务零触碰。
//! 链深上溯（fix_chain_depth）沿 fix_of 列计算。
//!
//! 局部键分配纯函数见本文件下半部（`allocate_local_id`）。

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use forge_infra::tiers::Tier;
use rusqlite::{Connection, TransactionBehavior};

use crate::audit::{AuditActor, AuditAppend, TaskRecordRepo};
use crate::errors::{BatchItemError, TaskError};
use crate::machines::{TaskAction, TaskStatus, machines};
use crate::repos::{NewTask, ReusableFixTaskRow, TaskRepo};

pub const CONTAINER_SLUG_FIX_HINT: &str =
    "容器 slug 禁裸 fix- 前缀（fix 判别单源化——前缀冒用即身份歧义）";

/// fix 链深上限（口径 = dsh contracts `FIX_CHAIN_DEPTH_LIMIT` = 6）。
pub const FIX_CHAIN_DEPTH_LIMIT: u64 = 6;

fn assert_container_slug_allowed(project_key: &str, slug: &str) -> Result<(), TaskError> {
    if slug.starts_with("fix-") {
        return Err(TaskError::ContainerSlugInvalid {
            project_key: project_key.to_owned(),
            slug: slug.to_owned(),
        });
    }
    Ok(())
}

#[derive(Debug)]
pub struct AddTaskInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub title: &'a str,
    pub brief: Option<&'a str>,
    pub acceptance_criteria_json: Option<&'a str>,
    pub priority: Option<&'a str>,
    pub tiers_json: Option<&'a str>,
    pub scope_json: Option<&'a str>,
    pub context_json: Option<&'a str>,
    pub depends_on: &'a [&'a str],
    /// 修复链源任务的容器内局部键（fix 判别单源：带源即 fix_of 关系）。
    pub source_task: Option<&'a str>,
    /// 要求阻塞源任务（fix 径）：同事务置源为受阻、挂 fix-chain 等待边、写审计行。
    pub block_source: bool,
}

#[derive(Debug)]
pub struct AddTaskResult {
    pub task_id: String,
    pub slug: String,
    pub local_id: String,
    /// 任务级去重命中既有卡（纯读复用，本次请求未建新行）。
    pub reused: bool,
    /// 复用命中时既有卡判据为空而本次判据合格，同事务补写了 ac_json。
    pub ac_backfilled: bool,
}

/// 单张建卡：task_tasks 行 → task_edges 行 → task_records 行单事务全成全败；卡面校验按
/// dsh 正本落在批量径，单张径仅修复链与内部装配使用，不带卡面门。
pub fn add_task(
    conn: &Connection,
    clock: &dyn Clock,
    input: &AddTaskInput<'_>,
) -> Result<AddTaskResult, TaskError> {
    assert_container_slug_allowed(input.project_key, input.slug)?;
    assert_fix_input_contract(input)?;
    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let result = add_task_in_tx(&tx, clock, input)?;
    tx.commit()?;
    Ok(result)
}

/// 事务内建卡主体：调用方持有事务（受阻结算的修复卡挂点在同一事务承接，见 fixchain.rs）。
pub fn add_task_in_tx(
    conn: &Connection,
    clock: &dyn Clock,
    input: &AddTaskInput<'_>,
) -> Result<AddTaskResult, TaskError> {
    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);

    let repo = TaskRepo::new(conn);

    let source_id = match input.source_task {
        Some(local_id) => Some(
            repo.container_task_id(input.project_key, input.slug, local_id)?
                .ok_or_else(|| TaskError::TaskNotFound {
                    project_key: input.project_key.to_owned(),
                    task_id: local_id.to_owned(),
                })?,
        ),
        None => None,
    };

    if let Some(source_id) = &source_id
        && let Some(hit) = match_reusable_fix_card(&repo, input, source_id)?
    {
        let ac_backfilled = backfill_reuse_ac(conn, clock, &hit, input.acceptance_criteria_json)?;
        return Ok(AddTaskResult {
            task_id: hit.id,
            slug: hit.slug,
            local_id: hit.local_id,
            reused: true,
            ac_backfilled,
        });
    }

    if let Some(source_id) = &source_id {
        assert_fix_source_status(&repo, input, source_id)?;
        if input.block_source {
            let depth = fix_chain_depth(&repo, source_id)?;
            crate::fixchain::assert_fix_chain_depth_allowed(depth)?;
        }
    }

    let existing = repo.local_ids_in_container(input.project_key, input.slug)?;
    let refs = existing.iter().map(String::as_str).collect::<Vec<_>>();
    let prefix = match (&input.source_task, input.block_source) {
        (Some(_), true) => LocalKeyPrefix::Fix,
        (Some(_), false) => LocalKeyPrefix::Disc,
        (None, _) => LocalKeyPrefix::Numeric,
    };
    let local_id = allocate_local_id(&refs, prefix);

    let mut depends = Vec::with_capacity(input.depends_on.len());
    for &dep_local_id in input.depends_on {
        let dep_id = repo
            .container_task_id(input.project_key, input.slug, dep_local_id)?
            .ok_or_else(|| TaskError::TaskNotFound {
                project_key: input.project_key.to_owned(),
                task_id: dep_local_id.to_owned(),
            })?;
        depends.push(dep_id);
    }

    if input.block_source
        && let Some(source_id) = &source_id
    {
        assert_fix_dep_acyclic(&repo, input, &local_id, source_id, &depends)?;
    }

    let task_id = repo.insert_task(
        input.project_key,
        &NewTask {
            slug: input.slug,
            local_id: &local_id,
            title: input.title,
            brief: input.brief,
            ac_json: input.acceptance_criteria_json,
            priority: input.priority,
            tiers_json: input.tiers_json,
            scope_json: input.scope_json,
            context_json: input.context_json,
            fix_of_task_id: source_id.as_deref(),
        },
        &now,
    )?;
    for dep_id in &depends {
        repo.insert_edge(&task_id, dep_id, "manual", &now)?;
    }
    if input.block_source {
        let source = source_id
            .as_deref()
            .ok_or_else(|| TaskError::ToolArgsInvalid {
                detail: "block_source=true 需要 source_task 成对出现".to_owned(),
            })?;
        repo.insert_edge(source, &task_id, "fix-chain", &now)?;
        auto_block_source(conn, clock, &repo, input.project_key, source)?;
    }
    append_add_record(conn, clock, &task_id)?;

    Ok(AddTaskResult {
        task_id,
        slug: input.slug.to_owned(),
        local_id,
        reused: false,
        ac_backfilled: false,
    })
}

/// fix 链入参契约：block_source 与 source_task 必须成对。
fn assert_fix_input_contract(input: &AddTaskInput<'_>) -> Result<(), TaskError> {
    if input.block_source && input.source_task.is_none() {
        return Err(TaskError::ToolArgsInvalid {
            detail: "blockSource=true 需要 sourceTask 成对出现（fix 链协议数据面）".to_owned(),
        });
    }
    Ok(())
}

/// block-source 径增量环校验（对齐 dsh add.ts ⑦）：新卡依赖 D 沿既有出边可达源 S 即成环
/// （D === S 两步环直报），回报 [S, T, D, …, S] 完整环路径（'slug/localId' 复合自然键，
/// 首尾相接）。不带 block_source 的新节点无入边、结构性无环，不做图遍历。
fn assert_fix_dep_acyclic(
    repo: &TaskRepo<'_>,
    input: &AddTaskInput<'_>,
    local_id: &str,
    source_id: &str,
    depends: &[String],
) -> Result<(), TaskError> {
    let source_key = composite_key(repo, input.slug, source_id)?;
    let task_key = format!("{}/{local_id}", input.slug);
    for dep_id in depends {
        let hop = find_path_through_out_edges(repo, dep_id, source_id)?;
        if let Some(hop) = hop {
            let mut path = Vec::with_capacity(hop.len() + 2);
            path.push(source_key);
            path.push(task_key.clone());
            for id in &hop {
                path.push(composite_key(repo, input.slug, id)?);
            }
            return Err(TaskError::CycleDetected {
                task_id: local_id.to_owned(),
                path,
            });
        }
    }
    Ok(())
}

/// 可达性 DFS（对齐 dsh findPathThroughOutEdges）：沿出边自 from 搜到 target，命中返回
/// [from, …, target] 全量路径。
fn find_path_through_out_edges(
    repo: &TaskRepo<'_>,
    from: &str,
    target: &str,
) -> Result<Option<Vec<String>>, TaskError> {
    let mut parent: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
    visited.insert(from.to_owned());
    let mut stack = vec![from.to_owned()];
    while let Some(cur) = stack.pop() {
        if cur == target {
            let mut path = vec![cur.clone()];
            let mut node = cur;
            while node != from {
                let prev = parent[&node].clone();
                path.push(prev.clone());
                node = prev;
            }
            path.reverse();
            return Ok(Some(path));
        }
        for next in repo.out_edge_prerequisites(&cur)? {
            if visited.insert(next.clone()) {
                parent.insert(next.clone(), cur.clone());
                stack.push(next);
            }
        }
    }
    Ok(None)
}

fn composite_key(repo: &TaskRepo<'_>, slug: &str, task_id: &str) -> Result<String, TaskError> {
    let local_id = repo
        .local_id_of(task_id)?
        .unwrap_or_else(|| task_id.to_owned());
    Ok(format!("{slug}/{local_id}"))
}

/// 任务级去重（修复请求）：同源未终态候选 + brief 相等 + context 键序无关相等即命中，
/// 命中即复用既有卡；不命中返回 None 走正常建卡径。
fn match_reusable_fix_card(
    repo: &TaskRepo<'_>,
    input: &AddTaskInput<'_>,
    source_id: &str,
) -> Result<Option<ReusableFixTaskRow>, TaskError> {
    let Some(hit) = repo.find_reusable_fix_task(source_id)? else {
        return Ok(None);
    };
    let context_matches =
        canonical_context(hit.context_json.as_deref()) == canonical_context(input.context_json);
    if hit.brief.as_deref() != input.brief || !context_matches {
        return Ok(None);
    }
    Ok(Some(hit))
}

/// 修复链源状态守卫：blocked 源必须走 fix 径（block_source=true）；
/// fix 径对执行中与终态源 fail-loud（挂不了等待边）。
fn assert_fix_source_status(
    repo: &TaskRepo<'_>,
    input: &AddTaskInput<'_>,
    source_id: &str,
) -> Result<(), TaskError> {
    let status = repo
        .status_of(input.project_key, source_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: source_id.to_owned(),
        })?;
    let status = parse_task_status(&status)?;
    let source_ref = input.source_task.unwrap_or_default();
    if status == TaskStatus::Blocked && !input.block_source {
        return Err(TaskError::ToolArgsInvalid {
            detail: format!(
                "源任务 {input_slug}/{source_ref} 已 blocked——block_source 缺省或为 false",
                input_slug = input.slug
            ),
        });
    }
    if input.block_source && status == TaskStatus::InProgress {
        return Err(TaskError::ToolArgsInvalid {
            detail: format!("源任务 {}/{source_ref} 正在执行——不可阻塞挂接", input.slug),
        });
    }
    if input.block_source && status.is_terminal() {
        return Err(TaskError::ToolArgsInvalid {
            detail: format!("源任务 {}/{source_ref} 已终态——不可阻塞挂接", input.slug),
        });
    }
    Ok(())
}

/// block-source 写路径内聚效果（对齐 dsh appendAutoBlock）：源同事务置 blocked +
/// auto-block 审计行；源已 blocked 时状态不变（自环不登记、不校验）。
fn auto_block_source(
    conn: &Connection,
    clock: &dyn Clock,
    repo: &TaskRepo<'_>,
    project_key: &str,
    source_id: &str,
) -> Result<(), TaskError> {
    let status = repo.status_of(project_key, source_id)?;
    let Some(status) = status else {
        return Err(TaskError::TaskNotFound {
            project_key: project_key.to_owned(),
            task_id: source_id.to_owned(),
        });
    };
    if status == TaskStatus::Blocked.as_str() {
        return Ok(());
    }
    let from = parse_task_status(&status)?;
    if !machines().is_action_allowed(from, TaskStatus::Blocked, TaskAction::AutoBlock) {
        return Err(TaskError::ActionNotAllowed {
            action: TaskAction::AutoBlock.as_str().to_owned(),
            from: from.as_str().to_owned(),
            to: TaskStatus::Blocked.as_str().to_owned(),
        });
    }
    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);
    repo.set_status(project_key, source_id, TaskStatus::Blocked.as_str(), &now)?;
    TaskRecordRepo::new(conn, clock).append(&AuditAppend {
        task_id: source_id,
        verb: "auto-block",
        from_status: Some(from.as_str()),
        to_status: Some(TaskStatus::Blocked.as_str()),
        note: None,
        payload_json: None,
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::Core,
        session_id: None,
    })
}

/// fix 去重命中时的 AC 补写（对齐 dsh backfillReuseAc）：既有卡判据为空或不合格而
/// 本次判据合格 → 同事务 UPDATE ac_json + 追加 verb='update-ac' 审计行。
fn backfill_reuse_ac(
    conn: &Connection,
    clock: &dyn Clock,
    hit: &ReusableFixTaskRow,
    ac_json: Option<&str>,
) -> Result<bool, TaskError> {
    if !ac_json_is_valid(ac_json) || ac_json_is_valid(hit.ac_json.as_deref()) {
        return Ok(false);
    }
    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);
    let ac = ac_json.unwrap_or_default();
    TaskRepo::new(conn).set_ac_json(&hit.id, ac, &now)?;
    TaskRecordRepo::new(conn, clock).append(&AuditAppend {
        task_id: &hit.id,
        verb: "update-ac",
        from_status: None,
        to_status: None,
        note: None,
        payload_json: Some(ac),
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::Core,
        session_id: None,
    })?;
    Ok(true)
}

/// 判据合格谓词（对齐 dsh acceptanceCriteriaIssue 的合取面）：非空数组且无空白条目。
fn ac_json_is_valid(ac_json: Option<&str>) -> bool {
    let Some(json) = ac_json else {
        return false;
    };
    let Ok(items) = serde_json::from_str::<Vec<String>>(json) else {
        return false;
    };
    !items.is_empty() && items.iter().all(|item| !item.trim().is_empty())
}

/// context_json 规范形（键序无关）：KEY=VALUE 条目数组按键排序后比较；解析失败原样区分。
fn canonical_context(context_json: Option<&str>) -> Option<String> {
    let json = context_json?;
    let Ok(entries) = serde_json::from_str::<Vec<String>>(json) else {
        return Some(json.to_owned());
    };
    let mut keyed: Vec<(&str, &str)> = entries
        .iter()
        .map(|entry| {
            let (key, _) = entry.split_once('=').unwrap_or((entry.as_str(), ""));
            (key, entry.as_str())
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(b.0));
    let sorted: Vec<&str> = keyed.into_iter().map(|(_, entry)| entry).collect();
    Some(serde_json::to_string(&sorted).unwrap_or_else(|_| json.to_owned()))
}

fn parse_task_status(value: &str) -> Result<TaskStatus, TaskError> {
    TaskStatus::all()
        .into_iter()
        .find(|status| status.as_str() == value)
        .ok_or_else(|| TaskError::InvalidStoredStatus(value.to_owned()))
}

/// 链深上溯（对齐 dsh fixOfAncestry 口径）：沿 fix_of 列计数 `fix-<n>` 形制祖先，
/// 深度 = fix 祖先数 + 1；disc 继任不耗深（遍历不中断、计数跳过）。
pub fn fix_chain_depth(repo: &TaskRepo<'_>, source_task_id: &str) -> Result<u64, TaskError> {
    let ancestors = repo.fix_of_ancestry(source_task_id)?;
    let fix_count = ancestors
        .iter()
        .filter(|ancestor| is_fix_local_id(&ancestor.local_id))
        .count();
    Ok(u64::try_from(fix_count).unwrap_or(u64::MAX) + 1)
}

fn is_fix_local_id(local_id: &str) -> bool {
    local_id
        .strip_prefix("fix-")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
}

#[derive(Debug)]
pub struct BatchAddTaskItem<'a> {
    pub local_id: &'a str,
    pub title: &'a str,
    pub brief: Option<&'a str>,
    pub acceptance_criteria_json: Option<&'a str>,
    pub priority: Option<&'a str>,
    pub tiers_json: Option<&'a str>,
    pub scope_json: Option<&'a str>,
    pub context_json: Option<&'a str>,
    pub depends_on: &'a [&'a str],
    pub before: &'a [&'a str],
}

#[derive(Debug)]
pub struct BatchAddTasksInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    /// 规格档位集（调用方传入，内核不读规格域）；None = 不做档位子集门。
    pub spec_tiers: Option<&'a [Tier]>,
    pub tasks: &'a [BatchAddTaskItem<'a>],
}

#[derive(Debug)]
pub struct BatchAddItemResult {
    pub local_id: String,
    pub task_id: String,
    pub slug: String,
}

/// 批量建卡：收集制校验（零写点）→ 任一项不合格整批拒绝 → 全过后整批单事务两遍式落库
/// （①全量任务行 ②同事务连依赖边，批内互引解析为批内 localId）。
pub fn batch_add_tasks(
    conn: &Connection,
    clock: &dyn Clock,
    input: &BatchAddTasksInput<'_>,
) -> Result<Vec<BatchAddItemResult>, TaskError> {
    assert_container_slug_allowed(input.project_key, input.slug)?;
    let errors = collect_batch_errors(conn, input)?;
    if !errors.is_empty() {
        return Err(TaskError::BatchInvalid {
            project_key: input.project_key.to_owned(),
            slug: input.slug.to_owned(),
            errors,
        });
    }
    if let Some(raw_cycle) = find_batch_cycle(conn, input)? {
        let repo = TaskRepo::new(conn);
        let declared: std::collections::HashSet<&str> =
            input.tasks.iter().map(|item| item.local_id).collect();
        let path = raw_cycle
            .iter()
            .map(|node| batch_composite_key(&repo, input.slug, node, &declared))
            .collect::<Result<Vec<_>, _>>()?;
        return Err(TaskError::CycleDetected {
            task_id: raw_cycle[0].clone(),
            path,
        });
    }
    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);

    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let repo = TaskRepo::new(&tx);
    let mut ids = Vec::with_capacity(input.tasks.len());
    for item in input.tasks {
        let task_id = repo.insert_task(
            input.project_key,
            &NewTask {
                slug: input.slug,
                local_id: item.local_id,
                title: item.title,
                brief: item.brief,
                ac_json: item.acceptance_criteria_json,
                priority: item.priority,
                tiers_json: item.tiers_json,
                scope_json: item.scope_json,
                context_json: item.context_json,
                fix_of_task_id: None,
            },
            &now,
        )?;
        append_add_record(&tx, clock, &task_id)?;
        ids.push((item.local_id.to_owned(), task_id));
    }

    for (item, (_, self_id)) in input.tasks.iter().zip(ids.iter()) {
        for &dep_local_id in item.depends_on {
            if let Some(dep_id) = resolve_ref(&repo, &ids, input, dep_local_id)? {
                repo.insert_edge(self_id, &dep_id, "manual", &now)?;
            }
        }
        for &successor_local_id in item.before {
            if let Some(successor_id) = resolve_ref(&repo, &ids, input, successor_local_id)? {
                repo.insert_edge(&successor_id, self_id, "manual", &now)?;
            }
        }
    }
    tx.commit()?;

    Ok(ids
        .into_iter()
        .map(|(local_id, task_id)| BatchAddItemResult {
            local_id,
            task_id,
            slug: input.slug.to_owned(),
        })
        .collect())
}

fn resolve_ref(
    repo: &TaskRepo<'_>,
    ids: &[(String, String)],
    input: &BatchAddTasksInput<'_>,
    local_id: &str,
) -> Result<Option<String>, TaskError> {
    if let Some((_, id)) = ids.iter().find(|(batch_id, _)| batch_id == local_id) {
        return Ok(Some(id.clone()));
    }
    repo.container_task_id(input.project_key, input.slug, local_id)
}

/// 收集制校验：错误逐项累积、零 fail-fast。依赖引用（dependsOn / before）在此一并解析：
/// 未命中批内 localId 或容器既有任务即悬空、整批拒绝。
fn collect_batch_errors(
    conn: &Connection,
    input: &BatchAddTasksInput<'_>,
) -> Result<Vec<BatchItemError>, TaskError> {
    let mut errors = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for (index, item) in input.tasks.iter().enumerate() {
        if item.local_id.trim().is_empty() {
            errors.push(BatchItemError {
                index,
                field: "localId",
                code: "ERR_DUP_LOCAL_ID",
                message: "localId 缺席".to_owned(),
                fix_hint: "每条任务必带批内唯一 localId（如 '2.1'）",
            });
        } else if let Some(first) = seen.iter().position(|seen_id| *seen_id == item.local_id) {
            errors.push(BatchItemError {
                index,
                field: "localId",
                code: "ERR_DUP_LOCAL_ID",
                message: format!("localId '{}' 批内重复（首现 #{first}）", item.local_id),
                fix_hint: "批内 localId 唯一——批内互引用 localId 表达，重复即全批拒绝",
            });
        } else {
            seen.push(item.local_id);
        }
        if item.title.trim().is_empty() {
            errors.push(item_error(
                index,
                "title",
                "ERR_TITLE_REQUIRED",
                "标题非空".to_owned(),
                "每条任务必带非空标题",
            ));
        }
        if !ac_json_is_valid(item.acceptance_criteria_json) {
            errors.push(item_error(
                index,
                "ac",
                "ERR_AC_INVALID",
                "判据须是非空数组且无空白条目".to_owned(),
                "每条任务必带至少一条非空白验收判据",
            ));
        }
        if let Some(error) = validate_tiers(index, item.tiers_json, input.spec_tiers) {
            errors.push(error);
        }
        if let Some(json) = item.scope_json
            && let Some(error) = validate_scope_json(index, json)
        {
            errors.push(error);
        }
        if let Some(json) = item.context_json
            && let Some(error) = validate_context_json(index, json)
        {
            errors.push(error);
        }
    }
    let repo = TaskRepo::new(conn);
    let declared: std::collections::HashSet<&str> =
        input.tasks.iter().map(|item| item.local_id).collect();
    for (index, item) in input.tasks.iter().enumerate() {
        for (field, refs) in [("dependsOn", item.depends_on), ("before", item.before)] {
            for &reference in refs {
                if declared.contains(reference) {
                    continue;
                }
                if repo
                    .container_task_id(input.project_key, input.slug, reference)?
                    .is_none()
                {
                    errors.push(item_error(
                        index,
                        field,
                        "ERR_TASK_NOT_FOUND",
                        format!("依赖 '{reference}' 未命中批内或容器既有任务"),
                        "依赖引用批内 localId 或容器既有任务的局部键",
                    ));
                }
            }
        }
    }
    Ok(errors)
}

/// 批内环校验（对齐 dsh 批量对照的三色 DFS）：新批边（dependsOn 与 before 双向）联合
/// 容器既有边建图，命中回边即返回环节点原始键序列（首尾相接）。
fn find_batch_cycle(
    conn: &Connection,
    input: &BatchAddTasksInput<'_>,
) -> Result<Option<Vec<String>>, TaskError> {
    let repo = TaskRepo::new(conn);
    let declared: std::collections::HashSet<&str> =
        input.tasks.iter().map(|item| item.local_id).collect();
    let resolve = |reference: &str| -> Result<String, TaskError> {
        if declared.contains(reference) {
            return Ok(reference.to_owned());
        }
        Ok(repo
            .container_task_id(input.project_key, input.slug, reference)?
            .unwrap_or_else(|| reference.to_owned()))
    };
    let mut adjacency: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for item in input.tasks {
        for &dep in item.depends_on {
            adjacency
                .entry(item.local_id.to_owned())
                .or_default()
                .push(resolve(dep)?);
        }
        for &successor in item.before {
            let successor_node = resolve(successor)?;
            adjacency
                .entry(successor_node)
                .or_default()
                .push(item.local_id.to_owned());
        }
    }
    for (waiter, prerequisite) in repo.container_edges(input.project_key, input.slug)? {
        adjacency.entry(waiter).or_default().push(prerequisite);
    }

    let mut color: std::collections::HashMap<String, u8> = std::collections::HashMap::new();
    let mut stack: Vec<String> = Vec::new();
    let mut roots = repo.container_task_ids(input.project_key, input.slug)?;
    roots.extend(input.tasks.iter().map(|item| item.local_id.to_owned()));
    for root in &roots {
        if color.get(root).copied().unwrap_or(0) == 0
            && let Some(raw_cycle) = dfs_cycle(root, &adjacency, &mut color, &mut stack)
        {
            return Ok(Some(raw_cycle));
        }
    }
    Ok(None)
}

/// 三色 DFS（对齐 dsh validate.ts ②）：命中灰节点回边即闭环（栈切片 + 回边终点，首尾同节点）。
fn dfs_cycle(
    node: &str,
    adjacency: &std::collections::HashMap<String, Vec<String>>,
    color: &mut std::collections::HashMap<String, u8>,
    stack: &mut Vec<String>,
) -> Option<Vec<String>> {
    const GRAY: u8 = 1;
    const BLACK: u8 = 2;
    color.insert(node.to_owned(), GRAY);
    stack.push(node.to_owned());
    for next in adjacency.get(node).into_iter().flatten() {
        match color.get(next).copied().unwrap_or(0) {
            0 => {
                if let Some(cycle) = dfs_cycle(next, adjacency, color, stack) {
                    return Some(cycle);
                }
            }
            GRAY => {
                let start = stack.iter().position(|entry| entry == next)?;
                let mut cycle = stack[start..].to_vec();
                cycle.push(next.clone());
                return Some(cycle);
            }
            _ => {}
        }
    }
    stack.pop();
    color.insert(node.to_owned(), BLACK);
    None
}

fn batch_composite_key(
    repo: &TaskRepo<'_>,
    slug: &str,
    node: &str,
    declared: &std::collections::HashSet<&str>,
) -> Result<String, TaskError> {
    let local_id = if declared.contains(node) {
        node.to_owned()
    } else {
        repo.local_id_of(node)?.unwrap_or_else(|| node.to_owned())
    };
    Ok(format!("{slug}/{local_id}"))
}

const SCOPE_KEYS: [&str; 3] = ["created", "modified", "removed"];

fn tiers_json_strings(tiers_json: &str) -> Option<Vec<String>> {
    let values = serde_json::from_str::<Vec<serde_json::Value>>(tiers_json).ok()?;
    values
        .into_iter()
        .map(|value| value.as_str().map(str::to_owned))
        .collect()
}

fn validate_tiers(
    index: usize,
    tiers_json: Option<&str>,
    spec_tiers: Option<&[Tier]>,
) -> Option<BatchItemError> {
    let invalid = |message: String| {
        item_error(
            index,
            "tiers",
            "ERR_TIERS_INVALID",
            message,
            "tiers 须是非空字符串数组，各值属六档词表 \
             (ui / public-api / internal-api / function / chore / docs)",
        )
    };
    let Some(json) = tiers_json else {
        return Some(invalid("tiers 缺席".to_owned()));
    };
    let Some(values) = tiers_json_strings(json) else {
        return Some(invalid("tiers 须是字符串数组".to_owned()));
    };
    if values.is_empty() {
        return Some(invalid("tiers 为空".to_owned()));
    }
    let mut tiers = Vec::with_capacity(values.len());
    for value in &values {
        let Some(tier) = Tier::parse(value) else {
            return Some(invalid(format!("档位 '{value}' 不在六档词表内")));
        };
        tiers.push(tier);
    }
    if let Some(spec_tiers) = spec_tiers
        && tiers.iter().any(|tier| !spec_tiers.contains(tier))
    {
        return Some(item_error(
            index,
            "tiers",
            "ERR_TIERS_NOT_IN_SPEC",
            format!(
                "档位超出规格档位集 [{}]",
                spec_tiers
                    .iter()
                    .map(|tier| tier.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            "任务档位须是调用方传入的规格档位集的子集",
        ));
    }
    None
}

fn item_error(
    index: usize,
    field: &'static str,
    code: &'static str,
    message: String,
    fix_hint: &'static str,
) -> BatchItemError {
    BatchItemError {
        index,
        field,
        code,
        message,
        fix_hint,
    }
}

fn scope_json_value(json: &str) -> Option<serde_json::Value> {
    serde_json::from_str(json).ok()
}

fn validate_scope_json(index: usize, json: &str) -> Option<BatchItemError> {
    let invalid = |message: String| {
        item_error(
            index,
            "scope",
            "ERR_SCOPE_INVALID",
            message,
            "scope 形制 {created[], modified[], removed[]}，各键为字符串数组，元素为相对路径",
        )
    };
    let value = scope_json_value(json)?;
    let Some(map) = value.as_object() else {
        return Some(invalid("scope 须是对象".to_owned()));
    };
    let unknown: Vec<&str> = map
        .keys()
        .map(String::as_str)
        .filter(|key| !SCOPE_KEYS.contains(key))
        .collect();
    if let Some(first) = unknown.first() {
        return Some(item_error(
            index,
            "scope",
            "ERR_SCOPE_UNKNOWN_KEY",
            format!("scope 含未知键 '{first}'"),
            "scope 只允许 created / modified / removed 三键",
        ));
    }
    let mut seen_paths: Vec<&str> = Vec::new();
    for key in SCOPE_KEYS {
        let Some(entries) = map.get(key) else {
            continue;
        };
        let Some(list) = entries.as_array() else {
            return Some(invalid(format!("scope.{key} 须是字符串数组")));
        };
        for entry in list {
            let Some(path) = entry.as_str() else {
                return Some(invalid(format!("scope.{key} 含非字符串条目")));
            };
            if path.is_empty() || is_absolute_path(path) {
                return Some(if path.is_empty() {
                    invalid(format!("scope.{key} 含空路径"))
                } else {
                    item_error(
                        index,
                        "scope",
                        "ERR_SCOPE_ABSOLUTE_PATH",
                        format!("scope.{key} 含绝对路径 '{path}'"),
                        "范围元素须是相对项目根的路径，分隔符用正斜杠",
                    )
                });
            }
            if seen_paths.contains(&path) {
                return Some(item_error(
                    index,
                    "scope",
                    "ERR_SCOPE_CROSS_ARRAY_DUP",
                    format!("路径 '{path}' 跨列表重复"),
                    "同一路径只能出现在一个键的列表里",
                ));
            }
            seen_paths.push(path);
        }
    }
    None
}

fn is_absolute_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes[0] == b'/'
        || bytes[0] == b'\\'
        || (bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic())
}

fn validate_context_json(index: usize, json: &str) -> Option<BatchItemError> {
    let invalid = |message: String| {
        item_error(
            index,
            "context",
            "ERR_CONTEXT_INVALID",
            message,
            "context 须是 KEY=VALUE 字符串数组，键唯一且非空",
        )
    };
    let value = scope_json_value(json)?;
    let Some(entries) = value.as_array() else {
        return Some(invalid("context 须是字符串数组".to_owned()));
    };
    let mut seen_keys: Vec<&str> = Vec::new();
    for entry in entries {
        let Some(text) = entry.as_str() else {
            return Some(invalid("context 含非字符串条目".to_owned()));
        };
        let Some((key, _)) = text.split_once('=') else {
            return Some(invalid(format!("context 条目 '{text}' 缺 '='")));
        };
        if key.is_empty() {
            return Some(invalid("context 键为空".to_owned()));
        }
        if seen_keys.contains(&key) {
            return Some(invalid(format!("context 键 '{key}' 重复")));
        }
        seen_keys.push(key);
    }
    None
}

fn append_add_record(conn: &Connection, clock: &dyn Clock, task_id: &str) -> Result<(), TaskError> {
    TaskRecordRepo::new(conn, clock).append(&AuditAppend {
        task_id,
        verb: "add",
        from_status: None,
        to_status: None,
        note: None,
        payload_json: None,
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::PluginTool,
        session_id: None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalKeyPrefix {
    Numeric,
    Fix,
    Disc,
}

#[must_use]
pub fn allocate_local_id(existing: &[&str], prefix: LocalKeyPrefix) -> String {
    match prefix {
        LocalKeyPrefix::Numeric => allocate_numeric(existing),
        LocalKeyPrefix::Fix => allocate_prefixed(existing, "fix-"),
        LocalKeyPrefix::Disc => allocate_prefixed(existing, "disc-"),
    }
}

fn allocate_numeric(existing: &[&str]) -> String {
    let mut max_major = 0;
    let mut max_minor = 0;
    let mut seen = false;
    for local_id in existing {
        let Some((major, minor)) = parse_major_minor(local_id) else {
            continue;
        };
        if !seen || major > max_major || (major == max_major && minor > max_minor) {
            seen = true;
            max_major = major;
            max_minor = minor;
        }
    }
    if seen {
        format!("{max_major}.{}", max_minor + 1)
    } else {
        "1.1".to_string()
    }
}

fn parse_major_minor(local_id: &str) -> Option<(u64, u64)> {
    let (major, minor) = match local_id.split_once('.') {
        Some((major, minor)) => (major, minor),
        None => (local_id, "0"),
    };
    if major.is_empty() || minor.is_empty() || !minor.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((major.parse().ok()?, minor.parse().ok()?))
}

fn allocate_prefixed(existing: &[&str], head: &str) -> String {
    let max_n = existing
        .iter()
        .filter_map(|local_id| local_id.strip_prefix(head))
        .filter_map(|rest| rest.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    format!("{head}{}", max_n + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_empty_container_starts_at_first_major() {
        assert_eq!(allocate_local_id(&[], LocalKeyPrefix::Numeric), "1.1");
    }

    #[test]
    fn numeric_advances_minor_of_max_major() {
        assert_eq!(
            allocate_local_id(&["1.1", "1.9", "2.3"], LocalKeyPrefix::Numeric),
            "2.4"
        );
    }

    #[test]
    fn numeric_single_segment_counts_as_minor_zero() {
        assert_eq!(allocate_local_id(&["3"], LocalKeyPrefix::Numeric), "3.1");
        assert_eq!(
            allocate_local_id(&["3", "2.9"], LocalKeyPrefix::Numeric),
            "3.1"
        );
    }

    #[test]
    fn numeric_non_major_keys_do_not_advance() {
        assert_eq!(
            allocate_local_id(&["fix-9", "disc-3"], LocalKeyPrefix::Numeric),
            "1.1"
        );
    }

    #[test]
    fn numeric_ignores_malformed_keys() {
        assert_eq!(
            allocate_local_id(&["2.x", "x.4", "1..2", "-1.3"], LocalKeyPrefix::Numeric),
            "1.1"
        );
    }

    #[test]
    fn numeric_advances_past_large_minor_gap() {
        assert_eq!(
            allocate_local_id(&["1.99"], LocalKeyPrefix::Numeric),
            "1.100"
        );
    }

    #[test]
    fn fix_takes_max_and_adds_one() {
        assert_eq!(
            allocate_local_id(&["fix-1", "fix-3"], LocalKeyPrefix::Fix),
            "fix-4"
        );
    }

    #[test]
    fn fix_counts_independently_of_disc_and_numeric() {
        assert_eq!(
            allocate_local_id(&["disc-2", "2.7"], LocalKeyPrefix::Fix),
            "fix-1"
        );
        assert_eq!(
            allocate_local_id(&["fix-5", "2.7"], LocalKeyPrefix::Disc),
            "disc-1"
        );
    }

    #[test]
    fn fix_ignores_non_numeric_suffixes() {
        assert_eq!(
            allocate_local_id(&["fix-x", "fix-"], LocalKeyPrefix::Fix),
            "fix-1"
        );
    }

    #[test]
    fn scope_is_whatever_the_caller_passes_per_container() {
        assert_eq!(allocate_local_id(&["2.9"], LocalKeyPrefix::Numeric), "2.10");
        assert_eq!(
            allocate_local_id(&["2.9", "3.1"], LocalKeyPrefix::Numeric),
            "3.2"
        );
    }
}
