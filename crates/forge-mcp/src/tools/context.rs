use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use forge_infra::ports::{Canonicalize, CommandRunner, EnvProbe};
use forge_infra::project_key::{KeyError, ProjectKeyDeps, resolve_project_key};

use crate::errors::ForgeMcpError;

fn stderr_diag(text: &str) {
    let mut stderr = std::io::stderr();
    let _ = stderr.write_all(text.as_bytes());
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectAddress {
    pub project_key: String,
    pub project_root: PathBuf,
    pub workspace_root: PathBuf,
}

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

    #[must_use]
    pub fn with_diag_sink(mut self, sink: Arc<dyn Fn(&str) + Send + Sync>) -> Self {
        self.diag = sink;
        self
    }

    pub fn resolve(&self, project_path: Option<&str>) -> Result<ProjectAddress, ForgeMcpError> {
        self.resolve_with_session(project_path, None)
    }

    /// 项目寻址缺省顺序：hook 并入的会话工作目录 → project_path → MCP 进程工作目录；
    /// hook 并入值覆盖模型自填的同名值。
    pub fn resolve_with_session(
        &self,
        project_path: Option<&str>,
        session_cwd: Option<&str>,
    ) -> Result<ProjectAddress, ForgeMcpError> {
        let raw = session_cwd
            .map(str::trim)
            .filter(|cwd| !cwd.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                project_path
                    .map(str::trim)
                    .filter(|path| !path.is_empty())
                    .map(PathBuf::from)
            })
            .unwrap_or_else(|| self.probe.cwd());
        self.resolve_raw(&raw)
    }

    fn resolve_raw(&self, raw: &Path) -> Result<ProjectAddress, ForgeMcpError> {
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
            resolve_project_key(raw, &deps).map_err(|e| ForgeMcpError::from_key(&e))?;
        let canonical = self
            .canonicalize
            .canonical(raw)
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

    #[must_use]
    pub fn forge_home(&self) -> PathBuf {
        match forge_infra::forge_home::discover_forge_home(&ProbeRef(&self.probe)) {
            Ok(home) => home.root,
            // 建目录失败仍回退用户缺省根（开库路径会显式报错），但须经 stderr 缝写诊断不得静默。
            Err(e) => {
                (self.diag)(&format!("forge 根兜底目录创建失败，回退用户缺省根：{e}\n"));
                forge_infra::forge_home::user_default_root(&ProbeRef(&self.probe))
            }
        }
    }
}

struct ProbeRef<'a>(&'a Arc<dyn EnvProbe>);

impl EnvProbe for ProbeRef<'_> {
    fn env_var(&self, name: &str) -> Option<String> {
        self.0.env_var(name)
    }

    fn path_exists(&self, path: &Path) -> bool {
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

    struct SessionProbe {
        cwd: PathBuf,
    }

    impl EnvProbe for SessionProbe {
        fn env_var(&self, _name: &str) -> Option<String> {
            None
        }

        fn path_exists(&self, path: &Path) -> bool {
            path.exists()
        }

        fn cwd(&self) -> PathBuf {
            self.cwd.clone()
        }
    }

    struct FsCanonicalizeFake;

    impl Canonicalize for FsCanonicalizeFake {
        fn canonical(&self, path: &Path) -> std::io::Result<PathBuf> {
            fs::canonicalize(path)
        }
    }

    fn session_resolver(cwd: PathBuf) -> ProjectResolver {
        ProjectResolver::new(
            Arc::new(SessionProbe { cwd }),
            Arc::new(FsCanonicalizeFake),
            Arc::new(NeverRun),
        )
    }

    fn prepared_dir(guard: &tempfile::TempDir, name: &str) -> PathBuf {
        let dir = guard.path().join(name);
        fs::create_dir_all(&dir).expect("夹具目录创建失败");
        dir
    }

    fn canonical(path: &Path) -> PathBuf {
        fs::canonicalize(path).expect("夹具目录规范化失败")
    }

    #[test]
    fn session_cwd_is_the_first_addressing_default() {
        let guard = tempfile::tempdir().expect("临时目录创建失败");
        let session_dir = prepared_dir(&guard, "session");
        let project_dir = prepared_dir(&guard, "project");
        let process_dir = prepared_dir(&guard, "process");
        let resolver = session_resolver(process_dir);
        let address = resolver
            .resolve_with_session(
                Some(project_dir.to_string_lossy().as_ref()),
                Some(session_dir.to_string_lossy().as_ref()),
            )
            .expect("会话寻址失败");
        assert_eq!(address.workspace_root, canonical(&session_dir));
    }

    #[test]
    fn project_path_takes_over_when_session_cwd_is_absent() {
        let guard = tempfile::tempdir().expect("临时目录创建失败");
        let project_dir = prepared_dir(&guard, "project");
        let process_dir = prepared_dir(&guard, "process");
        let resolver = session_resolver(process_dir);
        let address = resolver
            .resolve_with_session(Some(project_dir.to_string_lossy().as_ref()), None)
            .expect("project_path 寻址失败");
        assert_eq!(address.workspace_root, canonical(&project_dir));
    }

    #[test]
    fn process_cwd_is_the_last_addressing_default() {
        let guard = tempfile::tempdir().expect("临时目录创建失败");
        let process_dir = prepared_dir(&guard, "process");
        let resolver = session_resolver(process_dir.clone());
        let address = resolver
            .resolve_with_session(None, None)
            .expect("进程 cwd 寻址失败");
        assert_eq!(address.workspace_root, canonical(&process_dir));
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
                timed_out: false,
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
