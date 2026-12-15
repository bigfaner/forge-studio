//! install 子命令的编排：MCP 登记最先执行（claude 用户级经 claude mcp，其余走落点表给出的 JSON 文件），
//! 失败在任何文件写入之前上抛；登记成功后才落托管块、技能与专家档案。

pub(crate) mod args;
pub(crate) mod block;
pub(crate) mod expert;
pub(crate) mod hooks;
pub(crate) mod host;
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

use args::Agent;
pub(crate) use args::InstallArgs;
pub(crate) use block::write_atomic;
pub(crate) use forge_infra::ports::CommandRunner;

pub(crate) const TENETS: &str = include_str!("../../assets/prompts/tenets.md");

/// (技能名, 正本)；安装落到宿主的 `skills/<技能名>/SKILL.md`。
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

fn render_host(agent: Agent) -> render::Host {
    match agent {
        Agent::Claude => render::Host::ClaudeCode,
        Agent::Antigravity => render::Host::Antigravity,
    }
}

impl From<io::Error> for InstallError {
    fn from(e: io::Error) -> Self {
        InstallError::Io(e)
    }
}

const AGY_HINTS: [&str; 2] = [
    "提示：请在 Antigravity App 界面放行 forge 的 MCP 工具（App 侧权限不在本命令写入范围内）。",
    "提示：全局与项目级同时定义同名服务 forge 时会冲突，先运行的服务占住名字。",
];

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
    let exe = std::env::current_exe()?;
    let layout = host::layout(args.agent, args.scope, home_root, project_root);
    let registry_outcome = match (layout.mcp_channel, layout.mcp_file) {
        (host::McpChannel::Registry, _) => Some(if args.uninstall {
            registry::uninstall(runner, claude)?
        } else {
            registry::install(runner, &exe, claude)?
        }),
        (host::McpChannel::JsonFile, Some(file)) => {
            let json_outcome = if args.uninstall {
                mcpjson::uninstall(&file)?
            } else {
                let entry = match args.agent {
                    Agent::Claude => mcpjson::service_entry(&exe),
                    Agent::Antigravity => mcpjson::antigravity_entry(&exe),
                };
                mcpjson::install(&file, entry, host::duplicate_policy(args.agent))?
            };
            report_mcpjson(&file, &json_outcome, emit);
            None
        }
        (host::McpChannel::JsonFile, None) => {
            return Err(InstallError::Io(io::Error::new(
                io::ErrorKind::InvalidData,
                "落点表缺少 MCP JSON 文件路径",
            )));
        }
    };
    if args.uninstall {
        if let Some(settings) = &layout.settings_file {
            permissions::uninstall(settings)?;
        }
        if let Some(agents_md) = &layout.agents_md {
            block::uninstall(agents_md)?;
        }
        for (name, _) in SKILLS {
            skill::uninstall(&layout.skill_dir.join(name).join("SKILL.md"))?;
        }
        expert::uninstall(&layout.agents_dir, render_host(args.agent))?;
        let hooks_outcome = hooks::uninstall(args.agent, args.scope, home_root, project_root)?;
        report_hooks(&hooks_outcome, emit);
    } else {
        if let Some(settings) = &layout.settings_file {
            let outcome = permissions::install(settings)?;
            report_permissions(&outcome, emit);
        }
        if let Some(agents_md) = &layout.agents_md {
            let tenets = render::render_method_text(render_host(args.agent), TENETS)?;
            block::install(agents_md, &tenets)?;
        }
        for (name, content) in SKILLS {
            let rendered = render::render_method_text(render_host(args.agent), content)?;
            skill::install(&layout.skill_dir.join(name).join("SKILL.md"), &rendered)?;
        }
        expert::install(&layout.agents_dir, render_host(args.agent))?;
        let hooks_outcome = hooks::install(args.agent, args.scope, home_root, project_root, &exe)?;
        report_hooks(&hooks_outcome, emit);
        if args.agent == Agent::Antigravity {
            for hint in AGY_HINTS {
                emit(true, hint);
            }
        }
    }
    if let Some(outcome) = registry_outcome {
        report_registry(&outcome, emit);
    }
    Ok(())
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
