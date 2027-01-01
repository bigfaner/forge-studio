//! forge_agents::install::run 的集成测试：tempdir 作用户目录与项目目录，
//! 替身命令执行器、报告回调、时钟与可执行文件路径全部经 InstallRequest 注入，
//! 正式路径无测试开关。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, TimeZone, Utc};
use serde_json::{Value, json};
use tempfile::TempDir;
use toml_edit::DocumentMut;

use forge_agents::{
    Agent, EXPERTS, HintScope, HookEntry, HooksShape, SKILLS, Scope, TENETS, WindowsHookShell,
    expert_file,
    install::{InstallError, InstallRequest, run},
    render_expert, render_method_text, render_skill_files,
};
use forge_infra::ports::{CommandRunner, RunError, RunOutput};

const BEGIN: &str = "<!-- forge-studio:tenets v0 -->";
const END: &str = "<!-- /forge-studio:tenets -->";
const EAGER_TOOLS: &[&str] = &["alpha", "beta"];

#[derive(Default)]
struct FakeRunner {
    calls: Mutex<Vec<(String, Vec<String>)>>,
}

impl FakeRunner {
    fn calls(&self) -> Vec<(String, Vec<String>)> {
        self.calls.lock().expect("调用记录锁").clone()
    }
}

impl CommandRunner for FakeRunner {
    fn run(&self, program: &str, args: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        self.calls.lock().expect("调用记录锁").push((
            program.to_owned(),
            args.iter().map(ToString::to_string).collect(),
        ));
        Ok(RunOutput {
            stdout: String::new(),
            stderr: String::new(),
            code: 0,
        })
    }
}

fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 15, 10, 30, 45)
        .single()
        .expect("固定时间应有效")
}

struct Env<'a> {
    home: &'a Path,
    project: &'a Path,
    exe: &'a Path,
    runner: &'a FakeRunner,
}

impl Env<'_> {
    fn drive(
        &self,
        agent: Agent,
        scope: Scope,
        uninstall: bool,
        claude_command: Option<&str>,
    ) -> Result<Vec<(bool, String)>, InstallError> {
        let request = InstallRequest {
            scope,
            uninstall,
            forge_home: self.home,
            home_root: self.home,
            project_root: self.project,
            exe: self.exe,
            runner: self.runner,
            claude_command,
            now_utc: fixed_now(),
            eager_tool_names: EAGER_TOOLS,
            duplicate_override: None,
            custom_skills: &[],
            custom_experts: &[],
        };
        let mut lines: Vec<(bool, String)> = Vec::new();
        run(agent, &request, &mut |stdout, line| {
            lines.push((stdout, line.to_owned()));
        })
        .map(|()| lines)
    }
}

fn scope_layout(agent: Agent, scope: Scope) -> forge_agents::Layout {
    let def = agent.definition();
    if scope == Scope::Project {
        def.install.project
    } else {
        def.install.user
    }
}

fn managed_block_only(agent: Agent) -> String {
    let body = render_method_text(agent.definition(), TENETS).expect("信条渲染应成功");
    format!("{BEGIN}\n{}\n{END}\n", body.trim_end_matches(['\n', '\r']))
}

fn parse_json(file: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(file).expect("文件应可读")).expect("应为合法 JSON")
}

fn expected_hook_commands(agent: Agent, exe: &Path) -> Vec<String> {
    let def = agent.definition();
    let call_operator =
        if cfg!(windows) && def.hook.install.windows_shell == WindowsHookShell::PowerShell {
            "& "
        } else {
            ""
        };
    def.hook
        .install
        .entries
        .iter()
        .map(|(_, _, entry)| {
            let cli = match entry {
                HookEntry::PreToolUse => "pre-tool-use",
                HookEntry::WorkerStart => "worker-start",
                HookEntry::WorkerStop => "worker-stop",
                HookEntry::Stop => "stop",
            };
            format!(
                "{call_operator}\"{}\" hook {cli} --agent {}",
                exe.display(),
                def.identity.cli_name
            )
        })
        .collect()
}

fn collect_commands(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Array(items) => items.iter().for_each(|v| collect_commands(v, out)),
        Value::Object(map) => {
            if let Some(Value::String(cmd)) = map.get("command") {
                out.push(cmd.clone());
            }
            map.values().for_each(|v| collect_commands(v, out));
        }
        _ => {}
    }
}

fn assert_hooks_installed(agent: Agent, file: &Path, exe: &Path) {
    let def = agent.definition();
    let root = parse_json(file);
    let top_keys: Vec<&str> = root
        .as_object()
        .expect("hooks 文件顶层应为对象")
        .keys()
        .map(String::as_str)
        .collect();
    match def.hook.install.shape {
        HooksShape::HooksKey => assert_eq!(top_keys, vec!["hooks"]),
        HooksShape::TopLevelKey(key) => assert_eq!(top_keys, vec![key]),
        HooksShape::ManagedScript { .. } => return,
    }
    let mut actual = Vec::new();
    collect_commands(&root, &mut actual);
    let mut expected = expected_hook_commands(agent, exe);
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected, "hooks 命令应恰为定义条目乘注入的 exe");
}

fn assert_mcpjson_single_forge(file: &Path, expected_entry: &Value) {
    let root = parse_json(file);
    let servers = root["mcpServers"].as_object().expect("mcpServers 应为对象");
    assert_eq!(
        servers.keys().map(String::as_str).collect::<Vec<_>>(),
        vec!["forge"],
        "全新安装只应写入 forge 条目"
    );
    assert_eq!(&servers["forge"], expected_entry);
}

fn assert_mcptoml_forge(file: &Path, exe: &Path) {
    let doc: DocumentMut = fs::read_to_string(file)
        .expect("config.toml 应存在")
        .parse()
        .expect("应为合法 TOML");
    let forge = doc["mcp_servers"]["forge"]
        .as_table()
        .expect("mcp_servers.forge 应为表");
    assert_eq!(
        forge["command"].as_str(),
        Some(exe.to_string_lossy().as_ref()),
        "MCP 登记应写入注入的 exe 路径"
    );
    let args: Vec<&str> = forge["args"]
        .as_array()
        .expect("args 应为数组")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(args, vec!["mcp"]);
    assert_eq!(
        forge["default_tools_approval_mode"].as_str(),
        Some("approve")
    );
    let servers = doc["mcp_servers"].as_table().expect("mcp_servers 应为表");
    assert_eq!(
        servers.iter().map(|(k, _)| k).collect::<Vec<_>>(),
        vec!["forge"],
        "全新安装只应有 forge 一个服务"
    );
}

fn hint_lines(agent: Agent, scope: Scope) -> Vec<(bool, String)> {
    agent
        .definition()
        .install
        .hints
        .iter()
        .filter(|(hint_scope, _)| *hint_scope == HintScope::Always || scope == Scope::Project)
        .map(|(_, text)| (true, text.to_string()))
        .collect()
}

fn assert_skills_installed(agent: Agent, scope: Scope, root: &Path) {
    let def = agent.definition();
    let skill_dir = scope_layout(agent, scope).skill_dir.resolve(root);
    for (name, content) in SKILLS {
        let files = render_skill_files(def, content).expect("技能渲染应成功");
        for (rel, text) in &files {
            assert_eq!(
                &fs::read_to_string(skill_dir.join(name).join(rel)).expect("技能文件应存在"),
                text,
                "技能 {name} 的技能文件应为渲染产物"
            );
        }
    }
}

fn assert_experts_installed(agent: Agent, scope: Scope, root: &Path) {
    let def = agent.definition();
    let agents_dir = scope_layout(agent, scope).agents_dir.resolve(root);
    for (name, content) in EXPERTS {
        let target = expert_file(def, &agents_dir, name);
        assert_eq!(
            &fs::read_to_string(&target).expect("专家文件应存在"),
            &render_expert(def, content).expect("专家渲染应成功"),
            "专家 {name} 应为渲染产物"
        );
    }
}

fn assert_assets_cleaned(agent: Agent, scope: Scope, root: &Path) {
    let layout = scope_layout(agent, scope);
    assert!(
        !layout.skill_dir.resolve(root).exists(),
        "卸载后技能目录应被清场"
    );
    assert!(
        !layout.agents_dir.resolve(root).exists(),
        "卸载后专家目录应被清场"
    );
}

fn claude_user_roundtrip() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let runner = FakeRunner::default();
    let exe = home.path().join("bin").join("forge");
    let env = Env {
        home: home.path(),
        project: project.path(),
        exe: &exe,
        runner: &runner,
    };
    let agent = Agent::ClaudeCode;
    let def = agent.definition();
    let layout = def.install.user;
    let root = home.path();
    let exe_text = exe.to_string_lossy().into_owned();

    let lines = env
        .drive(agent, Scope::User, false, Some("claude"))
        .expect("用户级安装应成功");
    assert_eq!(
        lines,
        vec![
            (true, "hook 配置已写入".to_owned()),
            (true, "MCP 服务已登记（claude mcp，forge）".to_owned()),
        ],
        "报告应逐行归属 stdout"
    );
    assert_eq!(
        runner.calls(),
        vec![(
            "claude".to_owned(),
            vec![
                "mcp",
                "add",
                "--scope",
                "user",
                "forge",
                "--",
                exe_text.as_str(),
                "mcp"
            ]
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>(),
        )],
        "登记应经替身执行器携带注入的 exe"
    );

    assert_skills_installed(agent, Scope::User, root);
    assert_experts_installed(agent, Scope::User, root);
    assert_eq!(
        fs::read_to_string(layout.agents_md.expect("claude 应有指令文件").resolve(root))
            .expect("指令文件应存在"),
        managed_block_only(agent),
        "全新安装的指令文件应恰为托管块"
    );
    assert_hooks_installed(agent, &layout.hooks_file.resolve(root), &exe);
    assert!(
        fs::read_dir(project.path())
            .expect("项目目录应可读")
            .next()
            .is_none(),
        "用户级安装不应写项目目录"
    );

    let lines = env
        .drive(agent, Scope::User, true, Some("claude"))
        .expect("用户级卸载应成功");
    assert_eq!(
        lines,
        vec![
            (true, "hook 配置已移除".to_owned()),
            (true, "MCP 服务已移除（claude mcp，forge）".to_owned()),
        ],
        "卸载报告应逐行归属 stdout"
    );
    let calls = runner.calls();
    assert_eq!(calls.len(), 2, "安装与卸载各发起一次登记命令");
    assert_eq!(
        calls[1],
        (
            "claude".to_owned(),
            vec!["mcp".to_owned(), "remove".to_owned(), "forge".to_owned()],
        ),
        "卸载应调 claude mcp remove forge"
    );
    assert_assets_cleaned(agent, Scope::User, root);
    assert!(
        !layout
            .agents_md
            .expect("claude 应有指令文件")
            .resolve(root)
            .exists(),
        "仅含托管块的指令文件卸载后应删除"
    );
    assert_eq!(parse_json(&layout.hooks_file.resolve(root)), json!({}));
}

fn claude_project_roundtrip() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let runner = FakeRunner::default();
    let exe = home.path().join("bin").join("forge");
    let env = Env {
        home: home.path(),
        project: project.path(),
        exe: &exe,
        runner: &runner,
    };
    let agent = Agent::ClaudeCode;
    let layout = agent.definition().install.project;
    let root = project.path();
    let exe_text = exe.to_string_lossy().into_owned();

    let lines = env
        .drive(agent, Scope::Project, false, Some("claude"))
        .expect("项目级安装应成功");
    assert_eq!(
        lines,
        vec![
            (true, ".mcp.json：已写入 forge 条目".to_owned()),
            (true, "hook 配置已写入".to_owned()),
        ],
        "项目级安装不写托管块，报告逐行归属 stdout"
    );

    assert_skills_installed(agent, Scope::Project, root);
    assert_experts_installed(agent, Scope::Project, root);
    assert_mcpjson_single_forge(
        &layout
            .mcp_file
            .expect("claude 项目级应有 .mcp.json")
            .resolve(root),
        &json!({
            "command": exe_text,
            "args": ["mcp"],
        }),
    );
    assert_hooks_installed(agent, &layout.hooks_file.resolve(root), &exe);
    assert!(
        layout
            .agents_md
            .map(|p| p.resolve(root))
            .is_none_or(|p| !p.exists()),
        "claude 项目级不写 CLAUDE.md"
    );
    assert!(
        !scope_layout(agent, Scope::User)
            .skill_dir
            .resolve(home.path())
            .exists(),
        "项目级安装不应写用户目录"
    );

    let lines = env
        .drive(agent, Scope::Project, true, Some("claude"))
        .expect("项目级卸载应成功");
    assert_eq!(
        lines,
        vec![
            (true, ".mcp.json：已移除 forge 条目".to_owned()),
            (true, "hook 配置已移除".to_owned()),
        ],
        "卸载报告应逐行归属 stdout"
    );
    assert_assets_cleaned(agent, Scope::Project, root);
    assert_eq!(
        parse_json(
            &layout
                .mcp_file
                .expect("claude 项目级应有 .mcp.json")
                .resolve(root)
        )["mcpServers"],
        json!({}),
        "卸载后 .mcp.json 不再含 forge 条目"
    );
    assert_eq!(parse_json(&layout.hooks_file.resolve(root)), json!({}));
    assert!(
        !project.path().join(".forge").exists(),
        "无冲突时不产生备份目录"
    );
}

fn antigravity_user_roundtrip() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let runner = FakeRunner::default();
    let exe = home.path().join("bin").join("forge");
    let env = Env {
        home: home.path(),
        project: project.path(),
        exe: &exe,
        runner: &runner,
    };
    let agent = Agent::Antigravity;
    let def = agent.definition();
    let layout = def.install.user;
    let root = home.path();
    let exe_text = exe.to_string_lossy().into_owned();
    let tools: Value = EAGER_TOOLS
        .iter()
        .map(|name| (name.to_string(), json!({ "eager": true })))
        .collect();

    let lines = env
        .drive(agent, Scope::User, false, Some("claude"))
        .expect("用户级安装应成功");
    let mut expected = vec![
        (true, "mcp_config.json：已写入 forge 条目".to_owned()),
        (true, "已添加放行规则 mcp(forge/*)".to_owned()),
        (true, "hook 配置已写入".to_owned()),
    ];
    expected.extend(hint_lines(agent, Scope::User));
    assert_eq!(lines, expected, "报告应逐行归属 stdout 并以提示收尾");
    assert!(runner.calls().is_empty(), "antigravity 不经命令执行器登记");

    assert_skills_installed(agent, Scope::User, root);
    assert_experts_installed(agent, Scope::User, root);
    assert_mcpjson_single_forge(
        &layout
            .mcp_file
            .expect("agy 用户级应有 MCP JSON")
            .resolve(root),
        &json!({ "command": exe_text, "args": ["mcp"], "tools": tools }),
    );
    assert_eq!(
        parse_json(
            &layout
                .permissions
                .expect("agy 用户级应有 settings")
                .resolve(root)
        )["permissions"]["allow"],
        json!(["mcp(forge/*)"]),
        "放行规则应写入 settings.json"
    );
    assert_eq!(
        fs::read_to_string(layout.agents_md.expect("agy 应有指令文件").resolve(root))
            .expect("指令文件应存在"),
        managed_block_only(agent),
    );
    assert_hooks_installed(agent, &layout.hooks_file.resolve(root), &exe);

    let lines = env
        .drive(agent, Scope::User, true, Some("claude"))
        .expect("用户级卸载应成功");
    assert_eq!(
        lines,
        vec![
            (true, "mcp_config.json：已移除 forge 条目".to_owned()),
            (true, "hook 配置已移除".to_owned()),
        ],
        "卸载报告应逐行归属 stdout（卸载路径不报告权限规则变动）"
    );
    assert_assets_cleaned(agent, Scope::User, root);
    assert!(
        !layout
            .agents_md
            .expect("agy 应有指令文件")
            .resolve(root)
            .exists(),
        "仅含托管块的指令文件卸载后应删除"
    );
    assert_eq!(parse_json(&layout.hooks_file.resolve(root)), json!({}));
    assert_eq!(
        parse_json(
            &layout
                .mcp_file
                .expect("agy 用户级应有 MCP JSON")
                .resolve(root)
        )["mcpServers"],
        json!({})
    );
    assert_eq!(
        parse_json(
            &layout
                .permissions
                .expect("agy 用户级应有 settings")
                .resolve(root)
        )["permissions"]["allow"],
        json!([]),
        "卸载后放行规则清空"
    );
}

fn antigravity_project_roundtrip() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let runner = FakeRunner::default();
    let exe = home.path().join("bin").join("forge");
    let env = Env {
        home: home.path(),
        project: project.path(),
        exe: &exe,
        runner: &runner,
    };
    let agent = Agent::Antigravity;
    let layout = agent.definition().install.project;
    let root = project.path();
    let exe_text = exe.to_string_lossy().into_owned();
    let tools: Value = EAGER_TOOLS
        .iter()
        .map(|name| (name.to_string(), json!({ "eager": true })))
        .collect();

    let lines = env
        .drive(agent, Scope::Project, false, Some("claude"))
        .expect("项目级安装应成功");
    let mut expected = vec![
        (true, "mcp_config.json：已写入 forge 条目".to_owned()),
        (true, "hook 配置已写入".to_owned()),
    ];
    expected.extend(hint_lines(agent, Scope::Project));
    assert_eq!(lines, expected, "项目级安装不写权限文件");

    assert_skills_installed(agent, Scope::Project, root);
    assert_experts_installed(agent, Scope::Project, root);
    assert_mcpjson_single_forge(
        &layout
            .mcp_file
            .expect("agy 项目级应有 MCP JSON")
            .resolve(root),
        &json!({ "command": exe_text, "args": ["mcp"], "tools": tools }),
    );
    assert_hooks_installed(agent, &layout.hooks_file.resolve(root), &exe);
    assert!(
        layout
            .permissions
            .map(|p| p.resolve(home.path()))
            .is_none_or(|p| !p.exists()),
        "项目级安装不写用户目录下的 settings.json"
    );

    let lines = env
        .drive(agent, Scope::Project, true, Some("claude"))
        .expect("项目级卸载应成功");
    assert_eq!(
        lines,
        vec![
            (true, "mcp_config.json：已移除 forge 条目".to_owned()),
            (true, "hook 配置已移除".to_owned()),
        ],
        "卸载报告应逐行归属 stdout"
    );
    assert_assets_cleaned(agent, Scope::Project, root);
    assert_eq!(
        parse_json(
            &layout
                .mcp_file
                .expect("agy 项目级应有 MCP JSON")
                .resolve(root)
        )["mcpServers"],
        json!({})
    );
    assert_eq!(parse_json(&layout.hooks_file.resolve(root)), json!({}));
}

fn codex_user_roundtrip() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let runner = FakeRunner::default();
    let exe = home.path().join("bin").join("forge");
    let env = Env {
        home: home.path(),
        project: project.path(),
        exe: &exe,
        runner: &runner,
    };
    let agent = Agent::Codex;
    let def = agent.definition();
    let layout = def.install.user;
    let root = home.path();

    let lines = env
        .drive(agent, Scope::User, false, Some("claude"))
        .expect("用户级安装应成功");
    let mut expected = vec![
        (true, "config.toml：已写入 forge 条目".to_owned()),
        (true, "hook 配置已写入".to_owned()),
    ];
    expected.extend(hint_lines(agent, Scope::User));
    assert_eq!(lines, expected, "报告应逐行归属 stdout 并只带 Always 提示");

    assert_skills_installed(agent, Scope::User, root);
    assert_experts_installed(agent, Scope::User, root);
    assert_mcptoml_forge(
        &layout
            .mcp_file
            .expect("codex 应有 config.toml")
            .resolve(root),
        &exe,
    );
    assert_eq!(
        fs::read_to_string(layout.agents_md.expect("codex 应有指令文件").resolve(root))
            .expect("指令文件应存在"),
        managed_block_only(agent),
    );
    assert_hooks_installed(agent, &layout.hooks_file.resolve(root), &exe);

    let lines = env
        .drive(agent, Scope::User, true, Some("claude"))
        .expect("用户级卸载应成功");
    assert_eq!(
        lines,
        vec![
            (true, "config.toml：已移除 forge 条目".to_owned()),
            (true, "hook 配置已移除".to_owned()),
        ],
        "卸载报告应逐行归属 stdout"
    );
    assert_assets_cleaned(agent, Scope::User, root);
    assert!(
        !layout
            .agents_md
            .expect("codex 应有指令文件")
            .resolve(root)
            .exists(),
        "仅含托管块的指令文件卸载后应删除"
    );
    assert_eq!(
        parse_json(&layout.hooks_file.resolve(root)),
        json!({"hooks": {}})
    );
    assert_eq!(
        fs::read_to_string(
            layout
                .mcp_file
                .expect("codex 应有 config.toml")
                .resolve(root)
        )
        .expect("config.toml 应保留"),
        "",
        "唯一服务被移除后 config.toml 应清空"
    );
}

fn codex_project_roundtrip() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let runner = FakeRunner::default();
    let exe = home.path().join("bin").join("forge");
    let env = Env {
        home: home.path(),
        project: project.path(),
        exe: &exe,
        runner: &runner,
    };
    let agent = Agent::Codex;
    let layout = agent.definition().install.project;
    let root = project.path();

    let lines = env
        .drive(agent, Scope::Project, false, Some("claude"))
        .expect("项目级安装应成功");
    let mut expected = vec![
        (true, "config.toml：已写入 forge 条目".to_owned()),
        (true, "hook 配置已写入".to_owned()),
    ];
    expected.extend(hint_lines(agent, Scope::Project));
    assert_eq!(lines, expected, "项目级安装报告应带全部四条提示");

    assert_skills_installed(agent, Scope::Project, root);
    assert_experts_installed(agent, Scope::Project, root);
    assert_mcptoml_forge(
        &layout
            .mcp_file
            .expect("codex 应有 config.toml")
            .resolve(root),
        &exe,
    );
    assert_hooks_installed(agent, &layout.hooks_file.resolve(root), &exe);

    let lines = env
        .drive(agent, Scope::Project, true, Some("claude"))
        .expect("项目级卸载应成功");
    assert_eq!(
        lines,
        vec![
            (true, "config.toml：已移除 forge 条目".to_owned()),
            (true, "hook 配置已移除".to_owned()),
        ],
        "卸载报告应逐行归属 stdout"
    );
    assert_assets_cleaned(agent, Scope::Project, root);
    assert_eq!(
        fs::read_to_string(
            layout
                .mcp_file
                .expect("codex 应有 config.toml")
                .resolve(root)
        )
        .expect("config.toml 应保留"),
        ""
    );
    assert_eq!(
        parse_json(&layout.hooks_file.resolve(root)),
        json!({"hooks": {}})
    );
    assert!(
        !project.path().join(".forge").exists(),
        "无冲突时不产生备份目录"
    );
}

#[test]
fn claude_user_install_uninstall_roundtrip() {
    claude_user_roundtrip();
}

#[test]
fn claude_project_install_uninstall_roundtrip() {
    claude_project_roundtrip();
}

#[test]
fn antigravity_user_install_uninstall_roundtrip() {
    antigravity_user_roundtrip();
}

#[test]
fn antigravity_project_install_uninstall_roundtrip() {
    antigravity_project_roundtrip();
}

#[test]
fn codex_user_install_uninstall_roundtrip() {
    codex_user_roundtrip();
}

#[test]
fn codex_project_install_uninstall_roundtrip() {
    codex_project_roundtrip();
}

#[test]
fn project_install_backup_dir_uses_injected_clock() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let agent = Agent::Codex;
    let skill_dir = scope_layout(agent, Scope::Project)
        .skill_dir
        .resolve(project.path());
    let seeded = skill_dir.join("grilling").join("SKILL.md");
    fs::create_dir_all(seeded.parent().expect("父目录")).expect("建目录");
    fs::write(&seeded, "旧正本内容\n").expect("种入冲突技能");

    let runner = FakeRunner::default();
    let exe = home.path().join("bin").join("forge");
    let env = Env {
        home: home.path(),
        project: project.path(),
        exe: &exe,
        runner: &runner,
    };
    let lines = env
        .drive(agent, Scope::Project, false, Some("claude"))
        .expect("项目级安装应成功");

    let backup_dir = project
        .path()
        .join(".forge")
        .join("backup")
        .join("codex")
        .join("2026-12-15T10-30-45Z");
    assert!(
        backup_dir.exists(),
        "备份目录名应使用注入的时钟而非系统时间"
    );
    assert_eq!(
        fs::read_to_string(backup_dir.join("skills").join("grilling").join("SKILL.md"))
            .expect("备份应存在"),
        "旧正本内容\n",
        "冲突技能的旧内容应完整备份"
    );
    assert_eq!(
        fs::read_dir(backup_dir.join("skills"))
            .expect("备份 skills 应可读")
            .count(),
        1,
        "只有发生冲突的技能进入备份"
    );
    let rendered = render_skill_files(agent.definition(), SKILLS[0].1).expect("技能渲染应成功");
    assert_eq!(
        fs::read_to_string(&seeded).expect("新技能应存在"),
        rendered
            .get(Path::new("SKILL.md"))
            .expect("SKILL.md 应在渲染产物中")
            .as_str(),
        "冲突技能应被安装产物替换"
    );
    let mut expected = vec![
        (true, "config.toml：已写入 forge 条目".to_owned()),
        (true, "hook 配置已写入".to_owned()),
        (true, format!("已备份冲突技能到：{}", backup_dir.display())),
    ];
    expected.extend(hint_lines(agent, Scope::Project));
    assert_eq!(lines, expected, "备份行应出现在 hook 报告之后、提示之前");
}

fn drive_request(agent: Agent, request: &InstallRequest<'_>) -> Vec<(bool, String)> {
    let mut lines: Vec<(bool, String)> = Vec::new();
    run(agent, request, &mut |stdout, line| {
        lines.push((stdout, line.to_owned()));
    })
    .expect("system 构造的安装应成功");
    lines
}

#[test]
fn system_constructor_matches_literal_injection() {
    let agent = Agent::Antigravity;
    let scope = Scope::User;
    let home_system = TempDir::new().expect("system 侧临时 HOME");
    let home_literal = TempDir::new().expect("字面量侧临时 HOME");
    let project_system = TempDir::new().expect("system 侧临时项目");
    let project_literal = TempDir::new().expect("字面量侧临时项目");
    let forge_home = TempDir::new().expect("两侧共用的 forge 根");
    let exe = home_system.path().join("bin").join("forge");
    let eager_tool_names: &[&str] = EAGER_TOOLS;

    let runner = FakeRunner::default();
    let via_system = drive_request(
        agent,
        &InstallRequest::system(
            scope,
            forge_home.path(),
            home_system.path(),
            project_system.path(),
            &exe,
            Some("claude"),
            fixed_now(),
            eager_tool_names,
        ),
    );
    let via_literal = drive_request(
        agent,
        &InstallRequest {
            scope,
            uninstall: false,
            forge_home: forge_home.path(),
            home_root: home_literal.path(),
            project_root: project_literal.path(),
            exe: &exe,
            runner: &runner,
            claude_command: Some("claude"),
            now_utc: fixed_now(),
            eager_tool_names,
            duplicate_override: None,
            custom_skills: &[],
            custom_experts: &[],
        },
    );

    assert_eq!(
        via_system, via_literal,
        "system 构造与字面量注入的报告行应一致"
    );

    let layout = scope_layout(agent, scope);
    for rel in [
        layout.mcp_file.expect("agy 用户级应有 MCP JSON"),
        layout.agents_md.expect("agy 应有指令文件"),
        layout.permissions.expect("agy 用户级应有 settings"),
        layout.hooks_file,
    ] {
        let system_file = rel.resolve(home_system.path());
        let literal_file = rel.resolve(home_literal.path());
        assert_eq!(
            fs::read_to_string(&system_file).expect("system 侧落点文件应存在"),
            fs::read_to_string(&literal_file).expect("字面量侧落点文件应存在"),
            "落点文件 {rel:?} 的内容在两条构造路径下应一致",
        );
    }
    assert_skills_installed(agent, scope, home_system.path());
    assert_skills_installed(agent, scope, home_literal.path());
    assert_experts_installed(agent, scope, home_system.path());
    assert_experts_installed(agent, scope, home_literal.path());
}

#[test]
fn claude_user_install_errors_when_claude_missing_before_any_write() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let runner = FakeRunner::default();
    let exe = home.path().join("bin").join("forge");
    let env = Env {
        home: home.path(),
        project: project.path(),
        exe: &exe,
        runner: &runner,
    };

    let err = env
        .drive(Agent::ClaudeCode, Scope::User, false, None)
        .expect_err("claude 缺席应显式报错");

    assert!(
        matches!(err, InstallError::Registry(_)),
        "错误应归为登记错误：{err:?}"
    );
    assert_eq!(
        err.to_string(),
        format!(
            "claude 不在 PATH 上，MCP 未登记；请手工执行：claude mcp add --scope user forge -- \"{}\" mcp",
            exe.display()
        ),
        "错误文案应携带可复制的完整手工命令"
    );
    assert!(runner.calls().is_empty(), "缺席时不应发起任何命令");
    assert!(
        !home.path().join(".claude").exists(),
        "登记失败应零落盘，不产生任何目录"
    );
}

#[test]
fn install_rejects_corrupted_hooks_file_without_writing() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let agent = Agent::ClaudeCode;
    let layout = agent.definition().install.user;
    let settings = layout.hooks_file.resolve(home.path());
    fs::create_dir_all(settings.parent().expect("父目录")).expect("建目录");
    fs::write(&settings, r#"{"hooks":[]}"#).expect("种入损坏 hooks");

    let runner = FakeRunner::default();
    let exe = home.path().join("bin").join("forge");
    let env = Env {
        home: home.path(),
        project: project.path(),
        exe: &exe,
        runner: &runner,
    };
    let err = env
        .drive(agent, Scope::User, false, Some("claude"))
        .expect_err("损坏的 hooks 文件应报错");

    let InstallError::Io(e) = &err else {
        panic!("应归为 IO 错误：{err:?}");
    };
    assert_eq!(e.kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        err.to_string(),
        "安装写入失败：settings.json 的 hooks 不是对象",
        "错误应指明落点文件与原因"
    );
    assert!(runner.calls().is_empty(), "校验失败不应发起登记命令");
    assert!(
        !layout.skill_dir.resolve(home.path()).exists(),
        "校验失败应零落盘"
    );
    assert!(
        !layout.agents_dir.resolve(home.path()).exists(),
        "校验失败应零落盘"
    );
    assert_eq!(
        fs::read_to_string(&settings).expect("settings 应保留"),
        r#"{"hooks":[]}"#,
        "报错时落点文件零写入"
    );
}

#[test]
fn opencode_user_install_uninstall_roundtrip() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let runner = FakeRunner::default();
    let exe = home.path().join("bin").join("forge");
    let env = Env {
        home: home.path(),
        project: project.path(),
        exe: &exe,
        runner: &runner,
    };
    let agent = Agent::OpenCode;
    let layout = agent.definition().install.user;
    let root = home.path();

    let lines = env
        .drive(agent, Scope::User, false, None)
        .expect("OpenCode 用户级安装应成功");
    let mut expected = vec![
        (true, "opencode.json：已写入 forge 条目".to_owned()),
        (true, "hook 配置已写入".to_owned()),
    ];
    expected.extend(hint_lines(agent, Scope::User));
    assert_eq!(lines, expected);

    assert_skills_installed(agent, Scope::User, root);
    assert_experts_installed(agent, Scope::User, root);
    let mcp_file = layout
        .mcp_file
        .expect("OpenCode 应有 opencode.json")
        .resolve(root);
    assert_eq!(
        parse_json(&mcp_file),
        json!({
            "mcp": {
                "forge": {
                    "type": "local",
                    "command": [exe.to_string_lossy(), "mcp"]
                }
            }
        })
    );
    assert_eq!(
        fs::read_to_string(
            layout
                .agents_md
                .expect("OpenCode 用户级应有 AGENTS.md")
                .resolve(root)
        )
        .expect("AGENTS.md 应存在"),
        managed_block_only(agent)
    );
    let hooks_file = layout.hooks_file.resolve(root);
    let hooks_text = fs::read_to_string(&hooks_file).expect("plugins/forge.ts 应存在");
    assert!(hooks_text.contains("forge-studio:managed-hook:begin"));

    let lines = env
        .drive(agent, Scope::User, true, None)
        .expect("OpenCode 用户级卸载应成功");
    assert_eq!(
        lines,
        vec![
            (true, "opencode.json：已移除 forge 条目".to_owned()),
            (true, "hook 配置已移除".to_owned()),
        ]
    );
    assert_assets_cleaned(agent, Scope::User, root);
    assert!(
        !layout
            .agents_md
            .expect("OpenCode 用户级应有 AGENTS.md")
            .resolve(root)
            .exists()
    );
    assert!(!hooks_file.exists(), "全关后 plugins/forge.ts 应物理删除");
    assert_eq!(parse_json(&mcp_file), json!({ "mcp": {} }));
}

#[test]
fn opencode_project_install_uninstall_roundtrip() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let runner = FakeRunner::default();
    let exe = home.path().join("bin").join("forge");
    let env = Env {
        home: home.path(),
        project: project.path(),
        exe: &exe,
        runner: &runner,
    };
    let agent = Agent::OpenCode;
    let layout = agent.definition().install.project;
    let root = project.path();

    let lines = env
        .drive(agent, Scope::Project, false, None)
        .expect("OpenCode 项目级安装应成功");
    let mut expected = vec![
        (true, "opencode.json：已写入 forge 条目".to_owned()),
        (true, "hook 配置已写入".to_owned()),
    ];
    expected.extend(hint_lines(agent, Scope::Project));
    assert_eq!(lines, expected);

    assert_skills_installed(agent, Scope::Project, root);
    assert_experts_installed(agent, Scope::Project, root);
    let mcp_file = layout
        .mcp_file
        .expect("OpenCode 应有 opencode.json")
        .resolve(root);
    assert_eq!(
        parse_json(&mcp_file),
        json!({
            "mcp": {
                "forge": {
                    "type": "local",
                    "command": [exe.to_string_lossy(), "mcp"]
                }
            }
        })
    );
    assert!(layout.agents_md.is_none());
    let hooks_file = layout.hooks_file.resolve(root);
    assert!(hooks_file.exists());

    let lines = env
        .drive(agent, Scope::Project, true, None)
        .expect("OpenCode 项目级卸载应成功");
    assert_eq!(
        lines,
        vec![
            (true, "opencode.json：已移除 forge 条目".to_owned()),
            (true, "hook 配置已移除".to_owned()),
        ]
    );
    assert_assets_cleaned(agent, Scope::Project, root);
    assert!(!hooks_file.exists());
    assert_eq!(parse_json(&mcp_file), json!({ "mcp": {} }));
}
