//! install / uninstall 的编排：MCP 登记最先执行（claude 用户级经 claude mcp，其余走落点表给出的 JSON 文件），
//! 失败在任何文件写入之前上抛；登记成功后才落托管块、技能与专家档案。

mod block;
mod expert;
mod hooks;
mod mcp_read;
mod mcpjson;
mod mcptoml;
mod permissions;
mod registry;
mod render;
mod skill;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use forge_infra::ports::{CommandRunner, SystemRunner};

use crate::digest::{file_digest, tree_digest};
use crate::{
    Agent, AgentDefinition, DuplicatePolicy, EXPERTS, HintScope, HookEntry, McpFormat, SKILLS,
    Scope, TENETS, expert_file, render_expert,
};

pub const EMIT_BACKUP_PREFIX: &str = "已备份冲突技能到：";
pub const EMIT_MCP_SKIP_PREFIX: &str = "MCP 登记跳过：";

pub use block::BlockError;
pub(crate) use block::write_atomic;
pub(crate) use mcp_read::external_mcps;
pub use mcp_read::{
    McpManualCommands, McpRegistered, McpRegisteredEntry, McpRegistration, McpTarget,
    mcp_registered, mcp_registration,
};
pub use mcpjson::SERVICE;
pub(crate) use skill::write_tree_atomically;

#[derive(Debug)]
pub enum InstallError {
    Block(BlockError),
    Registry(registry::RegistryError),
    Render(render::RenderError),
    ForgeHome(io::Error),
    Io(io::Error),
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstallError::Block(e) => write!(f, "{e}"),
            InstallError::Registry(e) => write!(f, "{e}"),
            InstallError::Render(e) => write!(f, "{e}"),
            InstallError::ForgeHome(e) => write!(f, "forge 根目录定位失败：{e}"),
            InstallError::Io(e) => write!(f, "安装写入失败：{e}"),
        }
    }
}

impl From<BlockError> for InstallError {
    fn from(e: BlockError) -> Self {
        InstallError::Block(e)
    }
}

impl From<registry::RegistryError> for InstallError {
    fn from(e: registry::RegistryError) -> Self {
        InstallError::Registry(e)
    }
}

impl From<render::RenderError> for InstallError {
    fn from(e: render::RenderError) -> Self {
        InstallError::Render(e)
    }
}

impl From<io::Error> for InstallError {
    fn from(e: io::Error) -> Self {
        InstallError::Io(e)
    }
}

/// 编排的环境输入：作用域、forge 根、落点根、本可执行文件路径、命令执行器、
/// claude 启动命令解析值、时钟与 eager 工具清单，全部由调用方注入。
#[derive(Clone, Copy)]
pub struct InstallRequest<'a> {
    pub scope: Scope,
    pub uninstall: bool,
    pub forge_home: &'a Path,
    pub home_root: &'a Path,
    pub project_root: &'a Path,
    pub exe: &'a Path,
    pub runner: &'a dyn CommandRunner,
    /// `claude_command`：已在 PATH 上解析出的 claude 启动命令；`None` 表示缺席，登记直接报错不发起调用。
    pub claude_command: Option<&'a str>,
    pub now_utc: DateTime<Utc>,
    pub eager_tool_names: &'a [&'a str],
    pub duplicate_override: Option<DuplicatePolicy>,
    /// 调用方（capabilities 编排）列出的自定义条目；`run` 不读 forge 根。
    /// 安装只含已启用的、卸载含全部注入条目，取舍由调用方负责。
    pub custom_skills: &'a [CustomSkill<'a>],
    pub custom_experts: &'a [CustomExpert<'a>],
}

#[derive(Debug)]
pub struct CustomSkill<'a> {
    pub name: &'a str,
    pub files: &'a BTreeMap<PathBuf, Vec<u8>>,
}

#[derive(Debug)]
pub struct CustomExpert<'a> {
    pub name: &'a str,
    pub source: &'a str,
}

#[derive(Debug)]
pub struct CustomAssets<'a> {
    pub skills: &'a [CustomSkill<'a>],
    pub experts: &'a [CustomExpert<'a>],
}

impl<'a> InstallRequest<'a> {
    /// 生产装配入口：执行器取 forge-infra 的 SystemRunner，调用方无需认识机制层。
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "装配入口逐项承载全部注入值，与字面量构造同形"
    )]
    pub fn system(
        scope: Scope,
        forge_home: &'a Path,
        home_root: &'a Path,
        project_root: &'a Path,
        exe: &'a Path,
        claude_command: Option<&'a str>,
        now_utc: DateTime<Utc>,
        eager_tool_names: &'a [&'a str],
    ) -> Self {
        Self {
            scope,
            uninstall: false,
            forge_home,
            home_root,
            project_root,
            exe,
            runner: &SystemRunner,
            claude_command,
            now_utc,
            eager_tool_names,
            duplicate_override: None,
            custom_skills: &[],
            custom_experts: &[],
        }
    }
}

impl fmt::Debug for InstallRequest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InstallRequest")
            .field("scope", &self.scope)
            .field("uninstall", &self.uninstall)
            .field("home_root", &self.home_root)
            .field("project_root", &self.project_root)
            .field("exe", &self.exe)
            .field("claude_command", &self.claude_command)
            .field("now_utc", &self.now_utc)
            .field("eager_tool_names", &self.eager_tool_names)
            .finish_non_exhaustive()
    }
}

/// 单项入口的瘦身环境：作用域、两个根与时钟，由调用方注入；
/// 不含 exe / 执行器 / eager 清单，不做 hooks 校验，不触 MCP 登记、hooks、permissions、托管块。
#[derive(Clone, Copy, Debug)]
pub struct AssetEnv<'a> {
    pub scope: Scope,
    pub home_root: &'a Path,
    pub project_root: &'a Path,
    pub now_utc: DateTime<Utc>,
}

type BackupRecover<'a> = Box<dyn FnOnce(&Path) -> io::Result<()> + 'a>;

#[derive(Debug)]
pub enum SkillRef<'a> {
    Builtin {
        name: &'a str,
    },
    Custom {
        name: &'a str,
        files: &'a BTreeMap<PathBuf, Vec<u8>>,
    },
}

#[derive(Debug)]
pub enum ExpertRef<'a> {
    Builtin { name: &'a str },
    Custom { name: &'a str, source: &'a str },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledDigest {
    pub rendered_sha256: String,
}

pub fn install_skill(
    agent: Agent,
    env: &AssetEnv<'_>,
    skill: &SkillRef<'_>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<InstalledDigest, InstallError> {
    let (skill_dir, _) = scope_dirs(agent, env);
    let (name, files): (&str, Cow<'_, BTreeMap<PathBuf, Vec<u8>>>) = match skill {
        SkillRef::Builtin { name } => {
            let rendered = render::render_skill_files(
                agent.definition(),
                builtin_content(SKILLS, name, "技能")?,
            )?;
            (
                *name,
                Cow::Owned(
                    rendered
                        .iter()
                        .map(|(rel, text)| (rel.clone(), text.as_bytes().to_vec()))
                        .collect::<BTreeMap<PathBuf, Vec<u8>>>(),
                ),
            )
        }
        SkillRef::Custom { name, files } => (*name, Cow::Borrowed(*files)),
    };
    let digest = tree_digest(&files);
    let backup_base = if env.scope == Scope::Project {
        env.project_root.join(".forge").join("backup")
    } else {
        env.home_root.join("backup")
    };
    let mut backup = skill::BackupBatch::new(&backup_base, agent, env.now_utc);
    let recover: BackupRecover<'_> = match skill {
        SkillRef::Builtin { .. } => Box::new(|swap_backup| {
            restore_unmanaged_from_backup(swap_backup, &skill_dir.join(name), &files)
        }),
        SkillRef::Custom { .. } => Box::new(|_| Ok(())),
    };
    skill::install_tree_dir(&skill_dir, name, &files, Some(&mut backup), recover)?;
    report_backup(Some(&backup), emit);
    emit(true, &format!("已安装技能：{name}"));
    Ok(InstalledDigest {
        rendered_sha256: digest,
    })
}

/// 把换入备份中不属于托管清单的文件补回新树；补回失败由换入例程回滚整次替换。
fn restore_unmanaged_from_backup(
    swap_backup: &Path,
    target_dir: &Path,
    manifest: &BTreeMap<PathBuf, Vec<u8>>,
) -> io::Result<()> {
    fn walk(
        src: &Path,
        dst: &Path,
        rel: &Path,
        manifest: &BTreeMap<PathBuf, Vec<u8>>,
    ) -> io::Result<()> {
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let child_rel = rel.join(entry.file_name());
            if file_type.is_dir() {
                walk(
                    &entry.path(),
                    &dst.join(entry.file_name()),
                    &child_rel,
                    manifest,
                )?;
            } else if file_type.is_file() {
                if manifest.contains_key(&child_rel) {
                    continue;
                }
                let dst_file = dst.join(entry.file_name());
                let parent = dst_file
                    .parent()
                    .ok_or_else(|| io::Error::other("补回路径缺少父目录"))?;
                fs::create_dir_all(parent)?;
                fs::copy(entry.path(), &dst_file)?;
            } else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("备份含非常规文件：{}", entry.path().display()),
                ));
            }
        }
        Ok(())
    }
    walk(swap_backup, target_dir, Path::new(""), manifest)
}

pub fn uninstall_skill(
    agent: Agent,
    env: &AssetEnv<'_>,
    name: &str,
    managed_rel_paths: &[PathBuf],
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    let (skill_dir, _) = scope_dirs(agent, env);
    if SKILLS.iter().any(|(existing, _)| *existing == name) {
        skill::uninstall_dir(&skill_dir, name, skill::MANAGED_REL_PATHS)?;
    } else {
        skill::uninstall_tree_dir(&skill_dir, name, managed_rel_paths)?;
    }
    emit(true, &format!("已卸载技能：{name}"));
    Ok(())
}

pub fn install_expert(
    agent: Agent,
    env: &AssetEnv<'_>,
    expert: &ExpertRef<'_>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<InstalledDigest, InstallError> {
    let (_, agents_dir) = scope_dirs(agent, env);
    let definition = agent.definition();
    let (name, source) = match expert {
        ExpertRef::Builtin { name } => (*name, builtin_content(EXPERTS, name, "专家")?),
        ExpertRef::Custom { name, source } => (*name, *source),
    };
    let rendered = render_expert(definition, source)?;
    let digest = file_digest(rendered.as_bytes());
    expert::install_custom(&agents_dir, definition, name, &rendered)?;
    emit(true, &format!("已安装专家：{name}"));
    Ok(InstalledDigest {
        rendered_sha256: digest,
    })
}

pub fn uninstall_expert(
    agent: Agent,
    env: &AssetEnv<'_>,
    name: &str,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    let (_, agents_dir) = scope_dirs(agent, env);
    expert::uninstall_one(&agents_dir, agent.definition(), name)?;
    emit(true, &format!("已卸载专家：{name}"));
    Ok(())
}

pub fn install_hook_entry(
    agent: Agent,
    scope: Scope,
    root: &Path,
    entry: HookEntry,
    exe: &Path,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<hooks::Outcome, InstallError> {
    let file = agent
        .definition()
        .install
        .layout(scope)
        .hooks_file
        .resolve(root);
    let outcome = hooks::install_entry(agent, &file, entry, exe)?;
    report_hooks(&outcome, emit);
    Ok(outcome)
}

pub fn uninstall_hook_entry(
    agent: Agent,
    scope: Scope,
    root: &Path,
    entry: HookEntry,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<hooks::Outcome, InstallError> {
    let file = agent
        .definition()
        .install
        .layout(scope)
        .hooks_file
        .resolve(root);
    let outcome = hooks::uninstall_entry(agent, &file, entry)?;
    report_hooks(&outcome, emit);
    Ok(outcome)
}

#[derive(Clone, Copy, Debug)]
pub struct McpEnv<'a> {
    pub scope: Scope,
    pub root: &'a Path,
    pub exe: &'a Path,
    pub forge_home: &'a Path,
    pub claude_command: Option<&'a str>,
    pub eager_tool_names: &'a [&'a str],
    pub duplicate_override: Option<DuplicatePolicy>,
}

pub fn install_mcp(
    agent: Agent,
    env: &McpEnv<'_>,
    runner: &dyn CommandRunner,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    let layout = agent.definition().install.layout(env.scope);
    let paths = resolve_paths(&layout, env.root);
    let mcp = McpStep {
        runner,
        exe: env.exe,
        claude_command: env.claude_command,
        eager_tool_names: env.eager_tool_names,
        duplicate_override: env.duplicate_override,
    };
    let registry_outcome = register_mcp(&mcp, &layout, &paths, false, emit)?;
    if let Some(settings) = paths.permissions_file.as_deref() {
        let outcome = permissions::install(settings)?;
        report_permissions(&outcome, emit);
    }
    if let Some(outcome) = registry_outcome {
        report_registry(&outcome, emit);
    }
    Ok(())
}

pub fn uninstall_mcp(
    agent: Agent,
    scope: Scope,
    root: &Path,
    runner: &dyn CommandRunner,
    claude_command: Option<&str>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    let layout = agent.definition().install.layout(scope);
    let paths = resolve_paths(&layout, root);
    let mcp = McpStep {
        runner,
        exe: Path::new(""),
        claude_command,
        eager_tool_names: &[],
        duplicate_override: None,
    };
    let registry_outcome = register_mcp(&mcp, &layout, &paths, true, emit)?;
    if let Some(settings) = paths.permissions_file.as_deref() {
        let outcome = permissions::uninstall(settings)?;
        report_permissions(&outcome, emit);
    }
    if let Some(outcome) = registry_outcome {
        report_registry(&outcome, emit);
    }
    Ok(())
}

pub fn remove_external_skill(
    agent: Agent,
    scope: Scope,
    root: &Path,
    name: &str,
) -> Result<(), InstallError> {
    validate_external_name(name)?;
    let skill_dir = agent
        .definition()
        .install
        .layout(scope)
        .skill_dir
        .resolve(root);
    remove_external_entry(&skill_dir.join(name))?;
    prune_dir_if_empty(&skill_dir);
    Ok(())
}

pub fn remove_external_expert(
    agent: Agent,
    scope: Scope,
    root: &Path,
    name: &str,
) -> Result<(), InstallError> {
    validate_external_name(name)?;
    let definition = agent.definition();
    let agents_dir = definition.install.layout(scope).agents_dir.resolve(root);
    let target = if definition.install.expert_file.nested_file.is_some() {
        agents_dir.join(name)
    } else {
        expert_file(definition, &agents_dir, name)
    };
    remove_external_entry(&target)?;
    prune_dir_if_empty(&agents_dir);
    Ok(())
}

fn validate_external_name(name: &str) -> Result<(), InstallError> {
    crate::check_component(name).map_err(|e| {
        InstallError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("非法名称 {name}：{e}"),
        ))
    })
}

fn remove_external_entry(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let file_type = meta.file_type();
    if file_type.is_symlink() || is_reparse_point(&meta) {
        return remove_reparse_point(path, &meta);
    }
    if file_type.is_dir() {
        return fs::remove_dir_all(path);
    }
    fs::remove_file(path)
}

#[cfg(windows)]
pub(crate) fn is_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
pub(crate) fn is_reparse_point(_meta: &fs::Metadata) -> bool {
    false
}

#[cfg(windows)]
fn remove_reparse_point(path: &Path, meta: &fs::Metadata) -> io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0010;
    if meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0 {
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

#[cfg(not(windows))]
fn remove_reparse_point(path: &Path, _meta: &fs::Metadata) -> io::Result<()> {
    fs::remove_file(path)
}

fn scope_dirs(agent: Agent, env: &AssetEnv<'_>) -> (PathBuf, PathBuf) {
    let definition = agent.definition();
    let layout = if env.scope == Scope::Project {
        definition.install.project
    } else {
        definition.install.user
    };
    let root = if env.scope == Scope::Project {
        env.project_root
    } else {
        env.home_root
    };
    (
        layout.skill_dir.resolve(root),
        layout.agents_dir.resolve(root),
    )
}

pub(crate) fn builtin_content<'a>(
    table: &'a [(&'static str, &'static str)],
    name: &str,
    kind: &str,
) -> Result<&'a str, InstallError> {
    table
        .iter()
        .find(|(existing, _)| *existing == name)
        .map(|(_, content)| *content)
        .ok_or_else(|| {
            InstallError::Io(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("未知{kind}条目：{name}"),
            ))
        })
}

fn validate_custom_assets(
    definition: &AgentDefinition,
    custom_skills: &[CustomSkill<'_>],
    custom_experts: &[CustomExpert<'_>],
) -> Result<(), InstallError> {
    for skill in custom_skills {
        if !skill.files.contains_key(Path::new("SKILL.md")) {
            return Err(custom_reject("技能", skill.name, "缺少 SKILL.md"));
        }
    }
    for expert in custom_experts {
        render_expert(definition, expert.source)
            .map_err(|e| custom_render_error("专家", expert.name, &e))?;
    }
    Ok(())
}

fn custom_reject(kind: &str, name: &str, detail: &str) -> InstallError {
    InstallError::Io(io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{kind} {name}：{detail}"),
    ))
}

fn custom_asset_error(kind: &str, name: &str, e: &io::Error) -> InstallError {
    InstallError::Io(io::Error::new(e.kind(), format!("{kind} {name}：{e}")))
}

fn custom_install_error(kind: &str, name: &str, e: &InstallError) -> InstallError {
    InstallError::Io(io::Error::other(format!("{kind} {name}：{e}")))
}

fn custom_render_error(kind: &str, name: &str, e: &render::RenderError) -> InstallError {
    custom_reject(kind, name, &format!("渲染失败：{e}"))
}

fn report_backup(backup: Option<&skill::BackupBatch>, emit: &mut dyn FnMut(bool, &str)) {
    if let Some(dir) = backup.and_then(skill::BackupBatch::created_dir) {
        emit(true, &format!("{EMIT_BACKUP_PREFIX}{}", dir.display()));
    }
}

/// 输出经 `emit(to_stdout, line)` 报告，供调用方装配到标准输出或收集器。
pub fn run(
    agent: Agent,
    request: &InstallRequest<'_>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    let InstallRequest {
        scope,
        uninstall,
        forge_home: _,
        home_root,
        project_root,
        exe,
        runner,
        claude_command,
        now_utc,
        eager_tool_names,
        duplicate_override,
        custom_skills,
        custom_experts,
    } = *request;
    let definition = agent.definition();
    if !uninstall {
        validate_custom_assets(definition, custom_skills, custom_experts)?;
    }
    let layout = if scope == Scope::Project {
        definition.install.project
    } else {
        definition.install.user
    };
    let root: &Path = if scope == Scope::Project {
        project_root
    } else {
        home_root
    };
    let paths = resolve_paths(&layout, root);
    if !uninstall {
        hooks::validate(agent, &paths.hooks_file)?;
    }
    let mcp = McpStep {
        runner,
        exe,
        claude_command,
        eager_tool_names,
        duplicate_override,
    };
    let registry_outcome = register_mcp(&mcp, &layout, &paths, uninstall, emit)?;
    let custom = CustomAssets {
        skills: custom_skills,
        experts: custom_experts,
    };
    if uninstall {
        uninstall_assets(&paths, agent, &custom, emit)?;
    } else {
        let env = AssetEnv {
            scope,
            home_root,
            project_root,
            now_utc,
        };
        install_assets(&paths, agent, exe, &env, &custom, emit)?;
    }
    if let Some(outcome) = registry_outcome {
        report_registry(&outcome, emit);
    }
    Ok(())
}

struct McpStep<'a> {
    runner: &'a dyn CommandRunner,
    exe: &'a Path,
    claude_command: Option<&'a str>,
    eager_tool_names: &'a [&'a str],
    duplicate_override: Option<DuplicatePolicy>,
}

const ENV_FORGE_HOME: &str = "FORGE_HOME";
const MCP_ARGS: [&str; 1] = ["mcp"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SkipDecision {
    CleanEnv,
    Keep,
}

fn same_command_args(command: Option<&str>, args: Option<&[&str]>, exe: &Path) -> bool {
    command == Some(exe.to_string_lossy().as_ref()) && args == Some(&MCP_ARGS[..])
}

fn skip_decision(command_matches: bool, has_legacy_env: bool) -> SkipDecision {
    if command_matches && has_legacy_env {
        SkipDecision::CleanEnv
    } else {
        SkipDecision::Keep
    }
}

fn register_mcp(
    mcp: &McpStep<'_>,
    layout: &crate::Layout,
    paths: &ResolvedPaths,
    uninstall: bool,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<Option<registry::Outcome>, InstallError> {
    let format = layout.mcp.format;
    let duplicate = mcp.duplicate_override.unwrap_or(layout.mcp.duplicate);
    let outcome = match format {
        McpFormat::Registry => Some(if uninstall {
            registry::uninstall(mcp.runner, mcp.claude_command)?
        } else {
            registry::install(mcp.runner, mcp.exe, mcp.claude_command)?
        }),
        McpFormat::JsonEntry => {
            install_mcpjson(
                mcp.exe,
                paths.mcp_file.as_deref(),
                uninstall,
                duplicate,
                mcpjson::service_entry,
                emit,
            )?;
            None
        }
        McpFormat::JsonEntryWithEagerTools => {
            let tool_names = mcp.eager_tool_names;
            install_mcpjson(
                mcp.exe,
                paths.mcp_file.as_deref(),
                uninstall,
                duplicate,
                |exe| mcpjson::eager_tools_entry(exe, tool_names),
                emit,
            )?;
            None
        }
        McpFormat::JsonEntryWithDirectExposure => {
            install_mcpjson(
                mcp.exe,
                paths.mcp_file.as_deref(),
                uninstall,
                duplicate,
                mcpjson::direct_exposure_entry,
                emit,
            )?;
            None
        }
        McpFormat::OpenCodeJson => {
            let Some(file) = &paths.mcp_file else {
                return Err(missing_mcp_file());
            };
            let outcome = if uninstall {
                mcpjson::uninstall_opencode(file)?
            } else {
                mcpjson::install_opencode(file, mcp.exe, duplicate)?
            };
            report_mcp(file, &outcome, emit);
            None
        }
        McpFormat::Toml => {
            let Some(file) = &paths.mcp_file else {
                return Err(missing_mcp_file());
            };
            let toml_outcome = if uninstall {
                mcptoml::uninstall(file)?
            } else {
                mcptoml::install(file, mcp.exe, duplicate)?
            };
            report_mcp(file, &toml_outcome, emit);
            None
        }
    };
    Ok(outcome)
}

/// 落点表的解析值：按作用域根目录一次解析，编排内不再触碰相对路径。
struct ResolvedPaths {
    mcp_file: Option<PathBuf>,
    agents_md: Option<PathBuf>,
    skill_dir: PathBuf,
    agents_dir: PathBuf,
    permissions_file: Option<PathBuf>,
    hooks_file: PathBuf,
}

fn resolve_paths(layout: &crate::Layout, root: &Path) -> ResolvedPaths {
    ResolvedPaths {
        mcp_file: layout.mcp_file.map(|p| {
            let resolved = p.resolve(root);
            if layout.mcp.format == McpFormat::OpenCodeJson {
                mcpjson::resolve_opencode_path(&resolved)
            } else {
                resolved
            }
        }),
        agents_md: layout.agents_md.map(|p| p.resolve(root)),
        skill_dir: layout.skill_dir.resolve(root),
        agents_dir: layout.agents_dir.resolve(root),
        permissions_file: layout.permissions.map(|p| p.resolve(root)),
        hooks_file: layout.hooks_file.resolve(root),
    }
}
/// 卸载清场的收尾：目录只在变空时移除（NotFound / 非空都视为无需处理），尽力而为不阻塞卸载。
pub(crate) fn prune_dir_if_empty(dir: &Path) {
    let _ = fs::remove_dir(dir);
}

fn uninstall_assets(
    paths: &ResolvedPaths,
    agent: Agent,
    custom: &CustomAssets<'_>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    if let Some(settings) = paths.permissions_file.as_deref() {
        permissions::uninstall(settings)?;
    }
    if let Some(agents_md) = paths.agents_md.as_deref() {
        block::uninstall(agents_md)?;
    }
    for (name, _) in SKILLS {
        skill::uninstall_dir(&paths.skill_dir, name, skill::MANAGED_REL_PATHS)?;
    }
    for entry in custom.skills {
        let manifest: Vec<PathBuf> = entry.files.keys().cloned().collect();
        skill::uninstall_tree_dir(&paths.skill_dir, entry.name, &manifest)
            .map_err(|e| custom_asset_error("技能", entry.name, &e))?;
    }
    expert::uninstall(&paths.agents_dir, agent.definition())?;
    for entry in custom.experts {
        expert::uninstall_one(&paths.agents_dir, agent.definition(), entry.name)
            .map_err(|e| custom_asset_error("专家", entry.name, &e))?;
    }
    let hooks_outcome = hooks::uninstall(agent, &paths.hooks_file)?;
    report_hooks(&hooks_outcome, emit);
    Ok(())
}

fn install_assets(
    paths: &ResolvedPaths,
    agent: Agent,
    exe: &Path,
    env: &AssetEnv<'_>,
    custom: &CustomAssets<'_>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    let definition = agent.definition();
    if let Some(settings) = paths.permissions_file.as_deref() {
        let outcome = permissions::install(settings)?;
        report_permissions(&outcome, emit);
    }
    if let Some(agents_md) = paths.agents_md.as_deref() {
        let tenets = render::render_method_text(definition, TENETS)?;
        block::install(agents_md, &tenets)?;
    }
    let backup_base = if env.scope == Scope::Project {
        env.project_root.join(".forge").join("backup")
    } else {
        env.home_root.join("backup")
    };
    let mut backup_batch = skill::BackupBatch::new(&backup_base, agent, env.now_utc);
    for (name, content) in SKILLS {
        let files = render::render_skill_files(definition, content)?;
        skill::install_dir(&paths.skill_dir, name, &files, Some(&mut backup_batch))?;
    }
    for entry in custom.skills {
        skill::install_tree_dir(
            &paths.skill_dir,
            entry.name,
            entry.files,
            Some(&mut backup_batch),
            |_| Ok(()),
        )
        .map_err(|e| custom_asset_error("技能", entry.name, &e))?;
    }
    expert::install(&paths.agents_dir, definition)?;
    for entry in custom.experts {
        let rendered = render_expert(definition, entry.source)
            .map_err(|e| custom_render_error("专家", entry.name, &e))?;
        expert::install_custom(&paths.agents_dir, definition, entry.name, &rendered)
            .map_err(|e| custom_install_error("专家", entry.name, &e))?;
    }
    let hooks_outcome = hooks::install(agent, &paths.hooks_file, exe)?;
    report_hooks(&hooks_outcome, emit);
    if let Some(backup_dir) = backup_batch.created_dir() {
        emit(
            true,
            &format!("{EMIT_BACKUP_PREFIX}{}", backup_dir.display()),
        );
    }
    emit_install_hints(definition, env.scope, emit);
    Ok(())
}

fn missing_mcp_file() -> InstallError {
    InstallError::Io(io::Error::new(
        io::ErrorKind::InvalidData,
        "落点表缺少 MCP 配置文件路径",
    ))
}

fn install_mcpjson(
    exe: &Path,
    file: Option<&Path>,
    uninstall: bool,
    duplicate: DuplicatePolicy,
    entry: impl Fn(&Path) -> serde_json::Value,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    let Some(file) = file else {
        return Err(missing_mcp_file());
    };
    let outcome = if uninstall {
        mcpjson::uninstall(file)?
    } else {
        mcpjson::install(file, exe, entry(exe), duplicate)?
    };
    report_mcp(file, &outcome, emit);
    Ok(())
}

fn emit_install_hints(
    definition: &AgentDefinition,
    scope: Scope,
    emit: &mut dyn FnMut(bool, &str),
) {
    for (hint_scope, hint) in definition.install.hints {
        if *hint_scope == HintScope::ProjectOnly && scope != Scope::Project {
            continue;
        }
        emit(true, hint);
    }
}

trait McpFileOutcome: fmt::Display {
    fn changed(&self) -> bool;
}

impl McpFileOutcome for mcpjson::Outcome {
    fn changed(&self) -> bool {
        matches!(
            self,
            mcpjson::Outcome::Written | mcpjson::Outcome::EnvCleaned | mcpjson::Outcome::Removed
        )
    }
}

impl McpFileOutcome for mcptoml::Outcome {
    fn changed(&self) -> bool {
        matches!(
            self,
            mcptoml::Outcome::Written | mcptoml::Outcome::EnvCleaned | mcptoml::Outcome::Removed
        )
    }
}

fn report_mcp(file: &Path, outcome: &impl McpFileOutcome, emit: &mut dyn FnMut(bool, &str)) {
    let name = file
        .file_name()
        .map_or(String::new(), |name| name.to_string_lossy().into_owned());
    emit(outcome.changed(), &format!("{name}：{outcome}"));
}

fn report_permissions(outcome: &permissions::Outcome, emit: &mut dyn FnMut(bool, &str)) {
    match outcome {
        permissions::Outcome::Added | permissions::Outcome::Removed => {
            emit(true, &format!("{outcome}"));
        }
        permissions::Outcome::AlreadyAllowed | permissions::Outcome::NotAllowed => {
            emit(false, &format!("{outcome}"));
        }
    }
}

fn report_hooks(outcome: &hooks::Outcome, emit: &mut dyn FnMut(bool, &str)) {
    match outcome {
        hooks::Outcome::Written | hooks::Outcome::Removed => emit(true, &format!("{outcome}")),
        hooks::Outcome::Absent => emit(false, &format!("{outcome}")),
    }
}

fn report_registry(outcome: &registry::Outcome, emit: &mut dyn FnMut(bool, &str)) {
    match outcome {
        registry::Outcome::Registered => emit(true, "MCP 服务已登记（claude mcp，forge）"),
        registry::Outcome::Removed => emit(true, "MCP 服务已移除（claude mcp，forge）"),
        registry::Outcome::Skipped {
            reason,
            manual_command,
        } => {
            emit(false, &format!("{EMIT_MCP_SKIP_PREFIX}{reason}"));
            emit(true, manual_command);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{SkipDecision, same_command_args, skip_decision};

    use forge_infra::ports::{CommandRunner, RunError, RunOutput};

    use super::{McpFileOutcome, mcpjson, mcptoml, report_mcp};
    use crate::{Agent, CapabilityKind, DuplicatePolicy, EntryStatus, Scope, capabilities};

    fn verify_custom_target(
        home: &Path,
        entries: &[(CapabilityKind, &str)],
        agent: Agent,
        scope: Scope,
        root: &Path,
        expected: EntryStatus,
    ) {
        let file = capabilities::capabilities_root(home)
            .expect("capabilities")
            .join("digests.json");
        let digests: capabilities::digests::DigestsFile =
            serde_json::from_slice(&std::fs::read(file).expect("digests")).expect("parse");
        for &(kind, name) in entries {
            let report = capabilities::status(home, kind, name, agent, scope, root, true);
            assert_eq!(report.status, expected, "{name} @ {scope:?}");
            let table = match kind {
                CapabilityKind::Skill => &digests.skills,
                CapabilityKind::Expert => &digests.experts,
            };
            let entry = &table[name];
            let key = agent.definition().identity.cli_name;
            let recorded = match scope {
                Scope::User => entry.agents.get(key),
                Scope::Project => entry
                    .projects
                    .get(&capabilities::project_digest_key(root))
                    .and_then(|p| p.agents.get(key)),
            };
            assert_eq!(
                recorded.cloned().flatten(),
                capabilities::on_disk_digest(kind, agent, scope, root, name)
                    .expect("actual digest")
            );
        }
        assert_eq!(
            capabilities::on_disk_digest(CapabilityKind::Skill, agent, scope, root, "disabled")
                .expect("disabled"),
            None
        );
    }

    #[test]
    fn invalid_custom_skill_stops_before_any_target_writes() {
        let home = tempfile::tempdir().expect("forge");
        let user = tempfile::tempdir().expect("user");
        let project = tempfile::tempdir().expect("project");
        let exe = user.path().join("forge");
        let broken = capabilities::capabilities_root(home.path())
            .expect("cap root")
            .join("skills")
            .join("broken");
        std::fs::create_dir_all(broken).expect("broken skill without SKILL.md");
        let request = super::InstallRequest::system(
            Scope::Project,
            home.path(),
            user.path(),
            project.path(),
            &exe,
            None,
            chrono::Utc::now(),
            &[],
        );
        let error = capabilities::run_with_enabled_custom(
            Agent::Codex,
            &request,
            home.path(),
            &mut |_, _| {},
        )
        .expect_err("must reject");
        assert!(
            matches!(error, crate::CapabilityError::Io(ref e) if e.kind()==std::io::ErrorKind::InvalidData)
        );
        assert_eq!(
            std::fs::read_dir(project.path()).expect("project").count(),
            0
        );
        assert_eq!(std::fs::read_dir(user.path()).expect("user").count(), 0);
    }

    #[test]
    fn overall_install_tracks_enabled_custom_entries_per_target() {
        let home = tempfile::tempdir().expect("forge");
        let user = tempfile::tempdir().expect("user");
        let project = tempfile::tempdir().expect("project");
        let exe = user.path().join("forge");
        let agent = Agent::Codex;
        let entries = [
            (CapabilityKind::Skill, "custom-skill"),
            (CapabilityKind::Expert, "custom-expert"),
        ];
        capabilities::create_skill(home.path(), entries[0].1).expect("skill");
        capabilities::save_expert(
            home.path(),
            entries[1].1,
            "---\nname: custom-expert\ndescription: Example\n---\nbody\n",
        )
        .expect("expert");
        capabilities::create_skill(home.path(), "disabled").expect("skill");
        capabilities::set_enabled(home.path(), CapabilityKind::Skill, "disabled", false)
            .expect("disable");
        let run = |scope, uninstall| {
            let mut request = super::InstallRequest::system(
                scope,
                home.path(),
                user.path(),
                project.path(),
                &exe,
                None,
                chrono::Utc::now(),
                &[],
            );
            request.uninstall = uninstall;
            let mut paths = Vec::new();
            capabilities::run_with_enabled_custom(agent, &request, home.path(), &mut |_, line| {
                if let Some(path) = line.strip_prefix(super::EMIT_BACKUP_PREFIX) {
                    paths.push(std::path::PathBuf::from(path));
                }
            })
            .expect("overall");
            paths
        };
        let verify = |scope, root: &Path, expected| {
            verify_custom_target(home.path(), &entries, agent, scope, root, expected);
        };
        for (scope, root) in [(Scope::User, user.path()), (Scope::Project, project.path())] {
            run(scope, false);
            verify(scope, root, EntryStatus::Installed);
            let rel = Path::new("custom-skill").join("SKILL.md");
            let skill_dir = agent
                .definition()
                .install
                .layout(scope)
                .skill_dir
                .resolve(root);
            std::fs::write(skill_dir.join(&rel), "edited").expect("conflict");
            let backups = run(scope, false);
            assert_eq!(backups.len(), 1);
            let base = match scope {
                Scope::User => root.join("backup"),
                Scope::Project => root.join(".forge").join("backup"),
            };
            assert!(backups[0].starts_with(base));
            assert_eq!(
                std::fs::read(backups[0].join("skills").join(&rel)).expect("backup"),
                b"edited"
            );
        }
        run(Scope::Project, true);
        verify(Scope::Project, project.path(), EntryStatus::Missing);
        verify(Scope::User, user.path(), EntryStatus::Installed);
        run(Scope::User, true);
        verify(Scope::User, user.path(), EntryStatus::Missing);
    }

    struct RefuseRunner;

    impl CommandRunner for RefuseRunner {
        fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
            Err(RunError {
                message: "JSON 落点登记不得发起外部命令".to_owned(),
                timed_out: false,
            })
        }
    }

    fn seed_skip_host(file: &Path) {
        std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        std::fs::write(
            file,
            r#"{"mcpServers":{"forge":{"command":"/old/forge","args":["mcp"]}}}"#,
        )
        .expect("seed");
    }

    fn registered_command(file: &Path) -> String {
        let root: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(file).expect("mcp file")).expect("json");
        root["mcpServers"]["forge"]["command"]
            .as_str()
            .expect("command")
            .to_owned()
    }

    #[test]
    fn duplicate_override_overrides_host_default_skip_policy() {
        let home = tempfile::tempdir().expect("home");
        let project = tempfile::tempdir().expect("project");
        let exe = home.path().join("forge");
        let agent = Agent::ClaudeCode;
        let file = agent
            .definition()
            .install
            .project
            .mcp_file
            .expect("claude project .mcp.json")
            .resolve(project.path());

        seed_skip_host(&file);
        let mut request = super::InstallRequest::system(
            Scope::Project,
            home.path(),
            home.path(),
            project.path(),
            &exe,
            None,
            chrono::Utc::now(),
            &[],
        );
        super::run(agent, &request, &mut |_, _| {}).expect("run");
        assert_eq!(registered_command(&file), "/old/forge");

        request.duplicate_override = Some(DuplicatePolicy::Overwrite);
        super::run(agent, &request, &mut |_, _| {}).expect("run");
        assert_eq!(registered_command(&file), exe.to_string_lossy());

        seed_skip_host(&file);
        super::install_mcp(
            agent,
            &super::McpEnv {
                scope: Scope::Project,
                root: project.path(),
                exe: &exe,
                forge_home: home.path(),
                claude_command: None,
                eager_tool_names: &[],
                duplicate_override: Some(DuplicatePolicy::Overwrite),
            },
            &RefuseRunner,
            &mut |_, _| {},
        )
        .expect("install_mcp");
        assert_eq!(registered_command(&file), exe.to_string_lossy());
    }

    fn report_lines<O: McpFileOutcome>(file: &Path, outcome: &O) -> Vec<(bool, String)> {
        let mut lines = Vec::new();
        report_mcp(file, outcome, &mut |ok, line| {
            lines.push((ok, line.to_owned()));
        });
        lines
    }

    #[test]
    fn skip_decision_cleans_only_when_command_matches_and_legacy_env_present() {
        let exe = Path::new("/tmp/forge");
        assert!(same_command_args(Some("/tmp/forge"), Some(&["mcp"]), exe));
        assert!(!same_command_args(Some("/TMP/forge"), Some(&["mcp"]), exe));
        assert!(!same_command_args(
            Some("/tmp/forge"),
            Some(&["mcp", "-v"]),
            exe
        ));
        assert!(!same_command_args(Some("/tmp/forge"), None, exe));
        assert!(!same_command_args(None, Some(&["mcp"]), exe));

        assert_eq!(skip_decision(true, true), SkipDecision::CleanEnv);
        assert_eq!(skip_decision(true, false), SkipDecision::Keep);
        assert_eq!(skip_decision(false, true), SkipDecision::Keep);
        assert_eq!(skip_decision(false, false), SkipDecision::Keep);
    }

    #[test]
    fn mcp_json_and_toml_outcomes_report_through_one_path() {
        let file = Path::new("/root/cwd/mcp_config.json");
        let json = report_lines(file, &mcpjson::Outcome::Written);
        let toml = report_lines(file, &mcptoml::Outcome::Skipped);
        let cleaned = report_lines(file, &mcpjson::Outcome::EnvCleaned);
        assert_eq!(
            json,
            vec![(true, "mcp_config.json：已写入 forge 条目".to_owned())]
        );
        assert_eq!(
            cleaned,
            vec![(
                true,
                "mcp_config.json：已清理 forge 条目残留的 env.FORGE_HOME".to_owned()
            )]
        );
        assert_eq!(
            toml,
            vec![(
                false,
                "mcp_config.json：已存在同名条目 forge，跳过".to_owned()
            )]
        );
    }

    #[test]
    fn mcp_outcome_changed_routes_to_stdout_flag() {
        let file = Path::new("x.toml");
        for (outcome, expect_ok) in [
            (mcptoml::Outcome::Written, true),
            (mcptoml::Outcome::EnvCleaned, true),
            (mcptoml::Outcome::Removed, true),
            (mcptoml::Outcome::Skipped, false),
            (mcptoml::Outcome::Absent, false),
        ] {
            let lines = report_lines(file, &outcome);
            assert_eq!(lines.len(), 1, "{outcome}");
            assert_eq!(lines[0].0, expect_ok, "{outcome}");
        }
    }
}
