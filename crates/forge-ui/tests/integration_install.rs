//! Agent 集成页安装/卸载动作的进程内集成测试：临时目录作用户目录，
//! 组装真实 forge-agents 入口 `install::run`，eager_tool_names 与 forge-cli
//! 同源取 `forge_mcp::tools::TOOL_NAMES`，命令执行器经 `InstallRequest.runner`
//! 注入测试自写替身（forge-infra 仅 dev-dependency），生产代码零测试开关。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use forge_agents::install::{InstallError, InstallRequest, run};
use forge_agents::{AGENTS, Agent, EXPERTS, SKILLS, Scope, agents_dir, expert_file};
use forge_infra::ports::{CommandRunner, RunError, RunOutput};
use serde_json::{Value, json};
use tempfile::TempDir;
use toml_edit::DocumentMut;

const SERVICE: &str = "forge";

/// 与 forge-cli 生产装配（crates/forge-cli/src/install）同一来源的 eager 工具清单。
fn eager_tools() -> &'static [&'static str] {
    &forge_mcp::tools::TOOL_NAMES
}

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

struct Fixture {
    home: TempDir,
    project: TempDir,
    runner: FakeRunner,
    exe: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        Self {
            home: TempDir::new().expect("临时用户目录"),
            project: TempDir::new().expect("临时项目目录"),
            runner: FakeRunner::default(),
            exe: PathBuf::from("Z:\\tools\\forge.exe"),
        }
    }

    fn drive(
        &self,
        agent: Agent,
        uninstall: bool,
        claude_command: Option<&str>,
    ) -> Result<Vec<String>, InstallError> {
        let request = InstallRequest {
            scope: Scope::User,
            uninstall,
            home_root: self.home.path(),
            project_root: self.project.path(),
            exe: &self.exe,
            runner: &self.runner,
            claude_command,
            now_utc: chrono::Utc::now(),
            eager_tool_names: eager_tools(),
            custom_skills: &[],
            custom_experts: &[],
        };
        let mut lines: Vec<String> = Vec::new();
        run(agent, &request, &mut |_, line| lines.push(line.to_owned())).map(|()| lines)
    }
}

fn user_layout(agent: Agent) -> forge_agents::Layout {
    agent.definition().install.user
}

fn skill_file(agent: Agent, home: &Path, name: &str) -> PathBuf {
    user_layout(agent)
        .skill_dir
        .resolve(home)
        .join(name)
        .join("SKILL.md")
}

fn agents_dir_of(agent: Agent, home: &Path) -> PathBuf {
    agents_dir(agent.definition(), Scope::User, home)
}

fn expert_path_of(agent: Agent, home: &Path, name: &str) -> PathBuf {
    expert_file(agent.definition(), &agents_dir_of(agent, home), name)
}

fn external_skill_dir(agent: Agent, home: &Path, name: &str) -> PathBuf {
    user_layout(agent).skill_dir.resolve(home).join(name)
}

/// 预置外部自建内容：一个清单外技能目录与一个清单外专家文件。
fn seed_external_entries(agent: Agent, fixture: &Fixture) -> (PathBuf, PathBuf) {
    let skill_dir = external_skill_dir(agent, fixture.home.path(), "my-own-skill");
    fs::create_dir_all(&skill_dir).expect("mkdir 外部技能目录");
    fs::write(skill_dir.join("SKILL.md"), "# 外部自建").expect("write 外部技能");
    let experts = agents_dir_of(agent, fixture.home.path());
    fs::create_dir_all(&experts).expect("mkdir 专家目录");
    let extension = agent.definition().install.expert_file.extension;
    let expert = experts.join(format!("outsider.{extension}"));
    fs::write(&expert, "外部专家档案").expect("write 外部专家");
    (skill_dir, expert)
}

fn assert_all_canonical_installed(agent: Agent, fixture: &Fixture) {
    let home = fixture.home.path();
    for (name, _) in SKILLS {
        assert!(
            skill_file(agent, home, name).is_file(),
            "技能 {name} 应落盘"
        );
    }
    for (name, _) in EXPERTS {
        assert!(
            expert_path_of(agent, home, name).is_file(),
            "专家 {name} 应落盘"
        );
    }
}

fn assert_all_canonical_cleared(agent: Agent, fixture: &Fixture) {
    let home = fixture.home.path();
    for (name, _) in SKILLS {
        assert!(
            !skill_file(agent, home, name).exists(),
            "卸载后技能 {name} 应移除"
        );
    }
    for (name, _) in EXPERTS {
        assert!(
            !expert_path_of(agent, home, name).exists(),
            "卸载后专家 {name} 应移除"
        );
    }
}

fn agent_with_user_mcp(predicate: impl Fn(forge_agents::McpFormat) -> bool) -> Agent {
    AGENTS
        .iter()
        .copied()
        .find(|agent| predicate(user_layout(*agent).mcp.format))
        .expect("存在匹配 MCP 形态的 Agent")
}

fn eager_json_agent() -> Agent {
    agent_with_user_mcp(|format| format == forge_agents::McpFormat::JsonEntryWithEagerTools)
}

fn registry_agent() -> Agent {
    agent_with_user_mcp(|format| format == forge_agents::McpFormat::Registry)
}

fn toml_agent() -> Agent {
    agent_with_user_mcp(|format| format == forge_agents::McpFormat::Toml)
}

#[test]
fn eager_tool_names_are_sourced_from_forge_mcp_tool_names() {
    let names = eager_tools();
    assert!(
        names.len() >= 2,
        "TOOL_NAMES 至少应含两个工具，与 forge-cli 取值同源"
    );
    assert_eq!(
        names,
        forge_mcp::tools::TOOL_NAMES.as_slice(),
        "注入值必须逐字等于 forge_mcp::tools::TOOL_NAMES"
    );
    let mut sorted = names.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len(), "工具清单不应有重复项");
}

#[test]
fn install_for_eager_json_agent_lands_skills_experts_and_mcp_entry() {
    let agent = eager_json_agent();
    let fixture = Fixture::new();
    let (external_skill, external_expert) = seed_external_entries(agent, &fixture);
    let mcp_file = user_layout(agent)
        .mcp_file
        .expect("eager JSON Agent 应有 MCP 落点")
        .resolve(fixture.home.path());
    fs::create_dir_all(mcp_file.parent().expect("MCP 落点父目录")).expect("mkdir 配置目录");
    fs::write(
        &mcp_file,
        json!({
            "otherSetting": "keep-me",
            "mcpServers": { "context7": { "command": "npx" } }
        })
        .to_string(),
    )
    .expect("预置外部 MCP 配置");

    let lines = fixture.drive(agent, false, None).expect("安装应成功");

    assert_all_canonical_installed(agent, &fixture);
    let root: Value = serde_json::from_str(&fs::read_to_string(&mcp_file).expect("MCP 配置应可读"))
        .expect("应为合法 JSON");
    let forge = &root["mcpServers"][SERVICE];
    assert_eq!(
        forge["command"],
        json!(fixture.exe.to_string_lossy().into_owned()),
        "登记命令应为注入的 forge 可执行文件绝对路径"
    );
    assert_eq!(forge["args"], json!(["mcp"]));
    let tools = forge["tools"].as_object().expect("tools 应为对象");
    assert_eq!(
        tools.len(),
        eager_tools().len(),
        "eager 工具条目数应与 TOOL_NAMES 一致"
    );
    for name in eager_tools() {
        assert_eq!(
            tools.get(*name).and_then(|tool| tool.get("eager")),
            Some(&Value::Bool(true)),
            "工具 {name} 应有一条 eager: true"
        );
    }
    assert_eq!(
        root["mcpServers"]["context7"],
        json!({ "command": "npx" }),
        "外部 MCP 条目不被波及"
    );
    assert_eq!(root["otherSetting"], json!("keep-me"), "顶层键不被波及");
    assert!(external_skill.is_dir(), "外部自建技能目录不被波及");
    assert!(external_expert.is_file(), "外部自建专家文件不被波及");
    assert!(
        lines.iter().any(|line| line.contains(SERVICE)),
        "MCP 写入应有报告行，不静默：{lines:?}"
    );
    assert!(
        fixture.runner.calls().is_empty(),
        "JSON 落点形态不经命令执行器登记"
    );
}

#[test]
fn uninstall_for_eager_json_agent_clears_entries_and_spares_external() {
    let agent = eager_json_agent();
    let fixture = Fixture::new();
    fixture.drive(agent, false, None).expect("安装应成功");
    let (external_skill, external_expert) = seed_external_entries(agent, &fixture);
    let mcp_file = user_layout(agent)
        .mcp_file
        .expect("eager JSON Agent 应有 MCP 落点")
        .resolve(fixture.home.path());
    fs::read_to_string(&mcp_file).expect("安装后 MCP 配置应存在");

    let lines = fixture.drive(agent, true, None).expect("卸载应成功");

    assert_all_canonical_cleared(agent, &fixture);
    let root: Value = serde_json::from_str(&fs::read_to_string(&mcp_file).expect("配置应保留"))
        .expect("应为合法 JSON");
    assert_eq!(
        root["mcpServers"].get(SERVICE),
        None,
        "卸载应移除 {SERVICE} 条目"
    );
    assert!(external_skill.is_dir(), "外部自建技能目录不被清场");
    assert!(external_expert.is_file(), "外部自建专家文件不被清场");
    assert!(
        lines.iter().any(|line| line.contains(SERVICE)),
        "卸载报告应逐行呈现：{lines:?}"
    );
    assert!(
        fixture.runner.calls().is_empty(),
        "JSON 落点形态的卸载不经命令执行器"
    );
}

#[test]
fn registry_agent_records_mcp_through_injected_runner_only() {
    let agent = registry_agent();
    let fixture = Fixture::new();
    let claude = "claude";

    fixture
        .drive(agent, false, Some(claude))
        .expect("安装应成功");

    assert_all_canonical_installed(agent, &fixture);
    let install_calls = fixture.runner.calls();
    assert_eq!(
        install_calls,
        vec![(
            claude.to_owned(),
            vec![
                "mcp".into(),
                "add".into(),
                "--scope".into(),
                "user".into(),
                SERVICE.to_owned(),
                "--".into(),
                fixture.exe.to_string_lossy().into_owned(),
                "mcp".into(),
            ],
        )],
        "登记应经替身执行器发起一次 claude mcp add"
    );

    fixture
        .drive(agent, true, Some(claude))
        .expect("卸载应成功");

    assert_all_canonical_cleared(agent, &fixture);
    let uninstall_calls = fixture.runner.calls();
    assert_eq!(uninstall_calls.len(), 2, "卸载应再发起一次移除命令");
    assert_eq!(
        uninstall_calls[1],
        (
            claude.to_owned(),
            vec!["mcp".into(), "remove".into(), SERVICE.to_owned()]
        ),
        "移除应经替身执行器发起 claude mcp remove forge"
    );
}

#[test]
fn toml_agent_lands_and_clears_mcp_entry_preserving_others() {
    let agent = toml_agent();
    let fixture = Fixture::new();
    let mcp_file = user_layout(agent)
        .mcp_file
        .expect("Toml Agent 应有 MCP 落点")
        .resolve(fixture.home.path());
    fs::create_dir_all(mcp_file.parent().expect("MCP 落点父目录")).expect("mkdir 配置目录");
    fs::write(
        &mcp_file,
        "# 其他 MCP 服务\n[mcp_servers.context7]\ncommand = \"npx\"\n",
    )
    .expect("预置外部 MCP 配置");

    fixture.drive(agent, false, None).expect("安装应成功");

    assert_all_canonical_installed(agent, &fixture);
    let doc = fs::read_to_string(&mcp_file)
        .expect("配置应可读")
        .parse::<DocumentMut>()
        .expect("应为合法 TOML");
    assert_eq!(
        doc["mcp_servers"][SERVICE]["command"].as_str(),
        Some(fixture.exe.to_string_lossy().as_ref()),
        "登记命令应为注入的 forge 可执行文件"
    );
    assert_eq!(
        doc["mcp_servers"]["context7"]["command"].as_str(),
        Some("npx"),
        "外部 MCP 条目不被波及"
    );
    assert!(doc.to_string().contains("# 其他 MCP 服务"), "注释保留");
    fixture.drive(agent, true, None).expect("卸载应成功");

    assert_all_canonical_cleared(agent, &fixture);
    let after = fs::read_to_string(&mcp_file)
        .expect("配置应保留")
        .parse::<DocumentMut>()
        .expect("应为合法 TOML");
    assert!(
        matches!(
            after["mcp_servers"].get(SERVICE),
            None | Some(toml_edit::Item::None)
        ),
        "forge 条目应移除"
    );
    assert_eq!(
        after["mcp_servers"]["context7"]["command"].as_str(),
        Some("npx"),
        "外部条目不被清场"
    );
    assert!(
        fixture.runner.calls().is_empty(),
        "Toml 落点形态不经命令执行器"
    );
}

#[test]
fn registry_agent_without_claude_fails_explicitly_before_any_write() {
    let agent = registry_agent();
    let fixture = Fixture::new();

    let error = fixture
        .drive(agent, false, None)
        .expect_err("claude 缺席时登记应显式报错");

    assert!(
        matches!(error, InstallError::Registry(_)),
        "缺席登记应报 Registry typed 变体：{error:?}"
    );
    assert!(fixture.runner.calls().is_empty(), "缺席时不应发起任何命令");
    assert_all_canonical_cleared(agent, &fixture);
}
