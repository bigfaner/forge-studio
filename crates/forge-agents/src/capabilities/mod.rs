pub mod digests;
pub mod import;
pub mod manifest;
mod naming;

pub use crate::digest::tree_digest;
pub use import::{adopt_external_expert, adopt_external_skill};
pub use naming::{check_component, check_duplicates, validate_name, validate_rel_path};

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use forge_infra::forge_dirs::{DirError, DirParams, DirSources, registry, resolve};
use forge_infra::ports::SystemProbe;
use thiserror::Error;

use crate::digest::file_digest;
use crate::install::write_atomic;
use crate::install::{
    AssetEnv, ExpertRef, InstallError, InstallRequest, SkillRef, builtin_content, install_expert,
    install_skill, run, uninstall_expert, uninstall_skill, write_tree_atomically,
};
use crate::render::render_skill_files;
use crate::render_expert;
use crate::{AGENTS, Agent, RenderError, Scope, agents_dir, expert_file};

#[derive(Debug, Error)]
pub enum CapabilityError {
    #[error("能力名不合法：只能用小写字母、数字与连字符")]
    InvalidName,
    #[error("能力名与既有条目重名")]
    DuplicateName,
    #[error("能力树内相对路径越界")]
    InvalidRelPath,
    #[error("条目不存在")]
    EntryMissing,
    #[error("技能树根下缺少 SKILL.md")]
    MissingSkillMd,
    #[error("frontmatter name 与条目名不一致")]
    NameMismatch,
    #[error("检测到符号链接或非常规文件")]
    UnsupportedFileType,
    #[error("目标文件或安装记录已变化，请核对后再操作")]
    TargetChanged,
    #[error("正本渲染失败：{0}")]
    Render(RenderError),
    #[error("文件写入失败：{0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Install(InstallError),
    #[error("目录解析失败：{message}")]
    Dir { code: &'static str, message: String },
}

pub fn forge_home() -> io::Result<PathBuf> {
    forge_infra::forge_home::discover_forge_home(&SystemProbe).map(|home| home.root)
}

impl From<DirError> for CapabilityError {
    fn from(err: DirError) -> Self {
        CapabilityError::Dir {
            code: err.code(),
            message: err.to_string(),
        }
    }
}

impl From<RenderError> for CapabilityError {
    fn from(e: RenderError) -> Self {
        CapabilityError::Render(e)
    }
}

impl From<InstallError> for CapabilityError {
    fn from(e: InstallError) -> Self {
        match e {
            InstallError::Render(render) => CapabilityError::Render(render),
            other => CapabilityError::Install(other),
        }
    }
}

impl From<CapabilityError> for InstallError {
    fn from(e: CapabilityError) -> Self {
        match e {
            CapabilityError::Install(inner) => inner,
            CapabilityError::Render(render) => InstallError::Render(render),
            other => InstallError::Io(io::Error::other(other.to_string())),
        }
    }
}

impl CapabilityError {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            CapabilityError::InvalidName => "ERR_CAPABILITY_NAME_INVALID",
            CapabilityError::DuplicateName => "ERR_CAPABILITY_NAME_DUPLICATE",
            CapabilityError::InvalidRelPath => "ERR_CAPABILITY_REL_PATH_INVALID",
            CapabilityError::EntryMissing => "ERR_CAPABILITY_ENTRY_MISSING",
            CapabilityError::MissingSkillMd => "ERR_CAPABILITY_SKILL_MD_MISSING",
            CapabilityError::NameMismatch => "ERR_CAPABILITY_NAME_MISMATCH",
            CapabilityError::UnsupportedFileType => "ERR_CAPABILITY_FILE_TYPE_UNSUPPORTED",
            CapabilityError::TargetChanged => "ERR_CAPABILITY_TARGET_CHANGED",
            CapabilityError::Render(_) => "ERR_CAPABILITY_RENDER_FAILED",
            CapabilityError::Io(_) => "ERR_CAPABILITY_IO",
            CapabilityError::Install(_) => "ERR_CAPABILITY_INSTALL_FAILED",
            CapabilityError::Dir { code, .. } => code,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityKind {
    Skill,
    Expert,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomEntry {
    pub kind: CapabilityKind,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub canonical: Option<String>,
    pub agents: BTreeMap<String, Option<String>>,
}

#[derive(Debug)]
pub struct Listing {
    pub entries: Vec<CustomEntry>,
    pub reports: Vec<String>,
}

pub(crate) fn capabilities_root(forge_home: &Path) -> Result<PathBuf, CapabilityError> {
    let sources = DirSources {
        forge_home: forge_home.to_path_buf(),
        workspace_root: PathBuf::new(),
        project_root: PathBuf::new(),
    };
    let resolved = resolve(&registry(), &sources, &DirParams::default())?;
    resolved
        .get("capabilities.home")
        .and_then(|dir| dir.dir.clone())
        .ok_or_else(|| {
            CapabilityError::from(DirError::UnknownKey {
                key: "capabilities.home".to_owned(),
                valid: Vec::new(),
            })
        })
}

pub(crate) fn skills_dir(cap_root: &Path, name: &str) -> PathBuf {
    cap_root.join("skills").join(name)
}

pub(crate) fn experts_file(cap_root: &Path, name: &str) -> PathBuf {
    cap_root.join("experts").join(format!("{name}.md"))
}

pub fn list(forge_home: &Path) -> Result<Listing, CapabilityError> {
    let cap_root = capabilities_root(forge_home)?;
    let (manifest, mut reports) = manifest::load(&cap_root);
    let (file_digests, digest_reports) = digests::load(&cap_root);
    reports.extend(digest_reports);
    let mut entries = Vec::new();
    entries.extend(skill_entries(&cap_root, &manifest, &file_digests)?);
    entries.extend(expert_entries(&cap_root, &manifest, &file_digests)?);
    Ok(Listing { entries, reports })
}

fn skill_entries(
    cap_root: &Path,
    manifest: &manifest::ManifestFile,
    file_digests: &digests::DigestsFile,
) -> Result<Vec<CustomEntry>, CapabilityError> {
    let mut entries = Vec::new();
    let read = match fs::read_dir(cap_root.join("skills")) {
        Ok(read) => read,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(entries),
        Err(err) => return Err(err.into()),
    };
    for entry in read {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let description = fs::read_to_string(entry.path().join("SKILL.md"))
            .ok()
            .and_then(|text| frontmatter_field(&text, "description").map(str::to_owned))
            .unwrap_or_default();
        let entry_digests = file_digests.skills.get(&name);
        entries.push(CustomEntry {
            kind: CapabilityKind::Skill,
            enabled: !manifest.disabled_skills.iter().any(|n| n == &name),
            canonical: entry_digests.and_then(|d| d.canonical.clone()),
            agents: entry_digests.map_or_else(BTreeMap::new, |d| d.agents.clone()),
            description,
            name,
        });
    }
    Ok(entries)
}

fn expert_entries(
    cap_root: &Path,
    manifest: &manifest::ManifestFile,
    file_digests: &digests::DigestsFile,
) -> Result<Vec<CustomEntry>, CapabilityError> {
    let mut entries = Vec::new();
    let read = match fs::read_dir(cap_root.join("experts")) {
        Ok(read) => read,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(entries),
        Err(err) => return Err(err.into()),
    };
    for entry in read {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file() || path.extension().is_none_or(|ext| ext != "md") {
            continue;
        }
        let name = path
            .file_stem()
            .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
        let description = fs::read_to_string(&path)
            .ok()
            .and_then(|text| frontmatter_field(&text, "description").map(str::to_owned))
            .unwrap_or_default();
        let entry_digests = file_digests.experts.get(&name);
        entries.push(CustomEntry {
            kind: CapabilityKind::Expert,
            enabled: !manifest.disabled_experts.iter().any(|n| n == &name),
            canonical: entry_digests.and_then(|d| d.canonical.clone()),
            agents: entry_digests.map_or_else(BTreeMap::new, |d| d.agents.clone()),
            description,
            name,
        });
    }
    Ok(entries)
}

fn frontmatter_field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let rest = text
        .strip_prefix("---\r\n")
        .or_else(|| text.strip_prefix("---\n"))?;
    let earliest = ["\r\n---\r\n", "\n---\n", "\r\n---\n", "\n---\r\n"]
        .into_iter()
        .filter_map(|delim| rest.find(delim))
        .min();
    let frontmatter = match earliest {
        Some(pos) => &rest[..pos],
        None => rest
            .strip_suffix("\r\n---")
            .or_else(|| rest.strip_suffix("\n---"))?,
    };
    frontmatter.lines().find_map(|line| {
        line.split_once(':')
            .filter(|(k, _)| k.trim() == key)
            .map(|(_, v)| v.trim())
    })
}

pub fn create_skill(forge_home: &Path, name: &str) -> Result<(), CapabilityError> {
    let cap_root = capabilities_root(forge_home)?;
    validate_name(name)?;
    check_duplicates(name)?;
    let dir = skills_dir(&cap_root, name);
    if fs::symlink_metadata(&dir).is_ok() {
        return Err(CapabilityError::DuplicateName);
    }
    write_atomic(&dir.join("SKILL.md"), &entry_template(name))?;
    Ok(())
}

pub fn create_expert(forge_home: &Path, name: &str) -> Result<(), CapabilityError> {
    let cap_root = capabilities_root(forge_home)?;
    validate_name(name)?;
    check_duplicates(name)?;
    let file = experts_file(&cap_root, name);
    if fs::symlink_metadata(&file).is_ok() {
        return Err(CapabilityError::DuplicateName);
    }
    write_atomic(&file, &entry_template(name))?;
    Ok(())
}

fn entry_template(name: &str) -> String {
    format!("---\nname: {name}\ndescription: \n---\n\n")
}

pub fn read_skill(
    forge_home: &Path,
    name: &str,
) -> Result<BTreeMap<PathBuf, Vec<u8>>, CapabilityError> {
    let cap_root = capabilities_root(forge_home)?;
    check_component(name)?;
    let dir = skills_dir(&cap_root, name);
    open_entry_dir(&dir)?;
    let mut files = BTreeMap::new();
    collect_tree(&dir, Path::new(""), &mut files)?;
    Ok(files)
}

pub fn read_expert(forge_home: &Path, name: &str) -> Result<String, CapabilityError> {
    let cap_root = capabilities_root(forge_home)?;
    check_component(name)?;
    match fs::read_to_string(experts_file(&cap_root, name)) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(CapabilityError::EntryMissing),
        Err(e) => Err(e.into()),
    }
}

fn open_entry_dir(dir: &Path) -> Result<(), CapabilityError> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(CapabilityError::EntryMissing),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(CapabilityError::EntryMissing),
        Err(e) => Err(e.into()),
    }
}

fn collect_tree(
    dir: &Path,
    rel_prefix: &Path,
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
) -> Result<(), CapabilityError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let rel = if rel_prefix.as_os_str().is_empty() {
            PathBuf::from(entry.file_name())
        } else {
            rel_prefix.join(entry.file_name())
        };
        #[cfg(windows)]
        if crate::install::is_reparse_point(&entry.metadata()?) {
            return Err(CapabilityError::UnsupportedFileType);
        }
        if file_type.is_symlink() {
            return Err(CapabilityError::UnsupportedFileType);
        }
        if file_type.is_dir() {
            collect_tree(&entry.path(), &rel, files)?;
        } else if file_type.is_file() {
            files.insert(rel, fs::read(entry.path())?);
        } else {
            return Err(CapabilityError::UnsupportedFileType);
        }
    }
    Ok(())
}

pub fn save_skill(
    forge_home: &Path,
    name: &str,
    files: &BTreeMap<PathBuf, Vec<u8>>,
) -> Result<(), CapabilityError> {
    let cap_root = capabilities_root(forge_home)?;
    check_component(name)?;
    for rel in files.keys() {
        validate_rel_path(rel)?;
    }
    let skill_md = files
        .get(Path::new("SKILL.md"))
        .ok_or(CapabilityError::MissingSkillMd)?;
    let text = std::str::from_utf8(skill_md)
        .map_err(|_| CapabilityError::Render(RenderError::MalformedFrontmatter))?;
    check_frontmatter_name(text, name)?;
    let target = skills_dir(&cap_root, name);
    write_tree_atomically(&target, files)?;
    record_canonical(&cap_root, CapabilityKind::Skill, name, &tree_digest(files))?;
    Ok(())
}

pub(crate) fn check_frontmatter_name(text: &str, expected: &str) -> Result<(), CapabilityError> {
    match frontmatter_field(text, "name") {
        Some(file_name) if file_name != expected => Err(CapabilityError::NameMismatch),
        _ => Ok(()),
    }
}

pub fn save_expert(forge_home: &Path, name: &str, source: &str) -> Result<(), CapabilityError> {
    let cap_root = capabilities_root(forge_home)?;
    check_component(name)?;
    for agent in &AGENTS {
        render_expert(agent.definition(), source)?;
    }
    write_atomic(&experts_file(&cap_root, name), source)?;
    record_canonical(
        &cap_root,
        CapabilityKind::Expert,
        name,
        &file_digest(source.as_bytes()),
    )?;
    Ok(())
}

fn record_canonical(
    cap_root: &Path,
    kind: CapabilityKind,
    name: &str,
    canonical: &str,
) -> Result<(), CapabilityError> {
    let (mut file, _) = digests::load(cap_root);
    let table = match kind {
        CapabilityKind::Skill => &mut file.skills,
        CapabilityKind::Expert => &mut file.experts,
    };
    let entry = table.entry(name.to_owned()).or_default();
    entry.canonical = Some(canonical.to_owned());
    digests::store(cap_root, &file)
}

pub(crate) fn record_imported(
    cap_root: &Path,
    kind: CapabilityKind,
    name: &str,
    origin: &str,
) -> Result<(), CapabilityError> {
    let canonical = canonical_digest(cap_root, kind, name)?;
    record_canonical(cap_root, kind, name, &canonical)?;
    let (mut manifest, _) = manifest::load(cap_root);
    manifest.sources.insert(name.to_owned(), origin.to_owned());
    manifest::store(cap_root, &manifest)
}

fn canonical_digest(
    cap_root: &Path,
    kind: CapabilityKind,
    name: &str,
) -> Result<String, CapabilityError> {
    match kind {
        CapabilityKind::Skill => {
            let mut files = BTreeMap::new();
            collect_tree(&skills_dir(cap_root, name), Path::new(""), &mut files)?;
            Ok(tree_digest(&files))
        }
        CapabilityKind::Expert => Ok(file_digest(&fs::read(experts_file(cap_root, name))?)),
    }
}

pub fn delete(forge_home: &Path, kind: CapabilityKind, name: &str) -> Result<(), CapabilityError> {
    let cap_root = capabilities_root(forge_home)?;
    check_component(name)?;
    match kind {
        CapabilityKind::Skill => {
            let dir = skills_dir(&cap_root, name);
            if fs::symlink_metadata(&dir).is_ok() {
                fs::remove_dir_all(&dir)?;
            }
        }
        CapabilityKind::Expert => {
            let file = experts_file(&cap_root, name);
            if fs::symlink_metadata(&file).is_ok() {
                fs::remove_file(&file)?;
            }
        }
    }
    let (mut manifest, _) = manifest::load(&cap_root);
    manifest.disabled_skills.retain(|n| n != name);
    manifest.disabled_experts.retain(|n| n != name);
    manifest.sources.remove(name);
    manifest::store(&cap_root, &manifest)?;
    let (mut file, _) = digests::load(&cap_root);
    file.skills.remove(name);
    file.experts.remove(name);
    digests::store(&cap_root, &file)
}

pub fn set_enabled(
    forge_home: &Path,
    kind: CapabilityKind,
    name: &str,
    enabled: bool,
) -> Result<(), CapabilityError> {
    let cap_root = capabilities_root(forge_home)?;
    check_component(name)?;
    let (mut manifest, _) = manifest::load(&cap_root);
    let disabled = match kind {
        CapabilityKind::Skill => &mut manifest.disabled_skills,
        CapabilityKind::Expert => &mut manifest.disabled_experts,
    };
    if enabled {
        disabled.retain(|n| n != name);
    } else if !disabled.iter().any(|n| n == name) {
        disabled.push(name.to_owned());
    }
    manifest::store(&cap_root, &manifest)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomChange {
    Install,
    Update,
    Uninstall,
}

struct CustomTarget {
    forge_home: PathBuf,
    agent: Agent,
    scope: Scope,
    root: PathBuf,
    kind: CapabilityKind,
    name: String,
    path: PathBuf,
}

enum InstalledContent {
    Absent,
    Skill(BTreeMap<PathBuf, Vec<u8>>),
    Expert(String),
}

impl InstalledContent {
    fn digest(&self) -> Option<String> {
        match self {
            Self::Absent => None,
            Self::Skill(files) => Some(tree_digest(files)),
            Self::Expert(text) => Some(file_digest(text.as_bytes())),
        }
    }
}

/// 写入前的落点快照：落点内容与 `digests.json` 安装记录，撤销只在两者仍是写入后的样子时回滚。
pub struct SnapshotUndo {
    target: CustomTarget,
    previous: InstalledContent,
    previous_recorded: Option<String>,
    expected: Option<String>,
    expected_recorded: Option<String>,
}

impl std::fmt::Debug for SnapshotUndo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SnapshotUndo")
            .field("path", &self.target.path)
            .finish_non_exhaustive()
    }
}

impl SnapshotUndo {
    pub fn restore(&self) -> Result<(), CapabilityError> {
        let current = self.target.read()?;
        if current.digest() != self.expected {
            return Err(CapabilityError::TargetChanged);
        }
        self.target.swap(
            &current,
            &self.previous,
            self.expected_recorded.as_deref(),
            self.previous_recorded.clone(),
        )
    }
}

impl CustomTarget {
    fn at(
        forge_home: &Path,
        agent: Agent,
        scope: Scope,
        root: &Path,
        kind: CapabilityKind,
        name: &str,
    ) -> Self {
        let definition = agent.definition();
        let path = match kind {
            CapabilityKind::Skill => definition
                .install
                .layout(scope)
                .skill_dir
                .resolve(root)
                .join(name),
            CapabilityKind::Expert => {
                expert_file(definition, &agents_dir(definition, scope, root), name)
            }
        };
        Self {
            forge_home: forge_home.to_owned(),
            agent,
            scope,
            root: root.to_owned(),
            kind,
            name: name.to_owned(),
            path,
        }
    }

    fn read(&self) -> Result<InstalledContent, CapabilityError> {
        let relative = self
            .path
            .strip_prefix(&self.root)
            .map_err(|_| CapabilityError::InvalidRelPath)?;
        let mut path = self.root.clone();
        for part in relative.components() {
            path.push(part);
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_symlink() || crate::install::is_reparse_point(&meta) => {
                    return Err(CapabilityError::UnsupportedFileType);
                }
                Ok(meta) if path == self.path && !meta.is_file() && !meta.is_dir() => {
                    return Err(CapabilityError::UnsupportedFileType);
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    return Ok(InstalledContent::Absent);
                }
                Err(e) => return Err(e.into()),
            }
        }
        match self.kind {
            CapabilityKind::Skill => {
                let mut files = BTreeMap::new();
                collect_tree(&self.path, Path::new(""), &mut files)?;
                Ok(InstalledContent::Skill(files))
            }
            CapabilityKind::Expert => Ok(InstalledContent::Expert(fs::read_to_string(&self.path)?)),
        }
    }

    fn recorded(&self) -> Option<String> {
        let (file, _) = digests::load(&capabilities_root(&self.forge_home).ok()?);
        file.lookup(
            self.kind,
            &self.name,
            self.agent,
            self.scope,
            &project_digest_key(&self.root),
        )
    }

    fn write(&self, from: &InstalledContent, to: &InstalledContent) -> Result<(), CapabilityError> {
        match to {
            InstalledContent::Skill(files) => write_tree_atomically(&self.path, files)?,
            InstalledContent::Expert(text) => write_atomic(&self.path, text)?,
            InstalledContent::Absent => {
                let env = AssetEnv {
                    scope: self.scope,
                    home_root: &self.root,
                    project_root: &self.root,
                    now_utc: chrono::Utc::now(),
                };
                match from {
                    InstalledContent::Skill(files) => {
                        let paths = files.keys().cloned().collect::<Vec<_>>();
                        uninstall_skill(self.agent, &env, &self.name, &paths, &mut |_, _| {})?;
                    }
                    InstalledContent::Expert(_) => {
                        uninstall_expert(self.agent, &env, &self.name, &mut |_, _| {})?;
                    }
                    InstalledContent::Absent => return Err(CapabilityError::TargetChanged),
                }
            }
        }
        Ok(())
    }

    /// 安装记录仍是 `expected_recorded` 时，把落点从 `from` 换成 `to`、记录改为 `recorded`。
    fn swap(
        &self,
        from: &InstalledContent,
        to: &InstalledContent,
        expected_recorded: Option<&str>,
        recorded: Option<String>,
    ) -> Result<(), CapabilityError> {
        let cap_root = capabilities_root(&self.forge_home)?;
        let (mut file, warnings) = digests::load(&cap_root);
        let project = project_digest_key(&self.root);
        let current_recorded = file.lookup(self.kind, &self.name, self.agent, self.scope, &project);
        if !warnings.is_empty() || current_recorded.as_deref() != expected_recorded {
            return Err(CapabilityError::TargetChanged);
        }
        file.set(
            self.kind, &self.name, self.agent, self.scope, &project, recorded,
        );
        self.write(from, to)?;
        if let Err(err) = digests::store(&cap_root, &file) {
            if self.read()?.digest() == to.digest() {
                self.write(to, from)?;
            }
            return Err(err);
        }
        Ok(())
    }

    /// 写入已落盘：读回新内容与安装记录，与写入前的快照组成撤销句柄。
    fn undo_after_write(
        self,
        previous: InstalledContent,
        previous_recorded: Option<String>,
    ) -> Result<SnapshotUndo, CapabilityError> {
        let expected = self.read()?.digest();
        let expected_recorded = self.recorded();
        Ok(SnapshotUndo {
            target: self,
            previous,
            previous_recorded,
            expected,
            expected_recorded,
        })
    }
}

/// 自定义条目单项变更：落盘前快照目标内容与安装记录，写入复用 `install_custom_*` 单一写径
/// （与批量路径同样带冲突备份），撤销时目标已变化则拒绝。
pub fn apply_custom_change(
    forge_home: &Path,
    agent: Agent,
    env: &AssetEnv<'_>,
    kind: CapabilityKind,
    name: &str,
    change: CustomChange,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<SnapshotUndo, CapabilityError> {
    validate_name(name)?;
    check_component(name)?;
    check_duplicates(name)?;
    let uninstall = change == CustomChange::Uninstall;
    if !uninstall && kind == CapabilityKind::Skill {
        let files = read_skill(forge_home, name)?;
        if !files.contains_key(Path::new("SKILL.md")) {
            return Err(CapabilityError::MissingSkillMd);
        }
    }
    let root = match env.scope {
        Scope::User => env.home_root,
        Scope::Project => env.project_root,
    };
    let target = CustomTarget::at(forge_home, agent, env.scope, root, kind, name);
    let previous = target.read()?;
    if matches!(previous, InstalledContent::Absent) != (change == CustomChange::Install) {
        return Err(CapabilityError::TargetChanged);
    }
    let previous_recorded = target.recorded();
    match kind {
        CapabilityKind::Skill if uninstall => {
            uninstall_custom_skill(forge_home, agent, env, name, emit)
        }
        CapabilityKind::Skill => install_custom_skill(forge_home, agent, env, name, emit),
        CapabilityKind::Expert if uninstall => {
            uninstall_custom_expert(forge_home, agent, env, name, emit)
        }
        CapabilityKind::Expert => install_custom_expert(forge_home, agent, env, name, emit),
    }?;
    target.undo_after_write(previous, previous_recorded)
}

/// 内置条目更新：落盘前快照目标内容，按当前内置正本重写后读回，撤销恢复旧内容与安装记录。
pub fn apply_builtin_update(
    forge_home: &Path,
    agent: Agent,
    env: &AssetEnv<'_>,
    kind: CapabilityKind,
    name: &str,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<SnapshotUndo, CapabilityError> {
    check_component(name)?;
    let root = match env.scope {
        Scope::User => env.home_root,
        Scope::Project => env.project_root,
    };
    let target = CustomTarget::at(forge_home, agent, env.scope, root, kind, name);
    let previous = target.read()?;
    if matches!(previous, InstalledContent::Absent) {
        return Err(CapabilityError::TargetChanged);
    }
    let previous_recorded = target.recorded();
    match kind {
        CapabilityKind::Skill => {
            install_skill(agent, env, &SkillRef::Builtin { name }, emit)?;
        }
        CapabilityKind::Expert => {
            install_expert(agent, env, &ExpertRef::Builtin { name }, emit)?;
        }
    }
    target.undo_after_write(previous, previous_recorded)
}

pub fn install_custom_skill(
    forge_home: &Path,
    agent: Agent,
    env: &AssetEnv<'_>,
    name: &str,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), CapabilityError> {
    validate_name(name)?;
    let files = read_skill(forge_home, name)?;
    let digest = install_skill(
        agent,
        env,
        &SkillRef::Custom {
            name,
            files: &files,
        },
        emit,
    )?;
    record_agent_digest(
        forge_home,
        CapabilityKind::Skill,
        name,
        agent,
        env.scope,
        &project_digest_key(env.project_root),
        &digest.rendered_sha256,
    )
}

pub fn uninstall_custom_skill(
    forge_home: &Path,
    agent: Agent,
    env: &AssetEnv<'_>,
    name: &str,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), CapabilityError> {
    let files = read_skill(forge_home, name)?;
    let manifest: Vec<PathBuf> = files.keys().cloned().collect();
    uninstall_skill(agent, env, name, &manifest, emit)?;
    clear_agent_digest(
        forge_home,
        CapabilityKind::Skill,
        name,
        agent,
        env.scope,
        &project_digest_key(env.project_root),
    )
}

pub fn install_custom_expert(
    forge_home: &Path,
    agent: Agent,
    env: &AssetEnv<'_>,
    name: &str,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), CapabilityError> {
    validate_name(name)?;
    let source = read_expert(forge_home, name)?;
    let digest = install_expert(
        agent,
        env,
        &ExpertRef::Custom {
            name,
            source: &source,
        },
        emit,
    )?;
    record_agent_digest(
        forge_home,
        CapabilityKind::Expert,
        name,
        agent,
        env.scope,
        &project_digest_key(env.project_root),
        &digest.rendered_sha256,
    )
}

pub fn uninstall_custom_expert(
    forge_home: &Path,
    agent: Agent,
    env: &AssetEnv<'_>,
    name: &str,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), CapabilityError> {
    uninstall_expert(agent, env, name, emit)?;
    clear_agent_digest(
        forge_home,
        CapabilityKind::Expert,
        name,
        agent,
        env.scope,
        &project_digest_key(env.project_root),
    )
}

fn custom_reject(kind: &str, name: &str, detail: &str) -> CapabilityError {
    CapabilityError::Io(io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{kind} {name}：{detail}"),
    ))
}

fn enabled_custom_entries(
    forge_home: &Path,
    agent: Agent,
    uninstall: bool,
) -> Result<Vec<CustomEntry>, CapabilityError> {
    let listing = list(forge_home)?;
    if !listing.reports.is_empty() {
        return Err(CapabilityError::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            listing.reports.join("，"),
        )));
    }
    let entries: Vec<_> = listing
        .entries
        .into_iter()
        .filter(|entry| entry.enabled)
        .collect();
    for entry in &entries {
        let name = &entry.name;
        validate_name(name)
            .and_then(|()| check_component(name))
            .and_then(|()| check_duplicates(name))?;
        match entry.kind {
            CapabilityKind::Skill => {
                let files = read_skill(forge_home, name)?;
                if !files.contains_key(Path::new("SKILL.md")) {
                    return Err(custom_reject("技能", name, "缺少 SKILL.md"));
                }
            }
            CapabilityKind::Expert if !uninstall => {
                let source = read_expert(forge_home, name)?;
                render_expert(agent.definition(), &source)
                    .map_err(|e| custom_reject("专家", name, &format!("渲染失败：{e}")))?;
            }
            CapabilityKind::Expert => {}
        }
    }
    Ok(entries)
}

/// 整体安装/卸载加上已启用的自定义条目：先跑 `run` 的内置与托管块，再逐条走 `install_custom_*`。
pub fn run_with_enabled_custom(
    agent: Agent,
    request: &InstallRequest<'_>,
    forge_home: &Path,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), CapabilityError> {
    if !request.custom_skills.is_empty() || !request.custom_experts.is_empty() {
        return Err(CapabilityError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "整体安装不能重复指定自定义条目",
        )));
    }
    let entries = enabled_custom_entries(forge_home, agent, request.uninstall)?;
    run(agent, request, emit)?;
    let env = AssetEnv {
        scope: request.scope,
        home_root: request.home_root,
        project_root: request.project_root,
        now_utc: request.now_utc,
    };
    let scope_root = match env.scope {
        Scope::User => env.home_root,
        Scope::Project => env.project_root,
    };
    let experts = agents_dir(agent.definition(), env.scope, scope_root);
    for entry in entries {
        let name = &entry.name;
        let uninstall = request.uninstall;
        let written = match entry.kind {
            CapabilityKind::Skill if uninstall => {
                uninstall_custom_skill(forge_home, agent, &env, name, emit)
            }
            CapabilityKind::Skill => install_custom_skill(forge_home, agent, &env, name, emit),
            CapabilityKind::Expert if uninstall => {
                uninstall_custom_expert(forge_home, agent, &env, name, emit)
            }
            CapabilityKind::Expert => {
                let target = expert_file(agent.definition(), &experts, name);
                match fs::read_to_string(&target) {
                    Ok(text) if !text.contains(crate::marker_for(agent.definition())) => {
                        emit(
                            false,
                            &format!("跳过未托管的专家文件：{}", target.display()),
                        );
                        continue;
                    }
                    Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err.into()),
                    _ => {}
                }
                install_custom_expert(forge_home, agent, &env, name, emit)
            }
        };
        written.map_err(|error| custom_reject("自定义条目", name, &error.to_string()))?;
    }
    Ok(())
}

pub fn record_rendered(
    forge_home: &Path,
    kind: CapabilityKind,
    name: &str,
    agent: Agent,
    scope: Scope,
    project_root: &Path,
) -> Result<(), CapabilityError> {
    let digest =
        rendered_digest(forge_home, kind, name, agent)?.ok_or(CapabilityError::EntryMissing)?;
    record_agent_digest(
        forge_home,
        kind,
        name,
        agent,
        scope,
        &project_digest_key(project_root),
        &digest,
    )
}

pub fn rendered_digest(
    forge_home: &Path,
    kind: CapabilityKind,
    name: &str,
    agent: Agent,
) -> Result<Option<String>, CapabilityError> {
    match kind {
        CapabilityKind::Skill => match read_skill(forge_home, name) {
            Ok(files) => Ok(Some(tree_digest(&files))),
            Err(CapabilityError::EntryMissing) => Ok(None),
            Err(e) => Err(e),
        },
        CapabilityKind::Expert => match read_expert(forge_home, name) {
            Ok(source) => {
                let rendered = render_expert(agent.definition(), &source)?;
                Ok(Some(file_digest(rendered.as_bytes())))
            }
            Err(CapabilityError::EntryMissing) => Ok(None),
            Err(e) => Err(e),
        },
    }
}

pub(crate) fn project_digest_key(root: &Path) -> String {
    let normalized = root.to_string_lossy().replace('\\', "/").to_lowercase();
    let trimmed = normalized.trim_end_matches('/');
    if trimmed.is_empty() {
        return if normalized.is_empty() {
            normalized
        } else {
            "/".to_owned()
        };
    }
    let is_windows_drive = trimmed.len() == 2
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':';
    if is_windows_drive && trimmed.len() < normalized.len() {
        format!("{trimmed}/")
    } else {
        trimmed.to_owned()
    }
}

fn record_agent_digest(
    forge_home: &Path,
    kind: CapabilityKind,
    name: &str,
    agent: Agent,
    scope: Scope,
    project_key: &str,
    digest: &str,
) -> Result<(), CapabilityError> {
    let cap_root = capabilities_root(forge_home)?;
    let (mut file, _) = digests::load(&cap_root);
    file.set(
        kind,
        name,
        agent,
        scope,
        project_key,
        Some(digest.to_owned()),
    );
    digests::store(&cap_root, &file)
}

fn clear_agent_digest(
    forge_home: &Path,
    kind: CapabilityKind,
    name: &str,
    agent: Agent,
    scope: Scope,
    project_key: &str,
) -> Result<(), CapabilityError> {
    let cap_root = capabilities_root(forge_home)?;
    let (mut file, _) = digests::load(&cap_root);
    file.set(kind, name, agent, scope, project_key, None);
    digests::store(&cap_root, &file)
}

fn agent_digest_key(agent: Agent) -> String {
    agent.definition().identity.cli_name.to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryStatus {
    Installed,
    Missing,
    Foreign,
    Stale,
    PendingUninstall,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryStatusReport {
    pub status: EntryStatus,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusFacts {
    pub installed: bool,
    pub enabled: bool,
    pub recorded: Option<String>,
    pub rendered: Option<String>,
    pub on_disk: Option<String>,
}

#[must_use]
pub fn status_of(facts: &StatusFacts) -> EntryStatus {
    if !facts.installed {
        return EntryStatus::Missing;
    }
    let Some(recorded) = facts.recorded.as_deref() else {
        if let Some(rendered) = facts.rendered.as_deref()
            && facts.on_disk.as_deref() != Some(rendered)
        {
            return EntryStatus::Foreign;
        }
        return EntryStatus::Unknown;
    };
    if !facts.enabled {
        return EntryStatus::PendingUninstall;
    }
    if facts.rendered.as_deref() != Some(recorded) {
        return EntryStatus::Stale;
    }
    if facts.on_disk.as_deref() != Some(recorded) {
        return EntryStatus::Foreign;
    }
    EntryStatus::Installed
}

pub fn on_disk_digest(
    kind: CapabilityKind,
    agent: Agent,
    scope: Scope,
    scope_root: &Path,
    name: &str,
) -> Result<Option<String>, CapabilityError> {
    let definition = agent.definition();
    match kind {
        CapabilityKind::Skill => {
            let dir = definition
                .install
                .layout(scope)
                .skill_dir
                .resolve(scope_root)
                .join(name);
            if !dir.is_dir() || !dir.join("SKILL.md").is_file() {
                return Ok(None);
            }
            let mut files = BTreeMap::new();
            collect_tree(&dir, Path::new(""), &mut files)?;
            Ok(Some(tree_digest(&files)))
        }
        CapabilityKind::Expert => {
            let agents_dir = agents_dir(definition, scope, scope_root);
            let shape = &definition.install.expert_file;
            let path = match shape.nested_file {
                Some(nested) => agents_dir.join(name).join(nested),
                None => agents_dir.join(format!("{name}.{}", shape.extension)),
            };
            match fs::read(&path) {
                Ok(bytes) => Ok(Some(file_digest(&bytes))),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e.into()),
            }
        }
    }
}

fn recorded_digest(
    forge_home: &Path,
    kind: CapabilityKind,
    name: &str,
    agent: Agent,
    scope: Scope,
    scope_root: &Path,
) -> Option<String> {
    let cap_root = capabilities_root(forge_home).ok()?;
    let (file, _) = digests::load(&cap_root);
    file.lookup(kind, name, agent, scope, &project_digest_key(scope_root))
}

/// 内置条目按随包正本的渲染结果比对：落点缺 SKILL.md / 专家文件为 Missing，
/// 托管清单内文件与渲染结果摘要一致为 Installed，否则为 Stale；安装时保留的非托管文件不参与比对。
#[must_use]
pub fn builtin_status(
    agent: Agent,
    kind: CapabilityKind,
    scope: Scope,
    scope_root: &Path,
    name: &str,
) -> EntryStatus {
    builtin_status_checked(agent, kind, scope, scope_root, name).unwrap_or(EntryStatus::Unknown)
}

fn builtin_status_checked(
    agent: Agent,
    kind: CapabilityKind,
    scope: Scope,
    scope_root: &Path,
    name: &str,
) -> Result<EntryStatus, CapabilityError> {
    let definition = agent.definition();
    let (rendered, on_disk) = match kind {
        CapabilityKind::Skill => {
            let managed =
                render_skill_files(definition, builtin_content(crate::SKILLS, name, "技能")?)?
                    .into_iter()
                    .map(|(rel, text)| (rel, text.into_bytes()))
                    .collect::<BTreeMap<_, _>>();
            (
                tree_digest(&managed),
                managed_tree_digest(agent, scope, scope_root, name, &managed)?,
            )
        }
        CapabilityKind::Expert => {
            let rendered =
                render_expert(definition, builtin_content(crate::EXPERTS, name, "专家")?)?;
            (
                file_digest(rendered.as_bytes()),
                on_disk_digest(kind, agent, scope, scope_root, name)?,
            )
        }
    };
    Ok(match on_disk {
        None => EntryStatus::Missing,
        Some(on_disk) if on_disk == rendered => EntryStatus::Installed,
        Some(_) => EntryStatus::Stale,
    })
}

fn managed_tree_digest(
    agent: Agent,
    scope: Scope,
    scope_root: &Path,
    name: &str,
    managed: &BTreeMap<PathBuf, Vec<u8>>,
) -> Result<Option<String>, CapabilityError> {
    let dir = agent
        .definition()
        .install
        .layout(scope)
        .skill_dir
        .resolve(scope_root)
        .join(name);
    if !dir.join("SKILL.md").is_file() {
        return Ok(None);
    }
    let mut files = BTreeMap::new();
    for rel in managed.keys() {
        match fs::read(dir.join(rel)) {
            Ok(bytes) => {
                files.insert(rel.clone(), bytes);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(Some(tree_digest(&files)))
}

#[must_use]
pub fn status(
    forge_home: &Path,
    kind: CapabilityKind,
    name: &str,
    agent: Agent,
    scope: Scope,
    scope_root: &Path,
    enabled: bool,
) -> EntryStatusReport {
    // Root cause: 正本损坏时 rendered/on_disk 读失败，旧实现 .ok().flatten() 吞错后
    // rendered=None 与 recorded 不等被 status_of 误判为 Stale——读失败必须归 Unknown 并留因。
    let unknown_with = |note: String| EntryStatusReport {
        status: EntryStatus::Unknown,
        note: Some(note),
    };
    let recorded = recorded_digest(forge_home, kind, name, agent, scope, scope_root);
    let rendered = match rendered_digest(forge_home, kind, name, agent) {
        Ok(rendered) => rendered,
        Err(e) => return unknown_with(e.to_string()),
    };
    // 技能只比源清单内的文件：安装会保留非托管文件，整树比会把残留的旧版文件误判成手改。
    let on_disk = match kind {
        CapabilityKind::Skill => {
            let managed = match read_skill(forge_home, name) {
                Ok(managed) => managed,
                Err(CapabilityError::EntryMissing) => BTreeMap::new(),
                Err(e) => return unknown_with(e.to_string()),
            };
            managed_tree_digest(agent, scope, scope_root, name, &managed)
        }
        CapabilityKind::Expert => on_disk_digest(kind, agent, scope, scope_root, name),
    };
    let on_disk = match on_disk {
        Ok(on_disk) => on_disk,
        Err(e) => return unknown_with(e.to_string()),
    };
    EntryStatusReport {
        status: status_of(&StatusFacts {
            installed: on_disk.is_some(),
            enabled,
            recorded,
            rendered,
            on_disk,
        }),
        note: None,
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn install_error_round_trips_through_capability_error() {
        let inner = InstallError::ForgeHome(io::Error::other("forge 根目录定位失败"));
        let wrapped = CapabilityError::from(inner);
        assert!(matches!(
            wrapped,
            CapabilityError::Install(InstallError::ForgeHome(_))
        ));
        assert!(matches!(
            InstallError::from(wrapped),
            InstallError::ForgeHome(_)
        ));
    }

    #[test]
    fn builtin_skill_update_snapshots_previous_tree_and_restores_it_on_undo() {
        let home = tempdir().expect("home");
        let user = tempdir().expect("user");
        let agent = Agent::Codex;
        let (name, source) = crate::SKILLS[0];
        let env = AssetEnv {
            scope: Scope::User,
            home_root: user.path(),
            project_root: user.path(),
            now_utc: chrono::Utc::now(),
        };
        let dir = agent
            .definition()
            .install
            .layout(Scope::User)
            .skill_dir
            .resolve(user.path())
            .join(name);
        let old = "---\nname: previous\n---\nprevious body\n";
        fs::create_dir_all(dir.join("notes")).expect("旧技能目录");
        fs::write(dir.join("SKILL.md"), old).expect("旧技能");
        fs::write(dir.join("notes").join("keep.txt"), "keep").expect("非托管文件");

        let undo = apply_builtin_update(
            home.path(),
            agent,
            &env,
            CapabilityKind::Skill,
            name,
            &mut |_, _| {},
        )
        .expect("update");
        let rendered = render_skill_files(agent.definition(), source).expect("render");
        assert_eq!(
            fs::read_to_string(dir.join("SKILL.md")).expect("新技能"),
            rendered[Path::new("SKILL.md")]
        );
        assert_eq!(
            fs::read_to_string(dir.join("notes").join("keep.txt")).expect("补回非托管文件"),
            "keep"
        );
        assert_eq!(
            recorded_digest(
                home.path(),
                CapabilityKind::Skill,
                name,
                agent,
                Scope::User,
                user.path()
            ),
            None
        );

        undo.restore().expect("restore");
        let mut files = BTreeMap::new();
        collect_tree(&dir, Path::new(""), &mut files).expect("旧树");
        assert_eq!(
            files.keys().cloned().collect::<Vec<_>>(),
            vec![PathBuf::from("SKILL.md"), PathBuf::from("notes/keep.txt")]
        );
        assert_eq!(
            fs::read_to_string(dir.join("SKILL.md")).expect("旧技能"),
            old
        );
        assert_eq!(
            fs::read_to_string(dir.join("notes").join("keep.txt")).expect("旧附注"),
            "keep"
        );
    }

    #[test]
    fn builtin_expert_update_undo_restores_previous_file_and_digest_record() {
        let home = tempdir().expect("home");
        let user = tempdir().expect("user");
        let agent = Agent::Codex;
        let (name, _) = crate::EXPERTS[0];
        let env = AssetEnv {
            scope: Scope::User,
            home_root: user.path(),
            project_root: user.path(),
            now_utc: chrono::Utc::now(),
        };
        let path = CustomTarget::at(
            home.path(),
            agent,
            Scope::User,
            user.path(),
            CapabilityKind::Expert,
            name,
        )
        .path;
        fs::create_dir_all(path.parent().expect("父目录")).expect("专家目录");
        let old = format!("previous expert\n{}", crate::marker_for(agent.definition()));
        fs::write(&path, &old).expect("旧版托管专家");
        record_agent_digest(
            home.path(),
            CapabilityKind::Expert,
            name,
            agent,
            Scope::User,
            &project_digest_key(user.path()),
            "sha256:previous",
        )
        .expect("记录");
        let recorded = || {
            recorded_digest(
                home.path(),
                CapabilityKind::Expert,
                name,
                agent,
                Scope::User,
                user.path(),
            )
        };
        let update = || {
            apply_builtin_update(
                home.path(),
                agent,
                &env,
                CapabilityKind::Expert,
                name,
                &mut |_, _| {},
            )
            .expect("update")
        };

        let undo = update();
        let updated = fs::read(&path).expect("新专家");
        assert_ne!(String::from_utf8_lossy(&updated), old);
        assert_eq!(recorded().as_deref(), Some("sha256:previous"));

        undo.restore().expect("restore");
        assert_eq!(fs::read_to_string(&path).expect("旧专家"), old);
        assert_eq!(recorded().as_deref(), Some("sha256:previous"));

        let undo = update();
        fs::write(&path, "manual edit").expect("手改");
        assert!(matches!(
            undo.restore(),
            Err(CapabilityError::TargetChanged)
        ));
        assert_eq!(
            fs::read_to_string(&path).expect("手改不被覆盖"),
            "manual edit"
        );
    }

    #[test]
    fn undo_preserves_other_scopes_and_rejects_later_file_or_digest_changes() {
        let home = tempdir().expect("home");
        let user = tempdir().expect("user");
        let project = tempdir().expect("project");
        let name = "guarded";
        let agent = Agent::Codex;
        let kind = CapabilityKind::Expert;
        let save = |version: &str| {
            save_expert(
                home.path(),
                name,
                &format!("---\nname: guarded\ndescription: Guarded\n---\n{version}"),
            )
            .expect("save");
        };
        let change = |scope, op| {
            let root = if scope == Scope::User {
                user.path()
            } else {
                project.path()
            };
            let env = AssetEnv {
                scope,
                home_root: root,
                project_root: root,
                now_utc: chrono::Utc::now(),
            };
            apply_custom_change(home.path(), agent, &env, kind, name, op, &mut |_, _| {})
                .expect("change")
        };
        let digest =
            |scope, root: &Path| recorded_digest(home.path(), kind, name, agent, scope, root);
        save("v1");
        change(Scope::Project, CustomChange::Install);
        let old = digest(Scope::Project, project.path()).expect("v1 digest");
        save("v2");
        let undo = change(Scope::Project, CustomChange::Update);
        change(Scope::User, CustomChange::Install);
        let new = digest(Scope::User, user.path()).expect("v2 digest");
        assert_ne!(old, new);
        undo.restore().expect("restore");
        assert_eq!(digest(Scope::Project, project.path()).as_ref(), Some(&old));
        assert_eq!(digest(Scope::User, user.path()).as_ref(), Some(&new));
        let undo_remove = change(Scope::Project, CustomChange::Uninstall);
        let disk =
            || on_disk_digest(kind, agent, Scope::Project, project.path(), name).expect("disk");
        assert_eq!(disk(), None);
        undo_remove
            .restore()
            .expect("restore older uninstalled file");
        assert_eq!(disk().as_ref(), Some(&old));
        assert_eq!(digest(Scope::Project, project.path()).as_ref(), Some(&old));
        let undo = change(Scope::Project, CustomChange::Update);
        let path = expert_file(
            agent.definition(),
            &agents_dir(agent.definition(), Scope::Project, project.path()),
            name,
        );
        let updated = fs::read(&path).expect("v2");
        fs::write(&path, b"user changes").expect("manual edit");
        assert!(matches!(
            undo.restore(),
            Err(CapabilityError::TargetChanged)
        ));
        assert_eq!(fs::read(&path).expect("unchanged"), b"user changes");
        assert_eq!(digest(Scope::Project, project.path()).as_ref(), Some(&new));
        fs::write(&path, updated).expect("v2 again");
        clear_agent_digest(
            home.path(),
            kind,
            name,
            agent,
            Scope::Project,
            &project_digest_key(project.path()),
        )
        .expect("concurrent clear");
        assert!(matches!(
            undo.restore(),
            Err(CapabilityError::TargetChanged)
        ));
        assert_eq!(disk().as_ref(), Some(&new));
        assert_eq!(digest(Scope::Project, project.path()), None);
    }

    #[test]
    fn capabilities_root_is_forge_home_capabilities() {
        let home = tempdir().expect("临时目录应可创建");
        let root = capabilities_root(home.path()).expect("解析应成功");
        assert_eq!(root, home.path().join("capabilities"));
    }

    #[test]
    fn dir_errors_map_to_stable_code_and_message_with_zero_disk_writes() {
        let home = tempdir().expect("临时目录应可创建");

        let errors = [
            DirError::UnknownKey {
                key: "capabilities.home".to_owned(),
                valid: Vec::new(),
            },
            DirError::MissingParam {
                key: "spec.dir",
                param: "slug",
            },
            DirError::UnresolvedDep {
                key: "spec.dossier_dir",
                dep: "spec.dir".to_owned(),
            },
        ];
        for err in errors {
            let text = err.to_string();
            let mapped = CapabilityError::from(err);
            assert_eq!(mapped.code(), "ERR_DIR_PATH_INVALID");
            assert_eq!(mapped.to_string(), format!("目录解析失败：{text}"));
        }

        let remaining = fs::read_dir(home.path()).expect("目录应可读").count();
        assert_eq!(remaining, 0);
    }

    #[test]
    fn on_disk_digest_uses_project_scope_layout_for_skills() {
        let root = tempdir().expect("临时目录应可创建");
        let dir = Agent::Codex
            .definition()
            .install
            .layout(Scope::Project)
            .skill_dir
            .resolve(root.path())
            .join("my-skill");
        fs::create_dir_all(&dir).expect("创建技能目录应成功");
        fs::write(dir.join("SKILL.md"), "---\nname: my-skill\n---\n").expect("写入应成功");

        let user_root = tempdir().expect("临时目录应可创建");
        let user_dir = Agent::Codex
            .definition()
            .install
            .layout(Scope::User)
            .skill_dir
            .resolve(user_root.path())
            .join("my-skill");
        fs::create_dir_all(&user_dir).expect("创建技能目录应成功");
        fs::write(user_dir.join("SKILL.md"), "---\nname: my-skill\n---\n").expect("写入应成功");
        let expected = on_disk_digest(
            CapabilityKind::Skill,
            Agent::Codex,
            Scope::User,
            user_root.path(),
            "my-skill",
        )
        .expect("摘要应成功");

        let project = on_disk_digest(
            CapabilityKind::Skill,
            Agent::Codex,
            Scope::Project,
            root.path(),
            "my-skill",
        )
        .expect("摘要应成功");
        assert_eq!(project, expected, "项目级落点摘要应与同内容用户级一致");

        let user = on_disk_digest(
            CapabilityKind::Skill,
            Agent::Codex,
            Scope::User,
            root.path(),
            "my-skill",
        )
        .expect("摘要应成功");
        assert_eq!(user, None, "项目级落点不应命中用户级布局");
    }

    #[test]
    fn on_disk_digest_uses_user_scope_layout_for_skills() {
        let root = tempdir().expect("临时目录应可创建");
        let dir = Agent::Codex
            .definition()
            .install
            .layout(Scope::User)
            .skill_dir
            .resolve(root.path())
            .join("my-skill");
        fs::create_dir_all(&dir).expect("创建技能目录应成功");
        fs::write(dir.join("SKILL.md"), "---\nname: my-skill\n---\n").expect("写入应成功");

        let project_root = tempdir().expect("临时目录应可创建");
        let project_dir = Agent::Codex
            .definition()
            .install
            .layout(Scope::Project)
            .skill_dir
            .resolve(project_root.path())
            .join("my-skill");
        fs::create_dir_all(&project_dir).expect("创建技能目录应成功");
        fs::write(project_dir.join("SKILL.md"), "---\nname: my-skill\n---\n").expect("写入应成功");
        let project_tree_digest = on_disk_digest(
            CapabilityKind::Skill,
            Agent::Codex,
            Scope::Project,
            project_root.path(),
            "my-skill",
        )
        .expect("摘要应成功");

        let user = on_disk_digest(
            CapabilityKind::Skill,
            Agent::Codex,
            Scope::User,
            root.path(),
            "my-skill",
        )
        .expect("摘要应成功");
        assert_eq!(
            user, project_tree_digest,
            "用户级落点摘要应与同内容项目级一致"
        );

        let project = on_disk_digest(
            CapabilityKind::Skill,
            Agent::Codex,
            Scope::Project,
            root.path(),
            "my-skill",
        )
        .expect("摘要应成功");
        assert_eq!(project, None, "用户级落点不应命中项目级布局");
    }

    #[test]
    fn status_reports_unknown_with_note_when_render_fails() {
        let home = tempdir().expect("临时目录应可创建");
        save_expert(
            home.path(),
            "my-expert",
            "---\nname: my-expert\ndescription: 描述\n---\n正文\n",
        )
        .expect("保存专家应成功");
        record_rendered(
            home.path(),
            CapabilityKind::Expert,
            "my-expert",
            Agent::Codex,
            Scope::User,
            home.path(),
        )
        .expect("记录摘要应成功");

        let scope_root = tempdir().expect("临时目录应可创建");
        let source = experts_file(
            &capabilities_root(home.path()).expect("解析应成功"),
            "my-expert",
        );
        fs::write(&source, "::::broken-frontmatter\n").expect("损坏正本应成功");

        let report = status(
            home.path(),
            CapabilityKind::Expert,
            "my-expert",
            Agent::Codex,
            Scope::Project,
            scope_root.path(),
            true,
        );
        assert_eq!(report.status, EntryStatus::Unknown);
        let note = report.note.expect("应保留失败原因");
        assert!(note.contains("渲染失败"), "note 应含渲染失败原因：{note}");
    }

    #[test]
    fn check_component_allows_windows_reserved_with_unrelated_stem() {
        for rel in ["docs/control/a.md", "auxiliary.txt"] {
            validate_rel_path(Path::new(rel)).unwrap_or_else(|_| panic!("{rel} 应通过"));
        }
        for rel in ["docs/CON", "CON.txt"] {
            let err = validate_rel_path(Path::new(rel)).expect_err(rel);
            assert_eq!(err.code(), "ERR_CAPABILITY_REL_PATH_INVALID");
        }
    }

    #[test]
    fn legacy_entries_with_charset_invalid_names_are_readable_and_writable() {
        let home = tempdir().expect("临时目录应可创建");
        let cap_root = capabilities_root(home.path()).expect("解析应成功");
        let skill_name = "My_Skill";
        fs::create_dir_all(cap_root.join("skills").join(skill_name))
            .expect("种入非法名字符集条目应成功");
        let expert_name = "技能专家";
        fs::create_dir_all(cap_root.join("experts")).expect("创建 experts 目录应成功");
        fs::write(
            experts_file(&cap_root, expert_name),
            "---\nname: 技能专家\ndescription: 描述\n---\n正文\n",
        )
        .expect("种入非法名字符集专家应成功");

        read_skill(home.path(), skill_name).expect("charset 非法名技能应可读");
        read_expert(home.path(), expert_name).expect("charset 非法名专家应可读");
        save_skill(
            home.path(),
            skill_name,
            &BTreeMap::from([(
                PathBuf::from("SKILL.md"),
                b"---\nname: My_Skill\ndescription: \n---\n\n".to_vec(),
            )]),
        )
        .expect("charset 非法名技能应可保存");
        save_expert(
            home.path(),
            expert_name,
            "---\nname: 技能专家\ndescription: 描述\n---\n正文\n",
        )
        .expect("charset 非法名专家应可保存");
        set_enabled(home.path(), CapabilityKind::Skill, skill_name, false)
            .expect("charset 非法名条目应可停用");
        delete(home.path(), CapabilityKind::Expert, expert_name)
            .expect("charset 非法名专家应可删除");
    }

    #[test]
    fn legacy_entries_with_non_ascii_stem_pass_entry_operations() {
        let home = tempdir().expect("临时目录应可创建");
        let cap_root = capabilities_root(home.path()).expect("解析应成功");
        let name = "技能";
        fs::create_dir_all(cap_root.join("skills").join(name)).expect("种入条目应成功");
        read_skill(home.path(), name).expect("非 ASCII 名条目应可读");
    }

    #[test]
    fn entry_operations_still_reject_path_unsafe_names_with_exact_code() {
        let home = tempdir().expect("临时目录应可创建");
        let malicious = ["..", ".", "a/b", "a\\b", "C:x", "a ", "a.", "CON"];
        for name in malicious {
            let err = read_skill(home.path(), name).expect_err(name);
            assert_eq!(err.code(), "ERR_CAPABILITY_NAME_INVALID", "{name}");
            let err = read_expert(home.path(), name).expect_err(name);
            assert_eq!(err.code(), "ERR_CAPABILITY_NAME_INVALID", "{name}");
            let err = save_skill(home.path(), name, &BTreeMap::new()).expect_err(name);
            assert_eq!(err.code(), "ERR_CAPABILITY_NAME_INVALID", "{name}");
            let err = save_expert(home.path(), name, "正文").expect_err(name);
            assert_eq!(err.code(), "ERR_CAPABILITY_NAME_INVALID", "{name}");
            let err = delete(home.path(), CapabilityKind::Skill, name).expect_err(name);
            assert_eq!(err.code(), "ERR_CAPABILITY_NAME_INVALID", "{name}");
            let err = set_enabled(home.path(), CapabilityKind::Skill, name, false).expect_err(name);
            assert_eq!(err.code(), "ERR_CAPABILITY_NAME_INVALID", "{name}");
        }
        assert!(
            !capabilities_root(home.path())
                .expect("解析应成功")
                .join("skills")
                .join("..")
                .exists(),
            "恶意名操作不应落盘"
        );
    }

    #[test]
    fn install_custom_rejects_path_unsafe_names_with_zero_agent_files() {
        let home = tempdir().expect("临时目录应可创建");
        let cap_root = capabilities_root(home.path()).expect("解析应成功");
        let name = "a/b";
        let skill_dir = cap_root.join("skills").join("a").join("b");
        fs::create_dir_all(&skill_dir).expect("种入越界名条目应成功");
        fs::write(skill_dir.join("SKILL.md"), "---\nname: b\n---\n").expect("种入 SKILL.md");

        let scope_root = tempdir().expect("临时项目应可创建");
        let env = AssetEnv {
            scope: Scope::User,
            home_root: home.path(),
            project_root: scope_root.path(),
            now_utc: chrono::Utc::now(),
        };
        let mut emit = |_: bool, _: &str| {};
        let err = install_custom_skill(home.path(), Agent::Codex, &env, name, &mut emit)
            .expect_err("越界名技能安装应拒绝");
        assert_eq!(err.code(), "ERR_CAPABILITY_NAME_INVALID");
        let err = install_custom_expert(home.path(), Agent::Codex, &env, name, &mut emit)
            .expect_err("越界名专家安装应拒绝");
        assert_eq!(err.code(), "ERR_CAPABILITY_NAME_INVALID");

        let layout = Agent::Codex.definition().install.user;
        assert!(
            !layout.skill_dir.resolve(home.path()).exists(),
            "安装拒绝后 agent 技能布局应零落盘"
        );
        assert!(
            !layout.agents_dir.resolve(home.path()).exists(),
            "安装拒绝后 agent 专家布局应零落盘"
        );
    }

    #[test]
    fn check_frontmatter_name_rejects_mismatch_and_passes_missing_or_malformed() {
        let ok = "---\nname: my-skill\ndescription: 描述\n---\n正文\n";
        check_frontmatter_name(ok, "my-skill").unwrap();
        assert!(matches!(
            check_frontmatter_name(ok, "other"),
            Err(CapabilityError::NameMismatch)
        ));
        check_frontmatter_name("没有 frontmatter", "my-skill").unwrap();
        check_frontmatter_name("---\ndescription: 无名\n---\n", "my-skill").unwrap();
    }

    #[test]
    fn frontmatter_field_reads_name_and_description() {
        let text = "---\nname: my-skill\ndescription: 描述\n---\n正文\n";
        assert_eq!(frontmatter_field(text, "name"), Some("my-skill"));
        assert_eq!(frontmatter_field(text, "description"), Some("描述"));
        assert_eq!(frontmatter_field(text, "missing"), None);
    }

    #[test]
    fn frontmatter_field_reads_crlf_frontmatter() {
        let text = "---\r\nname: my-skill\r\ndescription: CRLF 描述\r\n---\r\n正文\r\n";
        assert_eq!(frontmatter_field(text, "name"), Some("my-skill"));
        assert_eq!(frontmatter_field(text, "description"), Some("CRLF 描述"));
    }

    #[test]
    fn frontmatter_field_ignores_non_frontmatter_lines() {
        let text = "没有 frontmatter 的正文";
        assert_eq!(frontmatter_field(text, "name"), None);
    }

    #[test]
    fn project_digest_key_normalizes_trailing_slashes_and_separators() {
        assert_eq!(
            project_digest_key(Path::new("/Users/Foo/Proj")),
            "/users/foo/proj"
        );
        assert_eq!(
            project_digest_key(Path::new("/Users/Foo/Proj/")),
            "/users/foo/proj"
        );
        assert_eq!(
            project_digest_key(Path::new("/Users/Foo/Proj///")),
            "/users/foo/proj"
        );
        assert_eq!(
            project_digest_key(Path::new(r"C:\Work\Proj")),
            "c:/work/proj"
        );
        assert_eq!(
            project_digest_key(Path::new(r"C:\Work\Proj\")),
            "c:/work/proj"
        );
        assert_eq!(
            project_digest_key(Path::new(r"C:\Work\Proj/")),
            "c:/work/proj"
        );
        assert_eq!(project_digest_key(Path::new("/")), "/");
        assert_eq!(project_digest_key(Path::new("///")), "/");
        assert_eq!(project_digest_key(Path::new(r"C:\")), "c:/");
        assert_eq!(project_digest_key(Path::new("C:///")), "c:/");
        assert_eq!(project_digest_key(Path::new("C:")), "c:");
        assert_eq!(project_digest_key(Path::new("")), "");
    }

    #[test]
    fn project_digest_read_write_and_clear_match_across_trailing_slash() {
        let home = tempdir().expect("临时目录应可创建");
        let with_slash = Path::new("/tmp/Forge-Proj/");
        let without_slash = Path::new("/tmp/Forge-Proj");

        record_agent_digest(
            home.path(),
            CapabilityKind::Skill,
            "my-skill",
            Agent::Codex,
            Scope::Project,
            &project_digest_key(with_slash),
            "sha256:abc",
        )
        .expect("写入摘要应成功");

        assert_eq!(
            recorded_digest(
                home.path(),
                CapabilityKind::Skill,
                "my-skill",
                Agent::Codex,
                Scope::Project,
                without_slash,
            ),
            Some("sha256:abc".to_owned())
        );

        clear_agent_digest(
            home.path(),
            CapabilityKind::Skill,
            "my-skill",
            Agent::Codex,
            Scope::Project,
            &project_digest_key(without_slash),
        )
        .expect("清理摘要应成功");

        assert_eq!(
            recorded_digest(
                home.path(),
                CapabilityKind::Skill,
                "my-skill",
                Agent::Codex,
                Scope::Project,
                with_slash,
            ),
            None
        );
    }

    #[test]
    fn on_disk_digest_returns_none_for_empty_or_skill_md_less_dir() {
        let root = tempdir().expect("临时目录应可创建");
        let dir = Agent::Codex
            .definition()
            .install
            .layout(Scope::Project)
            .skill_dir
            .resolve(root.path())
            .join("empty-skill");
        fs::create_dir_all(&dir).expect("创建空目录应成功");
        assert_eq!(
            on_disk_digest(
                CapabilityKind::Skill,
                Agent::Codex,
                Scope::Project,
                root.path(),
                "empty-skill",
            )
            .expect("摘要应成功"),
            None
        );

        let home = tempdir().expect("临时目录应可创建");
        let report = status(
            home.path(),
            CapabilityKind::Skill,
            "empty-skill",
            Agent::Codex,
            Scope::Project,
            root.path(),
            true,
        );
        assert_eq!(report.status, EntryStatus::Missing);
    }

    #[test]
    fn delete_removes_manifest_source_entry() {
        let home = tempdir().expect("临时目录应可创建");
        let cap_root = capabilities_root(home.path()).expect("解析应成功");
        create_skill(home.path(), "my-skill").expect("创建技能应成功");
        record_imported(
            &cap_root,
            CapabilityKind::Skill,
            "my-skill",
            "local:my-skill",
        )
        .expect("写入 source 应成功");
        let (before, _) = manifest::load(&cap_root);
        assert_eq!(
            before.sources.get("my-skill").map(String::as_str),
            Some("local:my-skill")
        );

        delete(home.path(), CapabilityKind::Skill, "my-skill").expect("删除应成功");
        let (after, _) = manifest::load(&cap_root);
        assert!(!after.sources.contains_key("my-skill"));
    }

    #[test]
    fn record_rendered_writes_to_given_scope_and_project_bucket() {
        let home = tempdir().expect("临时目录应可创建");
        let project = tempdir().expect("项目目录应可创建");
        save_expert(
            home.path(),
            "my-expert",
            "---\nname: my-expert\ndescription: 描述\n---\n正文\n",
        )
        .expect("保存专家应成功");

        record_rendered(
            home.path(),
            CapabilityKind::Expert,
            "my-expert",
            Agent::Codex,
            Scope::Project,
            project.path(),
        )
        .expect("记录项目级摘要应成功");

        let cap_root = capabilities_root(home.path()).expect("解析应成功");
        let (file, _) = digests::load(&cap_root);
        let entry = file.experts.get("my-expert").expect("应写入专家记录");
        assert!(
            entry.agents.is_empty(),
            "项目级记录不应污染用户级摘要槽：{:?}",
            entry.agents
        );
        let key = project_digest_key(project.path());
        let project_entry = entry.projects.get(&key).expect("应写入项目桶");
        assert!(
            project_entry
                .agents
                .contains_key(&agent_digest_key(Agent::Codex)),
            "项目桶应记录目标 agent 摘要"
        );
    }

    fn user_env(root: &Path) -> AssetEnv<'_> {
        AssetEnv {
            scope: Scope::User,
            home_root: root,
            project_root: root,
            now_utc: chrono::Utc::now(),
        }
    }

    fn project_env<'a>(home_root: &'a Path, project_root: &'a Path) -> AssetEnv<'a> {
        AssetEnv {
            scope: Scope::Project,
            home_root,
            project_root,
            now_utc: chrono::Utc::now(),
        }
    }

    #[test]
    fn builtin_skill_status_tracks_bundled_rendering() {
        let user_root = tempdir().expect("user root");
        let skill_name = crate::SKILLS[0].0;
        let env = user_env(user_root.path());

        for agent in AGENTS {
            let skill_dir = agent
                .definition()
                .install
                .layout(Scope::User)
                .skill_dir
                .resolve(user_root.path())
                .join(skill_name);
            let status = || {
                builtin_status(
                    agent,
                    CapabilityKind::Skill,
                    Scope::User,
                    user_root.path(),
                    skill_name,
                )
            };
            assert_eq!(status(), EntryStatus::Missing);

            install_skill(
                agent,
                &env,
                &SkillRef::Builtin { name: skill_name },
                &mut |_, _| {},
            )
            .expect("install builtin skill");
            assert_eq!(status(), EntryStatus::Installed);

            fs::create_dir_all(skill_dir.join("notes")).expect("mkdir unmanaged");
            fs::write(skill_dir.join("notes").join("keep.txt"), "keep").expect("unmanaged file");
            assert_eq!(
                status(),
                EntryStatus::Installed,
                "non-managed files must not count as stale"
            );

            fs::write(skill_dir.join("SKILL.md"), "# 手改").expect("edit skill");
            assert_eq!(status(), EntryStatus::Stale);

            fs::remove_file(skill_dir.join("SKILL.md")).expect("remove skill");
            assert_eq!(status(), EntryStatus::Missing);
        }
    }

    #[test]
    fn builtin_expert_status_tracks_bundled_rendering() {
        let user_root = tempdir().expect("user root");
        let project_root = tempdir().expect("project root");
        let expert_name = crate::EXPERTS[0].0;

        let claude = Agent::ClaudeCode;
        let user = user_env(user_root.path());
        install_expert(
            claude,
            &user,
            &ExpertRef::Builtin { name: expert_name },
            &mut |_, _| {},
        )
        .expect("install flat expert");
        let flat_status = || {
            builtin_status(
                claude,
                CapabilityKind::Expert,
                Scope::User,
                user_root.path(),
                expert_name,
            )
        };
        assert_eq!(flat_status(), EntryStatus::Installed);

        let flat = agents_dir(claude.definition(), Scope::User, user_root.path())
            .join(format!("{expert_name}.md"));
        fs::write(&flat, "# 手改").expect("edit flat expert");
        assert_eq!(flat_status(), EntryStatus::Stale);
        fs::remove_file(&flat).expect("remove flat expert");
        assert_eq!(flat_status(), EntryStatus::Missing);

        let agy = Agent::Antigravity;
        let project = project_env(user_root.path(), project_root.path());
        install_expert(
            agy,
            &project,
            &ExpertRef::Builtin { name: expert_name },
            &mut |_, _| {},
        )
        .expect("install nested expert");
        let nested_status = || {
            builtin_status(
                agy,
                CapabilityKind::Expert,
                Scope::Project,
                project_root.path(),
                expert_name,
            )
        };
        assert_eq!(nested_status(), EntryStatus::Installed);

        let nested_file = agy
            .definition()
            .install
            .expert_file
            .nested_file
            .expect("antigravity uses nested expert file");
        let nested = agents_dir(agy.definition(), Scope::Project, project_root.path())
            .join(expert_name)
            .join(nested_file);
        fs::write(&nested, "# 手改").expect("edit nested expert");
        assert_eq!(nested_status(), EntryStatus::Stale);
        fs::remove_file(&nested).expect("remove nested expert");
        assert_eq!(nested_status(), EntryStatus::Missing);
    }

    #[cfg(unix)]
    #[test]
    fn list_propagates_read_dir_permission_error() {
        use std::os::unix::fs::PermissionsExt as _;

        let home = tempdir().expect("tempdir");
        let skills_root = home.path().join("capabilities").join("skills");
        fs::create_dir_all(&skills_root).expect("mkdir skills");
        fs::set_permissions(&skills_root, fs::Permissions::from_mode(0o000)).expect("chmod 000");

        let blocked = fs::read_dir(&skills_root).is_err();
        let res = list(home.path());
        fs::set_permissions(&skills_root, fs::Permissions::from_mode(0o755))
            .expect("restore perms");

        if blocked {
            assert!(matches!(res, Err(CapabilityError::Io(_))));
        }
    }
}
