//! forge_agents::install 两个 MCP 读面的集成测试：tempdir 经 install::run 写入后读回，
//! 条目文本与文件内 forge 条目解析后相等；注册表形态不落盘，
//! 手工命令与 registry 的输出生成函数逐字一致，读面签名无命令执行器位（不发起外部命令的签名级证明）。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tempfile::TempDir;
use toml_edit::DocumentMut;

use forge_agents::{
    Agent, DuplicatePolicy, HintScope, McpFormat, Scope,
    install::{McpRegistered, McpRegisteredEntry, McpTarget, mcp_registered, mcp_registration},
};

mod common;
use common::{EAGER_TOOLS, drive};

fn mcp_file_of(agent: Agent, scope: Scope, root: &Path) -> PathBuf {
    let def = agent.definition();
    let layout = if scope == Scope::Project {
        def.install.project
    } else {
        def.install.user
    };
    layout
        .mcp_file
        .expect("文件形态的落点表应有 mcp_file 路径")
        .resolve(root)
}

fn hint_texts(agent: Agent, scope: Scope) -> Vec<&'static str> {
    agent
        .definition()
        .install
        .hints
        .iter()
        .filter(|(hint_scope, _)| *hint_scope == HintScope::Always || scope == Scope::Project)
        .map(|(_, text)| *text)
        .collect()
}

fn assert_common_file_registration(
    reg: &forge_agents::install::McpRegistration,
    agent: Agent,
    scope: Scope,
    root: &Path,
    format: McpFormat,
    duplicate: DuplicatePolicy,
) {
    let def = agent.definition();
    let layout = if scope == Scope::Project {
        def.install.project
    } else {
        def.install.user
    };
    assert_eq!(reg.format, format);
    assert_eq!(reg.target, McpTarget::File(mcp_file_of(agent, scope, root)));
    assert_eq!(reg.duplicate, layout.mcp.duplicate);
    assert_eq!(reg.duplicate, duplicate);
    assert_eq!(reg.manual, None, "文件形态不附手工命令");
    assert_eq!(reg.hints, hint_texts(agent, scope));
}

fn registered_entry(exe: &Path) -> McpRegistered {
    McpRegistered::Registered(entry_of(exe, None))
}

fn toml_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}
fn entry_of(exe: &Path, forge_home: Option<&Path>) -> McpRegisteredEntry {
    McpRegisteredEntry {
        command: Some(exe.to_string_lossy().into_owned()),
        forge_home: forge_home.map(|path| path.to_string_lossy().into_owned()),
    }
}

fn parse_json_entry_text(text: &str) -> Value {
    serde_json::from_str(text).expect("读面条目文本应为合法 JSON")
}

fn file_forge_entry(file: &Path) -> Value {
    let text = fs::read_to_string(file).expect("落点文件应存在");
    serde_json::from_str::<Value>(&text).expect("落点文件应为合法 JSON")["mcpServers"]["forge"]
        .clone()
}

#[test]
fn claude_project_json_entry_roundtrip() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let agent = Agent::ClaudeCode;
    let scope = Scope::Project;
    let root = project.path();
    let exe = home.path().join("bin").join("forge");
    drive(agent, scope, false, home.path(), root, &exe);

    let reg = mcp_registration(agent, scope, root, Some(&exe), home.path(), EAGER_TOOLS);
    assert_common_file_registration(
        &reg,
        agent,
        scope,
        root,
        McpFormat::JsonEntry,
        DuplicatePolicy::Skip,
    );
    let entry_text = reg.entry_text.expect("JsonEntry 形态应有条目文本");
    assert_eq!(
        parse_json_entry_text(&entry_text),
        file_forge_entry(&mcp_file_of(agent, scope, root)),
        "读面条目文本与文件内 forge 条目解析后相等"
    );
    assert_eq!(
        parse_json_entry_text(&entry_text).get("env"),
        None,
        "条目文本不硬编码 env.FORGE_HOME"
    );
    assert_eq!(
        mcp_registered(agent, scope, root, Some(&exe), home.path()).expect("读状态应成功"),
        registered_entry(&exe)
    );

    drive(agent, scope, true, home.path(), root, &exe);
    assert_eq!(
        mcp_registered(agent, scope, root, Some(&exe), root).expect("读状态应成功"),
        McpRegistered::Absent,
        "卸载后应为未登记"
    );
}

#[test]
fn antigravity_user_eager_roundtrip() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let agent = Agent::Antigravity;
    let scope = Scope::User;
    let root = home.path();
    let exe = home.path().join("bin").join("forge");
    drive(agent, scope, false, root, project.path(), &exe);

    let reg = mcp_registration(agent, scope, root, Some(&exe), root, EAGER_TOOLS);
    assert_common_file_registration(
        &reg,
        agent,
        scope,
        root,
        McpFormat::JsonEntryWithEagerTools,
        DuplicatePolicy::Overwrite,
    );
    let entry_text = reg.entry_text.expect("eager 形态应有条目文本");
    let tools: Value = EAGER_TOOLS
        .iter()
        .map(|name| (name.to_string(), json!({ "eager": true })))
        .collect();
    assert_eq!(
        parse_json_entry_text(&entry_text),
        json!({
            "command": exe.to_string_lossy(),
            "args": ["mcp"],
            "tools": tools,
        }),
        "读面条目文本应带 eager 工具清单且不硬编码 env.FORGE_HOME"
    );
    assert_eq!(
        parse_json_entry_text(&entry_text),
        file_forge_entry(&mcp_file_of(agent, scope, root))
    );
    assert_eq!(
        mcp_registered(agent, scope, root, Some(&exe), root).expect("读状态应成功"),
        registered_entry(&exe)
    );

    drive(agent, scope, true, root, project.path(), &exe);
    assert_eq!(
        mcp_registered(agent, scope, root, Some(&exe), root).expect("读状态应成功"),
        McpRegistered::Absent
    );
}

#[test]
fn codex_user_toml_roundtrip() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let agent = Agent::Codex;
    let scope = Scope::User;
    let root = home.path();
    let exe = home.path().join("bin").join("forge");
    drive(agent, scope, false, root, project.path(), &exe);

    let reg = mcp_registration(agent, scope, root, Some(&exe), root, EAGER_TOOLS);
    assert_common_file_registration(
        &reg,
        agent,
        scope,
        root,
        McpFormat::Toml,
        DuplicatePolicy::Overwrite,
    );
    let entry_text = reg.entry_text.expect("Toml 形态应有条目文本");
    let file = mcp_file_of(agent, scope, root);
    let file_doc: DocumentMut = fs::read_to_string(&file)
        .expect("config.toml 应存在")
        .parse()
        .expect("应为合法 TOML");
    let read_doc: DocumentMut = entry_text.parse().expect("读面表段文本应为合法 TOML");
    assert_eq!(
        file_doc["mcp_servers"]["forge"].to_string(),
        read_doc["mcp_servers"]["forge"].to_string(),
        "文件内 forge 表与读面表段解析后相等"
    );
    assert_eq!(
        mcp_registered(agent, scope, root, Some(&exe), root).expect("读状态应成功"),
        registered_entry(&exe)
    );

    drive(agent, scope, true, root, project.path(), &exe);
    assert_eq!(
        mcp_registered(agent, scope, root, Some(&exe), root).expect("读状态应成功"),
        McpRegistered::Absent
    );
}

#[test]
fn claude_user_registry_form_is_described_without_disk_or_commands() {
    let home = TempDir::new().expect("临时 HOME");
    let agent = Agent::ClaudeCode;
    let scope = Scope::User;
    let exe = home.path().join("bin").join("forge");

    let reg = mcp_registration(
        agent,
        scope,
        home.path(),
        Some(&exe),
        home.path(),
        EAGER_TOOLS,
    );
    assert_eq!(reg.format, McpFormat::Registry);
    assert_eq!(
        reg.target,
        McpTarget::Registry(
            "claude 用户级注册表（经 claude mcp add/remove 登记），无落点文件；状态在 Claude Code 内查看"
                .to_owned()
        )
    );
    assert_eq!(reg.entry_text, None, "注册表形态无文件条目可预览");
    let manual = reg.manual.expect("注册表形态应附手工命令");
    assert_eq!(
        manual.register,
        format!(
            "claude mcp add --scope user forge -- \"{}\" mcp",
            exe.display()
        ),
        "手工登记命令与 registry::add_command 的输出生成一致"
    );
    assert_eq!(
        manual.remove, "claude mcp remove forge",
        "手工移除命令与 registry::remove_command 的输出生成一致"
    );

    assert_eq!(
        mcp_registered(agent, scope, home.path(), Some(&exe), home.path()).expect("读状态应成功"),
        McpRegistered::RegistryForm,
        "注册表形态不读盘，直接返回注册表形态状态"
    );
    assert_eq!(
        mcp_registered(agent, scope, home.path(), None, home.path()).expect("读状态应成功"),
        McpRegistered::RegistryForm,
        "exe 未定位时注册表形态仍不比对"
    );
    assert!(!home.path().join(".claude").exists(), "读面不落盘");
}

#[test]
fn invalid_files_return_prefixed_invalid_without_writing() {
    let home = TempDir::new().expect("临时 HOME");
    let agent = Agent::Antigravity;
    let scope = Scope::User;
    let file = mcp_file_of(agent, scope, home.path());
    fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
    let broken = "{ not json";
    fs::write(&file, broken).expect("种入非法 JSON");

    let state = mcp_registered(agent, scope, home.path(), None, home.path())
        .expect("非法文件应折叠为 Invalid 状态");
    assert!(
        matches!(&state, McpRegistered::Invalid(reason)
            if reason.starts_with("mcp_config.json ") && reason.contains("JSON 解析失败")),
        "原因应带文件名前缀：{state:?}"
    );
    assert_eq!(
        fs::read_to_string(&file).expect("读取"),
        broken,
        "读面零写入"
    );

    let codex = Agent::Codex;
    let codex_file = mcp_file_of(codex, Scope::User, home.path());
    fs::create_dir_all(codex_file.parent().expect("父目录")).expect("建目录");
    let broken_toml = "[mcp_servers\ncommand = ";
    fs::write(&codex_file, broken_toml).expect("种入非法 TOML");
    let state = mcp_registered(codex, Scope::User, home.path(), None, home.path())
        .expect("非法文件应折叠为 Invalid");
    assert!(
        matches!(&state, McpRegistered::Invalid(reason)
            if reason.starts_with("config.toml ") && reason.contains("TOML 解析失败")),
        "TOML 非法原因应带文件名前缀：{state:?}"
    );
    assert_eq!(
        fs::read_to_string(&codex_file).expect("读取"),
        broken_toml,
        "读面零写入"
    );
}

#[test]
fn missing_and_blank_files_report_absent() {
    let home = TempDir::new().expect("临时 HOME");
    let agent = Agent::Antigravity;
    assert_eq!(
        mcp_registered(agent, Scope::User, home.path(), None, home.path()).expect("缺失文件应成功"),
        McpRegistered::Absent
    );
    let file = mcp_file_of(agent, Scope::User, home.path());
    fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
    fs::write(&file, "  \n").expect("种入空白文件");
    assert_eq!(
        mcp_registered(agent, Scope::User, home.path(), None, home.path()).expect("空白文件应成功"),
        McpRegistered::Absent
    );
    assert_eq!(
        fs::read_to_string(&file).expect("读取"),
        "  \n",
        "读面零写入"
    );
}

#[test]
fn registration_is_pure_and_independent_of_disk_state() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let agent = Agent::Codex;
    let scope = Scope::User;
    let exe = home.path().join("bin").join("forge");
    let reg = mcp_registration(
        agent,
        scope,
        home.path(),
        Some(&exe),
        home.path(),
        EAGER_TOOLS,
    );

    drive(agent, scope, false, home.path(), project.path(), &exe);
    let reg_after = mcp_registration(
        agent,
        scope,
        home.path(),
        Some(&exe),
        home.path(),
        EAGER_TOOLS,
    );
    assert_eq!(reg, reg_after, "登记描述是纯函数，安装前后输出不变");
}

#[test]
fn non_object_json_root_reports_invalid_with_prefix() {
    let project = TempDir::new().expect("临时项目");
    let agent = Agent::ClaudeCode;
    let scope = Scope::Project;
    let file = mcp_file_of(agent, scope, project.path());
    fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
    fs::write(&file, "[1, 2]\n").expect("种入非对象 JSON");

    let state = mcp_registered(agent, scope, project.path(), None, project.path())
        .expect("应折叠为 Invalid");
    assert!(
        matches!(&state, McpRegistered::Invalid(reason)
            if reason.starts_with(".mcp.json ") && reason.contains("顶层不是 JSON 对象")),
        "顶层非对象应带文件名前缀：{state:?}"
    );
    assert_eq!(
        fs::read_to_string(&file).expect("读取"),
        "[1, 2]\n",
        "读面零写入"
    );
}

#[test]
fn file_form_entries_expose_command_without_hardcoded_forge_home() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let root = home.path();
    let exe = home.path().join("bin").join("forge");
    for (agent, scope, scope_root) in [
        (Agent::ClaudeCode, Scope::Project, project.path()),
        (Agent::Antigravity, Scope::User, root),
        (Agent::Codex, Scope::User, root),
    ] {
        drive(agent, scope, false, root, project.path(), &exe);
        assert_eq!(
            mcp_registered(agent, scope, scope_root, Some(&exe), root).expect("读状态应成功"),
            registered_entry(&exe),
            "{agent:?} {scope:?} 新安装应暴露 command 且无硬编码 FORGE_HOME"
        );
        assert_eq!(
            mcp_registered(agent, scope, scope_root, Some(&exe), project.path())
                .expect("切根后读状态应成功"),
            registered_entry(&exe),
            "{agent:?} {scope:?} 无硬编码 FORGE_HOME 切根不漂移"
        );
    }
}

#[test]
fn mismatched_command_or_legacy_forge_home_reports_stale_and_reinstall_clears_it() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let root = home.path();
    let exe = home.path().join("bin").join("forge");
    let other_exe = home.path().join("other").join("forge");
    let legacy_root = home.path().join("legacy-forge-home");
    for (agent, scope, scope_root) in [
        (Agent::ClaudeCode, Scope::Project, project.path()),
        (Agent::Antigravity, Scope::User, root),
        (Agent::Codex, Scope::User, root),
    ] {
        let file = mcp_file_of(agent, scope, scope_root);
        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
        match agent.definition().install.layout(scope).mcp.format {
            McpFormat::Toml => {
                fs::write(
                    &file,
                    format!(
                        "[mcp_servers.forge]\ncommand = \"{}\"\nargs = [\"mcp\"]\n\n[mcp_servers.forge.env]\nFORGE_HOME = \"{}\"\n",
                        toml_string(&exe.display().to_string()),
                        toml_string(&legacy_root.display().to_string())
                    ),
                )
                .expect("种入旧 TOML 配置");
            }
            McpFormat::JsonEntry
            | McpFormat::JsonEntryWithEagerTools
            | McpFormat::JsonEntryWithDirectExposure => {
                fs::write(
                    &file,
                    serde_json::to_string_pretty(&json!({
                        "mcpServers": {
                            "forge": {
                                "command": exe.to_string_lossy(),
                                "args": ["mcp"],
                                "env": { "FORGE_HOME": legacy_root.to_string_lossy() }
                            }
                        }
                    }))
                    .expect("序列化旧 JSON"),
                )
                .expect("种入旧 JSON 配置");
            }
            McpFormat::OpenCodeJson => {
                fs::write(
                    &file,
                    serde_json::to_string_pretty(&json!({
                        "mcp": {
                            "forge": {
                                "type": "local",
                                "command": [exe.to_string_lossy(), "mcp"],
                                "environment": { "FORGE_HOME": legacy_root.to_string_lossy() }
                            }
                        }
                    }))
                    .expect("序列化旧 OpenCode JSON"),
                )
                .expect("种入旧 OpenCode JSON 配置");
            }
            McpFormat::Registry => unreachable!(),
        }

        assert_eq!(
            mcp_registered(agent, scope, scope_root, Some(&other_exe), &legacy_root)
                .expect("读状态应成功"),
            McpRegistered::Stale(entry_of(&exe, Some(&legacy_root))),
            "{agent:?} command 不一致应为 Stale 并带登记事实"
        );
        assert_eq!(
            mcp_registered(agent, scope, scope_root, Some(&exe), root).expect("读状态应成功"),
            McpRegistered::Stale(entry_of(&exe, Some(&legacy_root))),
            "{agent:?} 残留硬编码 FORGE_HOME 与活跃根不一致应为 Stale"
        );
        assert_eq!(
            mcp_registered(agent, scope, scope_root, Some(&exe), &legacy_root)
                .expect("读状态应成功"),
            McpRegistered::Registered(entry_of(&exe, Some(&legacy_root))),
            "{agent:?} 残留硬编码 FORGE_HOME 恰与活跃根一致时为 Registered"
        );

        drive(agent, scope, false, root, project.path(), &exe);
        assert_eq!(
            mcp_registered(agent, scope, scope_root, Some(&exe), root).expect("重装后读状态应成功"),
            registered_entry(&exe),
            "{agent:?} 重装后应清除残留硬编码 FORGE_HOME 并回到 Registered"
        );
    }
}

#[test]
fn unlocated_exe_keeps_registered_even_when_legacy_forge_home_differs() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let root = home.path();
    let exe = home.path().join("bin").join("forge");
    for agent in [Agent::Antigravity, Agent::Codex] {
        drive(agent, Scope::User, false, root, project.path(), &exe);
        assert_eq!(
            mcp_registered(agent, Scope::User, root, None, project.path()).expect("读状态应成功"),
            registered_entry(&exe),
            "{agent:?} exe 未定位时不比对，维持 Registered"
        );
    }
}

#[test]
fn registration_without_exe_has_no_entry_text_or_manual() {
    let home = TempDir::new().expect("临时 HOME");
    for agent in [Agent::ClaudeCode, Agent::Codex] {
        let reg = mcp_registration(
            agent,
            Scope::User,
            home.path(),
            None,
            home.path(),
            EAGER_TOOLS,
        );
        assert_eq!(reg.entry_text, None, "{agent:?} 未定位时无条目文本");
        assert_eq!(reg.manual, None, "{agent:?} 未定位时无手工命令");
    }
}
