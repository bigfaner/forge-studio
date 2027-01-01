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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpRegisteredEntry {
    pub command: Option<String>,
    pub forge_home: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpRegistered {
    Registered(McpRegisteredEntry),
    Stale(McpRegisteredEntry),
    Absent,
    RegistryForm,
    Invalid(String),
}

#[must_use]
pub fn mcp_registration(
    agent: Agent,
    scope: Scope,
    root: &Path,
    exe: Option<&Path>,
    _forge_home: &Path,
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
        entry_text: exe.map(|exe| entry_text_of(layout.mcp.format, exe, eager_tool_names)),
        manual: None,
        hints,
    }
}

/// 登记状态的读面：读盘取服务条目的 command 与 env.FORGE_HOME，与当前比对判定是否过期；
/// `exe` 未定位时不比对、维持已登记。不写盘。
pub fn mcp_registered(
    agent: Agent,
    scope: Scope,
    root: &Path,
    exe: Option<&Path>,
    forge_home: &Path,
) -> io::Result<McpRegistered> {
    let layout = agent.definition().install.layout(scope);
    if let McpFormat::Registry = layout.mcp.format {
        return Ok(McpRegistered::RegistryForm);
    }
    let file = file_face(layout, root);
    registered_state(
        match layout.mcp.format {
            McpFormat::JsonEntry
            | McpFormat::JsonEntryWithEagerTools
            | McpFormat::JsonEntryWithDirectExposure => mcpjson::read_servers(&file)
                .map(|(_, servers)| servers.get(mcpjson::SERVICE).map(json_entry_fields)),
            McpFormat::OpenCodeJson => mcpjson::read_opencode_servers(&file)
                .map(|(_, servers)| servers.get(mcpjson::SERVICE).map(opencode_entry_fields)),
            McpFormat::Toml => mcptoml::service_entry_fields(&file).map(|fields| {
                fields.map(|(command, forge_home)| McpRegisteredEntry {
                    command,
                    forge_home,
                })
            }),
            McpFormat::Registry => Ok(None),
        },
        exe,
        forge_home,
    )
}

fn json_entry_fields(entry: &serde_json::Value) -> McpRegisteredEntry {
    let field = |key: &str| {
        entry
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    McpRegisteredEntry {
        command: field("command"),
        forge_home: entry
            .get("env")
            .and_then(|env| env.get(mcptoml::ENV_KEY))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
    }
}

fn opencode_entry_fields(entry: &serde_json::Value) -> McpRegisteredEntry {
    McpRegisteredEntry {
        command: entry
            .get("command")
            .and_then(serde_json::Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        forge_home: entry
            .get("environment")
            .and_then(|env| env.get(mcptoml::ENV_KEY))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
    }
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
        McpFormat::JsonEntry
        | McpFormat::JsonEntryWithEagerTools
        | McpFormat::JsonEntryWithDirectExposure => {
            let (_, servers) = mcpjson::read_servers(&file)?;
            Ok(servers
                .into_iter()
                .filter(|(name, _)| name != mcpjson::SERVICE)
                .map(|(name, entry)| external_mcp_from_json(name, &entry))
                .collect())
        }
        McpFormat::OpenCodeJson => {
            let (_, servers) = mcpjson::read_opencode_servers(&file)?;
            Ok(servers
                .into_iter()
                .filter(|(name, _)| name != mcpjson::SERVICE)
                .map(|(name, entry)| external_mcp_from_opencode(name, &entry))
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
                .map(|(name, entry)| external_mcp_from_toml(name.to_owned(), entry))
                .collect())
        }
    }
}

fn external_mcp_from_json(name: String, entry: &serde_json::Value) -> crate::views::ExternalMcp {
    let transport = entry
        .get("type")
        .or_else(|| entry.get("transport"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let command = entry
        .get("command")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let args = entry
        .get("args")
        .and_then(serde_json::Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect()
        });
    let url = entry
        .get("url")
        .or_else(|| entry.get("serverUrl"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let env = entry
        .get("env")
        .and_then(serde_json::Value::as_object)
        .map_or_default(|map| {
            map.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                .collect()
        });
    crate::views::ExternalMcp {
        name,
        transport,
        command,
        args,
        url,
        env,
    }
}

fn external_mcp_from_opencode(
    name: String,
    entry: &serde_json::Value,
) -> crate::views::ExternalMcp {
    let transport = entry
        .get("type")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let command_arr = entry.get("command").and_then(serde_json::Value::as_array);
    let command = command_arr
        .and_then(|arr| arr.first())
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let args = command_arr.map_or_default(|arr| {
        arr.iter()
            .skip(1)
            .filter_map(serde_json::Value::as_str)
            .map(str::to_owned)
            .collect()
    });
    let url = entry
        .get("url")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let env = entry
        .get("environment")
        .and_then(serde_json::Value::as_object)
        .map_or_default(|map| {
            map.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                .collect()
        });
    crate::views::ExternalMcp {
        name,
        transport,
        command,
        args,
        url,
        env,
    }
}

fn external_mcp_from_toml(name: String, entry: &toml_edit::Item) -> crate::views::ExternalMcp {
    let transport = entry
        .get("type")
        .or_else(|| entry.get("transport"))
        .and_then(toml_edit::Item::as_str)
        .map(str::to_owned);
    let command = entry
        .get("command")
        .and_then(toml_edit::Item::as_str)
        .map(str::to_owned);
    let args = entry
        .get("args")
        .and_then(toml_edit::Item::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(toml_edit::Value::as_str)
                .map(str::to_owned)
                .collect()
        });
    let url = entry
        .get("url")
        .or_else(|| entry.get("serverUrl"))
        .and_then(toml_edit::Item::as_str)
        .map(str::to_owned);
    let env = entry
        .get("env")
        .and_then(toml_edit::Item::as_table_like)
        .map_or_default(|table| {
            table
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.to_owned(), s.to_owned())))
                .collect()
        });
    crate::views::ExternalMcp {
        name,
        transport,
        command,
        args,
        url,
        env,
    }
}

#[expect(
    clippy::expect_used,
    reason = "文件形态的落点表在 agents/*.rs 定义中恒有 mcp_file，纯描述函数不设错误臂"
)]
fn file_face(layout: crate::Layout, root: &Path) -> PathBuf {
    let resolved = layout
        .mcp_file
        .map(|rel| rel.resolve(root))
        .expect("文件形态的落点表应有 mcp_file 路径");
    if layout.mcp.format == McpFormat::OpenCodeJson {
        mcpjson::resolve_opencode_path(&resolved)
    } else {
        resolved
    }
}

fn registry_registration(
    layout: crate::Layout,
    exe: Option<&Path>,
    hints: Vec<&'static str>,
) -> McpRegistration {
    McpRegistration {
        format: layout.mcp.format,
        target: McpTarget::Registry(REGISTRY_TARGET.to_owned()),
        duplicate: layout.mcp.duplicate,
        entry_text: None,
        manual: exe.map(|exe| McpManualCommands {
            register: registry::add_command(exe),
            remove: registry::remove_command(),
        }),
        hints,
    }
}

fn entry_text_of(format: McpFormat, exe: &Path, eager_tool_names: &[&str]) -> String {
    match format {
        McpFormat::Registry => String::new(),
        McpFormat::JsonEntry => mcpjson::entry_text(&mcpjson::service_entry(exe)),
        McpFormat::JsonEntryWithEagerTools => {
            mcpjson::entry_text(&mcpjson::eager_tools_entry(exe, eager_tool_names))
        }
        McpFormat::JsonEntryWithDirectExposure => {
            mcpjson::entry_text(&mcpjson::direct_exposure_entry(exe))
        }
        McpFormat::OpenCodeJson => mcpjson::entry_text(&mcpjson::opencode_entry(exe)),
        McpFormat::Toml => mcptoml::forge_table_text(exe),
    }
}

fn registered_state(
    result: io::Result<Option<McpRegisteredEntry>>,
    exe: Option<&Path>,
    forge_home: &Path,
) -> io::Result<McpRegistered> {
    match result {
        Ok(None) => Ok(McpRegistered::Absent),
        Ok(Some(entry)) => Ok(if is_current(&entry, exe, forge_home) {
            McpRegistered::Registered(entry)
        } else {
            McpRegistered::Stale(entry)
        }),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            Ok(McpRegistered::Invalid(e.to_string()))
        }
        Err(e) => Err(e),
    }
}

fn is_current(entry: &McpRegisteredEntry, exe: Option<&Path>, forge_home: &Path) -> bool {
    let Some(exe) = exe else {
        return true;
    };
    let command_matches = entry.command.as_deref() == Some(exe.to_string_lossy().as_ref());
    let forge_home_ok = entry
        .forge_home
        .as_deref()
        .is_none_or(|registered| registered == forge_home.to_string_lossy().as_ref());
    command_matches && forge_home_ok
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
            Some(&exe()),
            Path::new("HOME"),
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
            Some(&exe()),
            Path::new("HOME"),
            &[],
        );
        assert_eq!(reg.format, McpFormat::JsonEntry);
        assert_eq!(
            reg.target,
            McpTarget::File(Path::new("PROJ").join(".mcp.json"))
        );
        assert_eq!(
            reg.entry_text,
            Some(mcpjson::entry_text(&mcpjson::service_entry(&exe())))
        );
        assert_eq!(reg.manual, None);
    }

    #[test]
    fn toml_registration_text_matches_forge_table_text() {
        let reg = mcp_registration(
            Agent::Codex,
            Scope::User,
            Path::new("HOME"),
            Some(&exe()),
            Path::new(""),
            &[],
        );
        assert_eq!(reg.entry_text, Some(mcptoml::forge_table_text(&exe())));
    }

    #[test]
    fn is_current_accepts_absent_forge_home_and_flags_mismatched_legacy_forge_home() {
        let current_exe = exe();
        let active_root = Path::new("/active/root");
        let other_root = Path::new("/other/root");
        let clean = McpRegisteredEntry {
            command: Some(current_exe.to_string_lossy().into_owned()),
            forge_home: None,
        };
        assert!(is_current(&clean, Some(&current_exe), active_root));
        assert!(is_current(&clean, Some(&current_exe), other_root));

        let legacy_matching = McpRegisteredEntry {
            command: Some(current_exe.to_string_lossy().into_owned()),
            forge_home: Some("/active/root".to_owned()),
        };
        assert!(is_current(
            &legacy_matching,
            Some(&current_exe),
            active_root
        ));
        assert!(!is_current(
            &legacy_matching,
            Some(&current_exe),
            other_root
        ));
    }

    #[test]
    fn hints_keep_project_only_only_for_project_scope() {
        let codex = Agent::Codex;
        let all = codex.definition().install.hints.len();
        let user = mcp_registration(
            codex,
            Scope::User,
            Path::new("H"),
            Some(&exe()),
            Path::new(""),
            &[],
        )
        .hints;
        let project = mcp_registration(
            codex,
            Scope::Project,
            Path::new("P"),
            Some(&exe()),
            Path::new(""),
            &[],
        )
        .hints;
        assert_eq!(user.len(), 2);
        assert_eq!(project.len(), all);
    }

    #[test]
    fn registered_states_fold_invalid_data_into_invalid() {
        let absent =
            registered_state(Ok(None), None, Path::new("H")).expect("Ok(None) 应为 Absent");
        assert_eq!(absent, McpRegistered::Absent);
        let invalid = registered_state(Err(invalid_data("x 坏了")), None, Path::new("H"))
            .expect("InvalidData 应折叠为 Invalid");
        assert_eq!(invalid, McpRegistered::Invalid("x 坏了".to_owned()));
        let other = registered_state(Err(other_io()), None, Path::new("H"))
            .expect_err("规格外 IO 失败应原样上抛");
        assert_eq!(other.kind(), io::ErrorKind::PermissionDenied);
    }

    fn invalid_data(message: &str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, message)
    }

    fn other_io() -> io::Error {
        io::Error::new(io::ErrorKind::PermissionDenied, "权限不足")
    }

    #[test]
    fn opencode_entry_fields_and_external_mcp_parse_array_command_and_environment() {
        let entry = serde_json::json!({
            "type": "local",
            "command": ["/usr/local/bin/forge", "mcp"],
            "environment": { "FORGE_HOME": "/tmp/forge" }
        });
        assert_eq!(
            opencode_entry_fields(&entry),
            McpRegisteredEntry {
                command: Some("/usr/local/bin/forge".to_owned()),
                forge_home: Some("/tmp/forge".to_owned()),
            }
        );

        let missing_cmd = serde_json::json!({ "type": "local" });
        assert_eq!(
            opencode_entry_fields(&missing_cmd),
            McpRegisteredEntry {
                command: None,
                forge_home: None,
            }
        );

        let ext = serde_json::json!({
            "type": "local",
            "command": ["npx", "-y", "@modelcontextprotocol/server-filesystem", "/tmp"],
            "environment": { "API_KEY": "secret" }
        });
        let parsed = external_mcp_from_opencode("fs".to_owned(), &ext);
        assert_eq!(parsed.name, "fs");
        assert_eq!(parsed.transport.as_deref(), Some("local"));
        assert_eq!(parsed.command.as_deref(), Some("npx"));
        assert_eq!(
            parsed.args,
            vec!["-y", "@modelcontextprotocol/server-filesystem", "/tmp"]
        );
        assert_eq!(parsed.url, None);
        assert_eq!(
            parsed.env,
            std::collections::BTreeMap::from([("API_KEY".to_owned(), "secret".to_owned())])
        );
    }

    #[test]
    fn opencode_entry_text_matches_opencode_entry() {
        assert_eq!(
            entry_text_of(McpFormat::OpenCodeJson, &exe(), &[]),
            mcpjson::entry_text(&mcpjson::opencode_entry(&exe()))
        );
    }
}
