use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicU64, Ordering};

use forge_infra::ports::RunOutput;
use thiserror::Error;

use super::naming::{self, validate_rel_path};
use super::{
    CapabilityError, CapabilityKind, capabilities_root, check_frontmatter_name, experts_file,
    forge_home, record_imported, skills_dir,
};
use crate::{Agent, Scope};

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
    pub target_name: Option<String>,
    pub overwrite: bool,
    pub runner: &'a dyn crate::CommandRunner,
    pub bytes: &'a dyn ByteSource,
    pub temp_root: &'a dyn TempRoot,
    pub root: &'a dyn CapabilitiesRoot,
}

/// 磁盘上是否已有同名的自定义条目（内置清单不算，内置名导入时仍被拒绝）。
pub fn entry_exists(kind: CapabilityKind, name: &str) -> Result<bool, ImportError> {
    let cap_root = ForgeDirsRoot.capabilities_root()?;
    let target = match kind {
        CapabilityKind::Skill => skills_dir(&cap_root, name),
        CapabilityKind::Expert => experts_file(&cap_root, name),
    };
    Ok(fs::symlink_metadata(target).is_ok())
}

impl std::fmt::Debug for ImportRequest<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportRequest")
            .field("kind", &self.kind)
            .field("source", &self.source)
            .field("target_name", &self.target_name)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportOutcome {
    pub name: String,
    pub origin: String,
}

pub trait CapabilitiesRoot: Send + Sync {
    fn capabilities_root(&self) -> Result<PathBuf, ImportError>;
}

#[derive(Debug, Clone, Copy)]
pub struct ForgeDirsRoot;

impl CapabilitiesRoot for ForgeDirsRoot {
    fn capabilities_root(&self) -> Result<PathBuf, ImportError> {
        let home = forge_home()?;
        capabilities_root(&home).map_err(ImportError::Name)
    }
}

static IMPORT_LOCK: Mutex<()> = Mutex::new(());

pub fn import(req: &ImportRequest<'_>) -> Result<ImportOutcome, ImportError> {
    let _guard = IMPORT_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(target_name) = req.target_name.as_deref() {
        naming::validate_name(target_name)?;
        naming::check_component(target_name)?;
        naming::check_duplicates(target_name)?;
    }
    let plan = resolve(req)?;
    let cap_root = req.root.capabilities_root()?;
    let staging_root = cap_root.join(".staging");
    let staging = TempImportDir::exclusive_under(&staging_root)?;
    materialize(plan, &staging.path, req)?;
    validate_staged(req.kind, &staging.path)?;
    let origin = origin_label(&req.source);
    commit(
        req.kind,
        req.overwrite,
        req.target_name.as_deref(),
        &staging.path,
        &cap_root,
        &origin,
    )
}

pub fn adopt_external_skill(
    forge_home: &Path,
    agent: Agent,
    scope: Scope,
    scope_root: &Path,
    source_name: &str,
    target_name: &str,
    sync_install: bool,
) -> Result<ImportOutcome, ImportError> {
    let _guard = IMPORT_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    naming::validate_name(target_name)?;
    naming::check_component(target_name)?;
    naming::check_duplicates(target_name)?;
    naming::check_component(source_name)?;

    let cap_root = capabilities_root(forge_home)?;
    let target = skills_dir(&cap_root, target_name);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(ImportError::DuplicateName);
    }

    let definition = agent.definition();
    let source_dir = definition
        .install
        .layout(scope)
        .skill_dir
        .resolve(scope_root)
        .join(source_name);
    let source_meta = fs::symlink_metadata(&source_dir).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            ImportError::LocalUnreadable {
                display: source_dir.display().to_string(),
            }
        } else {
            ImportError::Io(err)
        }
    })?;
    if source_meta.file_type().is_symlink() || !source_meta.file_type().is_dir() {
        return Err(ImportError::LocalUnreadable {
            display: source_dir.display().to_string(),
        });
    }
    let skill_md_path = source_dir.join("SKILL.md");
    let skill_md_meta = fs::symlink_metadata(&skill_md_path).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            ImportError::Name(CapabilityError::MissingSkillMd)
        } else {
            ImportError::Io(err)
        }
    })?;
    if skill_md_meta.file_type().is_symlink() || !skill_md_meta.file_type().is_file() {
        return Err(ImportError::Name(CapabilityError::MissingSkillMd));
    }

    let raw_bytes = fs::read(&skill_md_path)?;
    let raw_text = String::from_utf8(raw_bytes)
        .map_err(|_| CapabilityError::Render(crate::RenderError::MalformedFrontmatter))?;
    let updated_skill_md = rewrite_skill_frontmatter_name(&raw_text, target_name)?;

    let staging_root = cap_root.join(".staging");
    let staging = TempImportDir::exclusive_under(&staging_root)?;
    let staged_dir = staging.path.join(target_name);
    fs::create_dir_all(&staged_dir)?;
    copy_dir_filtered(&source_dir, &staged_dir, &ArchiveLimits::default())?;
    fs::write(staged_dir.join("SKILL.md"), updated_skill_md)?;

    land(&staged_dir, &target, false, &staging_root)?;
    let origin = format!("external:{}:{source_name}", definition.identity.cli_name);
    record_imported(&cap_root, CapabilityKind::Skill, target_name, &origin)?;

    if sync_install {
        let env = scope_asset_env(scope, scope_root);
        super::install_custom_skill(forge_home, agent, &env, target_name, &mut |_, _| {})?;
    } else if target_name == source_name {
        super::record_rendered(
            forge_home,
            CapabilityKind::Skill,
            target_name,
            agent,
            scope,
            scope_root,
        )?;
    }

    Ok(ImportOutcome {
        name: target_name.to_owned(),
        origin,
    })
}

pub fn adopt_external_expert(
    forge_home: &Path,
    agent: Agent,
    scope: Scope,
    scope_root: &Path,
    source_name: &str,
    target_name: &str,
    sync_install: bool,
) -> Result<ImportOutcome, ImportError> {
    let _guard = IMPORT_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    naming::validate_name(target_name)?;
    naming::check_component(target_name)?;
    naming::check_duplicates(target_name)?;
    naming::check_component(source_name)?;

    let cap_root = capabilities_root(forge_home)?;
    let target = experts_file(&cap_root, target_name);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(ImportError::DuplicateName);
    }

    let definition = agent.definition();
    let agents_dir = crate::agents_dir(definition, scope, scope_root);
    let source_path = crate::expert_file(definition, &agents_dir, source_name);
    let meta = fs::symlink_metadata(&source_path).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            ImportError::LocalUnreadable {
                display: source_path.display().to_string(),
            }
        } else {
            ImportError::Io(err)
        }
    })?;
    if meta.file_type().is_symlink()
        || windows_reject::is_reparse_point(&meta)
        || !meta.file_type().is_file()
    {
        return Err(ImportError::Name(CapabilityError::UnsupportedFileType));
    }

    let raw_bytes = fs::read(&source_path)?;
    let raw_text = String::from_utf8(raw_bytes)
        .map_err(|_| CapabilityError::Render(crate::RenderError::MalformedFrontmatter))?;
    let canonical = crate::render::normalize_external_expert(definition, target_name, &raw_text)
        .map_err(CapabilityError::from)?;
    for candidate in &crate::AGENTS {
        crate::render_expert(candidate.definition(), &canonical).map_err(CapabilityError::from)?;
    }

    crate::install::write_atomic(&target, &canonical)?;
    let origin = format!("external:{}:{source_name}", definition.identity.cli_name);
    record_imported(&cap_root, CapabilityKind::Expert, target_name, &origin)?;

    if sync_install {
        let rendered =
            crate::render_expert(definition, &canonical).map_err(CapabilityError::from)?;
        let dest_path = crate::expert_file(definition, &agents_dir, target_name);
        crate::install::write_atomic(&dest_path, &rendered)?;
        super::record_agent_digest(
            forge_home,
            CapabilityKind::Expert,
            target_name,
            agent,
            scope,
            &super::project_digest_key(scope_root),
            &crate::file_digest(rendered.as_bytes()),
        )?;
    } else if target_name == source_name {
        super::record_rendered(
            forge_home,
            CapabilityKind::Expert,
            target_name,
            agent,
            scope,
            scope_root,
        )?;
    }

    Ok(ImportOutcome {
        name: target_name.to_owned(),
        origin,
    })
}

fn scope_asset_env(scope: Scope, scope_root: &Path) -> crate::install::AssetEnv<'_> {
    let empty = Path::new("");
    crate::install::AssetEnv {
        scope,
        home_root: if scope == Scope::User {
            scope_root
        } else {
            empty
        },
        project_root: if scope == Scope::Project {
            scope_root
        } else {
            empty
        },
        now_utc: chrono::Utc::now(),
    }
}

fn rewrite_skill_frontmatter_name(text: &str, name: &str) -> Result<String, CapabilityError> {
    if text.starts_with("---\n") || text.starts_with("---\r\n") {
        if let Some(updated) = replace_frontmatter_name(text, name) {
            return Ok(updated);
        }
        let (prefix, rest) = if let Some(rest) = text.strip_prefix("---\r\n") {
            ("---\r\n", rest)
        } else {
            ("---\n", text.strip_prefix("---\n").unwrap_or(""))
        };
        let has_closing =
            rest.contains("\n---\n") || rest.contains("\n---\r\n") || rest.ends_with("\n---");
        if !has_closing {
            return Err(CapabilityError::Render(
                crate::RenderError::MalformedFrontmatter,
            ));
        }
        let line_end = if prefix.ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        return Ok(format!("{prefix}name: {name}{line_end}{rest}"));
    }
    Ok(format!("---\nname: {name}\n---\n{text}"))
}

fn origin_label(source: &ImportSource) -> String {
    match source {
        ImportSource::Url(url) => url.clone(),
        ImportSource::LocalFile(path) | ImportSource::LocalDir(path) => {
            format!("local:{}", url_segment(&path.to_string_lossy()))
        }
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

fn strip_trailing_skill_md(url: &str) -> (&str, bool) {
    let Some((parent, last)) = url.rsplit_once('/') else {
        return (url, false);
    };
    if last.eq_ignore_ascii_case("skill.md") && !parent.is_empty() {
        (parent, true)
    } else {
        (url, false)
    }
}

fn split_git_tree(url: &str) -> Result<Option<UrlTarget>, ImportError> {
    let (normalized, stripped_skill_md) = strip_trailing_skill_md(url);
    let split = normalized
        .split_once("/tree/")
        .map(|(repo, rest)| (repo, rest, false))
        .or_else(|| {
            normalized
                .split_once("/blob/")
                .map(|(repo, rest)| (repo, rest, true))
        });
    let Some((repo, after_marker, is_blob)) = split else {
        return Ok(None);
    };
    if is_blob
        && !stripped_skill_md
        && url_segment(normalized)
            .to_ascii_lowercase()
            .ends_with(".md")
    {
        return Ok(None);
    }
    let Some((_, subdir)) = after_marker.split_once('/') else {
        return if stripped_skill_md {
            Ok(Some(UrlTarget::GitRepo {
                repo: repo.to_owned(),
            }))
        } else {
            Err(ImportError::BadAddress)
        };
    };
    if subdir.is_empty() {
        return if stripped_skill_md {
            Ok(Some(UrlTarget::GitRepo {
                repo: repo.to_owned(),
            }))
        } else {
            Err(ImportError::BadAddress)
        };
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
    if name.len() >= 3 && name[name.len() - 3..].eq_ignore_ascii_case(".md") {
        name[..name.len() - 3].to_owned()
    } else {
        name.to_owned()
    }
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

enum Plan<'a> {
    Git {
        repo: String,
        subdir: Option<String>,
    },
    Archive {
        format: ArchiveFormat,
        input: Box<dyn Read + 'a>,
    },
    Markdown {
        name: String,
        bytes: Vec<u8>,
    },
    CopyDir(PathBuf),
}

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
            Ok(Plan::Markdown {
                name: strip_md_suffix(url_segment(&url)),
                bytes,
            })
        }
    }
}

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
            Ok(Plan::Markdown {
                name: strip_md_suffix(file_name),
                bytes,
            })
        }
        None => Err(ImportError::BadAddress),
    }
}

fn fetch_bytes<'a>(
    req: &'a ImportRequest<'_>,
    url: &str,
) -> Result<Box<dyn Read + 'a>, ImportError> {
    req.bytes.fetch(url).map_err(|_| unreachable_host(url))
}

#[derive(Debug, Clone, Copy)]
pub struct ArchiveLimits {
    pub max_source_bytes: u64,
    pub max_extracted_bytes: u64,
    pub max_files: u64,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        const MIB: u64 = 10 * 1024 * 1024;
        Self {
            max_source_bytes: MIB,
            max_extracted_bytes: MIB,
            max_files: 512,
        }
    }
}

mod archive_extract {
    use std::io::Write;

    use flate2::read::GzDecoder;
    use tar::EntryType;

    use super::{
        ArchiveFormat, ArchiveLimits, CapabilityError, ImportError, Path, PathBuf, Read, fs,
        has_hidden_segment, io, validate_rel_path,
    };

    const ZIP_FILE_TYPE_BITS: u32 = 0o170_000;
    const ZIP_REGULAR: u32 = 0o100_000;
    const ZIP_DIRECTORY: u32 = 0o040_000;

    #[derive(Debug)]
    struct SourceBudgetExceeded;

    impl std::fmt::Display for SourceBudgetExceeded {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("压缩来源超过体积上限")
        }
    }

    impl std::error::Error for SourceBudgetExceeded {}

    struct LimitedSource<R> {
        inner: R,
        read: u64,
        max: u64,
    }

    impl<R> LimitedSource<R> {
        fn new(inner: R, max: u64) -> Self {
            Self {
                inner,
                read: 0,
                max,
            }
        }
    }

    impl<R: Read> Read for LimitedSource<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.read += n as u64;
            if self.read > self.max {
                return Err(io::Error::other(SourceBudgetExceeded));
            }
            Ok(n)
        }
    }

    pub(super) struct ArchiveBudget {
        max_extracted_bytes: u64,
        max_files: u64,
        extracted_bytes: u64,
        files: u64,
    }

    impl ArchiveBudget {
        pub(super) fn new(limits: &ArchiveLimits) -> Self {
            Self {
                max_extracted_bytes: limits.max_extracted_bytes,
                max_files: limits.max_files,
                extracted_bytes: 0,
                files: 0,
            }
        }

        pub(super) fn charge_bytes(&mut self, bytes: u64) -> Result<(), ImportError> {
            self.extracted_bytes += bytes;
            if self.extracted_bytes > self.max_extracted_bytes {
                Err(ImportError::LimitExceeded)
            } else {
                Ok(())
            }
        }

        pub(super) fn charge_file(&mut self) -> Result<(), ImportError> {
            self.files += 1;
            if self.files > self.max_files {
                Err(ImportError::LimitExceeded)
            } else {
                Ok(())
            }
        }
    }

    pub(super) fn extract_archive(
        format: ArchiveFormat,
        input: impl Read,
        staging: &Path,
        limits: &ArchiveLimits,
    ) -> Result<(), ImportError> {
        let source = LimitedSource::new(input, limits.max_source_bytes);
        match format {
            ArchiveFormat::Zip => extract_zip(source, staging, limits),
            ArchiveFormat::Tar => extract_tar(source, staging, limits),
            ArchiveFormat::TarGz => extract_tar(GzDecoder::new(source), staging, limits),
        }
    }

    fn ensure_entry_rel_path(raw: &str) -> Result<(), ImportError> {
        if raw.contains('\\') {
            return Err(CapabilityError::InvalidRelPath.into());
        }
        validate_rel_path(Path::new(raw))?;
        Ok(())
    }

    fn extract_zip(
        input: impl Read,
        staging: &Path,
        limits: &ArchiveLimits,
    ) -> Result<(), ImportError> {
        let source = capped_source(input, limits.max_source_bytes)?;
        let mut archive = zip::ZipArchive::new(source).map_err(map_zip_error)?;
        let mut budget = ArchiveBudget::new(limits);
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).map_err(map_zip_error)?;
            let name = entry
                .name()
                .map_err(map_zip_error)?
                .trim_end_matches('/')
                .to_owned();
            ensure_entry_rel_path(&name)?;
            let rel = PathBuf::from(&name);
            if has_hidden_segment(&rel) {
                continue;
            }
            if entry.is_dir() {
                fs::create_dir_all(staging.join(rel))?;
                continue;
            }
            reject_non_regular_zip_mode(entry.unix_mode())?;
            let dest = place_entry(staging, &rel)?;
            write_entry_streaming(&mut entry, &dest, &mut budget).map_err(map_source_error)?;
        }
        Ok(())
    }

    fn extract_tar(
        input: impl Read,
        staging: &Path,
        limits: &ArchiveLimits,
    ) -> Result<(), ImportError> {
        let mut archive = tar::Archive::new(input);
        let entries = archive.entries().map_err(map_source_error)?;
        let mut budget = ArchiveBudget::new(limits);
        for entry in entries {
            let mut entry = entry.map_err(map_source_error)?;
            let name = entry
                .path()
                .map_err(map_source_error)?
                .to_string_lossy()
                .into_owned();
            ensure_entry_rel_path(&name)?;
            let rel = PathBuf::from(&name);
            if has_hidden_segment(&rel) {
                continue;
            }
            match entry.header().entry_type() {
                EntryType::Regular => {}
                EntryType::Directory => {
                    fs::create_dir_all(staging.join(rel))?;
                    continue;
                }
                _ => return Err(ImportError::UnsafeArchive),
            }
            let dest = place_entry(staging, &rel)?;
            write_entry_streaming(&mut entry, &dest, &mut budget).map_err(map_source_error)?;
        }
        Ok(())
    }

    fn reject_non_regular_zip_mode(mode: Option<u32>) -> Result<(), ImportError> {
        match mode {
            Some(bits)
                if bits & ZIP_FILE_TYPE_BITS != ZIP_REGULAR
                    && bits & ZIP_FILE_TYPE_BITS != ZIP_DIRECTORY =>
            {
                Err(ImportError::UnsafeArchive)
            }
            _ => Ok(()),
        }
    }

    fn capped_source(input: impl Read, max_bytes: u64) -> Result<io::Cursor<Vec<u8>>, ImportError> {
        let mut buf = Vec::new();
        LimitedSource::new(input, max_bytes)
            .read_to_end(&mut buf)
            .map_err(map_source_error)?;
        Ok(io::Cursor::new(buf))
    }

    fn place_entry(staging: &Path, rel: &Path) -> io::Result<PathBuf> {
        let dest = staging.join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(dest)
    }

    pub(super) fn write_entry_streaming(
        entry: &mut impl Read,
        dest: &Path,
        budget: &mut ArchiveBudget,
    ) -> io::Result<()> {
        let mut file = fs::File::create(dest)?;
        let mut chunk = [0u8; 8 * 1024];
        loop {
            let n = entry.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            budget
                .charge_bytes(n as u64)
                .map_err(|_| io::Error::other(SourceBudgetExceeded))?;
            file.write_all(&chunk[..n])?;
        }
        budget
            .charge_file()
            .map_err(|_| io::Error::other(SourceBudgetExceeded))
    }

    fn map_zip_error(err: zip::result::ZipError) -> ImportError {
        ImportError::Io(err.into())
    }

    pub(super) fn map_source_error(err: io::Error) -> ImportError {
        if err
            .get_ref()
            .is_some_and(<dyn std::error::Error + Send + Sync>::is::<SourceBudgetExceeded>)
        {
            ImportError::LimitExceeded
        } else {
            ImportError::Io(err)
        }
    }
}

fn copy_dir_filtered(
    src: &Path,
    staging: &Path,
    limits: &ArchiveLimits,
) -> Result<(), ImportError> {
    let mut budget = archive_extract::ArchiveBudget::new(limits);
    copy_entry_tree(src, staging, &mut budget)
}

fn copy_entry_tree(
    src: &Path,
    dest: &Path,
    budget: &mut archive_extract::ArchiveBudget,
) -> Result<(), ImportError> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let source_path = entry.path();
        let meta = fs::symlink_metadata(&source_path)?;
        if is_hidden(&entry.file_name().to_string_lossy()) || is_windows_hidden(&meta) {
            continue;
        }
        let target = dest.join(entry.file_name());
        let file_type = meta.file_type();
        if file_type.is_dir() {
            fs::create_dir_all(&target)?;
            copy_entry_tree(&source_path, &target, budget)?;
        } else {
            reject_unsafe_entry(&meta)?;
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut input = fs::File::open(&source_path)?;
            archive_extract::write_entry_streaming(&mut input, &target, budget)
                .map_err(archive_extract::map_source_error)?;
        }
    }
    Ok(())
}

fn reject_unsafe_entry(meta: &fs::Metadata) -> Result<(), ImportError> {
    let file_type = meta.file_type();
    if file_type.is_symlink() || windows_reject::is_reparse_point(meta) || !file_type.is_file() {
        Err(ImportError::UnsafeArchive)
    } else {
        Ok(())
    }
}

fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

fn has_hidden_segment(rel: &Path) -> bool {
    rel.components()
        .filter_map(|component| component.as_os_str().to_str())
        .any(is_hidden)
}

#[cfg(windows)]
fn is_windows_hidden(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    meta.file_attributes() & 0x2 != 0
}

#[cfg(not(windows))]
fn is_windows_hidden(_: &fs::Metadata) -> bool {
    false
}

mod windows_reject {
    #[cfg(windows)]
    pub(super) fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
        use std::os::windows::fs::MetadataExt;

        meta.file_attributes() & 0x400 != 0
    }

    #[cfg(not(windows))]
    pub(super) fn is_reparse_point(_: &std::fs::Metadata) -> bool {
        false
    }
}

struct TempImportDir {
    path: PathBuf,
}

impl TempImportDir {
    fn new(root: &Path) -> io::Result<Self> {
        Self::create(root.join(next_token("forge-import")))
    }

    fn exclusive_under(parent: &Path) -> io::Result<Self> {
        Self::create(parent.join(next_token(".import-tmp")))
    }

    fn create(path: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }
}

fn next_token(prefix: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!(
        "{prefix}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

impl Drop for TempImportDir {
    fn drop(&mut self) {
        // rename 成功后 staging 已不存在，NotFound 属正常收尾。
        if let Err(err) = fs::remove_dir_all(&self.path)
            && err.kind() != io::ErrorKind::NotFound
        {
            warn_temp_cleanup(&self.path, &err);
        }
        if let Some(parent) = self.path.parent()
            && parent.file_name().is_some_and(|name| name == ".staging")
        {
            let _ = fs::remove_dir(parent);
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

impl TempGitCheckout {
    #[must_use]
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }
}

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

fn validate_staged(kind: CapabilityKind, staging: &Path) -> Result<(), ImportError> {
    match kind {
        CapabilityKind::Skill => {
            let dir = single_top_level_dir(staging)?;
            if dir.join("SKILL.md").is_file() {
                Ok(())
            } else {
                Err(ImportError::BadShape {
                    kind: kind_label(kind),
                })
            }
        }
        CapabilityKind::Expert => single_markdown(staging).map(|_| ()),
    }
}

fn derive_name(kind: CapabilityKind, staging: &Path) -> Result<String, ImportError> {
    let anchor = match kind {
        CapabilityKind::Skill => single_top_level_dir(staging)?,
        CapabilityKind::Expert => single_markdown(staging)?,
    };
    let name = anchor
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_owned();
    match kind {
        CapabilityKind::Skill => Ok(name),
        CapabilityKind::Expert => Ok(strip_md_suffix(&name)),
    }
}

fn materialize(plan: Plan<'_>, staging: &Path, req: &ImportRequest<'_>) -> Result<(), ImportError> {
    let limits = ArchiveLimits::default();
    match plan {
        Plan::Git { repo, subdir } => {
            let checkout = checkout_git(req)?;
            let dir_name = match subdir.as_deref() {
                Some(sub) => sub.rsplit('/').next().unwrap_or(sub).to_owned(),
                None => repo_segment(&repo),
            };
            copy_dir_filtered(checkout.root(), &staging.join(dir_name), &limits)
        }
        Plan::Archive { format, input } => {
            archive_extract::extract_archive(format, input, staging, &limits)
        }
        Plan::Markdown { name, bytes } => {
            fs::write(staging.join(format!("{name}.md")), bytes)?;
            Ok(())
        }
        Plan::CopyDir(src) => {
            let lossy = src.to_string_lossy().into_owned();
            let dir_name = url_segment(&lossy).to_owned();
            copy_dir_filtered(&src, &staging.join(dir_name), &limits)
        }
    }
}

fn commit(
    kind: CapabilityKind,
    overwrite: bool,
    target_name: Option<&str>,
    staging: &Path,
    cap_root: &Path,
    origin: &str,
) -> Result<ImportOutcome, ImportError> {
    let name = match target_name {
        Some(override_name) => override_name.to_owned(),
        None => derive_name(kind, staging)?,
    };
    naming::validate_name(&name)?;
    naming::check_component(&name)?;
    naming::check_duplicates(&name)?;
    if target_name.is_some() {
        rewrite_staged_frontmatter_name(kind, staging, &name)?;
    } else {
        check_staged_frontmatter(kind, staging, &name)?;
    }
    let staged_entry = match kind {
        CapabilityKind::Skill => single_top_level_dir(staging)?,
        CapabilityKind::Expert => single_markdown(staging)?,
    };
    let target = match kind {
        CapabilityKind::Skill => skills_dir(cap_root, &name),
        CapabilityKind::Expert => experts_file(cap_root, &name),
    };
    let staging_root = cap_root.join(".staging");
    land(&staged_entry, &target, overwrite, &staging_root)?;
    record_imported(cap_root, kind, &name, origin)?;
    Ok(ImportOutcome {
        name,
        origin: origin.to_owned(),
    })
}

/// 落盘：默认创建独占；`overwrite` 时既有条目先挪到 `.staging` 备份，新条目就位后
/// 删备份，中途失败把备份挪回，旧条目不丢。
fn land(
    staging: &Path,
    target: &Path,
    overwrite: bool,
    staging_root: &Path,
) -> Result<(), ImportError> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    if !overwrite {
        return rename_exclusive(staging, target);
    }
    let existing = fs::symlink_metadata(target).is_ok();
    let backup = staging_root.join(next_token("import-backup"));
    if existing {
        fs::create_dir_all(staging_root)?;
        fs::rename(target, &backup)?;
    }
    if let Err(error) = fs::rename(staging, target) {
        if existing {
            fs::rename(&backup, target)?;
            let _ = fs::remove_dir(staging_root);
        }
        return Err(error.into());
    }
    if existing {
        remove_any(&backup)?;
        let _ = fs::remove_dir(staging_root);
    }
    Ok(())
}

fn remove_any(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn rename_exclusive(staging: &Path, target: &Path) -> Result<(), ImportError> {
    if fs::symlink_metadata(target).is_ok() {
        return Err(ImportError::DuplicateName);
    }
    fs::rename(staging, target).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty => {
            ImportError::DuplicateName
        }
        _ => e.into(),
    })
}

fn check_staged_frontmatter(
    kind: CapabilityKind,
    staging: &Path,
    name: &str,
) -> Result<(), ImportError> {
    let anchor = match kind {
        CapabilityKind::Skill => single_top_level_dir(staging)?.join("SKILL.md"),
        CapabilityKind::Expert => single_markdown(staging)?,
    };
    let Ok(bytes) = fs::read(&anchor) else {
        return Ok(());
    };
    // frontmatter 缺失或字节非 UTF-8 视为无不一致；安装/保存路径再拒。
    if let Ok(text) = String::from_utf8(bytes) {
        check_frontmatter_name(&text, name)?;
    }
    Ok(())
}

fn rewrite_staged_frontmatter_name(
    kind: CapabilityKind,
    staging: &Path,
    name: &str,
) -> Result<(), ImportError> {
    let anchor = match kind {
        CapabilityKind::Skill => single_top_level_dir(staging)?.join("SKILL.md"),
        CapabilityKind::Expert => single_markdown(staging)?,
    };
    let Ok(bytes) = fs::read(&anchor) else {
        return Ok(());
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(());
    };
    if let Some(updated) = replace_frontmatter_name(&text, name) {
        fs::write(&anchor, updated)?;
    }
    Ok(())
}

fn replace_frontmatter_name(text: &str, name: &str) -> Option<String> {
    let (prefix, rest) = if let Some(rest) = text.strip_prefix("---\r\n") {
        ("---\r\n", rest)
    } else {
        ("---\n", text.strip_prefix("---\n")?)
    };
    let (fm_end, suffix_start) = rest
        .find("\n---\n")
        .map(|pos| (pos, pos))
        .or_else(|| rest.find("\n---\r\n").map(|pos| (pos, pos)))
        .or_else(|| {
            rest.ends_with("\n---")
                .then(|| (rest.len() - 4, rest.len() - 4))
        })?;
    let frontmatter = &rest[..fm_end];
    let suffix = &rest[suffix_start..];
    let mut replaced = false;
    let mut out = String::with_capacity(text.len() + name.len());
    out.push_str(prefix);
    for segment in frontmatter.split_inclusive('\n') {
        let (line, ending) = if let Some(stripped) = segment.strip_suffix("\r\n") {
            (stripped, "\r\n")
        } else if let Some(stripped) = segment.strip_suffix('\n') {
            (stripped, "\n")
        } else {
            (segment, "")
        };
        if !replaced
            && line
                .split_once(':')
                .is_some_and(|(k, _)| k.trim() == "name")
        {
            out.push_str("name: ");
            out.push_str(name);
            out.push_str(ending);
            replaced = true;
        } else {
            out.push_str(segment);
        }
    }
    if !replaced {
        return None;
    }
    out.push_str(suffix);
    Some(out)
}

fn kind_label(kind: CapabilityKind) -> &'static str {
    match kind {
        CapabilityKind::Skill => "技能",
        CapabilityKind::Expert => "专家",
    }
}

fn single_top_level_dir(staging: &Path) -> Result<PathBuf, ImportError> {
    let mut entries: Vec<PathBuf> = fs::read_dir(staging)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<io::Result<_>>()?;
    match entries.len() {
        0 => Err(ImportError::BadShape {
            kind: kind_label(CapabilityKind::Skill),
        }),
        1 => match entries.pop() {
            Some(only) if only.is_dir() => Ok(only),
            _ => Err(ImportError::BadShape {
                kind: kind_label(CapabilityKind::Skill),
            }),
        },
        _ => Err(ImportError::MultipleEntries),
    }
}

fn single_markdown(staging: &Path) -> Result<PathBuf, ImportError> {
    let mut found = Vec::new();
    collect_markdowns(staging, &mut found)?;
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(ImportError::BadShape {
            kind: kind_label(CapabilityKind::Expert),
        }),
        _ => Err(ImportError::SubdirMdAmbiguous {
            path: staging.display().to_string(),
        }),
    }
}

fn collect_markdowns(dir: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_markdowns(&path, found)?;
        } else if is_markdown_name(&path) {
            found.push(path);
        }
    }
    Ok(())
}

fn is_markdown_name(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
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
                timed_out: false,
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
                timed_out: false,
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

    struct UnreachableRoot;

    impl CapabilitiesRoot for UnreachableRoot {
        fn capabilities_root(&self) -> Result<PathBuf, ImportError> {
            Err(ImportError::BadAddress)
        }
    }

    static UNREACHABLE_ROOT: UnreachableRoot = UnreachableRoot;

    fn request<'a>(
        source: ImportSource,
        runner: &'a dyn CommandRunner,
        bytes: &'a dyn ByteSource,
        temp_root: &'a dyn TempRoot,
    ) -> ImportRequest<'a> {
        ImportRequest {
            kind: CapabilityKind::Skill,
            source,
            target_name: None,
            overwrite: false,
            runner,
            bytes,
            temp_root,
            root: &UNREACHABLE_ROOT,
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

        let preview = preview_source(&ImportSource::Url(
            "https://github.com/oil-oil/oil-ui/blob/main/skills/oil-ux/SKILL.md".to_owned(),
        ))
        .expect("blob SKILL.md 应归一为子目录");
        assert_eq!(preview.name, "oil-ux");
        assert_eq!(preview.shape, SourceShape::GitSubdir);

        for url in [
            "https://github.com/oil-oil/oil-ui/blob/main/skills/oil-ux/skill.md",
            "https://github.com/oil-oil/oil-ui/blob/main/skills/oil-ux",
            "https://github.com/oil-oil/oil-ui/tree/main/skills/oil-ux/SKILL.md",
        ] {
            let p = preview_source(&ImportSource::Url(url.to_owned())).expect("skill URL 预览");
            assert_eq!(p.name, "oil-ux", "url={url}");
            assert_eq!(p.shape, SourceShape::GitSubdir, "url={url}");
        }

        let root_skill = preview_source(&ImportSource::Url(
            "https://github.com/oil-oil/oil-ux/blob/main/SKILL.md".to_owned(),
        ))
        .expect("根目录 SKILL.md 应归一为仓库");
        assert_eq!(root_skill.name, "oil-ux");
        assert_eq!(root_skill.shape, SourceShape::GitRepo);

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
            Ok(Plan::Markdown { bytes, .. }) => assert_eq!(bytes, b"# t"),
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
            Ok(Plan::Markdown { bytes, .. }) => assert_eq!(bytes, b"PK"),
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

    // ── 压缩包解压夹具与用例 ──────────────────────────────────

    use std::io::Write as IoWrite;

    fn zip_bytes(entries: &[(&str, u32, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for (name, mode, data) in entries {
            let options = zip::write::SimpleFileOptions::default().unix_permissions(*mode);
            writer
                .start_file(*name, options)
                .unwrap_or_else(|e| panic!("zip 条目 {name} 应可写：{e}"));
            writer
                .write_all(data)
                .unwrap_or_else(|e| panic!("zip 条目 {name} 内容应可写：{e}"));
        }
        writer
            .finish()
            .unwrap_or_else(|e| panic!("zip 字节应收尾：{e}"))
            .into_inner()
    }

    fn tar_bytes(entries: &[(&str, u32, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (name, mode, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Regular);
            header.set_mode(*mode);
            header.set_size(data.len() as u64);
            header.set_cksum();
            builder
                .append_data(&mut header, name, *data)
                .unwrap_or_else(|e| panic!("tar 条目 {name} 应可写：{e}"));
        }
        builder
            .into_inner()
            .unwrap_or_else(|e| panic!("tar 字节应收尾：{e}"))
    }

    fn tar_gz_bytes(entries: &[(&str, u32, &[u8])]) -> Vec<u8> {
        let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(1));
        let mut builder = tar::Builder::new(encoder);
        for (name, mode, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Regular);
            header.set_mode(*mode);
            header.set_size(data.len() as u64);
            header.set_cksum();
            builder
                .append_data(&mut header, name, *data)
                .unwrap_or_else(|e| panic!("tar.gz 条目 {name} 应可写：{e}"));
        }
        builder
            .into_inner()
            .unwrap_or_else(|e| panic!("tar.gz 字节应收尾：{e}"))
            .finish()
            .unwrap_or_else(|e| panic!("gzip 流应收尾：{e}"))
    }

    fn raw_tar_bytes(entries: &[(&str, tar::EntryType, u32, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, ty, mode, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(*ty);
            header.set_mode(*mode);
            header.set_size(data.len() as u64);
            header.set_mtime(0);
            let raw = header.as_mut_bytes();
            assert!(name.len() <= 100, "夹具条目名应落在 ustar 短名区：{name}");
            raw[..name.len()].copy_from_slice(name.as_bytes());
            header.set_cksum();
            out.extend_from_slice(header.as_bytes());
            out.extend_from_slice(data);
            let pad = (512 - data.len() % 512) % 512;
            out.extend(std::iter::repeat_n(0u8, pad));
        }
        out.extend_from_slice(&[0u8; 1024]);
        out
    }

    fn raw_tar_gz_bytes(entries: &[(&str, tar::EntryType, u32, &[u8])]) -> Vec<u8> {
        let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(1));
        let mut encoder = encoder;
        std::io::copy(&mut raw_tar_bytes(entries).as_slice(), &mut encoder)
            .unwrap_or_else(|e| panic!("gzip 流应可写：{e}"));
        encoder
            .finish()
            .unwrap_or_else(|e| panic!("gzip 流应收尾：{e}"))
    }

    fn zip_bytes_with_external_attributes(entries: &[(&str, u32, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for (name, external_mode, data) in entries {
            let options = zip::write::SimpleFileOptions::default()
                .system(zip::System::Unix)
                .external_attributes(*external_mode << 16);
            writer
                .start_file(*name, options)
                .unwrap_or_else(|e| panic!("zip 条目 {name} 应可写：{e}"));
            writer
                .write_all(data)
                .unwrap_or_else(|e| panic!("zip 条目 {name} 内容应可写：{e}"));
        }
        writer
            .finish()
            .unwrap_or_else(|e| panic!("zip 字节应收尾：{e}"))
            .into_inner()
    }

    fn limits(source: u64, extracted: u64, files: u64) -> ArchiveLimits {
        ArchiveLimits {
            max_source_bytes: source,
            max_extracted_bytes: extracted,
            max_files: files,
        }
    }

    fn extract_all(
        format: ArchiveFormat,
        bytes: &[u8],
        limits: &ArchiveLimits,
    ) -> (tempfile::TempDir, Result<(), ImportError>) {
        let root = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let staging = root.path().join("staging");
        fs::create_dir_all(&staging).unwrap_or_else(|e| panic!("staging 应可建：{e}"));
        let result = archive_extract::extract_archive(format, bytes, &staging, limits);
        (root, result)
    }

    fn staged_files(root: &Path) -> Vec<(String, Vec<u8>)> {
        fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, Vec<u8>)>) {
            let mut entries: Vec<PathBuf> = fs::read_dir(dir)
                .unwrap_or_else(|e| panic!("{} 应可读：{e}", dir.display()))
                .map(|e| e.unwrap_or_else(|err| panic!("目录项应可读：{err}")).path())
                .collect();
            entries.sort();
            for path in entries {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_owned();
                if path.is_dir() {
                    walk(&path, &format!("{prefix}{name}/"), out);
                } else {
                    let data = fs::read(&path)
                        .unwrap_or_else(|e| panic!("{} 应可读：{e}", path.display()));
                    out.push((format!("{prefix}{name}"), data));
                }
            }
        }
        let mut out = Vec::new();
        walk(root, "", &mut out);
        out
    }

    #[test]
    fn default_limits_are_ten_mib_and_512_files() {
        let default = ArchiveLimits::default();
        assert_eq!(default.max_source_bytes, 10 * 1024 * 1024);
        assert_eq!(default.max_extracted_bytes, 10 * 1024 * 1024);
        assert_eq!(default.max_files, 512);
    }

    #[test]
    fn zip_tar_and_tar_gz_extract_entries_into_staging() {
        let entries: [(&str, u32, &[u8]); 3] = [
            ("SKILL.md", 0o644, b"# hello"),
            ("sub/inner.md", 0o644, b"nested"),
            ("nested-archive.zip", 0o644, b"PK\x03\x04raw-bytes"),
        ];
        for (format, bytes) in [
            (ArchiveFormat::Zip, zip_bytes(&entries)),
            (ArchiveFormat::Tar, tar_bytes(&entries)),
            (ArchiveFormat::TarGz, tar_gz_bytes(&entries)),
        ] {
            let (root, result) = extract_all(format, &bytes, &limits(u64::MAX, u64::MAX, u64::MAX));
            result.unwrap_or_else(|err| panic!("{format:?} 应解压成功：{err:?}"));
            let files = staged_files(&root.path().join("staging"));
            assert_eq!(files.len(), 3, "{format:?} 应落盘三个普通文件");
            assert_eq!(files[0], ("SKILL.md".to_owned(), b"# hello".to_vec()));
            assert_eq!(
                files[1],
                (
                    "nested-archive.zip".to_owned(),
                    b"PK\x03\x04raw-bytes".to_vec()
                )
            );
            assert_eq!(files[2], ("sub/inner.md".to_owned(), b"nested".to_vec()));
        }
    }

    #[test]
    fn source_over_limit_aborts_zip_tar_and_tar_gz() {
        let entries = [("one.md", 0o644, &b"0123456789abcdef"[..])];
        for (format, bytes) in [
            (ArchiveFormat::Zip, zip_bytes(&entries)),
            (ArchiveFormat::Tar, tar_bytes(&entries)),
            (ArchiveFormat::TarGz, tar_gz_bytes(&entries)),
        ] {
            let (_, result) = extract_all(format, &bytes, &limits(8, u64::MAX, u64::MAX));
            let err = result.expect_err("{format:?} 压缩体积超限应中止");
            assert_eq!(err.code(), "ERR_IMPORT_LIMIT_EXCEEDED", "{format:?}");
        }
    }

    #[test]
    fn extracted_bytes_over_limit_aborts() {
        let entries = [
            ("a.md", 0o644, &b"012345"[..]),
            ("b.md", 0o644, &b"012345"[..]),
        ];
        for (format, bytes) in [
            (ArchiveFormat::Zip, zip_bytes(&entries)),
            (ArchiveFormat::Tar, tar_bytes(&entries)),
            (ArchiveFormat::TarGz, tar_gz_bytes(&entries)),
        ] {
            let (_, result) = extract_all(format, &bytes, &limits(u64::MAX, 10, u64::MAX));
            let err = result.expect_err("{format:?} 解压体积超限应中止");
            assert_eq!(err.code(), "ERR_IMPORT_LIMIT_EXCEEDED", "{format:?}");
        }
    }

    #[test]
    fn file_count_over_limit_aborts() {
        let entries = [
            ("a.md", 0o644, &b"x"[..]),
            ("b.md", 0o644, &b"x"[..]),
            ("c.md", 0o644, &b"x"[..]),
        ];
        for (format, bytes) in [
            (ArchiveFormat::Zip, zip_bytes(&entries)),
            (ArchiveFormat::Tar, tar_bytes(&entries)),
            (ArchiveFormat::TarGz, tar_gz_bytes(&entries)),
        ] {
            let (_, result) = extract_all(format, &bytes, &limits(u64::MAX, u64::MAX, 2));
            let err = result.expect_err("{format:?} 文件数超限应中止");
            assert_eq!(err.code(), "ERR_IMPORT_LIMIT_EXCEEDED", "{format:?}");
        }
    }

    #[test]
    fn limits_at_boundary_pass() {
        let entries = [
            ("a.md", 0o644, &b"012345"[..]),
            ("sub/b.md", 0o644, &b"012345"[..]),
        ];
        for (format, bytes) in [
            (ArchiveFormat::Zip, zip_bytes(&entries)),
            (ArchiveFormat::Tar, tar_bytes(&entries)),
            (ArchiveFormat::TarGz, tar_gz_bytes(&entries)),
        ] {
            let (root, result) = extract_all(format, &bytes, &limits(bytes.len() as u64, 12, 2));
            result.unwrap_or_else(|err| panic!("{format:?} 贴界值应放行：{err:?}"));
            assert_eq!(staged_files(&root.path().join("staging")).len(), 2);
        }
    }

    #[test]
    fn nested_archive_is_written_as_plain_file_without_recursion() {
        let inner_zip = zip_bytes(&[("leak.md", 0o644, b"should-not-extract")]);
        let outer_entries: [(&str, u32, &[u8]); 2] = [
            ("SKILL.md", 0o644, b"# ok"),
            ("inner.zip", 0o644, &inner_zip),
        ];
        for (format, bytes) in [
            (ArchiveFormat::Zip, zip_bytes(&outer_entries)),
            (ArchiveFormat::Tar, tar_bytes(&outer_entries)),
        ] {
            let (root, result) = extract_all(format, &bytes, &limits(u64::MAX, u64::MAX, u64::MAX));
            result.unwrap_or_else(|err| panic!("{format:?} 应解压成功：{err:?}"));
            let staging = root.path().join("staging");
            let files = staged_files(&staging);
            assert_eq!(files.len(), 2, "{format:?} 嵌套包不递归");
            assert_eq!(files[1].0, "inner.zip");
            assert_eq!(files[1].1, inner_zip, "嵌套包字节应原样落盘");
        }
    }

    #[test]
    fn staged_files_keep_no_permission_bits() {
        let entries = [("run.sh", 0o755, &b"#!/bin/sh\n"[..])];
        for (format, bytes) in [
            (ArchiveFormat::Zip, zip_bytes(&entries)),
            (ArchiveFormat::Tar, tar_bytes(&entries)),
            (ArchiveFormat::TarGz, tar_gz_bytes(&entries)),
        ] {
            let (root, result) = extract_all(format, &bytes, &limits(u64::MAX, u64::MAX, u64::MAX));
            result.unwrap_or_else(|err| panic!("{format:?} 应解压成功：{err:?}"));
            let staged = root.path().join("staging").join("run.sh");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(&staged)
                    .unwrap_or_else(|e| panic!("落盘文件应可读：{e}"))
                    .permissions()
                    .mode();
                assert_eq!(
                    mode & 0o111,
                    0,
                    "{format:?} 落盘不得带可执行位，实际 {mode:o}"
                );
            }
            #[cfg(not(unix))]
            {
                assert!(staged.is_file(), "{format:?} 条目应落盘");
            }
        }
    }

    #[test]
    fn limit_abort_leaves_no_staging_leftovers() {
        let dir = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let guard =
            TempImportDir::new(dir.path()).unwrap_or_else(|e| panic!("staging 应可建：{e}"));
        let entries = [("a.md", 0o644, &b"012345"[..])];
        let bytes = zip_bytes(&entries);
        let result = archive_extract::extract_archive(
            ArchiveFormat::Zip,
            bytes.as_slice(),
            &guard.path,
            &limits(u64::MAX, 3, u64::MAX),
        );
        let err = result.expect_err("解压体积超限应中止");
        assert_eq!(err.code(), "ERR_IMPORT_LIMIT_EXCEEDED");
        drop(guard);
        let leftovers = fs::read_dir(dir.path())
            .unwrap_or_else(|e| panic!("临时根应可读：{e}"))
            .count();
        assert_eq!(leftovers, 0, "超限中止后临时目录应清空");
    }

    // ── 本地文件夹逐条目复制夹具与用例 ─────────────────────────

    use std::time::SystemTime;

    fn write_source_file(path: &Path, data: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("夹具父目录应可建：{e}"));
        }
        fs::write(path, data).unwrap_or_else(|e| panic!("夹具文件应可写：{e}"));
    }

    type EntrySnapshot = (String, Vec<u8>, SystemTime, String);

    fn source_snapshot(root: &Path) -> Vec<EntrySnapshot> {
        fn walk(dir: &Path, prefix: &str, out: &mut Vec<EntrySnapshot>) {
            let mut entries: Vec<PathBuf> = fs::read_dir(dir)
                .unwrap_or_else(|e| panic!("{} 应可读：{e}", dir.display()))
                .map(|e| e.unwrap_or_else(|err| panic!("目录项应可读：{err}")).path())
                .collect();
            entries.sort();
            for path in entries {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_owned();
                let meta = fs::symlink_metadata(&path)
                    .unwrap_or_else(|e| panic!("{} 应可取属性：{e}", path.display()));
                let kind = format!("{:?}", meta.file_type());
                let rel = format!("{prefix}{name}");
                if meta.is_dir() {
                    walk(&path, &format!("{rel}/"), out);
                } else {
                    let data = fs::read(&path)
                        .unwrap_or_else(|e| panic!("{} 应可读：{e}", path.display()));
                    out.push((rel, data, meta.modified().unwrap(), kind));
                }
            }
        }
        let mut out = Vec::new();
        walk(root, "", &mut out);
        out
    }

    fn copy_all(
        src: &Path,
        limits: &ArchiveLimits,
    ) -> (tempfile::TempDir, Result<(), ImportError>) {
        let root = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let staging = root.path().join("staging");
        fs::create_dir_all(&staging).unwrap_or_else(|e| panic!("staging 应可建：{e}"));
        let result = copy_dir_filtered(src, &staging, limits);
        (root, result)
    }

    fn populated_source() -> tempfile::TempDir {
        let dir = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        write_source_file(&dir.path().join("SKILL.md"), b"# skill");
        write_source_file(&dir.path().join("sub/inner.md"), b"nested");
        write_source_file(&dir.path().join("nested.bin"), b"\x00\x01raw");
        dir
    }

    #[test]
    fn copy_dir_copies_tree_and_leaves_source_untouched() {
        let src = populated_source();
        let before = source_snapshot(src.path());
        let (root, result) = copy_all(src.path(), &limits(u64::MAX, u64::MAX, u64::MAX));
        result.unwrap_or_else(|err| panic!("文件夹应复制成功：{err:?}"));
        let staged = staged_files(&root.path().join("staging"));
        assert_eq!(staged.len(), 3, "三个普通文件应逐条目落盘");
        assert_eq!(staged[0], ("SKILL.md".to_owned(), b"# skill".to_vec()));
        assert_eq!(staged[2], ("sub/inner.md".to_owned(), b"nested".to_vec()));
        assert_eq!(
            source_snapshot(src.path()),
            before,
            "复制后源目录快照（路径+内容+mtime+属性）应逐项不变"
        );
    }

    #[test]
    fn copy_dir_rejects_symlink_entries() {
        let src = populated_source();
        let link = src.path().join("link");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(src.path().join("SKILL.md"), &link)
                .unwrap_or_else(|e| panic!("symlink 夹具应可建：{e}"));
        }
        #[cfg(windows)]
        {
            junction::create(src.path().join("sub"), &link)
                .unwrap_or_else(|e| panic!("junction 夹具应可建：{e}"));
        }
        let (_, result) = copy_all(src.path(), &limits(u64::MAX, u64::MAX, u64::MAX));
        let err = result.expect_err("符号链接 / 重解析点条目应拒绝");
        assert_eq!(err.code(), "ERR_IMPORT_ARCHIVE_UNSAFE", "{err} 错误码");
    }

    #[test]
    fn copy_dir_size_limit_aborts_with_boundary_passing() {
        let src = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        write_source_file(&src.path().join("a.md"), b"012345");
        write_source_file(&src.path().join("b.md"), b"012345");
        let (_, result) = copy_all(src.path(), &limits(u64::MAX, 10, u64::MAX));
        let err = result.expect_err("复制体积超限应中止");
        assert_eq!(err.code(), "ERR_IMPORT_LIMIT_EXCEEDED", "{err} 错误码");

        let (root, result) = copy_all(src.path(), &limits(u64::MAX, 12, u64::MAX));
        result.unwrap_or_else(|err| panic!("贴界值应放行：{err:?}"));
        assert_eq!(staged_files(&root.path().join("staging")).len(), 2);
    }

    #[test]
    fn copy_dir_file_count_limit_aborts_with_boundary_passing() {
        let src = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        for name in ["a.md", "b.md", "c.md"] {
            write_source_file(&src.path().join(name), b"x");
        }
        let (_, result) = copy_all(src.path(), &limits(u64::MAX, u64::MAX, 2));
        let err = result.expect_err("复制文件数超限应中止");
        assert_eq!(err.code(), "ERR_IMPORT_LIMIT_EXCEEDED", "{err} 错误码");

        let (root, result) = copy_all(src.path(), &limits(u64::MAX, u64::MAX, 3));
        result.unwrap_or_else(|err| panic!("贴界值应放行：{err:?}"));
        assert_eq!(staged_files(&root.path().join("staging")).len(), 3);
    }

    #[test]
    fn copied_files_keep_no_permission_bits() {
        let src = populated_source();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let exec = src.path().join("SKILL.md");
            fs::set_permissions(&exec, fs::Permissions::from_mode(0o755))
                .unwrap_or_else(|e| panic!("夹具权限应可设：{e}"));
        }
        let (root, result) = copy_all(src.path(), &limits(u64::MAX, u64::MAX, u64::MAX));
        result.unwrap_or_else(|err| panic!("文件夹应复制成功：{err:?}"));
        let staged = root.path().join("staging").join("SKILL.md");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&staged)
                .unwrap_or_else(|e| panic!("落盘文件应可读：{e}"))
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0, "复制落盘不得带可执行位，实际 {mode:o}");
        }
        #[cfg(not(unix))]
        {
            assert!(staged.is_file(), "复制条目应落盘");
        }
    }

    #[test]
    fn copy_dir_reject_leaves_no_staging_leftovers() {
        let dir = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let guard =
            TempImportDir::new(dir.path()).unwrap_or_else(|e| panic!("staging 应可建：{e}"));
        let src = guard.path.join("src");
        write_source_file(&src.join("a.md"), b"ok");
        let link = src.join("link");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(src.join("a.md"), &link)
                .unwrap_or_else(|e| panic!("symlink 夹具应可建：{e}"));
        }
        #[cfg(windows)]
        {
            junction::create(&src, &link).unwrap_or_else(|e| panic!("junction 夹具应可建：{e}"));
        }
        let result = copy_dir_filtered(
            &src,
            &guard.path.join("staging"),
            &limits(u64::MAX, u64::MAX, u64::MAX),
        );
        let err = result.expect_err("含重解析点的来源应拒绝");
        assert_eq!(err.code(), "ERR_IMPORT_ARCHIVE_UNSAFE");
        drop(guard);
        let leftovers = fs::read_dir(dir.path())
            .unwrap_or_else(|e| panic!("临时根应可读：{e}"))
            .count();
        assert_eq!(leftovers, 0, "拒绝中止后临时目录应清空");
    }

    // ── 隐藏条目过滤 ──────────────────────────────────────────

    #[test]
    fn is_hidden_matches_leading_dot_only() {
        assert!(is_hidden(".hidden"));
        assert!(is_hidden(".config"));
        assert!(!is_hidden("visible"));
        assert!(!is_hidden("a.b"));
    }

    fn hidden_archive_entries() -> [(&'static str, u32, &'static [u8]); 4] {
        [
            ("SKILL.md", 0o644, b"# ok"),
            (".hidden.md", 0o644, b"no"),
            (".hidden-dir/inner.md", 0o644, b"no"),
            ("sub/.dotfile", 0o644, b"no"),
        ]
    }

    #[test]
    fn archive_extraction_skips_dot_prefixed_files_and_dirs() {
        let entries = hidden_archive_entries();
        for (format, bytes) in [
            (ArchiveFormat::Zip, zip_bytes(&entries)),
            (ArchiveFormat::Tar, tar_bytes(&entries)),
            (ArchiveFormat::TarGz, tar_gz_bytes(&entries)),
        ] {
            let (root, result) = extract_all(format, &bytes, &limits(u64::MAX, u64::MAX, u64::MAX));
            result.unwrap_or_else(|err| panic!("{format:?} 应解压成功：{err:?}"));
            let staged = staged_files(&root.path().join("staging"));
            assert_eq!(
                staged,
                vec![("SKILL.md".to_owned(), b"# ok".to_vec())],
                "{format:?} 点前缀文件与目录应整体跳过"
            );
        }
    }

    #[test]
    fn copy_dir_skips_dot_prefixed_files_and_dirs() {
        let src = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        write_source_file(&src.path().join("SKILL.md"), b"# ok");
        write_source_file(&src.path().join(".hidden.md"), b"no");
        write_source_file(&src.path().join(".hidden-dir/inner.md"), b"no");
        write_source_file(&src.path().join("sub/.dotfile"), b"no");
        let (root, result) = copy_all(src.path(), &limits(u64::MAX, u64::MAX, u64::MAX));
        result.unwrap_or_else(|err| panic!("文件夹应复制成功：{err:?}"));
        let staged = staged_files(&root.path().join("staging"));
        assert_eq!(
            staged,
            vec![("SKILL.md".to_owned(), b"# ok".to_vec())],
            "点前缀文件与目录应整体跳过"
        );
    }

    #[cfg(windows)]
    #[test]
    fn copy_dir_skips_file_attribute_hidden_entries() {
        use std::os::windows::fs::MetadataExt;
        use std::process::Command;

        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN;

        fn set_hidden(path: &Path) {
            let literal = path.display().to_string().replace('\'', "''");
            let script =
                format!("(Get-Item -Force -LiteralPath '{literal}').Attributes = 'Hidden'");
            let output = Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", &script])
                .output()
                .unwrap_or_else(|e| panic!("应能启动 powershell 置隐藏属性：{e}"));
            assert!(
                output.status.success(),
                "隐藏属性应可设置：{}（{:?}）",
                path.display(),
                String::from_utf8_lossy(&output.stderr)
            );
            let attrs = fs::symlink_metadata(path)
                .unwrap_or_else(|e| panic!("{} 应可取属性：{e}", path.display()))
                .file_attributes();
            assert_eq!(
                attrs & FILE_ATTRIBUTE_HIDDEN,
                FILE_ATTRIBUTE_HIDDEN,
                "夹具应带 FILE_ATTRIBUTE_HIDDEN：{}",
                path.display()
            );
        }

        let src = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        write_source_file(&src.path().join("visible.md"), b"# ok");
        write_source_file(&src.path().join("hidden.md"), b"no");
        write_source_file(&src.path().join("hidden_dir/inner.md"), b"no");
        set_hidden(&src.path().join("hidden.md"));
        set_hidden(&src.path().join("hidden_dir"));
        let (root, result) = copy_all(src.path(), &limits(u64::MAX, u64::MAX, u64::MAX));
        result.unwrap_or_else(|err| panic!("文件夹应复制成功：{err:?}"));
        let staged = staged_files(&root.path().join("staging"));
        assert_eq!(
            staged,
            vec![("visible.md".to_owned(), b"# ok".to_vec())],
            "FILE_ATTRIBUTE_HIDDEN 的文件与目录应整体跳过"
        );
    }

    // ── 恶意条目路径与非常规类型（G1-06/07/08）────────────────

    const REL_PATH_INVALID: &str = "ERR_CAPABILITY_REL_PATH_INVALID";

    fn extract_must_reject_with(
        format: ArchiveFormat,
        bytes: &[u8],
        expected_code: &str,
        context: &str,
    ) {
        let (_, result) = extract_all(format, bytes, &limits(u64::MAX, u64::MAX, u64::MAX));
        let err = result.expect_err(&format!("{context} 应解压即拒"));
        assert_eq!(err.code(), expected_code, "{context} 错误码");
    }

    fn escaping_entry_names() -> [&'static str; 7] {
        [
            "../evil.md",
            "a/../b.md",
            "C:/abs/x.md",
            "C:relative.md",
            "//server/share/x.md",
            "skill.md:hidden",
            "sub\\evil.md",
        ]
    }

    #[test]
    fn archive_entries_with_escaping_names_reject_with_exact_code() {
        for name in escaping_entry_names() {
            let entries: [(&str, tar::EntryType, u32, &[u8]); 2] = [
                ("ok.md", tar::EntryType::Regular, 0o644, b"ok"),
                (name, tar::EntryType::Regular, 0o644, b"no"),
            ];
            let zip_entries = [("ok.md", 0o644, &b"ok"[..]), (name, 0o644, &b"no"[..])];
            for (format, bytes) in [
                (ArchiveFormat::Zip, zip_bytes(&zip_entries)),
                (ArchiveFormat::Tar, raw_tar_bytes(&entries)),
                (ArchiveFormat::TarGz, raw_tar_gz_bytes(&entries)),
            ] {
                extract_must_reject_with(
                    format,
                    &bytes,
                    REL_PATH_INVALID,
                    &format!("{format:?} 条目 {name:?}"),
                );
            }
        }
    }

    #[test]
    fn archive_entries_with_reserved_or_trailing_names_reject_with_exact_code() {
        let names = [
            "CON",
            "CON.txt",
            "con.md",
            "NUL",
            "aux.md",
            "LPT1",
            "com9.md",
            "trailing.",
            "trailing ",
        ];
        for name in names {
            let entries: [(&str, tar::EntryType, u32, &[u8]); 2] = [
                ("ok.md", tar::EntryType::Regular, 0o644, b"ok"),
                (name, tar::EntryType::Regular, 0o644, b"no"),
            ];
            let zip_entries = [("ok.md", 0o644, &b"ok"[..]), (name, 0o644, &b"no"[..])];
            for (format, bytes) in [
                (ArchiveFormat::Zip, zip_bytes(&zip_entries)),
                (ArchiveFormat::Tar, raw_tar_bytes(&entries)),
            ] {
                extract_must_reject_with(
                    format,
                    &bytes,
                    REL_PATH_INVALID,
                    &format!("{format:?} 条目 {name:?}"),
                );
            }
        }
    }

    #[test]
    fn tar_symlink_hardlink_and_special_entries_reject_with_unsafe_archive() {
        let extra = [
            ("link.md", tar::EntryType::Symlink, 0o644, &b""[..]),
            ("hard.md", tar::EntryType::Link, 0o644, &b""[..]),
            ("pipe", tar::EntryType::Fifo, 0o644, &b""[..]),
        ];
        for (name, ty, mode, data) in extra {
            let entries = [
                ("ok.md", tar::EntryType::Regular, 0o644, &b"ok"[..]),
                (name, ty, mode, data),
            ];
            extract_must_reject_with(
                ArchiveFormat::Tar,
                &raw_tar_bytes(&entries),
                "ERR_IMPORT_ARCHIVE_UNSAFE",
                &format!("tar 非常规类型条目 {name}（{ty:?}）"),
            );
        }
    }

    #[test]
    fn zip_symlink_and_special_mode_entries_reject_with_unsafe_archive() {
        for mode in [0o120_777, 0o010_644] {
            let entries = [("weird", mode, &b""[..])];
            extract_must_reject_with(
                ArchiveFormat::Zip,
                &zip_bytes_with_external_attributes(&entries),
                "ERR_IMPORT_ARCHIVE_UNSAFE",
                &format!("zip 外部属性 {mode:o}"),
            );
        }
    }

    // ── staged 结构校验与派生名（G1-16）────────────────────────

    fn staged_tree(files: &[(&str, &[u8])]) -> (tempfile::TempDir, PathBuf) {
        let root = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let staging = root.path().join("staging");
        fs::create_dir_all(&staging).unwrap_or_else(|e| panic!("staging 应可建：{e}"));
        for (rel, data) in files {
            let dest = staging.join(rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).unwrap_or_else(|e| panic!("夹具父目录应可建：{e}"));
            }
            fs::write(&dest, data).unwrap_or_else(|e| panic!("夹具 {rel} 应可写：{e}"));
        }
        (root, staging)
    }

    #[test]
    fn skill_with_one_dir_and_skill_md_passes_and_derives_dir_name() {
        let (_root, staging) = staged_tree(&[("alpha/SKILL.md", b"# s"), ("alpha/sub/a.md", b"x")]);
        validate_staged(CapabilityKind::Skill, &staging)
            .unwrap_or_else(|err| panic!("恰一个含 SKILL.md 的顶层目录应通过：{err:?}"));
        assert_eq!(
            derive_name(CapabilityKind::Skill, &staging)
                .unwrap_or_else(|err| panic!("派生名应取目录名：{err:?}")),
            "alpha"
        );
    }

    #[test]
    fn skill_rejects_zero_and_multiple_top_level_entries() {
        let (_root, empty) = staged_tree(&[]);
        let err = validate_staged(CapabilityKind::Skill, &empty)
            .map(|()| "应拒绝".to_owned())
            .expect_err("零顶层条目应拒绝");
        assert_eq!(err.code(), "ERR_IMPORT_SHAPE_INVALID", "{err} 错误码");

        let (_root, two_dirs) = staged_tree(&[("a/SKILL.md", b"x"), ("b/SKILL.md", b"x")]);
        let err = validate_staged(CapabilityKind::Skill, &two_dirs)
            .map(|()| "应拒绝".to_owned())
            .expect_err("两个顶层条目应拒绝");
        assert_eq!(err.code(), "ERR_IMPORT_MULTI_ENTRY", "{err} 错误码");

        let (_root, dir_plus_file) = staged_tree(&[("alpha/SKILL.md", b"x"), ("loose.md", b"y")]);
        let err = validate_staged(CapabilityKind::Skill, &dir_plus_file)
            .map(|()| "应拒绝".to_owned())
            .expect_err("目录加散文件应拒绝");
        assert_eq!(err.code(), "ERR_IMPORT_MULTI_ENTRY", "{err} 错误码");
    }

    #[test]
    fn skill_requires_skill_md_inside_the_single_top_dir() {
        let (_root, no_skill_md) = staged_tree(&[("alpha/readme.md", b"x")]);
        let err = validate_staged(CapabilityKind::Skill, &no_skill_md)
            .map(|()| "应拒绝".to_owned())
            .expect_err("顶层目录无 SKILL.md 应拒绝");
        assert_eq!(err.code(), "ERR_IMPORT_SHAPE_INVALID", "{err} 错误码");

        let (_root, bare_md) = staged_tree(&[("loose.md", b"# s")]);
        let err = validate_staged(CapabilityKind::Skill, &bare_md)
            .map(|()| "应拒绝".to_owned())
            .expect_err("顶层为散 .md 非目录应拒绝");
        assert_eq!(err.code(), "ERR_IMPORT_SHAPE_INVALID", "{err} 错误码");
    }

    #[test]
    fn expert_without_any_markdown_rejected_with_bad_shape() {
        let (_root, empty) = staged_tree(&[]);
        let err = validate_staged(CapabilityKind::Expert, &empty)
            .map(|()| "应拒绝".to_owned())
            .expect_err("专家零 .md 应拒绝");
        assert_eq!(err.code(), "ERR_IMPORT_SHAPE_INVALID", "{err} 错误码");

        let (_root, mdless_dir) = staged_tree(&[("notes.txt", b"x")]);
        let err = validate_staged(CapabilityKind::Expert, &mdless_dir)
            .map(|()| "应拒绝".to_owned())
            .expect_err("专家来源无 .md 应拒绝");
        assert_eq!(err.code(), "ERR_IMPORT_SHAPE_INVALID", "{err} 错误码");
    }

    #[test]
    fn expert_with_multiple_markdowns_rejected_with_ambiguous_code() {
        let (_root, archive_shaped) = staged_tree(&[("a.md", b"x"), ("nested/deep/b.md", b"y")]);
        let err = validate_staged(CapabilityKind::Expert, &archive_shaped)
            .map(|()| "应拒绝".to_owned())
            .expect_err("压缩包来源任意位置多 .md 应拒绝");
        assert_eq!(err.code(), "ERR_IMPORT_SUBDIR_MD_AMBIGUOUS", "{err} 错误码");

        let (_root, git_subdir_shaped) = staged_tree(&[("guide.md", b"x"), ("docs/more.md", b"y")]);
        let err = validate_staged(CapabilityKind::Expert, &git_subdir_shaped)
            .map(|()| "应拒绝".to_owned())
            .expect_err("Git 子目录多 .md 应拒绝");
        assert_eq!(err.code(), "ERR_IMPORT_SUBDIR_MD_AMBIGUOUS", "{err} 错误码");
    }

    #[test]
    fn expert_derives_name_from_the_single_markdown_verbatim() {
        let (_root, staged) = staged_tree(&[("docs/we ird!.md", b"# e")]);
        validate_staged(CapabilityKind::Expert, &staged)
            .unwrap_or_else(|err| panic!("恰一个 .md 位置不限应通过：{err:?}"));
        assert_eq!(
            derive_name(CapabilityKind::Expert, &staged)
                .unwrap_or_else(|err| panic!("派生名应取 .md 去扩展名：{err:?}")),
            "we ird!",
            "派生名不校验合法字符集"
        );
    }

    #[test]
    fn markdown_match_is_case_insensitive_on_extension() {
        let (_root, staged) = staged_tree(&[("UPPER.MD", b"# e")]);
        validate_staged(CapabilityKind::Expert, &staged)
            .unwrap_or_else(|err| panic!(".MD 大写扩展名应按 .md 识别：{err:?}"));
        assert_eq!(
            derive_name(CapabilityKind::Expert, &staged)
                .unwrap_or_else(|err| panic!("派生名应取 .md 去扩展名：{err:?}")),
            "UPPER"
        );
    }

    #[test]
    fn commit_rejects_path_unsafe_names_and_cleans_staging() {
        #[cfg(windows)]
        let bad_names = ["CON"];
        #[cfg(unix)]
        let bad_names = ["trailing.", "trailing "];
        for bad_name in bad_names {
            let root = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
            let cap_root = root.path().join("capabilities");
            let staging_root = cap_root.join(".staging");
            let staging = TempImportDir::exclusive_under(&staging_root)
                .unwrap_or_else(|e| panic!("staging 应可建：{e}"));
            let entry_dir = staging.path.join(bad_name);
            fs::create_dir_all(&entry_dir).unwrap_or_else(|e| panic!("夹具目录应可建：{e}"));
            fs::write(entry_dir.join("SKILL.md"), b"# bad\n")
                .unwrap_or_else(|e| panic!("夹具文件应可写：{e}"));

            let err = commit(
                CapabilityKind::Skill,
                false,
                None,
                &staging.path,
                &cap_root,
                "local:bad",
            )
            .expect_err(&format!("{bad_name} 应被 commit 拒绝"));
            assert_eq!(err.code(), "ERR_CAPABILITY_NAME_INVALID", "{bad_name}");
            drop(staging);
            assert!(
                !staging_root.exists(),
                "失败后空 .staging 应已清理：{bad_name}"
            );
        }
    }

    #[test]
    fn staging_and_backup_live_under_dot_staging_and_clean_up() {
        let root = tempdir().unwrap_or_else(|e| panic!("临时目录应可建：{e}"));
        let cap_root = root.path().join("capabilities");
        let target = cap_root.join("skills").join("dup");
        fs::create_dir_all(&target).unwrap_or_else(|e| panic!("既有目录应可建：{e}"));
        fs::write(target.join("SKILL.md"), b"old\n")
            .unwrap_or_else(|e| panic!("既有文件应可写：{e}"));

        let staging_root = cap_root.join(".staging");
        let staging = TempImportDir::exclusive_under(&staging_root)
            .unwrap_or_else(|e| panic!("staging 应可建：{e}"));
        assert!(staging.path.starts_with(&staging_root));
        let staged_entry = staging.path.join("dup");
        fs::create_dir_all(&staged_entry).unwrap_or_else(|e| panic!("staging 条目应可建：{e}"));
        fs::write(staged_entry.join("SKILL.md"), b"new\n")
            .unwrap_or_else(|e| panic!("staging 文件应可写：{e}"));

        land(&staged_entry, &target, true, &staging_root)
            .unwrap_or_else(|e| panic!("覆盖落盘应成功：{e}"));
        drop(staging);

        assert_eq!(
            fs::read_to_string(target.join("SKILL.md"))
                .unwrap_or_else(|e| panic!("新文件应可读：{e}")),
            "new\n"
        );
        assert!(!staging_root.exists(), "覆盖完成后 .staging 应已清理");
        let skill_siblings: Vec<String> = fs::read_dir(cap_root.join("skills"))
            .unwrap_or_else(|e| panic!("skills 目录应可读：{e}"))
            .map(|e| {
                e.unwrap_or_else(|err| panic!("目录项应可读：{err}"))
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(skill_siblings, vec!["dup".to_owned()]);
    }

    #[test]
    fn adopt_external_skill_sync_rewrites_frontmatter_and_marks_installed() {
        let forge_home = tempdir().expect("forge_home");
        let user_home = tempdir().expect("user_home");
        let skill_dir = Agent::ClaudeCode
            .definition()
            .install
            .layout(Scope::User)
            .skill_dir
            .resolve(user_home.path())
            .join("MyExternal");
        fs::create_dir_all(&skill_dir).expect("create skill dir");
        let original_md = "---\nname: MyExternal\ndescription: 外部技能\n---\n\n正文。\n";
        fs::write(skill_dir.join("SKILL.md"), original_md).expect("write SKILL.md");
        fs::write(skill_dir.join("helper.txt"), "aux").expect("write helper");

        let outcome = adopt_external_skill(
            forge_home.path(),
            Agent::ClaudeCode,
            Scope::User,
            user_home.path(),
            "MyExternal",
            "my-external",
            true,
        )
        .expect("纳管应成功");
        assert_eq!(outcome.name, "my-external");

        let canonical_md = fs::read_to_string(
            forge_home
                .path()
                .join("capabilities/skills/my-external/SKILL.md"),
        )
        .expect("canonical SKILL.md");
        assert!(canonical_md.contains("name: my-external\n"));
        assert!(!canonical_md.contains("name: MyExternal"));

        let target_dir = Agent::ClaudeCode
            .definition()
            .install
            .layout(Scope::User)
            .skill_dir
            .resolve(user_home.path())
            .join("my-external");
        let synced_md = fs::read_to_string(target_dir.join("SKILL.md")).expect("synced SKILL.md");
        assert_eq!(synced_md, canonical_md);

        let report = crate::capabilities::status(
            forge_home.path(),
            CapabilityKind::Skill,
            "my-external",
            Agent::ClaudeCode,
            Scope::User,
            user_home.path(),
            true,
        );
        assert_eq!(report.status, crate::EntryStatus::Installed);

        let listing = crate::capabilities::list(forge_home.path()).expect("list");
        assert!(listing.entries.iter().any(|e| {
            e.kind == CapabilityKind::Skill && e.name == "my-external" && e.canonical.is_some()
        }));
    }

    #[test]
    fn adopt_external_skill_without_sync_keeps_original_untouched() {
        let forge_home = tempdir().expect("forge_home");
        let project_root = tempdir().expect("project_root");
        let skill_dir = Agent::Codex
            .definition()
            .install
            .layout(Scope::Project)
            .skill_dir
            .resolve(project_root.path())
            .join("ext-skill");
        fs::create_dir_all(&skill_dir).expect("create skill dir");
        let original_md = "---\ndescription: 无 name 字段\n---\n\n内容。\n";
        fs::write(skill_dir.join("SKILL.md"), original_md).expect("write SKILL.md");

        adopt_external_skill(
            forge_home.path(),
            Agent::Codex,
            Scope::Project,
            project_root.path(),
            "ext-skill",
            "ext-skill",
            false,
        )
        .expect("仅纳管应成功");

        let canonical_md = fs::read_to_string(
            forge_home
                .path()
                .join("capabilities/skills/ext-skill/SKILL.md"),
        )
        .expect("canonical SKILL.md");
        assert!(canonical_md.contains("name: ext-skill\n"));

        let on_disk_bytes = fs::read(skill_dir.join("SKILL.md")).expect("original SKILL.md");
        assert_eq!(on_disk_bytes, original_md.as_bytes());

        let report = crate::capabilities::status(
            forge_home.path(),
            CapabilityKind::Skill,
            "ext-skill",
            Agent::Codex,
            Scope::Project,
            project_root.path(),
            true,
        );
        assert_ne!(report.status, crate::EntryStatus::Unknown);
        assert_eq!(report.status, crate::EntryStatus::Foreign);
    }

    #[test]
    fn adopt_external_skill_rejects_corrupt_and_invalid_with_zero_writes() {
        let forge_home = tempdir().expect("forge_home");
        let user_home = tempdir().expect("user_home");
        let skill_dir = Agent::ClaudeCode
            .definition()
            .install
            .layout(Scope::User)
            .skill_dir
            .resolve(user_home.path())
            .join("bad-skill");
        fs::create_dir_all(&skill_dir).expect("create skill dir");
        fs::write(skill_dir.join("SKILL.md"), [0xff, 0xfe, 0xfd]).expect("write invalid utf8");

        let err = adopt_external_skill(
            forge_home.path(),
            Agent::ClaudeCode,
            Scope::User,
            user_home.path(),
            "bad-skill",
            "bad-skill",
            true,
        )
        .expect_err("损坏 SKILL.md 应拒绝");
        assert_eq!(err.code(), "ERR_CAPABILITY_RENDER_FAILED");
        assert!(!forge_home.path().join("capabilities").exists());

        let dup_err = adopt_external_skill(
            forge_home.path(),
            Agent::ClaudeCode,
            Scope::User,
            user_home.path(),
            "bad-skill",
            "grilling",
            true,
        )
        .expect_err("内置重名应拒绝");
        assert_eq!(dup_err.code(), "ERR_CAPABILITY_NAME_DUPLICATE");
        assert!(!forge_home.path().join("capabilities").exists());
    }

    #[test]
    fn adopt_external_expert_syncs_markdown_nested_and_codex_toml() {
        let forge_home = tempdir().expect("forge_home");
        let user_home = tempdir().expect("user_home");

        let agy_agents = crate::agents_dir(
            Agent::Antigravity.definition(),
            Scope::User,
            user_home.path(),
        );
        let agy_file = crate::expert_file(Agent::Antigravity.definition(), &agy_agents, "agy-exp");
        fs::create_dir_all(agy_file.parent().expect("parent")).expect("mkdir");
        fs::write(
            &agy_file,
            "---\nname: agy-exp\ndescription: 嵌套专家\ntools:\n  - read_file\nsubagent: true\n---\n\n正文。\n",
        )
        .expect("write agy expert");

        adopt_external_expert(
            forge_home.path(),
            Agent::Antigravity,
            Scope::User,
            user_home.path(),
            "agy-exp",
            "agy-exp",
            true,
        )
        .expect("Antigravity 嵌套专家纳管应成功");

        let agy_synced = fs::read_to_string(&agy_file).expect("read synced agy");
        assert!(agy_synced.contains(crate::MARKER));
        assert_eq!(
            crate::capabilities::status(
                forge_home.path(),
                CapabilityKind::Expert,
                "agy-exp",
                Agent::Antigravity,
                Scope::User,
                user_home.path(),
                true,
            )
            .status,
            crate::EntryStatus::Installed
        );

        let codex_agents =
            crate::agents_dir(Agent::Codex.definition(), Scope::User, user_home.path());
        let codex_file = crate::expert_file(Agent::Codex.definition(), &codex_agents, "codex-ro");
        fs::create_dir_all(codex_file.parent().expect("parent")).expect("mkdir");
        fs::write(
            &codex_file,
            "name = \"codex-ro\"\ndescription = \"只读专家\"\nsandbox_mode = \"read-only\"\ndeveloper_instructions = \"审阅代码。\\n\"\n",
        )
        .expect("write codex toml");

        adopt_external_expert(
            forge_home.path(),
            Agent::Codex,
            Scope::User,
            user_home.path(),
            "codex-ro",
            "codex-ro",
            true,
        )
        .expect("Codex TOML 专家纳管应成功");

        let codex_synced = fs::read_to_string(&codex_file).expect("read synced codex");
        assert!(codex_synced.contains("# forge-studio:expert"));
        assert!(codex_synced.contains("sandbox_mode = \"read-only\""));
        assert_eq!(
            crate::capabilities::status(
                forge_home.path(),
                CapabilityKind::Expert,
                "codex-ro",
                Agent::Codex,
                Scope::User,
                user_home.path(),
                true,
            )
            .status,
            crate::EntryStatus::Installed
        );
    }

    #[test]
    fn adopt_external_expert_without_sync_and_corrupt_zero_writes() {
        let forge_home = tempdir().expect("forge_home");
        let user_home = tempdir().expect("user_home");

        let claude_agents = crate::agents_dir(
            Agent::ClaudeCode.definition(),
            Scope::User,
            user_home.path(),
        );
        let claude_file =
            crate::expert_file(Agent::ClaudeCode.definition(), &claude_agents, "ext-md");
        fs::create_dir_all(claude_agents).expect("mkdir");
        let raw = "---\nname: ext-md\ndescription: 外部\ntools: Read\n---\n\n正文。\n";
        fs::write(&claude_file, raw).expect("write claude expert");

        adopt_external_expert(
            forge_home.path(),
            Agent::ClaudeCode,
            Scope::User,
            user_home.path(),
            "ext-md",
            "ext-md",
            false,
        )
        .expect("仅纳管应成功");
        assert_eq!(fs::read(&claude_file).expect("read"), raw.as_bytes());
        assert!(
            forge_home
                .path()
                .join("capabilities/experts/ext-md.md")
                .is_file()
        );
        let report = crate::capabilities::status(
            forge_home.path(),
            CapabilityKind::Expert,
            "ext-md",
            Agent::ClaudeCode,
            Scope::User,
            user_home.path(),
            true,
        );
        assert_ne!(report.status, crate::EntryStatus::Unknown);
        assert_eq!(report.status, crate::EntryStatus::Foreign);

        let corrupt_home = tempdir().expect("corrupt_home");
        let codex_agents =
            crate::agents_dir(Agent::Codex.definition(), Scope::User, user_home.path());
        let bad_toml = crate::expert_file(Agent::Codex.definition(), &codex_agents, "bad-toml");
        fs::create_dir_all(codex_agents).expect("mkdir");
        fs::write(&bad_toml, "broken = [").expect("write bad toml");

        let err = adopt_external_expert(
            corrupt_home.path(),
            Agent::Codex,
            Scope::User,
            user_home.path(),
            "bad-toml",
            "bad-toml",
            true,
        )
        .expect_err("损坏 TOML 应拒绝");
        assert_eq!(err.code(), "ERR_CAPABILITY_RENDER_FAILED");
        assert!(!corrupt_home.path().join("capabilities").exists());
    }
}
