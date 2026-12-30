//! MCP 配置 JSON：只增改本服务的键，其余条目与顶层键保持不动。
//! 落点文件由 agent 应用落点表给出，本模块不出现具体路径字面量。

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Map, Value};

use crate::DuplicatePolicy;

use super::{ENV_FORGE_HOME, SkipDecision, same_command_args, skip_decision, write_atomic};

/// 本服务在 MCP 配置中的键名，对外经 crate 根 re-export 单源提供。
pub const SERVICE: &str = "forge";
const SERVERS_KEY: &str = "mcpServers";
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
    let obj = existing.as_object_mut()?;
    let env = obj.get_mut("env")?.as_object_mut()?;
    env.remove(ENV_FORGE_HOME);
    if env.is_empty() {
        obj.remove("env");
    }
    Some(())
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

fn write_root(file: &Path, mut root: Value, servers: Map<String, Value>) -> Result<(), io::Error> {
    let object = root
        .as_object_mut()
        .ok_or_else(|| invalid(file, "顶层不是 JSON 对象"))?;
    object.insert(SERVERS_KEY.to_owned(), Value::Object(servers));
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
}
