//! 项目级 .mcp.json：只增改本服务的键，其余条目与顶层键保持不动。

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Map, Value};

use forge_mcp::tools::TOOL_NAMES;

use super::write_atomic;

pub(crate) const SERVICE: &str = "forge";
const FILE_NAME: &str = ".mcp.json";
const SERVERS_KEY: &str = "mcpServers";
const MCP_ARG: &str = "mcp";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Written,
    Skipped,
    Removed,
    Absent,
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Outcome::Written => write!(f, "已写入 {SERVICE} 条目"),
            Outcome::Skipped => write!(f, "已存在同名条目 {SERVICE}，跳过"),
            Outcome::Removed => write!(f, "已移除 {SERVICE} 条目"),
            Outcome::Absent => write!(f, "无 {SERVICE} 条目，无需处理"),
        }
    }
}

/// 登记条目：命令为本可执行文件的绝对路径，参数为 `mcp` 子命令。
pub(crate) fn service_entry(exe: &Path) -> Value {
    serde_json::json!({
        "command": exe.to_string_lossy(),
        "args": [MCP_ARG],
    })
}

/// Antigravity 条目：注册表里的全部工具各一条 `eager: true`，清单取自 forge-mcp 的 TOOL_NAMES。
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "按宿主选条目与落点的编排接线归 install 编排任务，本任务只交付条目形状"
    )
)]
pub(crate) fn antigravity_entry(exe: &Path) -> Value {
    let mut tools = Map::new();
    for name in TOOL_NAMES.iter() {
        tools.insert((*name).to_owned(), serde_json::json!({ "eager": true }));
    }
    serde_json::json!({
        "command": exe.to_string_lossy(),
        "args": [MCP_ARG],
        "tools": Value::Object(tools),
    })
}

pub(crate) fn install(project_root: &Path, exe: &Path) -> Result<Outcome, io::Error> {
    let (root, mut servers) = read_servers(project_root)?;
    if servers.contains_key(SERVICE) {
        return Ok(Outcome::Skipped);
    }
    servers.insert(SERVICE.to_owned(), service_entry(exe));
    write_root(project_root, root, servers)?;
    Ok(Outcome::Written)
}

pub(crate) fn uninstall(project_root: &Path) -> Result<Outcome, io::Error> {
    let (root, mut servers) = read_servers(project_root)?;
    if servers.remove(SERVICE).is_none() {
        return Ok(Outcome::Absent);
    }
    write_root(project_root, root, servers)?;
    Ok(Outcome::Removed)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{FILE_NAME} {message}"))
}

fn read_servers(project_root: &Path) -> Result<(Value, Map<String, Value>), io::Error> {
    let file = project_root.join(FILE_NAME);
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok((Value::Object(Map::new()), Map::new()));
        }
        Err(e) => return Err(e),
    };
    let root: Value = serde_json::from_str(&text)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let object = root
        .as_object()
        .ok_or_else(|| invalid("顶层不是 JSON 对象"))?;
    let servers = match object.get(SERVERS_KEY) {
        None | Some(Value::Null) => Map::new(),
        Some(value) => value
            .as_object()
            .ok_or_else(|| invalid("的 mcpServers 不是对象"))?
            .clone(),
    };
    Ok((root, servers))
}

fn write_root(
    project_root: &Path,
    mut root: Value,
    servers: Map<String, Value>,
) -> Result<(), io::Error> {
    let object = root
        .as_object_mut()
        .ok_or_else(|| invalid("顶层不是 JSON 对象"))?;
    object.insert(SERVERS_KEY.to_owned(), Value::Object(servers));
    let mut text = serde_json::to_string_pretty(&root)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    text.push('\n');
    write_atomic(&project_root.join(FILE_NAME), &text)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn antigravity_entry_command_is_exe_absolute_path() {
        let exe = std::env::temp_dir().join("forge-cli.exe");
        assert_eq!(
            antigravity_entry(&exe)["command"],
            Value::String(exe.to_string_lossy().into_owned())
        );
    }

    #[test]
    fn antigravity_entry_args_is_mcp() {
        let exe = std::env::temp_dir().join("forge-cli.exe");
        assert_eq!(antigravity_entry(&exe)["args"], json!([MCP_ARG]));
    }

    #[test]
    fn antigravity_entry_tools_cover_registry_with_eager_true() {
        let exe = std::env::temp_dir().join("forge-cli.exe");
        let entry = antigravity_entry(&exe);
        let tools = entry["tools"].as_object().expect("tools 应为 JSON 对象");
        assert_eq!(tools.len(), TOOL_NAMES.len());
        for name in TOOL_NAMES.iter() {
            assert_eq!(
                tools.get(*name).and_then(|v| v.get("eager")),
                Some(&Value::Bool(true)),
                "工具 {name} 应有一条 eager 为 true"
            );
        }
    }
}
