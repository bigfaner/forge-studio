//! Agent 集成页安装/卸载动作的进程内集成测试：临时目录作用户目录，
//! 组装真实 forge-agents 入口 `install::run`，eager_tool_names 与 forge-cli
//! 同源取 `forge_mcp::TOOL_NAMES`，命令执行器经 `InstallRequest.runner`
//! 注入测试自写替身（forge-infra 仅 dev-dependency），生产代码零测试开关。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use forge_agents::install::{AssetEnv, InstallError, InstallRequest, run};
use forge_agents::{AGENTS, Agent, EXPERTS, SKILLS, Scope, agents_dir, expert_file};
use forge_agents::{CapabilityKind, EntryStatus, capabilities};
use forge_infra::ports::{CommandRunner, RunError, RunOutput};
use serde_json::{Value, json};
use tempfile::TempDir;
use toml_edit::DocumentMut;

const SERVICE: &str = "forge";

/// 与 forge-cli 生产装配（crates/forge-cli/src/install）同一来源的 eager 工具清单。
fn eager_tools() -> &'static [&'static str] {
    &forge_mcp::TOOL_NAMES
}

type RunnerCalls = Arc<Mutex<Vec<(String, Vec<String>)>>>;

#[derive(Default)]
struct FakeRunner {
    calls: RunnerCalls,
}

impl FakeRunner {
    fn shared() -> (Arc<dyn CommandRunner>, RunnerCalls) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        (
            Arc::new(Self {
                calls: Arc::clone(&calls),
            }),
            calls,
        )
    }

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
            forge_home: self.home.path(),
            home_root: self.home.path(),
            project_root: self.project.path(),
            exe: &self.exe,
            runner: &self.runner,
            claude_command,
            now_utc: chrono::Utc::now(),
            eager_tool_names: eager_tools(),
            duplicate_override: None,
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
        forge_mcp::TOOL_NAMES.as_slice(),
        "注入值必须逐字等于 forge_mcp::TOOL_NAMES"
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

use forge_ui::integration_page::{IntegrationPage, IntegrationPageEnv, build_with_env};
use forge_ui::pages::{NavEvent, NavTarget, PageSeed};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, Render, Styled as _, TestAppContext,
    Window, WindowHandle, div,
};
use gpui_kit::{ElementId, px, size};

struct PageHost(Option<Entity<IntegrationPage>>);

impl Render for PageHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        match &self.0 {
            Some(page) => page.clone().into_any_element(),
            None => div().size_full().into_any_element(),
        }
    }
}

fn page_host(window: &Window, cx: &App) -> Entity<PageHost> {
    Root::read(window, cx)
        .view()
        .clone()
        .downcast::<PageHost>()
        .expect("host")
}

struct Actions {
    home: TempDir,
    user: TempDir,
    project: TempDir,
    window: WindowHandle<Root>,
}

impl Actions {
    fn new(cx: &mut TestAppContext) -> Self {
        Self::seeded(cx, |_, _, _| {})
    }

    fn seeded(cx: &mut TestAppContext, seed_data: impl FnOnce(&Path, &Path, &Path)) -> Self {
        Self::seeded_with(cx, seed_data, Self::env)
    }

    fn seeded_with(
        cx: &mut TestAppContext,
        seed_data: impl FnOnce(&Path, &Path, &Path),
        env: impl FnOnce(&Path, &Path) -> IntegrationPageEnv,
    ) -> Self {
        Self::seeded_for_agent(cx, Agent::Codex, seed_data, env)
    }

    fn seeded_for_agent(
        cx: &mut TestAppContext,
        agent: Agent,
        seed_data: impl FnOnce(&Path, &Path, &Path),
        env: impl FnOnce(&Path, &Path) -> IntegrationPageEnv,
    ) -> Self {
        cx.update(|cx| {
            gpui_kit::init(cx);
            forge_ui::apply_studio_theme(cx);
        });
        let home = TempDir::new().expect("forge");
        let user = TempDir::new().expect("user");
        let project = TempDir::new().expect("project");
        seed_data(home.path(), user.path(), project.path());
        let seed = PageSeed {
            selected_agent: Some(agent.definition().identity.display_name.into()),
            project_root: Some(project.path().to_owned()),
            project_name: Some("演示项目".into()),
            ..PageSeed::default()
        };
        let env = env(home.path(), user.path());
        let window = cx.add_window(|window, cx| {
            let page = build_with_env(window, cx, &seed, None, env);
            Root::new(cx.new(|_| PageHost(Some(page))), window, cx)
        });
        cx.run_until_parked();
        Self {
            home,
            user,
            project,
            window,
        }
    }

    fn env(home: &Path, user: &Path) -> IntegrationPageEnv {
        Self::env_with_exe(home, user, Some(home.join("forge")))
    }

    fn env_with_exe(home: &Path, user: &Path, exe: Option<PathBuf>) -> IntegrationPageEnv {
        IntegrationPageEnv {
            forge_home: home.to_owned(),
            user_root: user.to_owned(),
            exe,
            claude_command: None,
            runner: Arc::new(FakeRunner::default()),
        }
    }

    fn update<T>(&self, cx: &mut TestAppContext, f: impl FnOnce(&mut Window, &mut App) -> T) -> T {
        let result = cx
            .update_window(self.window.into(), |_, window, cx| {
                window.render_frame(cx);
                f(window, cx)
            })
            .expect("integration window");
        cx.run_until_parked();
        result
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        self.update(cx, |window, cx| window.click(id, cx));
    }

    fn present(&self, cx: &mut TestAppContext, id: &'static str) -> bool {
        self.update(cx, |window, _| window.try_find(id).is_some())
    }

    fn text(&self, cx: &mut TestAppContext, id: &'static str) -> String {
        self.update(cx, |window, _| {
            gpui_kit::base::test_support::texts(window)
                .iter()
                .find(|snapshot| snapshot.path().last() == Some(&id.into()))
                .expect("visible text")
                .text()
                .to_owned()
        })
    }

    fn page_debug(&self, cx: &mut TestAppContext) -> String {
        self.update(cx, |window, cx| {
            let page = page_host(window, cx).read(cx).0.clone().expect("page");
            format!("{:?}", page.read(cx))
        })
    }

    fn skill(&self, cx: &mut TestAppContext, id: &'static str, scope: Scope) -> PathBuf {
        let text = self.text(cx, id);
        let (name, _) = text.split_once('|').expect("name | metadata");
        assert!(SKILLS.iter().any(|(skill, _)| *skill == name));
        let root = match scope {
            Scope::Project => self.project.path(),
            Scope::User => self.user.path(),
        };
        Agent::Codex
            .definition()
            .install
            .layout(scope)
            .skill_dir
            .resolve(root)
            .join(name)
            .join("SKILL.md")
    }

    fn advance(cx: &mut TestAppContext, duration: Duration) {
        cx.background_executor.advance_clock(duration);
        cx.run_until_parked();
    }

    fn expire(cx: &mut TestAppContext) {
        Self::advance(cx, Duration::from_secs(6));
        Self::advance(cx, Duration::from_millis(250));
    }
}

#[gpui_kit::test]
fn page_assembles_with_injected_forge_exe_without_real_forge_cli(cx: &mut TestAppContext) {
    let bin = TempDir::new().expect("bin");
    let exe = bin.path().join("forge");
    fs::write(&exe, "").expect("write forge placeholder");
    let app = Actions::seeded_with(
        cx,
        |_, _, _| {},
        |home, user| Actions::env_with_exe(home, user, Some(exe.clone())),
    );

    let debug = app.page_debug(cx);
    assert!(
        debug.contains(&format!("exe: Some({:?})", exe.display().to_string())),
        "{debug}"
    );
    assert!(
        app.present(cx, "integration-row-0-user-cell-act"),
        "行内安装入口应可用"
    );
    assert!(
        !app.present(cx, "integration-no-forge-cli"),
        "注入 exe 后不应提示未找到 Forge CLI"
    );
}

fn snapshot_root(root: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).expect("read dir") {
            let path = entry.expect("entry").path();
            out.push(
                path.strip_prefix(root)
                    .expect("under root")
                    .display()
                    .to_string(),
            );
            if path.is_dir() {
                walk(root, &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

static NAV_EVENTS: Mutex<Vec<NavEvent>> = Mutex::new(Vec::new());
thread_local! {
    static NAV_SUBSCRIPTION: std::cell::RefCell<Option<gpui_kit::Subscription>> =
        const { std::cell::RefCell::new(None) };
}

#[gpui_kit::test]
fn page_assembles_without_forge_exe_and_shows_banner(cx: &mut TestAppContext) {
    let app = Actions::seeded_with(
        cx,
        |_, _, _| {},
        |home, user| Actions::env_with_exe(home, user, None),
    );
    app.update(cx, |window, cx| {
        let page = page_host(window, cx).read(cx).0.clone().expect("page");
        let subscription = cx.subscribe(&page, |_, event: &NavEvent, _| {
            NAV_EVENTS.lock().expect("nav events").push(event.clone());
        });
        NAV_SUBSCRIPTION.with(|slot| *slot.borrow_mut() = Some(subscription));
    });

    let debug = app.page_debug(cx);
    assert!(debug.contains("exe: None"), "{debug}");
    assert!(
        debug.contains(&format!(
            "forge_home: {:?}",
            app.home.path().display().to_string()
        )),
        "{debug}"
    );
    assert!(
        app.present(cx, "integration-no-forge-cli"),
        "exe 为 None 时页头下应有未找到 Forge CLI 横幅"
    );
    assert_eq!(
        app.text(cx, "integration-no-forge-cli-text"),
        "未找到 Forge CLI，去设置指定路径",
        "横幅文案逐字"
    );
    app.click(cx, "integration-go-settings");
    assert_eq!(
        *NAV_EVENTS.lock().expect("nav events"),
        vec![NavEvent {
            target: NavTarget::Settings,
            selection: None,
        }],
        "「去设置」应经 NavEvent 跳转设置页"
    );
}

#[gpui_kit::test]
fn page_with_forge_exe_hides_banner(cx: &mut TestAppContext) {
    let bin = TempDir::new().expect("bin");
    let exe = bin.path().join("forge");
    fs::write(&exe, "").expect("write forge placeholder");
    let app = Actions::seeded_with(
        cx,
        |_, _, _| {},
        |home, user| Actions::env_with_exe(home, user, Some(exe.clone())),
    );

    assert!(
        !app.present(cx, "integration-no-forge-cli"),
        "exe 注入后横幅应消失"
    );
    assert!(
        !app.present(cx, "integration-go-settings"),
        "「去设置」随横幅一起消失"
    );
}

#[gpui_kit::test]
fn mcp_row_summary_shows_placeholder_without_forge_exe(cx: &mut TestAppContext) {
    let app = Actions::seeded_with(
        cx,
        |_, _, _| {},
        |home, user| Actions::env_with_exe(home, user, None),
    );
    app.click(cx, "integration-search-input");
    app.update(cx, |window, cx| window.input("\" mcp", cx));
    cx.run_until_parked();

    let meta = app.text(cx, "integration-row-0-entry");
    assert!(meta.contains("|MCP · Forge 内置 · "), "{meta}");
    let summary = meta.rsplit_once("· ").expect("summary").1;
    assert_eq!(
        summary, "\"<Forge CLI 路径>\" mcp",
        "未找到 Forge CLI 时命令摘要应以占位路径展示"
    );
    assert!(
        app.present(cx, "integration-row-0-placeholder"),
        "占位摘要应作为独立元素渲染"
    );
}

#[gpui_kit::test]
fn without_forge_exe_no_action_writes_anything(cx: &mut TestAppContext) {
    let (runner, runner_calls) = FakeRunner::shared();
    let app = Actions::seeded_with(
        cx,
        |home, _, _| {
            capabilities::create_skill(home, "enabled-item").expect("skill");
        },
        |home, user| IntegrationPageEnv {
            forge_home: home.to_owned(),
            user_root: user.to_owned(),
            exe: None,
            claude_command: None,
            runner,
        },
    );
    let user_before = snapshot_root(app.user.path());
    let project_before = snapshot_root(app.project.path());

    assert!(
        app.update(cx, |window, _| window.find("install-to-agent").disabled()) == Some(true),
        "未找到 Forge CLI 时「整体安装」保持禁用"
    );
    app.click(cx, "install-to-agent");
    assert!(!app.present(cx, "overall-blocks"), "禁用按钮不应打开对话框");
    app.click(cx, "integration-row-0-user-cell-act");
    app.click(cx, "integration-row-0-project-cell-act");
    cx.run_until_parked();

    assert!(
        runner_calls.lock().expect("调用记录锁").is_empty(),
        "exe 为 None 时命令执行器零调用"
    );
    assert_eq!(
        snapshot_root(app.user.path()),
        user_before,
        "用户目录零写入"
    );
    assert_eq!(
        snapshot_root(app.project.path()),
        project_before,
        "项目目录零写入"
    );
}

#[gpui_kit::test]
fn inline_install_and_project_uninstall_undo_only_the_clicked_scope(cx: &mut TestAppContext) {
    let app = Actions::new(cx);
    let user = app.skill(cx, "integration-row-0-entry", Scope::User);
    let project = app.skill(cx, "integration-row-0-entry", Scope::Project);
    app.click(cx, "integration-row-0-user-cell-act");
    assert!(user.is_file() && !project.exists());
    Actions::advance(cx, Duration::from_millis(500));
    app.click(cx, "integration-undo-btn");
    assert!(!user.exists() && !project.exists());
    Actions::expire(cx);
    app.click(cx, "integration-row-0-project-cell-act");
    assert!(!user.exists() && project.is_file());
    let installed = fs::read(&project).expect("project skill");
    assert!(app.present(cx, "integration-undo-btn"));
    Actions::expire(cx);
    assert!(!app.present(cx, "integration-undo-btn"));
    app.click(cx, "integration-row-0-project-cell-act");
    assert!(!project.exists());
    Actions::advance(cx, Duration::from_millis(500));
    app.click(cx, "integration-undo-btn");
    assert_eq!(fs::read(project).expect("restored"), installed);
    assert!(!user.exists());
}

#[gpui_kit::test]
fn user_uninstall_needs_explicit_confirmation_with_the_target_path(cx: &mut TestAppContext) {
    let app = Actions::new(cx);
    let path = app.skill(cx, "integration-row-0-entry", Scope::User);
    app.click(cx, "integration-row-0-user-cell-act");
    Actions::expire(cx);
    app.click(cx, "integration-row-0-user-cell-act");
    assert!(path.is_file());
    let body = app.text(cx, "single-confirm-body");
    assert!(
        body.contains("用户级")
            && body.contains(&path.display().to_string())
            && body.contains("影响")
    );
    app.click(cx, "cancel");
    assert!(path.is_file());
    app.click(cx, "integration-row-0-user-cell-act");
    app.click(cx, "ok");
    assert!(!path.exists());
    assert!(!app.present(cx, "integration-undo-btn"));
}

#[gpui_kit::test]
fn batch_scope_skips_existing_rows_and_success_toast_expires(cx: &mut TestAppContext) {
    let app = Actions::new(cx);
    let first = app.skill(cx, "integration-row-0-entry", Scope::User);
    let second = app.skill(cx, "integration-row-1-entry", Scope::User);
    let project = app.skill(cx, "integration-row-1-entry", Scope::Project);
    app.click(cx, "integration-row-0-user-cell-act");
    Actions::expire(cx);
    app.click(cx, "integration-row-0-check");
    app.click(cx, "integration-row-1-check");
    app.click(cx, "batch-install");
    assert_eq!(
        app.text(cx, "batch-confirm-summary"),
        "将执行 1 项，跳过 1 项"
    );
    app.click(cx, "scope-choice-project");
    assert_eq!(
        app.text(cx, "batch-confirm-summary"),
        "将执行 2 项，跳过 0 项"
    );
    assert!(!project.exists());
    app.click(cx, "batch-confirm-ok");
    assert!(first.is_file() && project.is_file() && !second.exists());
    assert_eq!(app.update(cx, |w, cx| w.notifications(cx).len()), 1);
    Actions::expire(cx);
    assert!(app.update(cx, |w, cx| w.notifications(cx).is_empty()));
    app.click(cx, "integration-row-1-check");
    app.click(cx, "batch-uninstall");
    app.click(cx, "scope-choice-project");
    app.click(cx, "batch-confirm-ok");
    assert!(!project.exists() && first.is_file());
}

#[gpui_kit::test]
fn partial_batch_keeps_errors_and_retries_only_failures_from_both_actions(cx: &mut TestAppContext) {
    let app = Actions::new(cx);
    let first = app.skill(cx, "integration-row-0-entry", Scope::User);
    let second = app.skill(cx, "integration-row-1-entry", Scope::User);
    let blocker = second.parent().expect("skill parent");
    fs::create_dir_all(blocker.parent().expect("skills")).expect("skills directory");
    fs::write(blocker, b"locked").expect("entry blocked by file");
    app.click(cx, "integration-row-0-check");
    app.click(cx, "integration-row-1-check");
    app.click(cx, "batch-install");
    app.click(cx, "batch-confirm-ok");
    assert!(first.is_file() && !second.exists());
    assert!(app.text(cx, "integration-row-1-entry").contains("失败"));
    app.update(cx, |w, _| {
        assert_eq!(w.find("integration-row-0-check").checked(), Some(false));
        assert_eq!(w.find("integration-row-1-check").checked(), Some(true));
    });
    Actions::expire(cx);
    assert!(app.present(cx, "batch-retry-toast-btn"));
    assert!(app.present(cx, "batch-retry"));
    fs::write(&first, b"preserve successful row").expect("marker");
    app.click(cx, "batch-retry");
    Actions::expire(cx);
    assert!(app.present(cx, "batch-retry-toast-btn"));
    fs::remove_file(blocker).expect("remove test fixture");
    app.click(cx, "batch-retry-toast-btn");
    app.update(cx, |window, cx| window.hover("integration-row-1-entry", cx));
    assert_eq!(fs::read(&first).expect("first"), b"preserve successful row");
    assert!(second.is_file());
    Actions::expire(cx);
    assert!(!app.present(cx, "batch-retry"));
    assert!(app.update(cx, |w, cx| w.notifications(cx).is_empty()));
}

#[gpui_kit::test]
fn batch_and_retry_keep_original_project_when_the_active_view_changes(cx: &mut TestAppContext) {
    let app = Actions::new(cx);
    let other = TempDir::new().expect("other project");
    let first = app.skill(cx, "integration-row-0-entry", Scope::Project);
    let second = app.skill(cx, "integration-row-1-entry", Scope::Project);
    let blocker = second.parent().expect("skill parent");
    fs::create_dir_all(blocker.parent().expect("skills")).expect("skills directory");
    fs::write(blocker, b"locked").expect("entry blocked by file");
    app.click(cx, "integration-row-0-check");
    app.click(cx, "integration-row-1-check");
    app.click(cx, "batch-install");
    app.click(cx, "scope-choice-project");
    app.update(cx, |window, cx| {
        let host = page_host(window, cx);
        let original = host.read(cx).0.clone().expect("original page");
        window.click("batch-confirm-ok", cx);
        assert!(original.read(cx).state().busy);
        assert!(!first.exists());
        let seed = PageSeed {
            selected_agent: Some(Agent::Codex.definition().identity.display_name.into()),
            project_root: Some(other.path().to_owned()),
            project_name: Some("另一个项目".into()),
            ..PageSeed::default()
        };
        let env = Actions::env(app.home.path(), app.user.path());
        let page = build_with_env(window, cx, &seed, None, env);
        host.update(cx, |host, cx| {
            host.0 = Some(page);
            cx.notify();
        });
    });
    assert!(first.is_file() && !second.exists());
    assert!(app.present(cx, "integration-row-0-project-cell-act"));
    assert!(!app.present(cx, "batch-retry"));
    Actions::expire(cx);
    assert!(app.present(cx, "batch-retry-toast-btn"));
    fs::write(&first, b"preserve existing success").expect("marker");
    fs::remove_file(blocker).expect("remove blocker");
    app.update(cx, |window, cx| {
        window.click("batch-retry-toast-btn", cx);
        assert!(!second.exists());
        page_host(window, cx).update(cx, |host, cx| {
            host.0 = None;
            cx.notify();
        });
    });
    assert!(second.is_file());
    assert_eq!(
        fs::read(first).expect("first"),
        b"preserve existing success"
    );
    assert_eq!(
        fs::read_dir(other.path()).expect("other project").count(),
        0
    );
    assert_eq!(fs::read_dir(app.user.path()).expect("user").count(), 0);
}

#[gpui_kit::test]
fn overall_dialog_counts_checked_agents_and_writes_only_their_targets(cx: &mut TestAppContext) {
    let app = Actions::seeded(cx, |home, _, _| {
        capabilities::create_skill(home, "enabled-item").expect("skill");
        capabilities::create_skill(home, "disabled-item").expect("skill");
        capabilities::set_enabled(home, CapabilityKind::Skill, "disabled-item", false)
            .expect("disable");
    });
    app.click(cx, "install-to-agent");
    assert_eq!(app.text(cx, "overall-title"), "安装全部托管项");
    app.update(cx, |window, _| {
        assert_eq!(window.find("confirm-install").label(), Some("执行安装 (1)"));
        assert_eq!(window.find("scope-choice-user").label(), Some("用户目录"));
        assert_eq!(
            window.find("scope-choice-project").label(),
            Some("项目 演示项目")
        );
    });
    app.click(cx, "overall-agent-codex");
    app.update(cx, |window, _| {
        let confirm = window.find("confirm-install");
        assert_eq!(confirm.label(), Some("执行安装 (0)"));
        assert_eq!(confirm.disabled(), Some(true));
    });
    app.click(cx, "overall-agent-claude");
    assert!(app.text(cx, "overall-blocks").contains("CLAUDE.md"));
    app.click(cx, "overall-agent-claude");
    app.click(cx, "overall-agent-agy");
    app.click(cx, "overall-agent-codex");
    let selected = [Agent::Antigravity, Agent::Codex];
    let summary = app.text(cx, "overall-blocks");
    assert!(!summary.contains("CLAUDE.md"));
    let mut total = 0;
    for agent in selected {
        let def = agent.definition();
        let layout = def.install.user;
        let count = SKILLS.len() + EXPERTS.len() + 1 + def.hook.install.entries.len() + 1;
        total += count;
        assert!(
            summary.contains(
                &layout
                    .agents_md
                    .expect("managed block")
                    .resolve(app.user.path())
                    .display()
                    .to_string()
            )
        );
    }
    assert_eq!(
        app.text(cx, "overall-total"),
        format!("预计影响 {total} 条")
    );
    app.update(cx, |w, _| {
        assert_eq!(w.find("confirm-install").label(), Some("执行安装 (2)"));
    });
    app.click(cx, "confirm-install");
    assert_eq!(app.update(cx, |w, cx| w.notifications(cx).len()), 2);
    for agent in selected {
        assert!(skill_file(agent, app.user.path(), "enabled-item").is_file());
        assert!(!skill_file(agent, app.user.path(), "disabled-item").exists());
    }
    assert!(!skill_file(Agent::ClaudeCode, app.user.path(), "enabled-item").exists());
    app.click(cx, "uninstall-from-agent");
    assert_eq!(app.text(cx, "overall-title"), "卸载全部托管项");
    app.update(cx, |w, _| {
        assert_eq!(w.find("confirm-uninstall").label(), Some("执行卸载 (1)"));
    });
    app.click(cx, "scope-choice-project");
    assert!(!app.text(cx, "overall-blocks").contains("AGENTS.md"));
    assert!(app.present(cx, "overall-shared-skills"));
    assert!(
        app.text(cx, "overall-paths-codex")
            .contains(&app.project.path().display().to_string())
    );
    app.click(cx, "scope-choice-user");
    app.click(cx, "overall-agent-agy");
    app.click(cx, "confirm-uninstall");
    for agent in selected {
        assert!(!skill_file(agent, app.user.path(), "enabled-item").exists());
    }
}

fn overall_action(app: &Actions, cx: &mut TestAppContext, scope: Scope, uninstall: bool) {
    app.update(cx, Window::clear_notifications);
    Actions::advance(cx, Duration::from_millis(500));
    assert!(app.update(cx, |w, cx| w.notifications(cx).is_empty()));
    app.click(
        cx,
        if uninstall {
            "uninstall-from-agent"
        } else {
            "install-to-agent"
        },
    );
    if scope == Scope::Project {
        app.click(cx, "scope-choice-project");
    }
    app.click(
        cx,
        if uninstall {
            "confirm-uninstall"
        } else {
            "confirm-install"
        },
    );
    assert_eq!(app.update(cx, |w, cx| w.notifications(cx).len()), 1);
}

fn assert_custom_state(app: &Actions, scope: Scope, expected: EntryStatus) {
    let root = if scope == Scope::User {
        app.user.path()
    } else {
        app.project.path()
    };
    let cap = app.home.path().join("capabilities");
    let records: capabilities::digests::DigestsFile =
        serde_json::from_slice(&fs::read(cap.join("digests.json")).expect("records"))
            .expect("digests");
    for (kind, name, table) in [
        (CapabilityKind::Skill, "custom-skill", &records.skills),
        (CapabilityKind::Expert, "custom-expert", &records.experts),
    ] {
        assert_eq!(
            capabilities::status(app.home.path(), kind, name, Agent::Codex, scope, root, true)
                .status,
            expected
        );
        let entry = &table[name];
        let agent = Agent::Codex.definition().identity.cli_name;
        let digest = match scope {
            Scope::User => entry.agents.get(agent),
            Scope::Project => entry
                .projects
                .values()
                .next()
                .and_then(|p| p.agents.get(agent)),
        };
        let actual = capabilities::on_disk_digest(kind, Agent::Codex, scope, root, name)
            .expect("disk digest");
        assert_eq!(digest.cloned().flatten(), actual);
    }
    assert_eq!(
        capabilities::on_disk_digest(CapabilityKind::Skill, Agent::Codex, scope, root, "disabled")
            .expect("disabled"),
        None
    );
}

#[gpui_kit::test]
fn overall_actions_use_injected_home_and_track_each_scope(cx: &mut TestAppContext) {
    let app = Actions::seeded(cx, |home, _, _| {
        capabilities::create_skill(home, "custom-skill").expect("skill");
        capabilities::save_expert(
            home,
            "custom-expert",
            "---\nname: custom-expert\ndescription: Example\n---\nbody\n",
        )
        .expect("expert");
        capabilities::create_skill(home, "disabled").expect("skill");
        capabilities::set_enabled(home, CapabilityKind::Skill, "disabled", false).expect("disable");
    });
    for scope in [Scope::User, Scope::Project] {
        overall_action(&app, cx, scope, false);
        assert_custom_state(&app, scope, EntryStatus::Installed);
    }
    overall_action(&app, cx, Scope::Project, true);
    assert_custom_state(&app, Scope::Project, EntryStatus::Missing);
    assert_custom_state(&app, Scope::User, EntryStatus::Installed);
    overall_action(&app, cx, Scope::User, true);
    assert_custom_state(&app, Scope::User, EntryStatus::Missing);
}

fn save_custom_version(home: &Path, kind: CapabilityKind, version: &str) {
    let source = format!("---\nname: undo-example\ndescription: Example\n---\n{version}\n");
    match kind {
        CapabilityKind::Skill => capabilities::save_skill(
            home,
            "undo-example",
            &std::collections::BTreeMap::from([
                (PathBuf::from("SKILL.md"), source.into_bytes()),
                (PathBuf::from("docs").join(version), vec![0, 255, 1]),
            ]),
        ),
        CapabilityKind::Expert => capabilities::save_expert(home, "undo-example", &source),
    }
    .expect("save custom version");
}

fn check_update_undo(
    cx: &mut TestAppContext,
    kind: CapabilityKind,
    scope: Scope,
    button: &'static str,
) {
    let name = "undo-example";
    let app = Actions::seeded(cx, |home, user, project| {
        save_custom_version(home, kind, "old-version");
        let env = AssetEnv {
            scope,
            home_root: user,
            project_root: project,
            now_utc: chrono::Utc::now(),
        };
        match kind {
            CapabilityKind::Skill => {
                capabilities::install_custom_skill(home, Agent::Codex, &env, name, &mut |_, _| {})
            }
            CapabilityKind::Expert => {
                capabilities::install_custom_expert(home, Agent::Codex, &env, name, &mut |_, _| {})
            }
        }
        .expect("install previous version");
        save_custom_version(home, kind, "new-version");
    });
    let root = match scope {
        Scope::User => app.user.path(),
        Scope::Project => app.project.path(),
    };
    let definition = Agent::Codex.definition();
    let path = match kind {
        CapabilityKind::Skill => definition
            .install
            .layout(scope)
            .skill_dir
            .resolve(root)
            .join(name)
            .join("SKILL.md"),
        CapabilityKind::Expert => {
            expert_file(definition, &agents_dir(definition, scope, root), name)
        }
    };
    let before = fs::read(&path).expect("before");
    let status = || {
        capabilities::status(app.home.path(), kind, name, Agent::Codex, scope, root, true).status
    };
    let rendered = || {
        capabilities::rendered_digest(app.home.path(), kind, name, Agent::Codex).expect("canonical")
    };
    let canonical = rendered();
    assert_eq!(status(), EntryStatus::Stale);
    app.click(cx, "integration-search-input");
    app.update(cx, |w, cx| w.input(name, cx));
    assert!(app.text(cx, "integration-row-0-entry").starts_with(name));
    app.click(cx, button);
    assert!(
        fs::read_to_string(&path)
            .expect("updated")
            .contains("new-version")
    );
    assert_eq!(status(), EntryStatus::Installed);
    Actions::advance(cx, Duration::from_millis(500));
    app.click(cx, "integration-undo-btn");
    assert_eq!(fs::read(&path).expect("old restored"), before);
    assert_eq!(rendered(), canonical);
    assert_eq!(status(), EntryStatus::Stale);
    if kind == CapabilityKind::Skill {
        let docs = path.parent().expect("skill").join("docs");
        assert_eq!(
            fs::read(docs.join("old-version")).expect("restored binary"),
            [0, 255, 1]
        );
        assert!(!docs.join("new-version").exists());
    }
}

#[gpui_kit::test]
fn undo_user_skill_update_restores_old_tree(cx: &mut TestAppContext) {
    check_update_undo(
        cx,
        CapabilityKind::Skill,
        Scope::User,
        "integration-row-0-user-cell-act",
    );
}

#[gpui_kit::test]
fn undo_project_expert_update_restores_rendered_file(cx: &mut TestAppContext) {
    check_update_undo(
        cx,
        CapabilityKind::Expert,
        Scope::Project,
        "integration-row-0-project-cell-act",
    );
}

fn seed_stale_claude_project_mcp(project: &Path) {
    fs::write(
        project.join(".mcp.json"),
        serde_json::to_string_pretty(&json!({
            "mcpServers": {
                SERVICE: {
                    "command": "/old/bin/forge",
                    "args": ["mcp"],
                    "env": { "FORGE_HOME": "/old/forge-home" }
                }
            }
        }))
        .expect("序列化过期条目"),
    )
    .expect("种入 Claude 项目级 .mcp.json");
}

fn claude_project_mcp_entry(project: &Path) -> Value {
    let text = fs::read_to_string(project.join(".mcp.json")).expect("读取 .mcp.json");
    serde_json::from_str::<Value>(&text).expect("解析 .mcp.json")
}

fn row_text(app: &Actions, cx: &mut TestAppContext, id: &str) -> Option<String> {
    let id = ElementId::Name(id.to_owned().into());
    app.update(cx, |window, _| {
        gpui_kit::base::test_support::texts(window)
            .iter()
            .find(|snapshot| snapshot.path().last() == Some(&id))
            .map(|snapshot| snapshot.text().to_owned())
    })
}

fn reveal_all_rows(app: &Actions, cx: &mut TestAppContext) {
    gpui_kit::VisualTestContext::from_window(app.window.into(), cx)
        .simulate_resize(size(px(1280.), px(2400.)));
    cx.run_until_parked();
}

fn mcp_row_ix(app: &Actions, cx: &mut TestAppContext) -> usize {
    (0..64)
        .find(|ix| {
            row_text(app, cx, &format!("integration-row-{ix}-entry"))
                .is_some_and(|text| text.starts_with(&format!("{SERVICE}|")))
        })
        .expect("MCP 行")
}

fn assert_mcp_row_rewritten_as_current(app: &Actions) {
    let exe = app.home.path().join("forge");
    let entry = claude_project_mcp_entry(app.project.path());
    assert_eq!(
        entry["mcpServers"][SERVICE]["command"],
        json!(exe.display().to_string())
    );
    assert_eq!(
        entry["mcpServers"][SERVICE].get("env"),
        None,
        "重装后应清除残留硬编码 env.FORGE_HOME"
    );
    assert_eq!(
        mcp_row(app)
            .write_scope_cell(Scope::Project)
            .expect("项目级落点")
            .state,
        forge_ui::catalog::CellState::Status(EntryStatus::Installed),
        "重写后重扫应回到已安装"
    );
}

fn mcp_row(app: &Actions) -> forge_ui::catalog::IntegrationRow {
    forge_ui::catalog::scan_integration_rows(
        AGENTS
            .iter()
            .position(|agent| *agent == Agent::ClaudeCode)
            .expect("Claude 序号"),
        app.home.path(),
        app.user.path(),
        Some(app.project.path()),
        Some(&app.home.path().join("forge")),
    )
    .rows
    .into_iter()
    .find(|row| row.kind == forge_ui::catalog::IntegrationKind::Mcp)
    .expect("MCP 行")
}

#[gpui_kit::test]
fn stale_mcp_row_shows_pending_update_and_update_rewrites_with_overwrite(cx: &mut TestAppContext) {
    let (runner, calls) = FakeRunner::shared();
    let app = Actions::seeded_for_agent(
        cx,
        Agent::ClaudeCode,
        |_, _, project| seed_stale_claude_project_mcp(project),
        |home, user| IntegrationPageEnv {
            runner: Arc::clone(&runner),
            ..Actions::env(home, user)
        },
    );
    reveal_all_rows(&app, cx);
    let ix = mcp_row_ix(&app, cx);
    let act = format!("integration-row-{ix}-project-cell-act");
    assert_eq!(
        mcp_row(&app)
            .write_scope_cell(Scope::Project)
            .unwrap()
            .state,
        forge_ui::catalog::CellState::Status(EntryStatus::Stale),
        "已登记但内容过期的项目级格应为待更新"
    );
    assert_eq!(
        app.update(cx, |window, _| window
            .find(act.clone())
            .label()
            .map(str::to_owned)),
        Some("更新".to_owned()),
        "Stale 的行内动作应为「更新」"
    );
    assert_eq!(
        mcp_row(&app)
            .write_scope_cell(Scope::User)
            .expect("用户级落点")
            .state,
        forge_ui::catalog::CellState::Registry,
        "用户级注册表形态维持「注册表（需手工核对）」"
    );

    app.click(cx, act);
    assert_mcp_row_rewritten_as_current(&app);
    assert!(
        calls.lock().expect("调用记录锁").is_empty(),
        "文件形态的更新不经外部命令"
    );
}

#[gpui_kit::test]
fn batch_install_includes_stale_mcp_row_and_rewrites_it(cx: &mut TestAppContext) {
    let app = Actions::seeded_for_agent(
        cx,
        Agent::ClaudeCode,
        |_, _, project| seed_stale_claude_project_mcp(project),
        Actions::env,
    );
    reveal_all_rows(&app, cx);
    let ix = mcp_row_ix(&app, cx);
    app.click(cx, format!("integration-row-{ix}-check"));
    app.click(cx, "batch-install");
    app.click(cx, "scope-choice-project");
    let summary = app.text(cx, "batch-confirm-summary");
    assert_eq!(
        summary, "将执行 1 项，跳过 0 项",
        "待更新 MCP 行应纳入批量安装而非跳过"
    );
    app.click(cx, "batch-confirm-ok");
    assert_mcp_row_rewritten_as_current(&app);
}

#[gpui_kit::test]
fn overall_install_rewrites_stale_mcp_entry_for_skip_host(cx: &mut TestAppContext) {
    let app = Actions::seeded_for_agent(
        cx,
        Agent::ClaudeCode,
        |_, _, project| seed_stale_claude_project_mcp(project),
        Actions::env,
    );
    app.click(cx, "install-to-agent");
    app.update(cx, |window, _| {
        assert_eq!(window.find("confirm-install").label(), Some("执行安装 (1)"));
    });
    app.click(cx, "scope-choice-project");
    app.click(cx, "confirm-install");
    assert_mcp_row_rewritten_as_current(&app);
}
