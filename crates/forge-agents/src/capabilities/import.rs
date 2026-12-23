use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use forge_infra::ports::RunOutput;
use thiserror::Error;

use super::{CapabilityError, CapabilityKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportSource {
    Url(String),
    LocalFile(PathBuf),
    LocalDir(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceShape {
    GitRepo,
    GitSubdir,
    ArchiveLink,
    LocalArchive,
    LocalMarkdown,
    LocalDir,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPreview {
    pub name: String,
    pub shape: SourceShape,
}

pub fn preview_source(source: &ImportSource) -> Result<ImportPreview, ImportError> {
    let target = match source {
        ImportSource::Url(url) => PreviewTarget::from_url_target(parse_url(url)?),
        ImportSource::LocalFile(path) => PreviewTarget::from_local_file(path)?,
        ImportSource::LocalDir(path) => PreviewTarget::from_local_dir(path)?,
    };
    Ok(ImportPreview {
        name: target.name,
        shape: target.shape,
    })
}

pub struct ImportRequest<'a> {
    pub kind: CapabilityKind,
    pub source: ImportSource,
    pub runner: &'a dyn forge_infra::ports::CommandRunner,
    pub bytes: &'a dyn ByteSource,
    pub temp_root: &'a dyn TempRoot,
}

impl std::fmt::Debug for ImportRequest<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportRequest")
            .field("kind", &self.kind)
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

pub trait ByteSource: Send + Sync {
    fn fetch(&self, url: &str) -> Result<Box<dyn Read>, ImportError>;
}

pub trait TempRoot: Send + Sync {
    fn temp_root(&self) -> PathBuf;
}

#[derive(Debug, Clone, Copy)]
pub struct HttpFetcher;

impl ByteSource for HttpFetcher {
    fn fetch(&self, url: &str) -> Result<Box<dyn Read>, ImportError> {
        let response = ureq::get(url).call().map_err(|_| unreachable_host(url))?;
        if (400..600).contains(&response.status().as_u16()) {
            return Err(unreachable_host(url));
        }
        Ok(Box::new(response.into_body().into_reader()))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LocalFileFetcher;

impl ByteSource for LocalFileFetcher {
    fn fetch(&self, url: &str) -> Result<Box<dyn Read>, ImportError> {
        fs::File::open(url)
            .map(|file| Box::new(file) as Box<dyn Read>)
            .map_err(|_| ImportError::LocalUnreadable {
                display: url.to_owned(),
            })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SystemTempRoot;

impl TempRoot for SystemTempRoot {
    fn temp_root(&self) -> PathBuf {
        std::env::temp_dir()
    }
}

#[derive(Debug, Error)]
pub enum ImportError {
    #[error("地址不合法")]
    BadAddress,
    #[error("来源不可达：{host}")]
    Unreachable { host: String },
    #[error("该地址不是 Git 仓库")]
    NotGitRepo,
    #[error("仓库内不存在子目录 {path}")]
    SubdirMissing { path: String },
    #[error("子目录 {path} 内 .md 不唯一")]
    SubdirMdAmbiguous { path: String },
    #[error("本地路径不存在或不可读：{display}")]
    LocalUnreadable { display: String },
    #[error("来源不是有效的{kind}结构")]
    BadShape { kind: &'static str },
    #[error("来源包含多个条目")]
    MultipleEntries,
    #[error("条目重名")]
    DuplicateName,
    #[error("超出大小或文件数上限")]
    LimitExceeded,
    #[error("压缩包不安全")]
    UnsafeArchive,
    #[error("{0}")]
    Name(#[from] CapabilityError),
    #[error("导入 IO 失败：{0}")]
    Io(#[from] io::Error),
}

impl ImportError {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            ImportError::BadAddress => "ERR_IMPORT_ADDRESS_INVALID",
            ImportError::Unreachable { .. } => "ERR_IMPORT_UNREACHABLE",
            ImportError::NotGitRepo => "ERR_IMPORT_NOT_GIT_REPO",
            ImportError::SubdirMissing { .. } => "ERR_IMPORT_SUBDIR_MISSING",
            ImportError::SubdirMdAmbiguous { .. } => "ERR_IMPORT_SUBDIR_MD_AMBIGUOUS",
            ImportError::LocalUnreadable { .. } => "ERR_IMPORT_LOCAL_UNREADABLE",
            ImportError::BadShape { .. } => "ERR_IMPORT_SHAPE_INVALID",
            ImportError::MultipleEntries => "ERR_IMPORT_MULTI_ENTRY",
            ImportError::DuplicateName => "ERR_CAPABILITY_NAME_DUPLICATE",
            ImportError::LimitExceeded => "ERR_IMPORT_LIMIT_EXCEEDED",
            ImportError::UnsafeArchive => "ERR_IMPORT_ARCHIVE_UNSAFE",
            ImportError::Name(err) => err.code(),
            ImportError::Io(_) => "ERR_CAPABILITY_IO",
        }
    }
}

enum UrlTarget {
    GitRepo { repo: String },
    GitSubdir { repo: String, subdir: String },
    Archive { url: String, format: ArchiveFormat },
    Markdown { url: String },
}

struct PreviewTarget {
    name: String,
    shape: SourceShape,
}

impl PreviewTarget {
    fn from_url_target(target: UrlTarget) -> Self {
        match target {
            UrlTarget::GitRepo { repo } => Self {
                shape: SourceShape::GitRepo,
                name: repo_segment(&repo),
            },
            UrlTarget::GitSubdir { repo, subdir } => {
                let last = subdir
                    .rsplit('/')
                    .next()
                    .filter(|segment| !segment.is_empty());
                Self {
                    shape: SourceShape::GitSubdir,
                    name: last.map_or_else(|| repo_segment(&repo), str::to_owned),
                }
            }
            UrlTarget::Archive { url, format } => Self {
                shape: SourceShape::ArchiveLink,
                name: strip_archive_suffix(url_segment(&url), format),
            },
            UrlTarget::Markdown { url } => Self {
                shape: SourceShape::LocalMarkdown,
                name: strip_md_suffix(url_segment(&url)),
            },
        }
    }

    fn from_local_file(path: &Path) -> Result<Self, ImportError> {
        let lossy = path.to_string_lossy();
        let file_name = url_segment(&lossy);
        match archive_format(file_name) {
            Some(format) => {
                ensure_readable_file(path)?;
                Ok(Self {
                    shape: SourceShape::LocalArchive,
                    name: strip_archive_suffix(file_name, format),
                })
            }
            None if file_name.to_ascii_lowercase().ends_with(".md") => {
                ensure_readable_file(path)?;
                Ok(Self {
                    shape: SourceShape::LocalMarkdown,
                    name: strip_md_suffix(file_name),
                })
            }
            None => Err(ImportError::BadAddress),
        }
    }

    fn from_local_dir(path: &Path) -> Result<Self, ImportError> {
        let lossy = path.to_string_lossy();
        let name = url_segment(&lossy).to_owned();
        if name.is_empty() || !path.is_dir() {
            return Err(ImportError::LocalUnreadable {
                display: path.display().to_string(),
            });
        }
        Ok(Self {
            shape: SourceShape::LocalDir,
            name,
        })
    }
}

fn parse_url(url: &str) -> Result<UrlTarget, ImportError> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(ImportError::BadAddress);
    }
    let without_slash = trimmed.trim_end_matches('/');
    if let Some(subdir_target) = split_git_tree(without_slash)? {
        return Ok(subdir_target);
    }
    let file_name = url_segment(without_slash);
    if let Some(format) = archive_format(file_name) {
        return Ok(UrlTarget::Archive {
            url: without_slash.to_owned(),
            format,
        });
    }
    if file_name.to_ascii_lowercase().ends_with(".md") {
        return Ok(UrlTarget::Markdown {
            url: without_slash.to_owned(),
        });
    }
    Ok(UrlTarget::GitRepo {
        repo: without_slash.to_owned(),
    })
}

fn split_git_tree(url: &str) -> Result<Option<UrlTarget>, ImportError> {
    let Some((repo, after_tree)) = url.split_once("/tree/") else {
        return Ok(None);
    };
    let Some((_, subdir)) = after_tree.split_once('/') else {
        return Err(ImportError::BadAddress);
    };
    if subdir.is_empty() {
        return Err(ImportError::BadAddress);
    }
    Ok(Some(UrlTarget::GitSubdir {
        repo: repo.to_owned(),
        subdir: subdir.to_owned(),
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveFormat {
    Zip,
    Tar,
    TarGz,
}

#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "入参已先 to_ascii_lowercase 归一，后缀比较实为大小写无关"
)]
fn archive_format(name: &str) -> Option<ArchiveFormat> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".zip") {
        Some(ArchiveFormat::Zip)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Some(ArchiveFormat::TarGz)
    } else if lower.ends_with(".tar") {
        Some(ArchiveFormat::Tar)
    } else {
        None
    }
}

fn strip_archive_suffix(name: &str, format: ArchiveFormat) -> String {
    let suffix = match format {
        ArchiveFormat::Zip => ".zip",
        ArchiveFormat::Tar => ".tar",
        ArchiveFormat::TarGz => ".tar.gz",
    };
    name.strip_suffix(suffix)
        .unwrap_or(name.strip_suffix(".tgz").unwrap_or(name))
        .to_owned()
}

fn strip_md_suffix(name: &str) -> String {
    name.strip_suffix(".md").unwrap_or(name).to_owned()
}

fn url_segment(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn repo_segment(url: &str) -> String {
    let name = url_segment(url);
    strip_md_suffix(name.strip_suffix(".git").unwrap_or(name))
}

fn ensure_readable_file(path: &Path) -> Result<(), ImportError> {
    if path.is_file() {
        Ok(())
    } else {
        Err(ImportError::LocalUnreadable {
            display: path.display().to_string(),
        })
    }
}

fn unreachable_host(url: &str) -> ImportError {
    let without_scheme = url.split("://").nth(1).unwrap_or(url);
    let host = without_scheme.split(['/', '?', '#']).next().unwrap_or("");
    ImportError::Unreachable {
        host: host.to_owned(),
    }
}

#[expect(
    dead_code,
    reason = "Archive / Markdown / CopyDir 分支由解压落盘任务消费，Git 分支已由 checkout_git 消费"
)]
enum Plan<'a> {
    Git {
        repo: String,
        subdir: Option<String>,
    },
    Archive {
        format: ArchiveFormat,
        input: Box<dyn Read + 'a>,
    },
    Markdown(Vec<u8>),
    CopyDir(PathBuf),
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "管道入口由解压落盘任务接入，当前仅 resolve 链路测试消费"
    )
)]
fn resolve<'a>(req: &'a ImportRequest<'_>) -> Result<Plan<'a>, ImportError> {
    match &req.source {
        ImportSource::Url(url) => resolve_url(req, url),
        ImportSource::LocalFile(path) => resolve_local_file(req, path),
        ImportSource::LocalDir(path) => {
            PreviewTarget::from_local_dir(path)?;
            Ok(Plan::CopyDir(path.clone()))
        }
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "管道入口由解压落盘任务接入，当前仅 resolve 链路测试消费"
    )
)]
fn resolve_url<'a>(req: &'a ImportRequest<'_>, url: &str) -> Result<Plan<'a>, ImportError> {
    match parse_url(url)? {
        UrlTarget::GitRepo { repo } => Ok(Plan::Git { repo, subdir: None }),
        UrlTarget::GitSubdir { repo, subdir } => Ok(Plan::Git {
            repo,
            subdir: Some(subdir),
        }),
        UrlTarget::Archive { url, format } => Ok(Plan::Archive {
            format,
            input: fetch_bytes(req, &url)?,
        }),
        UrlTarget::Markdown { url } => {
            let mut bytes = Vec::new();
            fetch_bytes(req, &url)?.read_to_end(&mut bytes)?;
            Ok(Plan::Markdown(bytes))
        }
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "管道入口由解压落盘任务接入，当前仅 resolve 链路测试消费"
    )
)]
fn resolve_local_file<'a>(
    req: &'a ImportRequest<'_>,
    path: &Path,
) -> Result<Plan<'a>, ImportError> {
    let binding = path.to_string_lossy().into_owned();
    let file_name = url_segment(&binding);
    match archive_format(file_name) {
        Some(format) => {
            ensure_readable_file(path)?;
            let input = req
                .bytes
                .fetch(&path.to_string_lossy())
                .map_err(|err| match err {
                    ImportError::LocalUnreadable { display } => {
                        ImportError::LocalUnreadable { display }
                    }
                    other => other,
                })?;
            Ok(Plan::Archive { format, input })
        }
        None if file_name.to_ascii_lowercase().ends_with(".md") => {
            ensure_readable_file(path)?;
            let mut bytes = Vec::new();
            req.bytes
                .fetch(&path.to_string_lossy())?
                .read_to_end(&mut bytes)?;
            Ok(Plan::Markdown(bytes))
        }
        None => Err(ImportError::BadAddress),
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "管道入口由解压落盘任务接入，当前仅 resolve 链路测试消费"
    )
)]
fn fetch_bytes<'a>(
    req: &'a ImportRequest<'_>,
    url: &str,
) -> Result<Box<dyn Read + 'a>, ImportError> {
    req.bytes.fetch(url).map_err(|_| unreachable_host(url))
}

struct TempImportDir {
    path: PathBuf,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Drop guard 由解压落盘任务接入管道后启用")
)]
impl TempImportDir {
    fn new(root: &Path) -> io::Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let token = format!(
            "forge-import-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = root.join(token);
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }
}

impl Drop for TempImportDir {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_dir_all(&self.path) {
            warn_temp_cleanup(&self.path, &err);
        }
    }
}

#[expect(
    clippy::print_stderr,
    reason = "临时目录清理失败须留痕，不静默吞错（同 warn_backup_cleanup 口径）"
)]
fn warn_temp_cleanup(path: &Path, cause: &io::Error) {
    eprintln!(
        "[forge-studio] 临时导入目录清理失败，已保留：{}（{cause}）",
        path.display()
    );
}

pub(crate) struct TempGitCheckout {
    _guard: TempImportDir,
    root: PathBuf,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "克隆结果由解压落盘任务接入管道后消费")
)]
impl TempGitCheckout {
    #[must_use]
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "克隆由落盘任务接入管道后调用，当前仅 argv 测试消费"
    )
)]
fn checkout_git(req: &ImportRequest<'_>) -> Result<TempGitCheckout, ImportError> {
    let ImportSource::Url(url) = &req.source else {
        return Err(ImportError::BadAddress);
    };
    let (repo, subdir) = match parse_url(url)? {
        UrlTarget::GitRepo { repo } => (repo, None),
        UrlTarget::GitSubdir { repo, subdir } => (repo, Some(subdir)),
        UrlTarget::Archive { .. } | UrlTarget::Markdown { .. } => {
            return Err(ImportError::BadAddress);
        }
    };
    let guard = TempImportDir::new(&req.temp_root.temp_root())?;
    let dest = guard.path.to_string_lossy().into_owned();
    let output = req
        .runner
        .run(
            "git",
            &[
                "clone",
                "--depth",
                "1",
                "--single-branch",
                repo.as_str(),
                dest.as_str(),
            ],
            None,
        )
        .map_err(|_| ImportError::NotGitRepo)?;
    ensure_clone_succeeded(&output)?;
    let root = match subdir {
        Some(sub) => {
            let root = guard.path.join(&sub);
            if !root.is_dir() {
                return Err(ImportError::SubdirMissing { path: sub });
            }
            root
        }
        None => guard.path.clone(),
    };
    Ok(TempGitCheckout {
        _guard: guard,
        root,
    })
}

fn ensure_clone_succeeded(output: &RunOutput) -> Result<(), ImportError> {
    if output.code == 0 {
        Ok(())
    } else {
        Err(ImportError::NotGitRepo)
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use forge_infra::ports::{CommandRunner, RunError, RunOutput};
    use tempfile::tempdir;

    use super::*;

    struct FakeBytes {
        calls: AtomicUsize,
        payload: Vec<u8>,
    }

    impl FakeBytes {
        fn new(payload: &[u8]) -> Self {
            Self {
                calls: AtomicUsize::new(0),
                payload: payload.to_vec(),
            }
        }

        fn call_count(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl ByteSource for FakeBytes {
        fn fetch(&self, _: &str) -> Result<Box<dyn Read>, ImportError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(io::Cursor::new(self.payload.clone())))
        }
    }

    struct RefuseRunner;

    impl CommandRunner for RefuseRunner {
        fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
            Err(RunError {
                message: "测试中不应发起外部命令".to_owned(),
            })
        }
    }

    struct RecordingRunner {
        calls: AtomicUsize,
    }

    impl CommandRunner for RecordingRunner {
        fn run(
            &self,
            program: &str,
            args: &[&str],
            cwd: Option<&Path>,
        ) -> Result<RunOutput, RunError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            assert_eq!(program, "git");
            assert_eq!(
                &args[..5],
                &[
                    "clone",
                    "--depth",
                    "1",
                    "--single-branch",
                    "https://example.com/acme/my-skill.git"
                ]
            );
            assert_eq!(args.len(), 6, "argv 应为参数数组：5 个克隆参数 + 目标目录");
            assert_eq!(cwd, None);
            let dest = Path::new(args[args.len() - 1]);
            fs::create_dir_all(dest).map_err(|e| RunError {
                message: e.to_string(),
            })?;
            Ok(RunOutput {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
            })
        }
    }

    struct FixedRoot(PathBuf);

    impl TempRoot for FixedRoot {
        fn temp_root(&self) -> PathBuf {
            self.0.clone()
        }
    }

    fn request<'a>(
        source: ImportSource,
        runner: &'a dyn CommandRunner,
        bytes: &'a dyn ByteSource,
        temp_root: &'a dyn TempRoot,
    ) -> ImportRequest<'a> {
        ImportRequest {
            kind: CapabilityKind::Skill,
            source,
            runner,
            bytes,
            temp_root,
        }
    }

    #[test]
    fn preview_accepts_all_url_shapes() {
        let cases = [
            (
                "https://example.com/acme/my-skill.git",
                SourceShape::GitRepo,
                "my-skill",
            ),
            (
                "https://example.com/acme/repo/tree/main/skills/alpha/",
                SourceShape::GitSubdir,
                "alpha",
            ),
            (
                "https://example.com/packs/beta.zip",
                SourceShape::ArchiveLink,
                "beta",
            ),
            (
                "https://example.com/packs/gamma.tar.gz",
                SourceShape::ArchiveLink,
                "gamma",
            ),
            (
                "https://example.com/docs/delta.md",
                SourceShape::LocalMarkdown,
                "delta",
            ),
        ];
        for (url, shape, name) in cases {
            let preview = preview_source(&ImportSource::Url(url.to_owned()))
                .unwrap_or_else(|err| panic!("{url} 应解析成功，实际 {err:?}"));
            assert_eq!(preview.shape, shape, "{url} 形态");
            assert_eq!(preview.name, name, "{url} 名称");
        }
    }

    #[test]
    fn preview_accepts_local_shapes_without_network() {
        let dir = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let archive = dir.path().join("pack.tar.gz");
        fs::write(&archive, b"x").unwrap_or_else(|e| panic!("夹具应可写：{e}"));
        let markdown = dir.path().join("note.md");
        fs::write(&markdown, b"# t").unwrap_or_else(|e| panic!("夹具应可写：{e}"));

        let pack = preview_source(&ImportSource::LocalFile(archive))
            .unwrap_or_else(|err| panic!("压缩包应解析成功，实际 {err:?}"));
        assert_eq!(pack.shape, SourceShape::LocalArchive);
        assert_eq!(pack.name, "pack");

        let md = preview_source(&ImportSource::LocalFile(markdown))
            .unwrap_or_else(|err| panic!("markdown 应解析成功，实际 {err:?}"));
        assert_eq!(md.shape, SourceShape::LocalMarkdown);
        assert_eq!(md.name, "note");

        let folder = preview_source(&ImportSource::LocalDir(dir.path().to_path_buf()))
            .unwrap_or_else(|err| panic!("文件夹应解析成功，实际 {err:?}"));
        assert_eq!(folder.shape, SourceShape::LocalDir);
    }

    #[test]
    fn preview_rejects_with_stable_codes() {
        let dir = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let plain = dir.path().join("thing.txt");
        fs::write(&plain, b"").unwrap_or_else(|e| panic!("夹具应可写：{e}"));
        let missing = dir.path().join("nope.zip");
        let cases = [
            (
                ImportSource::Url("ftp://example.com/a.zip".to_owned()),
                "ERR_IMPORT_ADDRESS_INVALID",
            ),
            (
                ImportSource::Url("https://example.com/repo/tree/main".to_owned()),
                "ERR_IMPORT_ADDRESS_INVALID",
            ),
            (
                ImportSource::Url("example.com/a.zip".to_owned()),
                "ERR_IMPORT_ADDRESS_INVALID",
            ),
            (ImportSource::LocalFile(plain), "ERR_IMPORT_ADDRESS_INVALID"),
            (
                ImportSource::LocalFile(missing),
                "ERR_IMPORT_LOCAL_UNREADABLE",
            ),
            (
                ImportSource::LocalDir(dir.path().join("absent")),
                "ERR_IMPORT_LOCAL_UNREADABLE",
            ),
        ];
        for (source, expected_code) in cases {
            let err = preview_source(&source)
                .map(|preview| format!("应拒绝，却得到 {preview:?}"))
                .expect_err("应拒绝");
            assert_eq!(err.code(), expected_code, "{err} 错误码");
        }
    }

    #[test]
    fn resolve_local_sources_never_touches_runner_or_network_bytes() {
        let dir = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let markdown = dir.path().join("note.md");
        fs::write(&markdown, b"# t").unwrap_or_else(|e| panic!("夹具应可写：{e}"));
        let bytes = FakeBytes::new(b"# t");
        let root = FixedRoot(dir.path().to_path_buf());
        let req = request(
            ImportSource::LocalDir(dir.path().to_path_buf()),
            &RefuseRunner,
            &bytes,
            &root,
        );
        match resolve(&req) {
            Ok(Plan::CopyDir(_)) => {}
            _other => panic!("文件夹来源应得 CopyDir，实际得到其它计划"),
        }
        assert_eq!(bytes.call_count(), 0, "本地来源不应发起字节请求");

        let req = request(
            ImportSource::LocalFile(markdown),
            &RefuseRunner,
            &bytes,
            &root,
        );
        match resolve(&req) {
            Ok(Plan::Markdown(text)) => assert_eq!(text, b"# t"),
            _other => panic!("本地 .md 应得 Markdown，实际得到其它计划"),
        }
        assert_eq!(bytes.call_count(), 1, "本地 .md 只应经本地字节读取一次");
    }

    #[test]
    fn resolve_url_archive_and_markdown_go_through_byte_source() {
        let dir = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let bytes = FakeBytes::new(b"PK");
        let root = FixedRoot(dir.path().to_path_buf());
        let req = request(
            ImportSource::Url("https://example.com/pack.zip".to_owned()),
            &RefuseRunner,
            &bytes,
            &root,
        );
        match resolve(&req) {
            Ok(Plan::Archive { format, .. }) => assert_eq!(format, ArchiveFormat::Zip),
            _other => panic!("zip 链接应得 Archive，实际得到其它计划"),
        }
        assert_eq!(bytes.call_count(), 1);

        let req = request(
            ImportSource::Url("https://example.com/note.md".to_owned()),
            &RefuseRunner,
            &bytes,
            &root,
        );
        match resolve(&req) {
            Ok(Plan::Markdown(text)) => assert_eq!(text, b"PK"),
            _other => panic!(".md 链接应得 Markdown，实际得到其它计划"),
        }
        assert_eq!(bytes.call_count(), 2);
    }

    #[test]
    fn resolve_url_git_splits_repo_and_subdir() {
        let dir = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let bytes = FakeBytes::new(b"");
        let root = FixedRoot(dir.path().to_path_buf());
        let req = request(
            ImportSource::Url("https://example.com/acme/repo/tree/v1/skills/alpha".to_owned()),
            &RefuseRunner,
            &bytes,
            &root,
        );
        match resolve(&req) {
            Ok(Plan::Git { repo, subdir }) => {
                assert_eq!(repo, "https://example.com/acme/repo");
                assert_eq!(subdir.as_deref(), Some("skills/alpha"));
            }
            _other => panic!("tree 地址应得 Git 计划，实际得到其它计划"),
        }
        assert_eq!(bytes.call_count(), 0, "Git 计划不应发起字节请求");
    }

    #[test]
    fn git_checkout_passes_argv_array_without_shell() {
        let dir = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let runner = RecordingRunner {
            calls: AtomicUsize::new(0),
        };
        let bytes = FakeBytes::new(b"");
        let root = FixedRoot(dir.path().to_path_buf());
        let req = request(
            ImportSource::Url("https://example.com/acme/my-skill.git".to_owned()),
            &runner,
            &bytes,
            &root,
        );
        let checkout = checkout_git(&req).unwrap_or_else(|err| panic!("克隆应成功：{err:?}"));
        assert!(checkout.root().is_dir(), "克隆目标应落在临时目录内");
        assert!(
            checkout.root().starts_with(dir.path()),
            "克隆目录应在注入的临时根下"
        );
        assert_eq!(runner.calls.load(Ordering::SeqCst), 1);
        assert_eq!(bytes.call_count(), 0, "Git 来源不经字节来源");
    }

    #[test]
    fn git_checkout_failure_maps_to_not_git_repo() {
        let dir = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let bytes = FakeBytes::new(b"");
        let root = FixedRoot(dir.path().to_path_buf());
        let req = request(
            ImportSource::Url("https://example.com/acme/my-skill.git".to_owned()),
            &RefuseRunner,
            &bytes,
            &root,
        );
        let err = checkout_git(&req)
            .map(|_| "应失败".to_owned())
            .expect_err("spawn 失败应报 NotGitRepo");
        assert_eq!(err.code(), "ERR_IMPORT_NOT_GIT_REPO");
        let leftovers = fs::read_dir(dir.path())
            .unwrap_or_else(|e| panic!("临时根应可读：{e}"))
            .count();
        assert_eq!(leftovers, 0, "失败后临时克隆目录应被清理");
    }

    #[test]
    fn temp_import_dirs_from_concurrent_threads_coexist_and_clean_up() {
        let dir = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let guards: Vec<TempImportDir> = std::thread::scope(|scope| {
            let handles = [
                scope.spawn(|| TempImportDir::new(dir.path())),
                scope.spawn(|| TempImportDir::new(dir.path())),
            ];
            handles
                .into_iter()
                .map(|handle| {
                    handle
                        .join()
                        .expect("线程不应 panic")
                        .unwrap_or_else(|e| panic!("临时目录应可建：{e}"))
                })
                .collect()
        });
        let paths: Vec<PathBuf> = guards.iter().map(|guard| guard.path.clone()).collect();
        assert_ne!(paths[0], paths[1], "并发两次导入 token 应互不相同");
        let pid_prefix = format!("forge-import-{}-", std::process::id());
        for path in &paths {
            assert!(path.is_dir(), "两目录应并存：{}", path.display());
            assert!(
                path.starts_with(dir.path()),
                "目录应建在注入的临时根下：{}",
                path.display()
            );
            let token = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            assert!(
                token.starts_with(&pid_prefix),
                "token 应为 forge-import-<pid>-<n> 形状：{token}"
            );
        }
        drop(guards);
        for path in &paths {
            assert!(!path.exists(), "drop 后目录应被清理：{}", path.display());
        }
    }

    #[test]
    fn git_checkout_missing_subdir_maps_to_subdir_missing() {
        let dir = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let runner = RecordingRunner {
            calls: AtomicUsize::new(0),
        };
        let bytes = FakeBytes::new(b"");
        let root = FixedRoot(dir.path().to_path_buf());
        let req = request(
            ImportSource::Url("https://example.com/acme/my-skill.git/tree/main/absent".to_owned()),
            &runner,
            &bytes,
            &root,
        );
        let err = checkout_git(&req)
            .map(|_| "应失败".to_owned())
            .expect_err("缺失子目录应报错");
        assert_eq!(err.code(), "ERR_IMPORT_SUBDIR_MISSING");
    }
}
