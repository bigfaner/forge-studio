//! 目录键注册表：基座键、项目键与规格键共九键，解析为纯函数零 IO。
//!
//! 描述文本与参照实现的 `forge_dirs` 输出逐字一致；带参键的参数经 `DirParams`
//! 传入，依赖键按注册序先解析（注册表按依赖序登记）。

use std::collections::BTreeMap;
use std::path::PathBuf;

use thiserror::Error;

use crate::project_key::derive_dir_name;

/// 目录参数集：参数名 → 参数值。
pub type DirParams = BTreeMap<String, String>;

/// 同名键的已解析结果集：目录键 → 解析路径。
pub type ResolvedByName = BTreeMap<&'static str, PathBuf>;

/// 解析期的目录事实来源。
#[derive(Debug, Clone)]
pub struct DirSources {
    /// 发现到的 forge 根。
    pub forge_home: PathBuf,
    /// 项目的检出根（规范化真实路径）。
    pub workspace_root: PathBuf,
    /// 项目主检出根（worktree 归拢后；与检出根同形）。
    pub project_root: PathBuf,
}

/// 目录键解析失败。
#[derive(Debug, Error)]
pub enum DirError {
    /// 目录键未知。
    #[error("未知目录键 {key}，合法键：{}", valid.join("、"))]
    UnknownKey {
        /// 收到的未知键。
        key: String,
        /// 注册表合法键全集。
        valid: Vec<String>,
    },
    /// 带参键缺参数。
    #[error("目录键 {key} 缺参数 {param}")]
    MissingParam {
        /// 目录键。
        key: &'static str,
        /// 缺失的参数名。
        param: &'static str,
    },
    /// 依赖键尚未解析。
    #[error("目录键 {key} 的依赖 {dep} 未解析")]
    UnresolvedDep {
        /// 目录键。
        key: &'static str,
        /// 缺失的依赖键。
        dep: String,
    },
}

impl DirError {
    /// 结构化错误码。
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            DirError::UnknownKey { .. }
            | DirError::MissingParam { .. }
            | DirError::UnresolvedDep { .. } => "ERR_DIR_PATH_INVALID",
        }
    }
}

/// 目录键解析闭包：来源、已解析依赖与参数 → 解析路径。
type ResolveFn = fn(&DirSources, &ResolvedByName, &DirParams) -> Result<PathBuf, DirError>;

/// 注册表条目：键、描述、依赖、参数与解析规则。
#[derive(Clone, Debug)]
pub struct DirKeyEntry {
    /// 目录键。
    pub key: &'static str,
    /// 描述文本（与参照逐字一致）。
    pub description: &'static str,
    /// 依赖键或来源名。
    pub deps: &'static [&'static str],
    /// 所需参数名（空 = 无参键）。
    pub params: &'static [&'static str],
    /// 解析规则（纯函数零 IO）。
    resolve: ResolveFn,
}

impl DirKeyEntry {
    /// 执行本条目的解析规则。
    ///
    /// # Errors
    ///
    /// 缺参数或依赖键未解析时报错。
    pub fn resolve(
        &self,
        sources: &DirSources,
        resolved: &ResolvedByName,
        params: &DirParams,
    ) -> Result<PathBuf, DirError> {
        (self.resolve)(sources, resolved, params)
    }
}

/// 注册表：九键按依赖序登记。
#[must_use]
pub fn registry() -> Vec<DirKeyEntry> {
    vec![
        DirKeyEntry {
            key: "forge.home",
            description: "forge 根",
            deps: &[],
            params: &[],
            resolve: |sources, _resolved, _params| Ok(sources.forge_home.clone()),
        },
        DirKeyEntry {
            key: "project.runtime_dir",
            description: "项目运行时产物根目录",
            deps: &["forge.home", "projectRoot"],
            params: &[],
            resolve: |sources, _resolved, _params| {
                Ok(sources
                    .forge_home
                    .join("projects")
                    .join(derive_dir_name(&sources.project_root.to_string_lossy())))
            },
        },
        DirKeyEntry {
            key: "project.docs_dir",
            description: "文档位置",
            deps: &["workspaceRoot"],
            params: &[],
            resolve: |sources, _resolved, _params| {
                Ok(sources.workspace_root.join(".forge").join("docs"))
            },
        },
        DirKeyEntry {
            key: "project.probes_dir",
            description: "探针目录（一次性验证脚本与取证产物；先检索知识库已有结论再探索，探索只读求证、不改产品代码；适用：复现缺陷、判别根因、核验外部或官方机械的承重假设、走查取证，回答「事实是什么」；按 <bugId>（缺陷链）或 <主题> 分子目录；顶层须有 .md 结论文件——验证了什么、怎么验、结论、证据引用；不入 git；需长期保留的结论经 learn 技能进知识库）",
            deps: &["workspaceRoot"],
            params: &[],
            resolve: |sources, _resolved, _params| {
                Ok(sources.workspace_root.join(".forge").join("probes"))
            },
        },
        DirKeyEntry {
            key: "project.spikes_dir",
            description: "Spike 目录（方案级不确定时的探索验证结论与脚本；适用：对接外部系统、引入第三方库或新机制之前，回答「可不可行、什么形态、代价多大」；按 <主题> 分子目录；须有 README.md——问题、结论（可行 / 不可行 / 条件可行）、关键取舍、证据，脚本仅作佐证；不入 git；需长期保留的结论经 learn 技能进知识库）",
            deps: &["workspaceRoot"],
            params: &[],
            resolve: |sources, _resolved, _params| {
                Ok(sources.workspace_root.join(".forge").join("spikes"))
            },
        },
        DirKeyEntry {
            key: "project.tmp_dir",
            description: "工作区临时区",
            deps: &["workspaceRoot"],
            params: &[],
            resolve: |sources, _resolved, _params| {
                Ok(sources.workspace_root.join(".forge").join("tmp"))
            },
        },
        DirKeyEntry {
            key: "project.worktrees_dir",
            description: "Worktree根目录",
            deps: &["workspaceRoot"],
            params: &[],
            resolve: |sources, _resolved, _params| {
                Ok(sources.workspace_root.join(".forge").join("worktrees"))
            },
        },
        DirKeyEntry {
            key: "spec.dir",
            description: "规格目录",
            deps: &["workspaceRoot"],
            params: &["slug"],
            resolve: |sources, _resolved, params| {
                let slug = require_param("spec.dir", params, "slug")?;
                Ok(sources
                    .workspace_root
                    .join(".forge")
                    .join("specs")
                    .join(slug))
            },
        },
        DirKeyEntry {
            key: "spec.dossier_dir",
            description: "任务卷宗目录",
            deps: &["spec.dir"],
            params: &["slug", "localId"],
            resolve: |_sources, resolved, params| {
                let local_id = require_param("spec.dossier_dir", params, "localId")?;
                let spec_dir = resolved.get("spec.dir").ok_or(DirError::UnresolvedDep {
                    key: "spec.dossier_dir",
                    dep: "spec.dir".to_owned(),
                })?;
                Ok(spec_dir.join("issues").join(local_id))
            },
        },
    ]
}

fn require_param(
    key: &'static str,
    params: &DirParams,
    name: &'static str,
) -> Result<String, DirError> {
    params
        .get(name)
        .cloned()
        .ok_or(DirError::MissingParam { key, param: name })
}

/// 单个键的解析结果。
#[derive(Debug, Clone)]
pub struct ResolvedDir {
    /// 目录键。
    pub key: &'static str,
    /// 描述文本。
    pub description: &'static str,
    /// 所需参数名。
    pub params: Vec<&'static str>,
    /// 解析出的路径；带参键缺参时为 `None`。
    pub dir: Option<PathBuf>,
}

/// 注册表解析结果：逐键解析行。
#[derive(Debug, Clone)]
pub struct ResolvedDirs {
    /// 按注册序排列的解析行。
    pub dirs: Vec<ResolvedDir>,
}

impl ResolvedDirs {
    /// 取指定键的解析行。
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&ResolvedDir> {
        self.dirs.iter().find(|d| d.key == key)
    }
}

/// 解析注册表全部条目：无参键给路径，带参键参数齐备时给路径、缺参时路径为空。
///
/// # Errors
///
/// 依赖键未解析时报错。
pub fn resolve(
    entries: &[DirKeyEntry],
    sources: &DirSources,
    params: &DirParams,
) -> Result<ResolvedDirs, DirError> {
    let mut resolved: ResolvedByName = BTreeMap::new();
    let mut dirs = Vec::with_capacity(entries.len());
    for entry in entries {
        let complete = entry.params.iter().all(|name| params.contains_key(*name));
        let dir = if complete {
            let path = entry.resolve(sources, &resolved, params)?;
            resolved.insert(entry.key, path.clone());
            Some(path)
        } else {
            None
        };
        dirs.push(ResolvedDir {
            key: entry.key,
            description: entry.description,
            params: entry.params.to_vec(),
            dir,
        });
    }
    Ok(ResolvedDirs { dirs })
}
