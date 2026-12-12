//! 逐调用项目寻径：解析 `project_path` 为项目键与项目根，键按原始串缓存。

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use forge_infra::ports::{Canonicalize, CommandRunner, EnvProbe};
use forge_infra::project_key::{KeyError, ProjectKeyDeps, resolve_project_key};

use crate::errors::ForgeMcpError;

/// 缺省诊断缝：原样把诊断文本写往标准错误（标准输出只走协议帧；写失败不掩盖回退行为）。
fn stderr_diag(text: &str) {
    let mut stderr = std::io::stderr();
    let _ = stderr.write_all(text.as_bytes());
}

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
    diag: Arc<dyn Fn(&str) + Send + Sync>,
}

impl std::fmt::Debug for ProjectResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectResolver").finish_non_exhaustive()
    }
}

impl ProjectResolver {
    /// 组装寻径器（诊断默认写标准错误——forge-mcp 的标准输出只能是协议帧）。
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
            diag: Arc::new(stderr_diag),
        }
    }

    /// 换用注入的诊断写出缝（测试捕获标准错误用）。
    #[must_use]
    pub fn with_diag_sink(mut self, sink: Arc<dyn Fn(&str) + Send + Sync>) -> Self {
        self.diag = sink;
        self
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
            // 建目录失败仍按兜底根寻径（与既有寻径行为一致，失败原因由开库路径显式上抛），
            // 但回退本身不得静默：带原因写一行诊断（经注入缝，标准输出只走协议帧）。
            Err(e) => {
                (self.diag)(&format!("forge 根兜底目录创建失败，回退用户缺省根：{e}\n"));
                forge_infra::forge_home::user_default_root(&ProbeRef(&self.probe))
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    struct RejectingProbe {
        forge_home: PathBuf,
        cwd: PathBuf,
    }

    impl EnvProbe for RejectingProbe {
        fn env_var(&self, name: &str) -> Option<String> {
            (name == "FORGE_HOME").then(|| self.forge_home.to_string_lossy().into_owned())
        }

        fn path_exists(&self, path: &Path) -> bool {
            path.exists()
        }

        fn cwd(&self) -> PathBuf {
            self.cwd.clone()
        }
    }

    struct NeverCanonicalize;

    impl Canonicalize for NeverCanonicalize {
        fn canonical(&self, _path: &Path) -> std::io::Result<PathBuf> {
            Err(std::io::Error::other("not called"))
        }
    }

    struct NeverRun;

    impl CommandRunner for NeverRun {
        fn run(
            &self,
            _program: &str,
            _args: &[&str],
            _cwd: Option<&Path>,
        ) -> Result<forge_infra::ports::RunOutput, forge_infra::ports::RunError> {
            Err(forge_infra::ports::RunError {
                message: "not called".to_owned(),
            })
        }
    }

    #[test]
    fn forge_home_fallback_writes_diagnostic_with_failure_reason() {
        let guard = tempfile::tempdir().expect("临时目录创建失败");
        // cwd 指向一个已存在的文件：user_default_root 落在文件之下，第四级建目录树必失败。
        let blocker = guard.path().join("blocker");
        fs::write(&blocker, b"").expect("占位文件创建失败");
        let lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::new({
            let lines = Arc::clone(&lines);
            move |line: &str| {
                if let Ok(mut buf) = lines.lock() {
                    buf.push(line.to_owned());
                }
            }
        });
        let resolver = ProjectResolver::new(
            Arc::new(RejectingProbe {
                forge_home: blocker.clone(),
                cwd: blocker.clone(),
            }),
            Arc::new(NeverCanonicalize),
            Arc::new(NeverRun),
        )
        .with_diag_sink(sink);
        let home = resolver.forge_home();
        assert_eq!(
            home,
            blocker.join(".dsh").join("forge"),
            "应回退用户缺省根（无 USERPROFILE/HOME 时取 cwd）"
        );
        let captured = lines.lock().expect("诊断缓冲").concat();
        assert!(
            captured.contains("forge 根兜底目录创建失败"),
            "回退时标准错误应有诊断行：{captured}"
        );
        assert!(
            captured.contains("创建失败") && captured.contains("os error"),
            "诊断应带失败原因（OS 错误码）：{captured}"
        );
        assert!(
            captured.ends_with('\n'),
            "诊断写标准错误必须以换行结束：{captured:?}"
        );

        let _ = resolver.forge_home();
        let repeated = lines.lock().expect("诊断缓冲").concat();
        assert_eq!(
            repeated.lines().count(),
            2,
            "连续两次回退诊断应各自成行、不得粘连：{repeated:?}"
        );
    }

    #[test]
    fn forge_home_hit_writes_no_diagnostic() {
        let guard = tempfile::tempdir().expect("临时目录创建失败");
        let home_root = guard.path().join("forge-home");
        let cwd = guard.path().join("project");
        fs::create_dir_all(home_root.join("db").join("forge")).expect("库目录创建失败");
        fs::write(home_root.join("db").join("forge").join("forge.db"), b"")
            .expect("库文件创建失败");
        fs::create_dir_all(&cwd).expect("项目根创建失败");
        let lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::new({
            let lines = Arc::clone(&lines);
            move |line: &str| {
                if let Ok(mut buf) = lines.lock() {
                    buf.push(line.to_owned());
                }
            }
        });
        let resolver = ProjectResolver::new(
            Arc::new(RejectingProbe {
                forge_home: home_root,
                cwd,
            }),
            Arc::new(NeverCanonicalize),
            Arc::new(NeverRun),
        )
        .with_diag_sink(sink);
        let _ = resolver.forge_home();
        assert!(
            lines.lock().expect("诊断缓冲").is_empty(),
            "命中既有根不得写诊断"
        );
    }
}
