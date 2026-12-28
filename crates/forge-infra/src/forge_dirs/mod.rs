use std::collections::BTreeMap;
use std::path::PathBuf;

use thiserror::Error;

use crate::project_key::derive_dir_name;

pub type DirParams = BTreeMap<String, String>;

pub type ResolvedByName = BTreeMap<&'static str, PathBuf>;

#[derive(Debug, Clone)]
pub struct DirSources {
    pub forge_home: PathBuf,
    pub workspace_root: PathBuf,
    pub project_root: PathBuf,
}

#[derive(Debug, Error)]
pub enum DirError {
    #[error("未知目录键 {key}，合法键：{}", valid.join("、"))]
    UnknownKey { key: String, valid: Vec<String> },
    #[error("目录键 {key} 缺参数 {param}")]
    MissingParam {
        key: &'static str,
        param: &'static str,
    },
    #[error("目录键 {key} 的依赖 {dep} 未解析")]
    UnresolvedDep { key: &'static str, dep: String },
}

impl DirError {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            DirError::UnknownKey { .. }
            | DirError::MissingParam { .. }
            | DirError::UnresolvedDep { .. } => "ERR_DIR_PATH_INVALID",
        }
    }
}

type ResolveFn = fn(&DirSources, &ResolvedByName, &DirParams) -> Result<PathBuf, DirError>;

#[derive(Clone, Debug)]
pub struct DirKeyEntry {
    pub key: &'static str,
    pub description: &'static str,
    pub deps: &'static [&'static str],
    pub params: &'static [&'static str],
    resolve: ResolveFn,
}

impl DirKeyEntry {
    pub fn resolve(
        &self,
        sources: &DirSources,
        resolved: &ResolvedByName,
        params: &DirParams,
    ) -> Result<PathBuf, DirError> {
        (self.resolve)(sources, resolved, params)
    }
}

// 注册序即依赖解析序：被依赖键必须排在依赖它的键之前；description 与参照实现逐字对齐。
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
            key: "capabilities.home",
            description: "自定义技能与专家正本根目录（capabilities/，含 skills/、experts/、manifest.json、digests.json）",
            deps: &["forge.home"],
            params: &[],
            resolve: |_sources, resolved, _params| {
                let home = resolved.get("forge.home").ok_or(DirError::UnresolvedDep {
                    key: "capabilities.home",
                    dep: "forge.home".to_owned(),
                })?;
                Ok(home.join("capabilities"))
            },
        },
    ]
    .into_iter()
    .chain(project_entries())
    .chain(task_loop_entries())
    .collect()
}

fn project_entries() -> Vec<DirKeyEntry> {
    vec![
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

fn task_loop_entries() -> Vec<DirKeyEntry> {
    vec![
        DirKeyEntry {
            key: "task_loop.runtime_dir",
            description: "任务循环运行时数据根（dispatch 派发日志与各任务目录在此）",
            deps: &["project.runtime_dir"],
            params: &[],
            resolve: |_sources, resolved, _params| {
                let runtime =
                    resolved
                        .get("project.runtime_dir")
                        .ok_or(DirError::UnresolvedDep {
                            key: "task_loop.runtime_dir",
                            dep: "project.runtime_dir".to_owned(),
                        })?;
                Ok(runtime.join("task-dispatch"))
            },
        },
        DirKeyEntry {
            key: "task_loop.task_dir",
            description: "任务循环任务目录（resume.md 进度文件与证据产物在此）",
            deps: &["task_loop.runtime_dir"],
            params: &["slug", "localId"],
            resolve: |_sources, resolved, params| {
                let slug = require_param("task_loop.task_dir", params, "slug")?;
                let local_id = require_param("task_loop.task_dir", params, "localId")?;
                let runtime =
                    resolved
                        .get("task_loop.runtime_dir")
                        .ok_or(DirError::UnresolvedDep {
                            key: "task_loop.task_dir",
                            dep: "task_loop.runtime_dir".to_owned(),
                        })?;
                Ok(runtime.join(slug).join(local_id))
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

#[derive(Debug, Clone)]
pub struct ResolvedDir {
    pub key: &'static str,
    pub description: &'static str,
    pub params: Vec<&'static str>,
    pub dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct ResolvedDirs {
    pub dirs: Vec<ResolvedDir>,
}

impl ResolvedDirs {
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&ResolvedDir> {
        self.dirs.iter().find(|d| d.key == key)
    }
}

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
