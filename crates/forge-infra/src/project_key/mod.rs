//! 项目键派生与主检出归拢。
//!
//! 流程：可达性门（绝对路径且真实可达）→ 规范化真实路径 → 落在
//! `.forge/worktrees/` 下才经命令执行器现查 `git worktree list --porcelain`
//! 归拢到主检出 → `扁平化路径@sha256 前 8 位` 派生。不查项目注册表。

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::ports::{Canonicalize, CommandRunner, RunError};

/// 项目键派生失败。
#[derive(Debug, Error)]
pub enum KeyError {
    /// `project_path` 是相对路径。
    #[error("project_path 必须是绝对路径，收到相对路径：{0}")]
    RelativePath(String),
    /// `project_path` 指向不可达路径。
    #[error("project_path 指向的路径不可达：{0}")]
    Unreachable(String),
    /// 路径为空或空白，无归属可派生。
    #[error("项目键派生失败：路径为空或空白")]
    Derivation,
}

impl KeyError {
    /// 结构化错误码。
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            KeyError::RelativePath(_) | KeyError::Unreachable(_) => "ERR_PROJECT_PATH_UNRESOLVABLE",
            KeyError::Derivation => "ERR_PROJECT_KEY_DERIVATION",
        }
    }
}

/// 归一拼写：分隔符统一为 `\`，去尾部分隔符。派生输入大小写敏感——
/// 大小写一致性来自规范化后的真实路径，不在派生处折叠。
///
/// 为什么全平台把 `/` 归一为 `\`：dsh-forge@91a4736d 的参照实现
/// `lib/path/src/path-key.ts` 的 `normalizeDirSpelling` 不分平台无条件归一，
/// 键算法是跨语言共享的身份约定，单边改会导致同一工作区在两侧派生出不同键。
#[must_use]
pub fn normalize_dir_spelling(path: &str) -> String {
    let normalized = path.replace('/', "\\");
    normalized.trim_end_matches('\\').to_owned()
}

/// 规范路径扁平化：归一拼写后去盘符冒号，`\` 全量替换为 `-`。
/// UNC 双前导与 POSIX 前导收敛为前导 `-`。
#[must_use]
pub fn flatten_workspace_path(path: &str) -> String {
    let normalized = normalize_dir_spelling(path);
    let de_colonized = strip_drive_colon(&normalized);
    de_colonized.replace('\\', "-")
}

/// 归一拼写输入的 sha-256 前 8 位小写 hex。
#[must_use]
pub fn hash8_of_path(path: &str) -> String {
    let digest = Sha256::digest(normalize_dir_spelling(path).as_bytes());
    let mut hex = String::with_capacity(8);
    for byte in &digest[..4] {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// 工作区派生目录名单源：`{flatten}@{hash8}`。
#[must_use]
pub fn derive_dir_name(canonical: &str) -> String {
    format!(
        "{}@{}",
        flatten_workspace_path(canonical),
        hash8_of_path(canonical)
    )
}

/// worktree 检出形态触发标记：路径落在 `.forge/worktrees/` 段内。
#[must_use]
pub fn is_in_worktree_marker(path: &str) -> bool {
    let bytes = path.as_bytes();
    let needle = [".forge", "worktrees"];
    let mut cursor = 0;
    for part in needle {
        let Some(found) = find_segment(bytes, cursor, part) else {
            return false;
        };
        cursor = found + part.len();
    }
    true
}

/// 在 `bytes[cursor..]` 里找 `[/\\]<part>[/\\]` 段，返回该前导分隔符的下标。
fn find_segment(bytes: &[u8], from: usize, part: &str) -> Option<usize> {
    let part_bytes = part.as_bytes();
    let mut start = from;
    while start < bytes.len() {
        let candidate = &bytes[start..];
        let rel = find_subslice(candidate, part_bytes)?;
        let before_ok = rel > 0 && matches!(candidate[rel - 1], b'/' | b'\\');
        let after_idx = rel + part_bytes.len();
        let after_ok = candidate
            .get(after_idx)
            .is_some_and(|b| matches!(b, b'/' | b'\\'));
        if before_ok && after_ok {
            return Some(start + rel);
        }
        start += rel + 1;
    }
    None
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|i| &hay[*i..*i + needle.len()] == needle)
}

/// `git worktree list --porcelain` 的一个条目。
#[derive(Debug, Clone)]
pub struct WorktreeEntry {
    /// worktree 绝对路径（git 输出原样，正斜杠口径）。
    pub path: String,
    /// 分支行原值（`refs/heads/x`）；缺席为 `None`。
    pub branch: Option<String>,
}

/// porcelain 输出解析：空行分块，主检出行恒为清单首条目。
#[must_use]
pub fn parse_worktree_porcelain(output: &str) -> Vec<WorktreeEntry> {
    let mut entries = Vec::new();
    let mut current: Option<WorktreeEntry> = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("worktree ") {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            current = Some(WorktreeEntry {
                path: rest.to_owned(),
                branch: None,
            });
        } else if let Some(rest) = trimmed.strip_prefix("branch ")
            && let Some(entry) = current.as_mut()
        {
            entry.branch = Some(rest.to_owned());
        }
    }
    if let Some(entry) = current.take() {
        entries.push(entry);
    }
    entries
}

/// 成员判定：目录落本仓 worktree 清单任一条目子树内（拼写归一后前缀比对）。
#[must_use]
pub fn is_in_worktree_tree(entries: &[WorktreeEntry], dir: &str) -> bool {
    let dir_key = normalize_fs_path(dir);
    entries.iter().any(|entry| {
        let entry_key = normalize_fs_path(&entry.path);
        dir_key == entry_key || dir_key.starts_with(&format!("{entry_key}/"))
    })
}

/// 比对键归一：分隔符统一为 `/`、去尾部、小写折叠。
fn normalize_fs_path(path: &str) -> String {
    let slashed = path.replace('\\', "/");
    slashed.trim_end_matches('/').to_lowercase()
}

/// 主根拼写随样本路径风格改写（键派生拼写敏感——写读两侧键全等）。
#[must_use]
fn match_path_spelling(sample: &str, path: &str) -> String {
    if sample.contains('\\') {
        path.replace('/', "\\")
    } else {
        path.replace('\\', "/")
    }
}

/// 项目键解析的注入缝：规范化函数与命令执行器。
pub struct ProjectKeyDeps<'a> {
    /// 路径规范化缝。
    pub canonicalize: &'a dyn Canonicalize,
    /// git porcelain 等命令执行缝。
    pub runner: &'a dyn CommandRunner,
}

impl std::fmt::Debug for ProjectKeyDeps<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectKeyDeps").finish_non_exhaustive()
    }
}

/// 主检出归拢结果。
#[derive(Debug, Clone)]
pub struct ProjectKeyResolution {
    /// 派生的项目键。
    pub key: String,
    /// 归拢成功时的主检出根（规范化真实路径）。
    pub main_root: Option<PathBuf>,
    /// 是否经 git 现查归拢到主检出。
    pub rolled_up: bool,
    /// 回退原因（git 失败或清单不含样本路径时在场）。
    pub fallback_reason: Option<String>,
}

/// 项目键解析：可达性门 → 规范化 → worktree 标记预检 → git 归拢 → 派生。
///
/// # Errors
///
/// 相对路径返回 [`KeyError::RelativePath`]，不可达路径返回
/// [`KeyError::Unreachable`]，空或空白路径返回 [`KeyError::Derivation`]。
pub fn resolve_project_key(
    raw: &Path,
    deps: &ProjectKeyDeps<'_>,
) -> Result<ProjectKeyResolution, KeyError> {
    let raw_str = raw.to_string_lossy();
    if raw_str.trim().is_empty() {
        return Err(KeyError::Derivation);
    }
    if !raw.has_root() {
        return Err(KeyError::RelativePath(raw_str.into_owned()));
    }
    let canonical = deps
        .canonicalize
        .canonical(raw)
        .map_err(|_| KeyError::Unreachable(raw_str.into_owned()))?;
    let canonical_str = canonical.to_string_lossy().into_owned();
    let canonical_str = if canonical_str.trim().is_empty() {
        return Err(KeyError::Derivation);
    } else {
        canonical_str
    };

    if !is_in_worktree_marker(&canonical_str) {
        return Ok(ProjectKeyResolution {
            key: derive_dir_name(&canonical_str),
            main_root: None,
            rolled_up: false,
            fallback_reason: None,
        });
    }

    let run = deps.runner.run(
        "git",
        &["worktree", "list", "--porcelain"],
        Some(&canonical),
    );
    let (entries, run_failure) = match run {
        Ok(output) if output.code == 0 => (parse_worktree_porcelain(&output.stdout), None),
        Ok(output) => (
            Vec::new(),
            Some(fallback_from_run_error(&RunError {
                message: format!(
                    "git worktree list --porcelain 退出码 {}：{}",
                    output.code,
                    output.stderr.trim()
                ),
            })),
        ),
        Err(err) => (Vec::new(), Some(fallback_from_run_error(&err))),
    };

    if run_failure.is_some() || entries.is_empty() {
        return Ok(fallback_resolution(
            &canonical_str,
            run_failure.unwrap_or_else(|| "porcelain 清单为空（非 git 检出）".to_owned()),
        ));
    }
    if !is_in_worktree_tree(&entries, &canonical_str) {
        return Ok(fallback_resolution(
            &canonical_str,
            "porcelain 清单不含 cwd（非本仓 worktree）——回退 cwd 键".to_owned(),
        ));
    }

    let main = match_path_spelling(&canonical_str, &entries[0].path);
    let main_path = PathBuf::from(&main);
    let main_canonical = deps.canonicalize.canonical(&main_path).unwrap_or(main_path);
    let main_str = main_canonical.to_string_lossy().into_owned();
    Ok(ProjectKeyResolution {
        key: derive_dir_name(&main_str),
        main_root: Some(main_canonical),
        rolled_up: true,
        fallback_reason: None,
    })
}

fn fallback_from_run_error(err: &RunError) -> String {
    format!("git porcelain 探针失败 fail-soft：{}", err.message)
}

fn fallback_resolution(canonical: &str, reason: String) -> ProjectKeyResolution {
    ProjectKeyResolution {
        key: derive_dir_name(canonical),
        main_root: None,
        rolled_up: false,
        fallback_reason: Some(reason),
    }
}

/// 去盘符冒号（`Z:\a` → `Z\a`）；非盘符拼写原样。
fn strip_drive_colon(normalized: &str) -> String {
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        format!("{}{}", bytes[0] as char, &normalized[2..])
    } else {
        normalized.to_owned()
    }
}
