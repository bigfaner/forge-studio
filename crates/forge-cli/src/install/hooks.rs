//! 宿主 hook 配置的写入与摘除：Claude Code 写 settings.json 的 `hooks`，Codex 写
//! hooks.json 的 `hooks`，Antigravity 写 hooks.json 的 `forge-studio` 顶层键；
//! 条目带本应用标记，重复安装幂等，卸载按标记只摘自己的，其余内容不动。

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Map, Value};

use super::write_atomic;
use forge_agents::Agent;

const HOOKS_KEY: &str = "hooks";
const AGY_HOOK_NAME: &str = "forge-studio";
const TIMEOUT: u64 = 10;
const CLAUDE_PRE_TOOL_USE_MATCHER: &str = "mcp__forge__|^Agent$|^Task$";
const AGY_PRE_TOOL_USE_MATCHER: &str = "call_mcp_tool|mcp_forge_.*|invoke_subagent";
const CODEX_PRE_TOOL_USE_MATCHER: &str = "mcp__forge__.*";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Written,
    Removed,
    Absent,
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Outcome::Written => write!(f, "hook 配置已写入"),
            Outcome::Removed => write!(f, "hook 配置已移除"),
            Outcome::Absent => write!(f, "无本应用 hook 条目，无需处理"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Entry {
    event: &'static str,
    matcher: Option<&'static str>,
    cli: &'static str,
}

fn entries(agent: Agent) -> Vec<Entry> {
    match agent {
        Agent::ClaudeCode => vec![
            Entry {
                event: "PreToolUse",
                matcher: Some(CLAUDE_PRE_TOOL_USE_MATCHER),
                cli: "pre-tool-use",
            },
            Entry {
                event: "SubagentStart",
                matcher: None,
                cli: "worker-start",
            },
            Entry {
                event: "SubagentStop",
                matcher: None,
                cli: "worker-stop",
            },
            Entry {
                event: "Stop",
                matcher: None,
                cli: "stop",
            },
        ],
        // Antigravity 没有子代理结束事件（裁决 45）：worker-stop 不挂载。
        Agent::Antigravity => vec![
            Entry {
                event: "PreToolUse",
                matcher: Some(AGY_PRE_TOOL_USE_MATCHER),
                cli: "pre-tool-use",
            },
            Entry {
                event: "SessionStart",
                matcher: None,
                cli: "worker-start",
            },
            Entry {
                event: "Stop",
                matcher: None,
                cli: "stop",
            },
        ],
        Agent::Codex => vec![
            Entry {
                event: "PreToolUse",
                matcher: Some(CODEX_PRE_TOOL_USE_MATCHER),
                cli: "pre-tool-use",
            },
            Entry {
                event: "SubagentStart",
                matcher: None,
                cli: "worker-start",
            },
            Entry {
                event: "SubagentStop",
                matcher: None,
                cli: "worker-stop",
            },
            Entry {
                event: "Stop",
                matcher: None,
                cli: "stop",
            },
        ],
    }
}

fn agent_flag(agent: Agent) -> &'static str {
    agent.definition().identity.cli_name
}

fn command(exe: &Path, entry: &Entry, agent: Agent) -> String {
    format!(
        "\"{}\" hook {} --agent {}",
        exe.display(),
        entry.cli,
        agent_flag(agent)
    )
}

fn handler(command_text: &str) -> Value {
    serde_json::json!({
        "type": "command",
        "command": command_text,
        "timeout": TIMEOUT,
    })
}

pub(crate) fn validate(agent: Agent, file: &Path) -> Result<(), io::Error> {
    let root = read_object(file)?;
    if matches!(agent, Agent::ClaudeCode | Agent::Codex)
        && let Some(hooks_val) = root.get(HOOKS_KEY)
    {
        let hooks = hooks_val
            .as_object()
            .ok_or_else(|| invalid(file, "的 hooks 不是对象"))?;
        for entry in entries(agent) {
            if let Some(event_val) = hooks.get(entry.event)
                && !event_val.is_array()
            {
                return Err(invalid(file, &format!("的 hooks.{} 不是数组", entry.event)));
            }
        }
    }
    Ok(())
}

pub(crate) fn install(agent: Agent, file: &Path, exe: &Path) -> Result<Outcome, io::Error> {
    match agent {
        Agent::ClaudeCode | Agent::Codex => hooks_key_install(agent, file, exe),
        Agent::Antigravity => antigravity_install(file, exe),
    }
}

pub(crate) fn uninstall(agent: Agent, file: &Path) -> Result<Outcome, io::Error> {
    match agent {
        Agent::ClaudeCode | Agent::Codex => hooks_key_uninstall(agent, file),
        Agent::Antigravity => antigravity_uninstall(file),
    }
}

fn marker(entry: &Entry, agent: Agent) -> String {
    format!("hook {} --agent {}", entry.cli, agent_flag(agent))
}

fn is_our_group(group: &Value, entry: &Entry, agent: Agent) -> bool {
    let needle = marker(entry, agent);
    group
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|handlers| {
            handlers.iter().any(|h| {
                h.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| c.contains(&needle))
            })
        })
}

fn read_object(file: &Path) -> Result<Map<String, Value>, io::Error> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    let root: Value = serde_json::from_str(&text)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    root.as_object()
        .cloned()
        .ok_or_else(|| invalid(file, "顶层不是 JSON 对象"))
}

fn invalid(file: &Path, message: &str) -> io::Error {
    let name = file
        .file_name()
        .map_or_else(String::new, |n| format!("{} ", n.to_string_lossy()));
    io::Error::new(io::ErrorKind::InvalidData, format!("{name}{message}"))
}

fn write_root(file: &Path, root: Map<String, Value>) -> Result<(), io::Error> {
    let mut text = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    text.push('\n');
    write_atomic(file, &text)
}

fn hooks_key_install(agent: Agent, file: &Path, exe: &Path) -> Result<Outcome, io::Error> {
    let mut root = read_object(file)?;
    let mut hooks = match root.remove(HOOKS_KEY) {
        Some(value) => value
            .as_object()
            .cloned()
            .ok_or_else(|| invalid(file, "的 hooks 不是对象"))?,
        None => Map::new(),
    };
    for entry in entries(agent) {
        let mut groups = hooks
            .get(entry.event)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        groups.retain(|g| !is_our_group(g, &entry, agent));
        let mut group = Map::new();
        if let Some(matcher) = entry.matcher {
            group.insert("matcher".to_owned(), Value::String(matcher.to_owned()));
        }
        group.insert(
            "hooks".to_owned(),
            Value::Array(vec![handler(&command(exe, &entry, agent))]),
        );
        groups.push(Value::Object(group));
        hooks.insert(entry.event.to_owned(), Value::Array(groups));
    }
    root.insert(HOOKS_KEY.to_owned(), Value::Object(hooks));
    write_root(file, root)?;
    Ok(Outcome::Written)
}

fn hooks_key_uninstall(agent: Agent, file: &Path) -> Result<Outcome, io::Error> {
    let mut root = read_object(file)?;
    let Some(mut hooks) = root.remove(HOOKS_KEY).and_then(|v| v.as_object().cloned()) else {
        return Ok(Outcome::Absent);
    };
    let mut removed = false;
    for entry in entries(agent) {
        let Some(groups) = hooks.get_mut(entry.event).and_then(Value::as_array_mut) else {
            continue;
        };
        let before = groups.len();
        groups.retain(|g| !is_our_group(g, &entry, agent));
        if groups.len() != before {
            removed = true;
        }
        if groups.is_empty() {
            hooks.remove(entry.event);
        }
    }
    if !removed {
        return Ok(Outcome::Absent);
    }
    if agent == Agent::Codex || !hooks.is_empty() {
        root.insert(HOOKS_KEY.to_owned(), Value::Object(hooks));
    }
    write_root(file, root)?;
    Ok(Outcome::Removed)
}

fn antigravity_install(file: &Path, exe: &Path) -> Result<Outcome, io::Error> {
    let mut root = read_object(file)?;
    let mut events = Map::new();
    for entry in entries(Agent::Antigravity) {
        let handler = handler(&command(exe, &entry, Agent::Antigravity));
        let value = match entry.matcher {
            Some(matcher) => serde_json::json!([{
                "matcher": matcher,
                "hooks": [handler],
            }]),
            None => Value::Array(vec![handler]),
        };
        events.insert(entry.event.to_owned(), value);
    }
    root.insert(AGY_HOOK_NAME.to_owned(), Value::Object(events));
    write_root(file, root)?;
    Ok(Outcome::Written)
}

fn antigravity_uninstall(file: &Path) -> Result<Outcome, io::Error> {
    let mut root = read_object(file)?;
    if root.remove(AGY_HOOK_NAME).is_none() {
        return Ok(Outcome::Absent);
    }
    write_root(file, root)?;
    Ok(Outcome::Removed)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;
    use tempfile::tempdir;

    use super::*;

    fn exe() -> PathBuf {
        PathBuf::from("C:\\tools\\forge.exe")
    }

    fn claude_group_text(file: &Path, event: &str) -> Value {
        let text = fs::read_to_string(file).expect("落点文件应存在");
        let root: Value = serde_json::from_str(&text).expect("应为合法 JSON");
        root["hooks"][event].clone()
    }

    #[test]
    fn claude_entries_cover_four_events_with_pre_tool_use_matcher() {
        let all = entries(Agent::ClaudeCode);
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].event, "PreToolUse");
        assert_eq!(all[0].matcher, Some(CLAUDE_PRE_TOOL_USE_MATCHER));
        assert_eq!(all[0].cli, "pre-tool-use");
        assert_eq!(
            all[1],
            Entry {
                event: "SubagentStart",
                matcher: None,
                cli: "worker-start"
            }
        );
        assert_eq!(
            all[2],
            Entry {
                event: "SubagentStop",
                matcher: None,
                cli: "worker-stop"
            }
        );
        assert_eq!(
            all[3],
            Entry {
                event: "Stop",
                matcher: None,
                cli: "stop"
            }
        );
    }

    #[test]
    fn agy_entries_mount_three_events_without_worker_stop() {
        let all = entries(Agent::Antigravity);
        let clis: Vec<_> = all.iter().map(|e| e.cli).collect();
        assert_eq!(clis, ["pre-tool-use", "worker-start", "stop"]);
        assert!(
            !clis.contains(&"worker-stop"),
            "Antigravity 不挂 worker-stop"
        );
        assert_eq!(all[0].matcher, Some(AGY_PRE_TOOL_USE_MATCHER));
    }

    #[test]
    fn command_is_quoted_exe_absolute_path_with_agent_flag() {
        let entry = Entry {
            event: "Stop",
            matcher: None,
            cli: "stop",
        };
        assert_eq!(
            command(&exe(), &entry, Agent::ClaudeCode),
            "\"C:\\tools\\forge.exe\" hook stop --agent claude"
        );
    }

    #[test]
    fn claude_pre_tool_use_group_shape() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        hooks_key_install(Agent::ClaudeCode, &file, &exe()).expect("安装应成功");
        let group = claude_group_text(&file, "PreToolUse");
        let groups = group.as_array().expect("事件应为组数组");
        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0]["matcher"],
            Value::String(CLAUDE_PRE_TOOL_USE_MATCHER.to_owned())
        );
        let handlers = groups[0]["hooks"].as_array().expect("hooks 数组");
        assert_eq!(handlers.len(), 1);
        assert_eq!(handlers[0]["type"], "command");
        assert_eq!(handlers[0]["timeout"], json!(TIMEOUT));
        assert_eq!(
            handlers[0]["command"],
            Value::String("\"C:\\tools\\forge.exe\" hook pre-tool-use --agent claude".to_owned())
        );
    }

    #[test]
    fn claude_other_events_are_matcher_less_groups() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        hooks_key_install(Agent::ClaudeCode, &file, &exe()).expect("安装应成功");
        for event in ["SubagentStart", "SubagentStop", "Stop"] {
            let groups = claude_group_text(&file, event)
                .as_array()
                .cloned()
                .expect("事件应为组数组");
            assert_eq!(groups.len(), 1, "{event} 应恰有一组");
            assert!(groups[0].get("matcher").is_none(), "{event} 不应带 matcher");
            assert_eq!(
                groups[0]["hooks"][0]["command"],
                Value::String(format!(
                    "\"C:\\tools\\forge.exe\" hook {} --agent claude",
                    match event {
                        "SubagentStart" => "worker-start",
                        "SubagentStop" => "worker-stop",
                        _ => "stop",
                    }
                ))
            );
        }
    }

    #[test]
    fn agy_shapes_match_official_contract() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("hooks.json");
        antigravity_install(&file, &exe()).expect("安装应成功");
        let text = fs::read_to_string(&file).expect("落点文件应存在");
        let root: Value = serde_json::from_str(&text).expect("应为合法 JSON");
        let forge = &root[AGY_HOOK_NAME];
        assert!(forge.is_object(), "forge-studio 键应为事件映射");
        let pre = forge["PreToolUse"].as_array().expect("PreToolUse 应为数组");
        assert_eq!(pre.len(), 1);
        assert_eq!(
            pre[0]["matcher"],
            Value::String(AGY_PRE_TOOL_USE_MATCHER.to_owned())
        );
        assert_eq!(
            pre[0]["hooks"][0]["command"],
            Value::String("\"C:\\tools\\forge.exe\" hook pre-tool-use --agent agy".to_owned())
        );
        for (event, cli) in [("SessionStart", "worker-start"), ("Stop", "stop")] {
            let handlers = forge[event].as_array().expect("直接 handler 数组");
            assert_eq!(handlers.len(), 1, "{event} 应为直接 handler 数组");
            assert!(
                handlers[0].get("matcher").is_none(),
                "{event} 不应带 matcher"
            );
            assert_eq!(
                handlers[0]["command"],
                Value::String(format!("\"C:\\tools\\forge.exe\" hook {cli} --agent agy"))
            );
        }
        assert!(forge.get("SubagentStop").is_none(), "worker-stop 不挂载");
    }

    #[test]
    fn codex_entries_cover_four_events_with_mcp_only_matcher() {
        let all = entries(Agent::Codex);
        assert_eq!(all.len(), 4);
        assert_eq!(
            all[0],
            Entry {
                event: "PreToolUse",
                matcher: Some(CODEX_PRE_TOOL_USE_MATCHER),
                cli: "pre-tool-use",
            }
        );
        assert_eq!(
            all[1],
            Entry {
                event: "SubagentStart",
                matcher: None,
                cli: "worker-start",
            }
        );
        assert_eq!(
            all[2],
            Entry {
                event: "SubagentStop",
                matcher: None,
                cli: "worker-stop",
            }
        );
        assert_eq!(
            all[3],
            Entry {
                event: "Stop",
                matcher: None,
                cli: "stop",
            }
        );
    }

    #[test]
    fn validate_handles_missing_whitespace_and_rejects_malformed() {
        let dir = tempdir().expect("临时目录");
        let missing = dir.path().join("missing.json");
        validate(Agent::Codex, &missing).expect("不存在按空对象放行");

        let blank = dir.path().join("blank.json");
        fs::write(&blank, "  \n\t ").expect("写空白文件");
        validate(Agent::Codex, &blank).expect("空白按空对象放行");

        let broken = dir.path().join("broken.json");
        fs::write(&broken, "{broken").expect("写损坏 JSON");
        assert_eq!(
            validate(Agent::Codex, &broken).expect_err("应报错").kind(),
            io::ErrorKind::InvalidData
        );

        let not_obj = dir.path().join("array.json");
        fs::write(&not_obj, "[]").expect("写数组");
        assert_eq!(
            validate(Agent::Codex, &not_obj).expect_err("应报错").kind(),
            io::ErrorKind::InvalidData
        );

        let hooks_not_obj = dir.path().join("hooks_arr.json");
        fs::write(&hooks_not_obj, r#"{"hooks":[]}"#).expect("写非法 hooks");
        assert_eq!(
            validate(Agent::Codex, &hooks_not_obj)
                .expect_err("应报错")
                .kind(),
            io::ErrorKind::InvalidData
        );

        let event_not_arr = dir.path().join("event_obj.json");
        fs::write(&event_not_arr, r#"{"hooks":{"Stop":{}}}"#).expect("写非法 event");
        assert_eq!(
            validate(Agent::Codex, &event_not_arr)
                .expect_err("应报错")
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn codex_uninstall_empty_keeps_empty_hooks_object() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("hooks.json");
        assert_eq!(
            install(Agent::Codex, &file, &exe()).expect("安装"),
            Outcome::Written
        );
        assert_eq!(
            uninstall(Agent::Codex, &file).expect("卸载"),
            Outcome::Removed
        );
        let after: Value =
            serde_json::from_str(&fs::read_to_string(&file).expect("读文件")).expect("合法 JSON");
        assert_eq!(after, json!({ "hooks": {} }));
    }
}
