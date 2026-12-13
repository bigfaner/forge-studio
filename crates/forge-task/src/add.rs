//! 建卡写动词：单张与批量、先校验后落库。
//!
//! 语义对齐 dsh `plugins/task-loop/host/domain/tasks/add.ts@91a4736d`：
//! 批量 = 收集制校验（任一项不合格整批拒绝、零落库）→ 全过后单事务两遍式写入
//! （①全量任务行 ②同事务连依赖边）；单张 = 事务内解析依赖后写入。
//! 校验项的逐条拒收（判据、档位、范围、专家、环、修复链）由后续任务承接，本模块先落骨架。
//!
//! 局部键分配纯函数见本文件下半部（`allocate_local_id`）。

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use rusqlite::Connection;

use crate::audit::{AuditActor, AuditAppend, TaskRecordRepo};
use crate::errors::{BatchItemError, TaskError};
use crate::repos::{NewTask, TaskRepo};

pub const CONTAINER_SLUG_FIX_HINT: &str =
    "容器 slug 禁裸 fix- 前缀（fix 判别单源化——前缀冒用即身份歧义）";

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
}

#[derive(Debug)]
pub struct AddTaskResult {
    pub task_id: String,
    pub slug: String,
    pub local_id: String,
}

/// 单张建卡：task_tasks 行 → task_edges 行 → task_records 行单事务全成全败。
pub fn add_task(
    conn: &Connection,
    clock: &dyn Clock,
    input: &AddTaskInput<'_>,
) -> Result<AddTaskResult, TaskError> {
    assert_container_slug_allowed(input.project_key, input.slug)?;
    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);

    let tx = conn.unchecked_transaction()?;
    let repo = TaskRepo::new(&tx);
    let existing = repo.local_ids_in_container(input.project_key, input.slug)?;
    let refs = existing.iter().map(String::as_str).collect::<Vec<_>>();
    let local_id = allocate_local_id(&refs, LocalKeyPrefix::Numeric);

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
            fix_of_task_id: None,
        },
        &now,
    )?;
    for dep_id in &depends {
        repo.insert_edge(&task_id, dep_id, "manual", &now)?;
    }
    append_add_record(&tx, clock, &task_id)?;
    tx.commit()?;

    Ok(AddTaskResult {
        task_id,
        slug: input.slug.to_owned(),
        local_id,
    })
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
    let errors = collect_batch_errors(input);
    if !errors.is_empty() {
        return Err(TaskError::BatchInvalid {
            project_key: input.project_key.to_owned(),
            slug: input.slug.to_owned(),
            errors,
        });
    }
    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);

    let tx = conn.unchecked_transaction()?;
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

/// 收集制校验：错误逐项累积、零 fail-fast。
fn collect_batch_errors(input: &BatchAddTasksInput<'_>) -> Vec<BatchItemError> {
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
    errors
}

const SCOPE_KEYS: [&str; 3] = ["created", "modified", "removed"];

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
