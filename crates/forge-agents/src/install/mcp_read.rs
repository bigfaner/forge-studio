//! MCP 读面：登记描述与登记状态的纯查询——不写盘、不发起外部命令。
//! 读面签名无命令执行器位，「不发起外部命令」由类型约束而非运行期开关保证。

use std::io;
use std::path::{Path, PathBuf};

use crate::{Agent, DuplicatePolicy, HintScope, McpFormat, Scope};

use super::{mcpjson, mcptoml, registry};

const REGISTRY_TARGET: &str =
    "claude 用户级注册表（经 claude mcp add/remove 登记），无落点文件；状态在 Claude Code 内查看";

/// 注册表形态的手工命令对。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpManualCommands {
    pub register: String,
    pub remove: String,
}

/// 落点：文件形态带绝对路径；注册表形态带说明文案。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpTarget {
    File(PathBuf),
    Registry(String),
}

/// 登记描述：一页右栏需要的全部事实，一次调用取全。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpRegistration {
    pub format: McpFormat,
    pub target: McpTarget,
    pub duplicate: DuplicatePolicy,
    pub entry_text: Option<String>,
    pub manual: Option<McpManualCommands>,
    pub hints: Vec<&'static str>,
}

/// 登记状态：已登记判定 = 服务键存在，不校验条目的 command 是否与当前 exe 一致。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpRegistered {
    Registered,
    Absent,
    RegistryForm,
    Invalid(String),
}

/// 登记描述的纯函数读面：全部输入来自定义常量与参数，不触盘。
#[must_use]
pub fn mcp_registration(
    agent: Agent,
    scope: Scope,
    root: &Path,
    exe: &Path,
    eager_tool_names: &[&str],
) -> McpRegistration {
    let definition = agent.definition();
    let layout = definition.install.layout(scope);
    let hints = scoped_hints(definition.install.hints, scope);
    if let McpFormat::Registry = layout.mcp.format {
        return registry_registration(layout, exe, hints);
    }
    McpRegistration {
        format: layout.mcp.format,
        target: McpTarget::File(file_face(layout, root)),
        duplicate: layout.mcp.duplicate,
        entry_text: entry_text_of(layout.mcp.format, exe, eager_tool_names),
        manual: None,
        hints,
    }
}

/// 登记状态的读面：读盘判定服务键存在与否，不写盘。
pub fn mcp_registered(agent: Agent, scope: Scope, root: &Path) -> io::Result<McpRegistered> {
    let layout = agent.definition().install.layout(scope);
    if let McpFormat::Registry = layout.mcp.format {
        return Ok(McpRegistered::RegistryForm);
    }
    let file = file_face(layout, root);
    registered_state(match layout.mcp.format {
        McpFormat::JsonEntry | McpFormat::JsonEntryWithEagerTools => {
            mcpjson::read_servers(&file).map(|(_, servers)| servers.contains_key(mcpjson::SERVICE))
        }
        McpFormat::Toml => mcptoml::service_registered(&file),
        McpFormat::Registry => Ok(false),
    })
}

pub(crate) fn external_mcps(
    agent: Agent,
    scope: Scope,
    root: &Path,
) -> io::Result<Vec<crate::views::ExternalMcp>> {
    let layout = agent.definition().install.layout(scope);
    if let McpFormat::Registry = layout.mcp.format {
        return Ok(Vec::new());
    }
    let file = file_face(layout, root);
    match layout.mcp.format {
        McpFormat::Registry => Ok(Vec::new()),
        McpFormat::JsonEntry | McpFormat::JsonEntryWithEagerTools => {
            let (_, servers) = mcpjson::read_servers(&file)?;
            Ok(servers
                .into_iter()
                .filter(|(name, _)| name != mcpjson::SERVICE)
                .map(|(name, entry)| crate::views::ExternalMcp {
                    name,
                    command: entry
                        .get("command")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned),
                    url: entry
                        .get("url")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned),
                })
                .collect())
        }
        McpFormat::Toml => {
            let Some(doc) = mcptoml::read_doc(&file)? else {
                return Ok(Vec::new());
            };
            let Some(item) = doc.get("mcp_servers") else {
                return Ok(Vec::new());
            };
            let file_name = file
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let servers = item.as_table().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{file_name} 的 mcp_servers 不是表"),
                )
            })?;
            Ok(servers
                .iter()
                .filter(|(name, _)| *name != mcptoml::SERVICE)
                .map(|(name, entry)| crate::views::ExternalMcp {
                    name: name.to_owned(),
                    command: entry
                        .get("command")
                        .and_then(toml_edit::Item::as_str)
                        .map(str::to_owned),
                    url: entry
                        .get("url")
                        .and_then(toml_edit::Item::as_str)
                        .map(str::to_owned),
                })
                .collect())
        }
    }
}

#[expect(
    clippy::expect_used,
    reason = "文件形态的落点表在 agents/*.rs 定义中恒有 mcp_file，纯描述函数不设错误臂"
)]
fn file_face(layout: crate::Layout, root: &Path) -> PathBuf {
    layout
        .mcp_file
        .map(|rel| rel.resolve(root))
        .expect("文件形态的落点表应有 mcp_file 路径")
}

fn registry_registration(
    layout: crate::Layout,
    exe: &Path,
    hints: Vec<&'static str>,
) -> McpRegistration {
    McpRegistration {
        format: layout.mcp.format,
        target: McpTarget::Registry(REGISTRY_TARGET.to_owned()),
        duplicate: layout.mcp.duplicate,
        entry_text: None,
        manual: Some(McpManualCommands {
            register: registry::add_command(exe),
            remove: registry::remove_command(),
        }),
        hints,
    }
}

fn entry_text_of(format: McpFormat, exe: &Path, eager_tool_names: &[&str]) -> Option<String> {
    match format {
        McpFormat::Registry => None,
        McpFormat::JsonEntry => Some(mcpjson::entry_text(&mcpjson::service_entry(
            exe,
            Path::new(""),
        ))),
        McpFormat::JsonEntryWithEagerTools => Some(mcpjson::entry_text(
            &mcpjson::eager_tools_entry(exe, Path::new(""), eager_tool_names),
        )),
        McpFormat::Toml => Some(mcptoml::forge_table_text(exe, Path::new(""))),
    }
}

fn registered_state(result: io::Result<bool>) -> io::Result<McpRegistered> {
    match result {
        Ok(registered) => Ok(if registered {
            McpRegistered::Registered
        } else {
            McpRegistered::Absent
        }),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            Ok(McpRegistered::Invalid(e.to_string()))
        }
        Err(e) => Err(e),
    }
}

fn scoped_hints(hints: &'static [(HintScope, &'static str)], scope: Scope) -> Vec<&'static str> {
    hints
        .iter()
        .filter(|(hint_scope, _)| *hint_scope == HintScope::Always || scope == Scope::Project)
        .map(|(_, text)| *text)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn exe() -> PathBuf {
        std::env::temp_dir().join("forge.exe")
    }

    #[test]
    fn registry_registration_carries_manual_commands_of_registry_module() {
        let reg = mcp_registration(
            Agent::ClaudeCode,
            Scope::User,
            Path::new("HOME"),
            &exe(),
            &[],
        );
        assert_eq!(reg.format, McpFormat::Registry);
        assert_eq!(reg.target, McpTarget::Registry(REGISTRY_TARGET.to_owned()));
        assert_eq!(reg.entry_text, None);
        assert_eq!(
            reg.manual,
            Some(McpManualCommands {
                register: registry::add_command(&exe()),
                remove: registry::remove_command(),
            })
        );
    }

    #[test]
    fn json_entry_registration_resolves_file_under_root() {
        let reg = mcp_registration(
            Agent::ClaudeCode,
            Scope::Project,
            Path::new("PROJ"),
            &exe(),
            &[],
        );
        assert_eq!(reg.format, McpFormat::JsonEntry);
        assert_eq!(
            reg.target,
            McpTarget::File(Path::new("PROJ").join(".mcp.json"))
        );
        assert_eq!(
            reg.entry_text,
            Some(mcpjson::entry_text(&mcpjson::service_entry(
                &exe(),
                Path::new("")
            )))
        );
        assert_eq!(reg.manual, None);
    }

    #[test]
    fn toml_registration_text_matches_forge_table_text() {
        let reg = mcp_registration(Agent::Codex, Scope::User, Path::new("HOME"), &exe(), &[]);
        assert_eq!(
            reg.entry_text,
            Some(mcptoml::forge_table_text(&exe(), Path::new("")))
        );
    }

    #[test]
    fn hints_keep_project_only_only_for_project_scope() {
        let codex = Agent::Codex;
        let all = codex.definition().install.hints.len();
        let user = mcp_registration(codex, Scope::User, Path::new("H"), &exe(), &[]).hints;
        let project = mcp_registration(codex, Scope::Project, Path::new("P"), &exe(), &[]).hints;
        assert_eq!(user.len(), 2);
        assert_eq!(project.len(), all);
    }

    #[test]
    fn registered_states_fold_invalid_data_into_invalid() {
        let absent = registered_state(Ok(false)).expect("Ok(false) 应为 Absent");
        assert_eq!(absent, McpRegistered::Absent);
        let registered = registered_state(Ok(true)).expect("Ok(true) 应为 Registered");
        assert_eq!(registered, McpRegistered::Registered);
        let invalid =
            registered_state(Err(invalid_data("x 坏了"))).expect("InvalidData 应折叠为 Invalid");
        assert_eq!(invalid, McpRegistered::Invalid("x 坏了".to_owned()));
        let other = registered_state(Err(other_io())).expect_err("规格外 IO 失败应原样上抛");
        assert_eq!(other.kind(), io::ErrorKind::PermissionDenied);
    }

    fn invalid_data(message: &str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, message)
    }

    fn other_io() -> io::Error {
        io::Error::new(io::ErrorKind::PermissionDenied, "权限不足")
    }
}
