//! install 子命令的编排：MCP 登记最先执行（claude 用户级经 claude mcp，其余走落点表给出的 JSON 文件），
//! 失败在任何文件写入之前上抛；登记成功后才落托管块、技能与专家档案。

pub(crate) mod args;
pub(crate) mod block;
pub(crate) mod expert;
pub(crate) mod hooks;
pub(crate) mod mcpjson;
pub(crate) mod mcptoml;
pub(crate) mod permissions;
pub(crate) mod registry;
pub(crate) mod render;
pub(crate) mod skill;

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

pub(crate) use args::InstallArgs;
use args::Scope;
pub(crate) use block::write_atomic;
use forge_agents::{Agent, AgentDefinition, DuplicatePolicy, HintScope, McpFormat};
pub(crate) use forge_infra::ports::CommandRunner;

pub(crate) const TENETS: &str = include_str!("../../assets/prompts/tenets.md");

/// (技能名, 正本)；安装落到 agent 应用的 `skills/<技能名>/SKILL.md`。
pub(crate) const SKILLS: &[(&str, &str)] = &[
    (
        "grilling",
        include_str!("../../assets/skills/grilling/SKILL.md"),
    ),
    (
        "to-spec",
        include_str!("../../assets/skills/to-spec/SKILL.md"),
    ),
    (
        "to-design",
        include_str!("../../assets/skills/to-design/SKILL.md"),
    ),
    (
        "to-tasks",
        include_str!("../../assets/skills/to-tasks/SKILL.md"),
    ),
    (
        "run-tasks",
        include_str!("../../assets/skills/run-tasks/SKILL.md"),
    ),
    (
        "submit-task",
        include_str!("../../assets/skills/submit-task/SKILL.md"),
    ),
];

#[derive(Debug)]
pub(crate) enum InstallError {
    Block(block::BlockError),
    Registry(registry::RegistryError),
    Render(render::RenderError),
    Io(io::Error),
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstallError::Block(e) => write!(f, "{e}"),
            InstallError::Registry(e) => write!(f, "{e}"),
            InstallError::Render(e) => write!(f, "{e}"),
            InstallError::Io(e) => write!(f, "安装写入失败：{e}"),
        }
    }
}

impl From<block::BlockError> for InstallError {
    fn from(e: block::BlockError) -> Self {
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

/// 卸载清场的收尾：目录只在变空时移除（NotFound / 非空都视为无需处理），尽力而为不阻塞卸载。
pub(crate) fn prune_dir_if_empty(dir: &Path) {
    let _ = fs::remove_dir(dir);
}

/// `claude`：已在 PATH 上解析出的启动命令；`None` 表示缺席，登记直接报错不发起调用。
pub(crate) fn run(
    args: &InstallArgs,
    home_root: &Path,
    project_root: &Path,
    runner: &dyn CommandRunner,
    claude: Option<&str>,
) -> Result<(), InstallError> {
    run_with_reporter(
        args,
        home_root,
        project_root,
        runner,
        claude,
        &mut |stdout, line| {
            #[expect(clippy::print_stdout, reason = "install 子命令的报告写标准输出")]
            #[expect(clippy::print_stderr, reason = "install 的跳过报告按口径写标准错误")]
            if stdout {
                println!("{line}");
            } else {
                eprintln!("{line}");
            }
        },
    )
}

/// 输出经 `emit(to_stdout, line)` 报告，供断言 stdout 文本的测试注入收集器。
pub(crate) fn run_with_reporter(
    args: &InstallArgs,
    home_root: &Path,
    project_root: &Path,
    runner: &dyn CommandRunner,
    claude: Option<&str>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    run_with_reporter_at(
        args,
        home_root,
        project_root,
        runner,
        claude,
        chrono::Utc::now(),
        emit,
    )
}

pub(crate) fn run_with_reporter_at(
    args: &InstallArgs,
    home_root: &Path,
    project_root: &Path,
    runner: &dyn CommandRunner,
    claude: Option<&str>,
    now_utc: chrono::DateTime<chrono::Utc>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    let exe = std::env::current_exe()?;
    let agent = Agent::from(args.agent);
    let definition = agent.definition();
    let layout = if args.scope == Scope::Project {
        definition.install.project
    } else {
        definition.install.user
    };
    let root: &Path = if args.scope == Scope::Project {
        project_root
    } else {
        home_root
    };
    let mcp_file = layout.mcp_file.map(|p| p.resolve(root));
    let agents_md = layout.agents_md.map(|p| p.resolve(root));
    let skill_dir = layout.skill_dir.resolve(root);
    let agents_dir = layout.agents_dir.resolve(root);
    let permissions_file = layout.permissions.map(|p| p.resolve(root));
    let hooks_file = layout.hooks_file.resolve(root);
    if !args.uninstall {
        hooks::validate(agent, &hooks_file)?;
    }
    let registry_outcome = match layout.mcp.format {
        McpFormat::Registry => Some(if args.uninstall {
            registry::uninstall(runner, claude)?
        } else {
            registry::install(runner, &exe, claude)?
        }),
        McpFormat::JsonEntry => {
            install_mcpjson(
                &exe,
                mcp_file.as_deref(),
                args.uninstall,
                layout.mcp.duplicate,
                mcpjson::service_entry,
                emit,
            )?;
            None
        }
        McpFormat::JsonEntryWithEagerTools => {
            install_mcpjson(
                &exe,
                mcp_file.as_deref(),
                args.uninstall,
                layout.mcp.duplicate,
                mcpjson::antigravity_entry,
                emit,
            )?;
            None
        }
        McpFormat::Toml => {
            let Some(file) = &mcp_file else {
                return Err(missing_mcp_file());
            };
            let toml_outcome = if args.uninstall {
                mcptoml::uninstall(file)?
            } else {
                mcptoml::install(file, &exe, layout.mcp.duplicate)?
            };
            report_mcptoml(file, &toml_outcome, emit);
            None
        }
    };
    if args.uninstall {
        uninstall_assets(
            permissions_file.as_deref(),
            agents_md.as_deref(),
            &skill_dir,
            &agents_dir,
            agent,
            &hooks_file,
            emit,
        )?;
    } else {
        install_assets(
            permissions_file.as_deref(),
            agents_md.as_deref(),
            &skill_dir,
            &agents_dir,
            agent,
            definition,
            &hooks_file,
            &exe,
            args.scope,
            project_root,
            now_utc,
            emit,
        )?;
    }
    if let Some(outcome) = registry_outcome {
        report_registry(&outcome, emit);
    }
    Ok(())
}

fn uninstall_assets(
    permissions_file: Option<&Path>,
    agents_md: Option<&Path>,
    skill_dir: &Path,
    agents_dir: &Path,
    agent: Agent,
    hooks_file: &Path,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    if let Some(settings) = permissions_file {
        permissions::uninstall(settings)?;
    }
    if let Some(agents_md) = agents_md {
        block::uninstall(agents_md)?;
    }
    for (name, _) in SKILLS {
        skill::uninstall_dir(skill_dir, name, skill::MANAGED_REL_PATHS)?;
    }
    expert::uninstall(agents_dir, agent.definition())?;
    let hooks_outcome = hooks::uninstall(agent, hooks_file)?;
    report_hooks(&hooks_outcome, emit);
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "install 资产落点的解析值整体传入"
)]
fn install_assets(
    permissions_file: Option<&Path>,
    agents_md: Option<&Path>,
    skill_dir: &Path,
    agents_dir: &Path,
    agent: Agent,
    definition: &AgentDefinition,
    hooks_file: &Path,
    exe: &Path,
    scope: Scope,
    project_root: &Path,
    now_utc: chrono::DateTime<chrono::Utc>,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    if let Some(settings) = permissions_file {
        let outcome = permissions::install(settings)?;
        report_permissions(&outcome, emit);
    }
    if let Some(agents_md) = agents_md {
        let tenets = render::render_method_text(definition, TENETS)?;
        block::install(agents_md, &tenets)?;
    }
    let mut backup_batch =
        (scope == Scope::Project).then(|| skill::BackupBatch::new(project_root, agent, now_utc));
    for (name, content) in SKILLS {
        let files = render::render_skill_files(definition, content)?;
        skill::install_dir(skill_dir, name, &files, backup_batch.as_mut())?;
    }
    expert::install(agents_dir, definition)?;
    let hooks_outcome = hooks::install(agent, hooks_file, exe)?;
    report_hooks(&hooks_outcome, emit);
    if let Some(backup_dir) = backup_batch
        .as_ref()
        .and_then(skill::BackupBatch::created_dir)
    {
        emit(true, &format!("已备份冲突技能到：{}", backup_dir.display()));
    }
    emit_install_hints(definition, scope, emit);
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
    entry: fn(&Path) -> serde_json::Value,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), InstallError> {
    let Some(file) = file else {
        return Err(missing_mcp_file());
    };
    let outcome = if uninstall {
        mcpjson::uninstall(file)?
    } else {
        mcpjson::install(file, entry(exe), duplicate)?
    };
    report_mcpjson(file, &outcome, emit);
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

fn report_mcpjson(file: &Path, outcome: &mcpjson::Outcome, emit: &mut dyn FnMut(bool, &str)) {
    let name = match file.file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => String::new(),
    };
    match outcome {
        mcpjson::Outcome::Written | mcpjson::Outcome::Removed => {
            emit(true, &format!("{name}：{outcome}"));
        }
        mcpjson::Outcome::Skipped | mcpjson::Outcome::Absent => {
            emit(false, &format!("{name}：{outcome}"));
        }
    }
}

fn report_mcptoml(file: &Path, outcome: &mcptoml::Outcome, emit: &mut dyn FnMut(bool, &str)) {
    let name = match file.file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => String::new(),
    };
    match outcome {
        mcptoml::Outcome::Written | mcptoml::Outcome::Removed => {
            emit(true, &format!("{name}：{outcome}"));
        }
        mcptoml::Outcome::Skipped | mcptoml::Outcome::Absent => {
            emit(false, &format!("{name}：{outcome}"));
        }
    }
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
        registry::Outcome::Skipped {
            reason,
            manual_command,
        } => {
            emit(false, &format!("MCP 登记跳过：{reason}"));
            emit(true, manual_command);
        }
    }
}
