//! MCP 配置 JSON：只增改本服务的键，其余条目与顶层键保持不动。
//! 落点文件由 agent 应用落点表给出，本模块不出现具体路径字面量。

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::DuplicatePolicy;

use super::{ENV_FORGE_HOME, SkipDecision, same_command_args, skip_decision, write_atomic};

/// 本服务在 MCP 配置中的键名，对外经 crate 根 re-export 单源提供。
pub const SERVICE: &str = "forge";
const SERVERS_KEY: &str = "mcpServers";
const OPENCODE_MCP_KEY: &str = "mcp";
const MCP_ARG: &str = "mcp";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Written,
    EnvCleaned,
    Skipped,
    Removed,
    Absent,
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Outcome::Written => write!(f, "已写入 {SERVICE} 条目"),
            Outcome::EnvCleaned => write!(f, "已清理 {SERVICE} 条目残留的 env.{ENV_FORGE_HOME}"),
            Outcome::Skipped => write!(f, "已存在同名条目 {SERVICE}，跳过"),
            Outcome::Removed => write!(f, "已移除 {SERVICE} 条目"),
            Outcome::Absent => write!(f, "无 {SERVICE} 条目，无需处理"),
        }
    }
}

pub(crate) fn service_entry(exe: &Path) -> Value {
    serde_json::json!({
        "command": exe.to_string_lossy(),
        "args": [MCP_ARG],
    })
}

pub(crate) fn direct_exposure_entry(exe: &Path) -> Value {
    serde_json::json!({
        "command": exe.to_string_lossy(),
        "args": [MCP_ARG],
        "exposure": "direct",
    })
}

pub(crate) fn eager_tools_entry(exe: &Path, tool_names: &[&str]) -> Value {
    let mut tools = Map::new();
    for name in tool_names {
        tools.insert((*name).to_owned(), serde_json::json!({ "eager": true }));
    }
    serde_json::json!({
        "command": exe.to_string_lossy(),
        "args": [MCP_ARG],
        "tools": Value::Object(tools),
    })
}

pub(crate) fn opencode_entry(exe: &Path) -> Value {
    serde_json::json!({
        "type": "local",
        "command": [exe.to_string_lossy(), MCP_ARG],
    })
}

pub(crate) fn resolve_opencode_path(default_file: &Path) -> PathBuf {
    let jsonc = default_file.with_extension("jsonc");
    if jsonc.exists() {
        jsonc
    } else {
        default_file.to_path_buf()
    }
}

pub(crate) fn install(
    file: &Path,
    exe: &Path,
    entry: Value,
    policy: DuplicatePolicy,
) -> Result<Outcome, io::Error> {
    let (root, mut servers) = read_servers(file)?;
    if servers.contains_key(SERVICE) && policy == DuplicatePolicy::Skip {
        return match skip_decision_for(&servers[SERVICE], exe) {
            SkipDecision::Keep => Ok(Outcome::Skipped),
            SkipDecision::CleanEnv => {
                let cleaned = servers.get_mut(SERVICE).and_then(clean_env);
                write_root(file, root, servers)?;
                match cleaned {
                    Some(()) => Ok(Outcome::EnvCleaned),
                    None => Err(invalid(file, "的 forge 条目或其 env 不是对象")),
                }
            }
        };
    }
    servers.insert(SERVICE.to_owned(), entry);
    write_root(file, root, servers)?;
    Ok(Outcome::Written)
}

fn skip_decision_for(existing: &Value, exe: &Path) -> SkipDecision {
    let command = existing.get("command").and_then(Value::as_str);
    let args = existing
        .get("args")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .map(|item| item.as_str())
                .collect::<Option<Vec<_>>>()
        });
    let has_legacy_env = existing
        .get("env")
        .and_then(Value::as_object)
        .is_some_and(|env| env.contains_key(ENV_FORGE_HOME));
    skip_decision(
        same_command_args(command, args.as_deref(), exe),
        has_legacy_env,
    )
}

fn clean_env(existing: &mut Value) -> Option<()> {
    clean_env_key(existing, "env")
}

fn clean_env_key(existing: &mut Value, env_key: &str) -> Option<()> {
    let obj = existing.as_object_mut()?;
    let env = obj.get_mut(env_key)?.as_object_mut()?;
    env.remove(ENV_FORGE_HOME);
    if env.is_empty() {
        obj.remove(env_key);
    }
    Some(())
}

pub(crate) fn install_opencode(
    file: &Path,
    exe: &Path,
    policy: DuplicatePolicy,
) -> Result<Outcome, io::Error> {
    let (root, mut servers) = read_opencode_servers(file)?;
    if servers.contains_key(SERVICE) && policy == DuplicatePolicy::Skip {
        return match opencode_skip_decision(&servers[SERVICE], exe) {
            SkipDecision::Keep => Ok(Outcome::Skipped),
            SkipDecision::CleanEnv => {
                let cleaned = servers
                    .get_mut(SERVICE)
                    .and_then(|entry| clean_env_key(entry, "environment"));
                write_root_with_key(file, root, OPENCODE_MCP_KEY, servers)?;
                match cleaned {
                    Some(()) => Ok(Outcome::EnvCleaned),
                    None => Err(invalid(file, "的 forge 条目或其 environment 不是对象")),
                }
            }
        };
    }
    servers.insert(SERVICE.to_owned(), opencode_entry(exe));
    write_root_with_key(file, root, OPENCODE_MCP_KEY, servers)?;
    Ok(Outcome::Written)
}

fn opencode_skip_decision(existing: &Value, exe: &Path) -> SkipDecision {
    let exe_str = exe.to_string_lossy();
    let command_matches = existing
        .get("command")
        .and_then(Value::as_array)
        .and_then(|items| items.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
        .is_some_and(|cmd| cmd == [exe_str.as_ref(), MCP_ARG]);
    let has_legacy_env = existing
        .get("environment")
        .and_then(Value::as_object)
        .is_some_and(|env| env.contains_key(ENV_FORGE_HOME));
    skip_decision(command_matches, has_legacy_env)
}

pub(crate) fn uninstall_opencode(file: &Path) -> Result<Outcome, io::Error> {
    let (root, mut servers) = read_opencode_servers(file)?;
    if servers.remove(SERVICE).is_none() {
        return Ok(Outcome::Absent);
    }
    write_root_with_key(file, root, OPENCODE_MCP_KEY, servers)?;
    Ok(Outcome::Removed)
}

pub(crate) fn uninstall(file: &Path) -> Result<Outcome, io::Error> {
    let (root, mut servers) = read_servers(file)?;
    if servers.remove(SERVICE).is_none() {
        return Ok(Outcome::Absent);
    }
    write_root(file, root, servers)?;
    Ok(Outcome::Removed)
}

fn invalid(file: &Path, message: &str) -> io::Error {
    let name = match file.file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => String::new(),
    };
    io::Error::new(io::ErrorKind::InvalidData, format!("{name} {message}"))
}

/// 条目文本：与 `write_root` 的整文序列化同口径（pretty + 尾换行）。
#[expect(clippy::expect_used, reason = "Value 的键恒为字符串，序列化不可能失败")]
pub(crate) fn entry_text(entry: &Value) -> String {
    let mut text = serde_json::to_string_pretty(entry).expect("Value 序列化不会失败");
    text.push('\n');
    text
}

pub(crate) fn read_servers(file: &Path) -> Result<(Value, Map<String, Value>), io::Error> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    if text.trim().is_empty() {
        return Ok((Value::Object(Map::new()), Map::new()));
    }
    let root: Value =
        serde_json::from_str(&text).map_err(|e| invalid(file, &format!("JSON 解析失败：{e}")))?;
    let object = root
        .as_object()
        .ok_or_else(|| invalid(file, "顶层不是 JSON 对象"))?;
    let servers = match object.get(SERVERS_KEY) {
        None | Some(Value::Null) => Map::new(),
        Some(value) => value
            .as_object()
            .ok_or_else(|| invalid(file, "的 mcpServers 不是对象"))?
            .clone(),
    };
    Ok((root, servers))
}

pub(crate) fn read_opencode_servers(file: &Path) -> Result<(Value, Map<String, Value>), io::Error> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    if text.trim().is_empty() {
        return Ok((Value::Object(Map::new()), Map::new()));
    }
    let stripped = strip_jsonc(&text).map_err(|e| invalid(file, &e.to_string()))?;
    if stripped.trim().is_empty() {
        return Ok((Value::Object(Map::new()), Map::new()));
    }
    let root: Value = serde_json::from_str(&stripped)
        .map_err(|e| invalid(file, &format!("JSON 解析失败：{e}")))?;
    let object = root
        .as_object()
        .ok_or_else(|| invalid(file, "顶层不是 JSON 对象"))?;
    let servers = match object.get(OPENCODE_MCP_KEY) {
        None | Some(Value::Null) => Map::new(),
        Some(value) => value
            .as_object()
            .ok_or_else(|| invalid(file, "的 mcp 不是对象"))?
            .clone(),
    };
    Ok((root, servers))
}

pub(crate) fn strip_jsonc(input: &str) -> Result<String, io::Error> {
    let without_comments = strip_jsonc_comments(input)?;
    Ok(strip_trailing_commas(&without_comments))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CommentState {
    Normal,
    InString,
    InStringEscape,
    LineComment,
    BlockComment,
}

fn strip_jsonc_comments(input: &str) -> Result<String, io::Error> {
    let mut out = String::with_capacity(input.len());
    let mut state = CommentState::Normal;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match state {
            CommentState::Normal => match ch {
                '"' => {
                    out.push(ch);
                    state = CommentState::InString;
                }
                '/' if chars.peek() == Some(&'/') => {
                    chars.next();
                    state = CommentState::LineComment;
                }
                '/' if chars.peek() == Some(&'*') => {
                    chars.next();
                    state = CommentState::BlockComment;
                }
                _ => out.push(ch),
            },
            CommentState::InString => match ch {
                '\\' => {
                    out.push(ch);
                    state = CommentState::InStringEscape;
                }
                '"' => {
                    out.push(ch);
                    state = CommentState::Normal;
                }
                _ => out.push(ch),
            },
            CommentState::InStringEscape => {
                out.push(ch);
                state = CommentState::InString;
            }
            CommentState::LineComment => {
                if ch == '\n' {
                    out.push('\n');
                    state = CommentState::Normal;
                }
            }
            CommentState::BlockComment => match ch {
                '*' if chars.peek() == Some(&'/') => {
                    chars.next();
                    state = CommentState::Normal;
                }
                '\n' => out.push('\n'),
                _ => {}
            },
        }
    }
    if state == CommentState::BlockComment {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "JSONC 存在未闭合的块注释",
        ));
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CommaState {
    Normal,
    InString,
    InStringEscape,
}

fn strip_trailing_commas(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut state = CommaState::Normal;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match state {
            CommaState::Normal => match ch {
                '"' => {
                    out.push(ch);
                    state = CommaState::InString;
                }
                ',' => {
                    let next_non_ws = chars.clone().find(|c| !c.is_whitespace());
                    if !matches!(next_non_ws, Some('}' | ']')) {
                        out.push(ch);
                    }
                }
                _ => out.push(ch),
            },
            CommaState::InString => match ch {
                '\\' => {
                    out.push(ch);
                    state = CommaState::InStringEscape;
                }
                '"' => {
                    out.push(ch);
                    state = CommaState::Normal;
                }
                _ => out.push(ch),
            },
            CommaState::InStringEscape => {
                out.push(ch);
                state = CommaState::InString;
            }
        }
    }
    out
}

fn write_root(file: &Path, root: Value, servers: Map<String, Value>) -> Result<(), io::Error> {
    write_root_with_key(file, root, SERVERS_KEY, servers)
}

fn write_root_with_key(
    file: &Path,
    mut root: Value,
    key: &str,
    servers: Map<String, Value>,
) -> Result<(), io::Error> {
    let object = root
        .as_object_mut()
        .ok_or_else(|| invalid(file, "顶层不是 JSON 对象"))?;
    object.insert(key.to_owned(), Value::Object(servers));
    let mut text = serde_json::to_string_pretty(&root)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    text.push('\n');
    write_atomic(file, &text)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;
    use tempfile::tempdir;

    use super::*;

    const TEST_TOOLS: &[&str] = &["search_docs", "read_file"];

    fn exe() -> PathBuf {
        std::env::temp_dir().join("forge.exe")
    }

    #[test]
    fn eager_tools_entry_command_is_exe_absolute_path() {
        assert_eq!(
            eager_tools_entry(&exe(), TEST_TOOLS)["command"],
            Value::String(exe().to_string_lossy().into_owned())
        );
    }

    #[test]
    fn entries_omit_hardcoded_env_forge_home() {
        assert_eq!(service_entry(&exe()).get("env"), None);
        assert_eq!(direct_exposure_entry(&exe()).get("env"), None);
        assert_eq!(eager_tools_entry(&exe(), TEST_TOOLS).get("env"), None);
    }

    #[test]
    fn direct_exposure_entry_sets_exposure_direct_without_env() {
        let entry = direct_exposure_entry(&exe());
        assert_eq!(
            entry["command"],
            Value::String(exe().to_string_lossy().into_owned())
        );
        assert_eq!(entry["args"], json!([MCP_ARG]));
        assert_eq!(entry["exposure"], json!("direct"));
        assert_eq!(entry.get("env"), None);
    }

    #[test]
    fn direct_exposure_overwrite_preserves_third_party_servers_and_top_level_keys() {
        let home = tempdir().expect("临时 HOME");
        let file = home.path().join(".pi").join("agent").join("mcp.json");
        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
        fs::write(
            &file,
            r#"{
  "theme": "dark",
  "mcpServers": {
    "forge": { "command": "old-forge", "args": ["mcp"], "env": { "FORGE_HOME": "/old" } },
    "other": { "command": "npx", "args": ["-y", "other-mcp"] }
  }
}
"#,
        )
        .expect("种入既有配置");

        let outcome = install(
            &file,
            &exe(),
            direct_exposure_entry(&exe()),
            DuplicatePolicy::Overwrite,
        )
        .expect("覆盖安装应成功");
        assert_eq!(outcome, Outcome::Written);

        let root: Value =
            serde_json::from_str(&fs::read_to_string(&file).expect("读取")).expect("JSON");
        assert_eq!(root["theme"], json!("dark"));
        assert_eq!(
            root["mcpServers"]["forge"],
            json!({
                "command": exe().to_string_lossy(),
                "args": [MCP_ARG],
                "exposure": "direct",
            })
        );
        assert_eq!(
            root["mcpServers"]["other"],
            json!({ "command": "npx", "args": ["-y", "other-mcp"] })
        );
    }

    #[test]
    fn eager_tools_entry_args_is_mcp() {
        assert_eq!(
            eager_tools_entry(&exe(), TEST_TOOLS)["args"],
            json!([MCP_ARG])
        );
    }

    #[test]
    fn eager_tools_entry_tools_cover_injected_names_with_eager_true() {
        let entry = eager_tools_entry(&exe(), TEST_TOOLS);
        let tools = entry["tools"].as_object().expect("tools 应为 JSON 对象");
        assert_eq!(tools.len(), TEST_TOOLS.len());
        for name in TEST_TOOLS {
            assert_eq!(
                tools.get(*name).and_then(|v| v.get("eager")),
                Some(&Value::Bool(true)),
                "工具 {name} 应有一条 eager 为 true"
            );
        }
    }

    #[test]
    fn install_writes_forge_entry_into_given_file() {
        let home = tempdir().expect("临时 HOME");
        let file = home
            .path()
            .join(".gemini")
            .join("config")
            .join("mcp_config.json");
        let outcome = install(
            &file,
            &exe(),
            eager_tools_entry(&exe(), TEST_TOOLS),
            DuplicatePolicy::Overwrite,
        )
        .expect("安装应成功");
        assert_eq!(outcome, Outcome::Written);
        let text = fs::read_to_string(&file).expect("落点文件应存在");
        let root: Value = serde_json::from_str(&text).expect("应为合法 JSON");
        let forge = &root["mcpServers"][SERVICE];
        assert_eq!(forge["args"], json!([MCP_ARG]));
        assert_eq!(forge.get("env"), None);
        assert_eq!(
            forge["tools"].as_object().expect("tools").len(),
            TEST_TOOLS.len()
        );
    }

    #[test]
    fn install_keeps_other_entries_and_top_level_keys() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("mcp_config.json");
        fs::write(
            &file,
            r#"{
  "mcpServers": {
    "other": { "command": "node", "args": ["server.js"] }
  },
  "extraTopLevel": true
}
"#,
        )
        .expect("种入既有配置");
        install(&file, &exe(), service_entry(&exe()), DuplicatePolicy::Skip).expect("安装应成功");
        let root: Value =
            serde_json::from_str(&fs::read_to_string(&file).expect("读取")).expect("JSON");
        let servers = root["mcpServers"].as_object().expect("mcpServers");
        assert_eq!(servers.len(), 2, "只新增 forge，其余条目不动");
        assert_eq!(servers["other"]["command"], "node");
        assert_eq!(root["extraTopLevel"], Value::Bool(true));
    }

    #[test]
    fn skip_policy_leaves_existing_forge_entry_untouched() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("mcp_config.json");
        let before = r#"{
  "mcpServers": {
    "forge": { "command": "custom-forge", "args": ["mcp"] }
  }
}
"#;
        fs::write(&file, before).expect("种入既有配置");
        let outcome = install(&file, &exe(), service_entry(&exe()), DuplicatePolicy::Skip)
            .expect("安装应返回跳过");
        assert_eq!(outcome, Outcome::Skipped);
        assert_eq!(
            fs::read_to_string(&file).expect("读取"),
            before,
            "跳过时文件零变化"
        );
    }

    #[test]
    fn overwrite_policy_replaces_existing_forge_entry() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("mcp_config.json");
        fs::write(
            &file,
            r#"{
  "mcpServers": {
    "forge": { "command": "stale-forge", "args": ["mcp"] },
    "other": { "command": "node", "args": ["server.js"] }
  }
}
"#,
        )
        .expect("种入既有配置");
        let outcome = install(
            &file,
            &exe(),
            eager_tools_entry(&exe(), TEST_TOOLS),
            DuplicatePolicy::Overwrite,
        )
        .expect("安装应成功");
        assert_eq!(outcome, Outcome::Written, "重复安装应覆盖而非跳过");
        let root: Value =
            serde_json::from_str(&fs::read_to_string(&file).expect("读取")).expect("JSON");
        let servers = root["mcpServers"].as_object().expect("mcpServers");
        assert_eq!(servers.len(), 2, "覆盖 forge 之外其余条目不动");
        assert_eq!(
            servers[SERVICE]["command"],
            exe().to_string_lossy().into_owned()
        );
        let tools = servers[SERVICE].get("tools").expect("覆盖后条目应带 tools");
        let expected: Map<String, Value> = TEST_TOOLS
            .iter()
            .map(|name| ((*name).to_owned(), json!({ "eager": true })))
            .collect();
        assert_eq!(
            tools,
            &Value::Object(expected),
            "覆盖后条目应带 tools.eager"
        );
    }

    #[test]
    fn empty_file_is_treated_as_empty_object() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("mcp_config.json");
        fs::write(&file, "").expect("种入空文件");
        install(&file, &exe(), service_entry(&exe()), DuplicatePolicy::Skip).expect("安装应成功");
        let root: Value =
            serde_json::from_str(&fs::read_to_string(&file).expect("读取")).expect("JSON");
        assert_eq!(
            root["mcpServers"][SERVICE]["command"],
            exe().to_string_lossy().into_owned()
        );
    }

    #[test]
    fn whitespace_only_file_is_treated_as_empty_object() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("mcp_config.json");
        fs::write(&file, "  \r\n\t ").expect("种入纯空白文件");
        install(
            &file,
            &exe(),
            eager_tools_entry(&exe(), TEST_TOOLS),
            DuplicatePolicy::Overwrite,
        )
        .expect("安装应成功");
        let root: Value =
            serde_json::from_str(&fs::read_to_string(&file).expect("读取")).expect("JSON");
        assert_eq!(
            root["mcpServers"][SERVICE]["tools"]
                .as_object()
                .expect("tools")
                .len(),
            TEST_TOOLS.len()
        );
    }

    #[test]
    fn nonempty_invalid_json_errors_without_writing() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("mcp_config.json");
        let before = "{ not json";
        fs::write(&file, before).expect("种入非法 JSON");
        let outcome = install(&file, &exe(), service_entry(&exe()), DuplicatePolicy::Skip);
        match outcome {
            Ok(_) => panic!("非空非法 JSON 应报错"),
            Err(e) => assert_eq!(e.kind(), io::ErrorKind::InvalidData, "{e}"),
        }
        assert_eq!(
            fs::read_to_string(&file).expect("读取"),
            before,
            "报错时零写入"
        );
    }

    #[test]
    fn nonempty_non_object_root_errors_without_writing() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("mcp_config.json");
        fs::write(&file, "[1, 2]\n").expect("种入非对象 JSON");
        match install(&file, &exe(), service_entry(&exe()), DuplicatePolicy::Skip) {
            Ok(_) => panic!("顶层非对象应报错"),
            Err(e) => assert!(
                e.to_string().contains("顶层不是 JSON 对象"),
                "错误应指明原因：{e}"
            ),
        }
        assert_eq!(fs::read_to_string(&file).expect("读取"), "[1, 2]\n");
    }

    #[test]
    fn uninstall_removes_forge_and_keeps_others() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("mcp_config.json");
        fs::write(
            &file,
            r#"{
  "mcpServers": {
    "forge": { "command": "x", "args": ["mcp"] },
    "other": { "command": "node", "args": ["server.js"] }
  }
}
"#,
        )
        .expect("种入既有配置");
        assert_eq!(uninstall(&file).expect("卸载应成功"), Outcome::Removed);
        let root: Value =
            serde_json::from_str(&fs::read_to_string(&file).expect("读取")).expect("JSON");
        let servers = root["mcpServers"].as_object().expect("mcpServers");
        assert_eq!(servers.len(), 1);
        assert_eq!(servers["other"]["command"], "node");
        assert_eq!(uninstall(&file).expect("二次卸载"), Outcome::Absent);
    }

    #[test]
    fn missing_file_uninstall_reports_absent() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("absent").join("mcp_config.json");
        assert_eq!(uninstall(&file).expect("卸载应成功"), Outcome::Absent);
        assert!(!file.exists(), "无条目时不应落文件");
    }

    #[test]
    fn project_install_skips_when_forge_entry_exists() {
        let project = tempdir().expect("临时项目");
        let before = r#"{
  "mcpServers": {
    "forge": { "command": "custom-forge", "args": ["mcp"] }
  }
}
"#;
        fs::write(project.path().join(".mcp.json"), before).expect("种入既有条目");

        let exe_path = std::env::current_exe().expect("测试进程应有可执行路径");
        let outcome = install(
            &project.path().join(".mcp.json"),
            &exe_path,
            service_entry(&exe_path),
            DuplicatePolicy::Skip,
        )
        .expect("安装应返回跳过");
        assert_eq!(outcome, Outcome::Skipped, "已有同名条目应跳过");
        assert_eq!(
            fs::read_to_string(project.path().join(".mcp.json")).expect("读取"),
            before,
            "跳过时文件零变化"
        );
    }

    #[test]
    fn project_uninstall_removes_forge_and_keeps_others() {
        let project = tempdir().expect("临时项目");
        fs::write(
            project.path().join(".mcp.json"),
            r#"{
  "mcpServers": {
    "forge": { "command": "x", "args": ["mcp"] },
    "other": { "command": "node", "args": ["server.js"] }
  }
}
"#,
        )
        .expect("种入既有配置");

        let outcome = uninstall(&project.path().join(".mcp.json")).expect("卸载应成功");
        assert_eq!(outcome, Outcome::Removed);
        let servers = serde_json::from_str::<Value>(
            &fs::read_to_string(project.path().join(".mcp.json")).expect("读取"),
        )
        .expect("应为合法 JSON")["mcpServers"]
            .as_object()
            .expect("mcpServers 应为对象")
            .to_owned();
        assert!(!servers.contains_key("forge"), "forge 键应被移除");
        assert_eq!(servers.len(), 1, "其余条目不动");
        assert_eq!(
            servers.get("other").expect("other 条目应在")["command"],
            Value::String("node".to_owned())
        );

        let absent = uninstall(&project.path().join(".mcp.json")).expect("二次卸载应成功");
        assert_eq!(absent, Outcome::Absent, "二次卸载无事可做");
    }

    mod wiring {
        use tempfile::tempdir;

        use super::super::super::InstallRequest;
        use super::super::super::run;
        use super::super::{MCP_ARG, SERVICE};
        use crate::Agent;
        use crate::layout::Scope;
        use forge_infra::ports::{CommandRunner, RunError, RunOutput};
        use serde_json::json;
        use std::path::Path;

        const TEST_TOOLS: &[&str] = &["search_docs", "read_file"];

        struct RefuseRunner;

        impl CommandRunner for RefuseRunner {
            fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
                Err(RunError {
                    message: "Antigravity 安装不得调用命令执行器".to_owned(),
                    timed_out: false,
                })
            }
        }

        fn agy_request<'a>(
            scope: Scope,
            uninstall: bool,
            home: &'a Path,
            project: &'a Path,
            exe: &'a Path,
        ) -> InstallRequest<'a> {
            InstallRequest {
                scope,
                uninstall,
                forge_home: home,
                home_root: home,
                project_root: project,
                exe,
                runner: &RefuseRunner,
                claude_command: None,
                now_utc: chrono::Utc::now(),
                eager_tool_names: TEST_TOOLS,
                duplicate_override: None,
                custom_skills: &[],
                custom_experts: &[],
            }
        }

        fn current_exe_text() -> String {
            std::env::current_exe()
                .expect("测试进程应有可执行路径")
                .to_string_lossy()
                .into_owned()
        }

        fn read_forge(file: &Path) -> serde_json::Value {
            let text = std::fs::read_to_string(file).expect("落点文件应存在");
            serde_json::from_str::<serde_json::Value>(&text).expect("应为合法 JSON")["mcpServers"]
                ["forge"]
                .clone()
        }

        #[test]
        fn agy_user_install_writes_home_mcp_config_with_eager_tools() {
            let home = tempdir().expect("临时 HOME");
            let project = tempdir().expect("临时项目");
            let exe = std::env::current_exe().expect("测试进程应有可执行路径");
            run(
                Agent::Antigravity,
                &agy_request(Scope::User, false, home.path(), project.path(), &exe),
                &mut |_, _| {},
            )
            .expect("安装应成功");
            let file = home
                .path()
                .join(".gemini")
                .join("config")
                .join("mcp_config.json");
            let forge = read_forge(&file);
            assert_eq!(forge["command"], current_exe_text());
            assert_eq!(forge["args"], json!([MCP_ARG]));
            assert_eq!(
                forge["tools"].as_object().expect("tools").len(),
                TEST_TOOLS.len()
            );
            assert!(
                !project.path().join(".mcp.json").exists(),
                "Antigravity 用户级安装不写项目 .mcp.json"
            );
        }

        #[test]
        fn agy_project_install_writes_agents_mcp_config() {
            let home = tempdir().expect("临时 HOME");
            let project = tempdir().expect("临时项目");
            let exe = std::env::current_exe().expect("测试进程应有可执行路径");
            run(
                Agent::Antigravity,
                &agy_request(Scope::Project, false, home.path(), project.path(), &exe),
                &mut |_, _| {},
            )
            .expect("安装应成功");
            let file = project.path().join(".agents").join("mcp_config.json");
            assert_eq!(
                read_forge(&file)["tools"].as_object().expect("tools").len(),
                TEST_TOOLS.len()
            );
        }

        #[test]
        fn agy_repeated_install_overwrites_forge_key() {
            let home = tempdir().expect("临时 HOME");
            let project = tempdir().expect("临时项目");
            let exe = std::env::current_exe().expect("测试进程应有可执行路径");
            let file = home
                .path()
                .join(".gemini")
                .join("config")
                .join("mcp_config.json");
            std::fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
            std::fs::write(
                &file,
                r#"{
  "mcpServers": {
    "forge": { "command": "stale-forge", "args": ["mcp"] },
    "other": { "command": "node", "args": ["server.js"] }
  }
}
"#,
            )
            .expect("种入陈旧条目");
            run(
                Agent::Antigravity,
                &agy_request(Scope::User, false, home.path(), project.path(), &exe),
                &mut |_, _| {},
            )
            .expect("重复安装应成功");
            let forge = read_forge(&file);
            assert_eq!(
                forge["command"],
                current_exe_text(),
                "已有 forge 键时重复安装应覆盖"
            );
            let text = std::fs::read_to_string(&file).expect("读取");
            let root: serde_json::Value = serde_json::from_str(&text).expect("JSON");
            assert_eq!(
                root["mcpServers"].as_object().expect("mcpServers").len(),
                2,
                "覆盖 forge 之外其余条目不动"
            );
        }

        #[test]
        fn agy_uninstall_removes_forge_key_keeps_others() {
            let home = tempdir().expect("临时 HOME");
            let project = tempdir().expect("临时项目");
            let exe = std::env::current_exe().expect("测试进程应有可执行路径");
            let file = home
                .path()
                .join(".gemini")
                .join("config")
                .join("mcp_config.json");
            std::fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
            std::fs::write(
                &file,
                r#"{
  "mcpServers": {
    "forge": { "command": "x", "args": ["mcp"] },
    "other": { "command": "node", "args": ["server.js"] }
  }
}
"#,
            )
            .expect("种入既有配置");
            run(
                Agent::Antigravity,
                &agy_request(Scope::User, true, home.path(), project.path(), &exe),
                &mut |_, _| {},
            )
            .expect("卸载应成功");
            let root: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&file).expect("读取")).expect("JSON");
            let servers = root["mcpServers"].as_object().expect("mcpServers");
            assert!(!servers.contains_key(SERVICE), "forge 键应被移除");
            assert_eq!(servers.len(), 1, "其余条目不动");
        }
    }

    #[test]
    fn opencode_entry_uses_local_type_and_command_array_without_env() {
        let entry = opencode_entry(&exe());
        assert_eq!(entry["type"], json!("local"));
        assert_eq!(entry["command"], json!([exe().to_string_lossy(), MCP_ARG]));
        assert_eq!(entry.get("environment"), None);
        assert_eq!(entry.get("env"), None);
    }

    #[test]
    fn resolve_opencode_path_prefers_existing_jsonc() {
        let dir = tempdir().expect("临时目录");
        let default_file = dir.path().join("opencode.json");
        assert_eq!(resolve_opencode_path(&default_file), default_file);

        let jsonc_file = dir.path().join("opencode.jsonc");
        fs::write(&jsonc_file, "{}").expect("写入 jsonc");
        assert_eq!(resolve_opencode_path(&default_file), jsonc_file);
    }

    #[test]
    fn strip_jsonc_handles_comments_trailing_commas_and_preserves_strings() {
        let input = r#"{
  // line comment
  "provider": {
    "openai": {
      "baseURL": "https://api.example.com/v1/*keep*/", // inline comment
      "note": "escaped \"quote\" // stay, }",
    },
  },
  /* multi-line
     block comment */
  "mcp": {
    "other": {
      "type": "remote",
      "url": "https://mcp.example.com/sse",
    },
  },
}"#;
        let stripped = strip_jsonc(input).expect("合法 JSONC 应剥离成功");
        let parsed: Value = serde_json::from_str(&stripped).expect("剥离后应为合法 JSON");
        assert_eq!(
            parsed["provider"]["openai"]["baseURL"],
            json!("https://api.example.com/v1/*keep*/")
        );
        assert_eq!(
            parsed["provider"]["openai"]["note"],
            json!("escaped \"quote\" // stay, }")
        );
        assert_eq!(
            parsed["mcp"]["other"]["url"],
            json!("https://mcp.example.com/sse")
        );
    }

    #[test]
    fn strip_jsonc_rejects_unterminated_block_comment() {
        let err =
            strip_jsonc(r#"{ "mcp": {} /* unclosed"#).expect_err("未闭合块注释应 fail-closed");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn opencode_install_and_uninstall_preserve_provider_and_third_party_mcp() {
        let dir = tempdir().expect("临时目录");
        let default_file = dir.path().join("opencode.json");
        let jsonc_file = dir.path().join("opencode.jsonc");
        fs::write(
            &jsonc_file,
            r#"{
  // user config
  "provider": { "anthropic": { "url": "https://api.anthropic.com" } },
  "mcp": {
    "forge": {
      "type": "local",
      "command": ["old-forge", "mcp"],
      "environment": { "FORGE_HOME": "/old" }
    },
    "context7": {
      "type": "remote",
      "url": "https://mcp.context7.com/mcp",
    },
  },
}"#,
        )
        .expect("写入初始 jsonc");

        let target = resolve_opencode_path(&default_file);
        assert_eq!(target, jsonc_file);

        let outcome =
            install_opencode(&target, &exe(), DuplicatePolicy::Overwrite).expect("覆盖安装");
        assert_eq!(outcome, Outcome::Written);

        let (_, servers) = read_opencode_servers(&target).expect("读回");
        assert_eq!(servers[SERVICE], opencode_entry(&exe()));
        assert_eq!(
            servers["context7"]["url"],
            json!("https://mcp.context7.com/mcp")
        );

        let text = fs::read_to_string(&target).expect("读取文件");
        let root: Value = serde_json::from_str(&text).expect("合法 JSON");
        assert_eq!(
            root["provider"]["anthropic"]["url"],
            json!("https://api.anthropic.com")
        );

        let skipped =
            install_opencode(&target, &exe(), DuplicatePolicy::Skip).expect("Skip 应跳过");
        assert_eq!(skipped, Outcome::Skipped);

        let uninstall_outcome = uninstall_opencode(&target).expect("卸载");
        assert_eq!(uninstall_outcome, Outcome::Removed);

        let (_, after_uninstall) = read_opencode_servers(&target).expect("卸载后读回");
        assert!(!after_uninstall.contains_key(SERVICE));
        assert!(after_uninstall.contains_key("context7"));
        let root_after: Value =
            serde_json::from_str(&fs::read_to_string(&target).expect("读取")).expect("JSON");
        assert_eq!(
            root_after["provider"]["anthropic"]["url"],
            json!("https://api.anthropic.com")
        );

        let absent = uninstall_opencode(&target).expect("重复卸载应为 Absent");
        assert_eq!(absent, Outcome::Absent);
    }

    #[test]
    fn opencode_skip_cleans_legacy_environment_forge_home() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("opencode.json");
        fs::write(
            &file,
            serde_json::to_string_pretty(&json!({
                "mcp": {
                    "forge": {
                        "type": "local",
                        "command": [exe().to_string_lossy(), MCP_ARG],
                        "environment": { "FORGE_HOME": "/legacy" }
                    }
                }
            }))
            .expect("序列化"),
        )
        .expect("写入");

        let outcome = install_opencode(&file, &exe(), DuplicatePolicy::Skip)
            .expect("Skip 命中残留应清理 environment");
        assert_eq!(outcome, Outcome::EnvCleaned);

        let (_, servers) = read_opencode_servers(&file).expect("读回");
        assert_eq!(servers[SERVICE].get("environment"), None);
    }
}
