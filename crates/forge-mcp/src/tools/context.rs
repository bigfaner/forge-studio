//! 逐调用项目寻径：解析 `project_path` 为项目键与项目根，键按原始串缓存。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use forge_infra::ports::{Canonicalize, CommandRunner, EnvProbe};
use forge_infra::project_key::{KeyError, ProjectKeyDeps, resolve_project_key};

use crate::errors::ForgeMcpError;

/// 一次调用的项目上下文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectAddress {
    /// 项目归属键。
    pub project_key: String,
    /// 项目检出根（规范化真实路径）。
    pub project_root: PathBuf,
    /// 检出根的规范化路径（worktree 路径与主根不同时各自保留）。
    pub workspace_root: PathBuf,
}

/// 项目寻径器：探针注入，键按原始串缓存避免逐调用 canonicalize。
#[derive(Clone)]
pub struct ProjectResolver {
    probe: Arc<dyn EnvProbe>,
    canonicalize: Arc<dyn Canonicalize>,
    runner: Arc<dyn CommandRunner>,
    cache: Arc<Mutex<HashMap<String, ProjectAddress>>>,
}

impl std::fmt::Debug for ProjectResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectResolver").finish_non_exhaustive()
    }
}

impl ProjectResolver {
    /// 组装寻径器。
    #[must_use]
    pub fn new(
        probe: Arc<dyn EnvProbe>,
        canonicalize: Arc<dyn Canonicalize>,
        runner: Arc<dyn CommandRunner>,
    ) -> Self {
        Self {
            probe,
            canonicalize,
            runner,
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 解析本次调用的项目上下文：`project_path` 缺省取进程工作目录。
    ///
    /// # Errors
    /// 相对路径或不可达返回 `ERR_PROJECT_PATH_UNRESOLVABLE`；
    /// 空路径派生失败返回 `ERR_PROJECT_KEY_DERIVATION`。
    pub fn resolve(&self, project_path: Option<&str>) -> Result<ProjectAddress, ForgeMcpError> {
        let raw = match project_path {
            Some(raw) if !raw.trim().is_empty() => PathBuf::from(raw),
            _ => self.probe.cwd(),
        };
        let raw_str = raw.to_string_lossy().into_owned();
        if let Ok(cache) = self.cache.lock()
            && let Some(hit) = cache.get(&raw_str)
        {
            return Ok(hit.clone());
        }
        let deps = ProjectKeyDeps {
            canonicalize: self.canonicalize.as_ref(),
            runner: self.runner.as_ref(),
        };
        let resolution =
            resolve_project_key(&raw, &deps).map_err(|e| ForgeMcpError::from_key(&e))?;
        let canonical = self
            .canonicalize
            .canonical(&raw)
            .map_err(|_| ForgeMcpError::from_key(&KeyError::Unreachable(raw_str.clone())))?;
        let address = ProjectAddress {
            project_key: resolution.key,
            project_root: resolution.main_root.unwrap_or_else(|| canonical.clone()),
            workspace_root: canonical,
        };
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(raw_str, address.clone());
        }
        Ok(address)
    }

    /// 本次调用视角的 forge 根：与开库装配同源的四级发现（探针注入，测试不触生产环境）。
    #[must_use]
    pub fn forge_home(&self) -> PathBuf {
        match forge_infra::forge_home::discover_forge_home(&ProbeRef(&self.probe)) {
            Ok(home) => home.root,
            // 建目录失败时仍按兜底根寻径（与既有寻径行为一致），失败原因由开库路径显式上抛。
            Err(_) => forge_infra::forge_home::user_default_root(&ProbeRef(&self.probe)),
        }
    }
}

/// `&Arc<dyn EnvProbe>` → [`EnvProbe`] 的委托适配（`discover_forge_home` 收具体实现引用）。
struct ProbeRef<'a>(&'a Arc<dyn EnvProbe>);

impl EnvProbe for ProbeRef<'_> {
    fn env_var(&self, name: &str) -> Option<String> {
        self.0.env_var(name)
    }

    fn path_exists(&self, path: &std::path::Path) -> bool {
        self.0.path_exists(path)
    }

    fn cwd(&self) -> PathBuf {
        self.0.cwd()
    }
}
