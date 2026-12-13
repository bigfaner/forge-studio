//! install 子命令的编排：MCP 登记最先执行（claude 用户级经 claude mcp，其余走落点表给出的 JSON 文件），
//! 失败在任何文件写入之前上抛；登记成功后才落托管块、技能与专家档案。

pub(crate) mod args;
pub(crate) mod block;
pub(crate) mod expert;
pub(crate) mod host;
pub(crate) mod mcpjson;
pub(crate) mod permissions;
pub(crate) mod registry;
pub(crate) mod render;
pub(crate) mod skill;

use std::fmt;
use std::io;
use std::path::Path;

use args::Agent;
pub(crate) use args::InstallArgs;
pub(crate) use block::write_atomic;
pub(crate) use forge_infra::ports::CommandRunner;

pub(crate) const TENETS: &str = include_str!("../../assets/tenets.md");
pub(crate) const GRILLING: &str = include_str!("../../assets/grilling.md");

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

/// `claude`：已在 PATH 上解析出的启动命令；`None` 表示缺席，登记直接报错不发起调用。
pub(crate) fn run(
    args: &InstallArgs,
    home_root: &Path,
    project_root: &Path,
    runner: &dyn CommandRunner,
    claude: Option<&str>,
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
            report_mcpjson(&file, &json_outcome);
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
        skill::uninstall(&layout.skill_dir)?;
        expert::uninstall(&layout.agents_dir)?;
    } else {
        if let Some(settings) = &layout.settings_file {
            let outcome = permissions::install(settings)?;
            report_permissions(&outcome);
        }
        if let Some(agents_md) = &layout.agents_md {
            let tenets = render::render_method_text(render_host(args.agent), TENETS)?;
            block::install(agents_md, &tenets)?;
        }
        let grilling = render::render_method_text(render_host(args.agent), GRILLING)?;
        skill::install(&layout.skill_file, &grilling)?;
        expert::install(&layout.agents_dir, render_host(args.agent))?;
    }
    if let Some(outcome) = registry_outcome {
        report_registry(&outcome);
    }
    Ok(())
}

#[expect(
    clippy::print_stdout,
    reason = "install 子命令的 stdout 放逐项写入清单"
)]
fn report_mcpjson(file: &Path, outcome: &mcpjson::Outcome) {
    let name = match file.file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => String::new(),
    };
    match outcome {
        mcpjson::Outcome::Written | mcpjson::Outcome::Removed => println!("{name}：{outcome}"),
        mcpjson::Outcome::Skipped | mcpjson::Outcome::Absent => {
            #[expect(clippy::print_stderr, reason = "install 的跳过报告按口径写标准错误")]
            {
                eprintln!("{name}：{outcome}");
            }
        }
    }
}

#[expect(
    clippy::print_stdout,
    reason = "install 子命令的 stdout 放放行规则写入报告"
)]
fn report_permissions(outcome: &permissions::Outcome) {
    match outcome {
        permissions::Outcome::Added | permissions::Outcome::Removed => println!("{outcome}"),
        permissions::Outcome::AlreadyAllowed | permissions::Outcome::NotAllowed => {
            #[expect(clippy::print_stderr, reason = "install 的跳过报告按口径写标准错误")]
            {
                eprintln!("{outcome}");
            }
        }
    }
}

#[expect(clippy::print_stdout, reason = "install 子命令的 stdout 放复制用命令")]
fn report_registry(outcome: &registry::Outcome) {
    match outcome {
        registry::Outcome::Registered => println!("MCP 服务已登记（claude mcp，forge）"),
        registry::Outcome::Skipped {
            reason,
            manual_command,
        } => {
            #[expect(clippy::print_stderr, reason = "install 的跳过报告按口径写标准错误")]
            {
                eprintln!("MCP 登记跳过：{reason}");
            }
            println!("{manual_command}");
        }
    }
}
