//! MCP 页正本卡「待更新」胶囊与说明行、未找到 Forge CLI 时的片段位：
//! 壳内导航到 MCP 页，按真实读面（临时 HOME 下预置的 Agent 配置）断言作用域行与卡体。
//!
//! 用户级根取自 `HOME` 环境变量，走隔离子进程：runner 持临时 FORGE_HOME 起子进程
//! 执行内层 `#[gpui_kit::test]`，避免测试进程共享真实环境。

#![expect(
    clippy::expect_used,
    reason = "集成测试夹具与断言：expect 失败即测试失败"
)]
#![expect(
    clippy::default_trait_access,
    reason = "装载器类型未经 crate 根 re-export，按既有壳测试口径写 Default"
)]

use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;
use std::sync::Arc;

use forge_agents::views::McpRegistered;
use forge_agents::{AGENTS, Agent, McpFormat, Scope};
use forge_ui::Studio;
use forge_ui::mcp_page::McpPage;
#[cfg(unix)]
use forge_ui::mcp_page::{McpStatus, card_status, detail_reason};
use forge_ui::pages::project::tree_source::load_tree_rail;
use forge_ui::pages::{NavTarget, PageId};
use forge_ui::studio_read::{list_projects, stderr_diag_sink};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, ElementId, Entity, TestAppContext, Window, WindowHandle};

const ISOLATION_MARKER: &str = "FORGE_MCP_PAGE_ISOLATED";
const SERVICE: &str = "forge";
const CARD: &str = "mcp-card";
#[cfg(unix)]
const STALE_PILL: &str = "tag-用户级 · 待更新";
const REGISTERED_PILL: &str = "tag-用户级 · 已登记";
const REASON_ROW: &str = "mcp-user-reason";
const SNIPPET_MISSING: &str = "mcp-snippet-missing";
const SNIPPET_COPY: &str = "mcp-copy-snippet";

#[cfg(unix)]
const INNER_TESTS: [&str; 3] = [
    "stale_entry_shows_amber_pill_and_registered_facts",
    "current_entry_shows_registered_without_reason",
    "missing_forge_cli_renders_snippet_hint_instead_of_commands",
];

fn json_agent() -> (usize, Agent) {
    AGENTS
        .iter()
        .enumerate()
        .find(|(_, agent)| {
            matches!(
                agent.definition().install.user.mcp.format,
                McpFormat::JsonEntry | McpFormat::JsonEntryWithEagerTools
            )
        })
        .map(|(ix, agent)| (ix, *agent))
        .expect("存在 JSON 条目形态的 Agent")
}

fn mcp_file(agent: Agent, user_root: &Path) -> PathBuf {
    agent
        .definition()
        .install
        .user
        .mcp_file
        .expect("JSON 条目形态有 MCP 落点")
        .resolve(user_root)
}

fn seed_entry(file: &Path, command: Option<&str>, forge_home: Option<&str>) {
    let entry = serde_json::json!({
        "command": command,
        "env": { "FORGE_HOME": forge_home }
    });
    let root = serde_json::json!({ "mcpServers": { SERVICE: entry } });
    std::fs::create_dir_all(file.parent().expect("落点父目录")).expect("建配置目录");
    std::fs::write(
        file,
        serde_json::to_string_pretty(&root).expect("序列化夹具"),
    )
    .expect("写 MCP 配置夹具");
}

#[cfg(unix)]
fn write_executable(path: &Path) {
    std::fs::create_dir_all(path.parent().expect("父目录")).expect("建目录");
    std::fs::write(path, "#!/bin/sh\n").expect("写可执行文件");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("加执行位");
    }
}

fn read_face(agent: Agent, user_root: &Path, forge_home: &Path) -> forge_agents::McpView {
    let ix = AGENTS
        .iter()
        .position(|candidate| *candidate == agent)
        .expect("Agent 在清单内");
    let exe = forge_ui::catalog::forge_cli_location(forge_home).map(|location| location.path);
    forge_ui::catalog::mcp_view(
        ix,
        Scope::User,
        user_root,
        user_root,
        exe.as_deref(),
        forge_home,
    )
}

fn open_page(cx: &mut TestAppContext, agent_ix: usize) -> (WindowHandle<Root>, Entity<McpPage>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
    });
    let forge_home = forge_ui::catalog::forge_home();
    let mut entity = None;
    let window = cx.add_window(|window, cx| {
        let studio = cx.new(|cx| {
            Studio::with_loaders_at(
                &forge_home,
                Arc::new(|_, _| Default::default()),
                Arc::new(|root, reader| list_projects(root, &reader, stderr_diag_sink())),
                Arc::new(|_, _| Default::default()),
                Arc::new(|r, k| load_tree_rail(r, k, stderr_diag_sink())),
                cx,
            )
        });
        entity = Some(studio.clone());
        Root::new(studio, window, cx)
    });
    let studio = entity.expect("壳实体");
    cx.run_until_parked();
    studio.update(cx, |studio, _| {
        studio.navigate(NavTarget::AgentMcp, None);
    });
    let mut previous = None;
    for _ in 0..5 {
        render(window, cx);
        let page = studio.read_with(cx, |studio, _| {
            studio
                .page_view(PageId::Mcp)
                .expect("MCP 页已挂载")
                .downcast::<McpPage>()
                .expect("页面类型匹配")
        });
        if previous == Some(page.entity_id()) {
            break;
        }
        previous = Some(page.entity_id());
    }
    let page = previous.and_then(|_| {
        studio.read_with(cx, |studio, _| {
            studio
                .page_view(PageId::Mcp)
                .and_then(|view| view.downcast::<McpPage>().ok())
        })
    });
    let page = page.expect("MCP 页视图稳定");
    for _ in 0..40 {
        if page.read_with(cx, |page, _| page.load_is_ready()) {
            break;
        }
        cx.run_until_parked();
    }
    assert!(
        page.read_with(cx, |page, _| page.load_is_ready()),
        "装配完成后两级视图快照应就绪"
    );
    select_agent(window, cx, agent_ix);
    (window, page)
}

fn select_agent(window: WindowHandle<Root>, cx: &mut TestAppContext, agent_ix: usize) {
    cx.update_window(window.into(), |_, window, cx| {
        window.click("mcp-agent-picker", cx);
    })
    .expect("打开 Agent 选择器");
    cx.run_until_parked();
    for _ in 0..agent_ix {
        cx.update_window(window.into(), |_, window, cx| window.press("down", cx))
            .expect("下移一项");
    }
    cx.update_window(window.into(), |_, window, cx| window.press("enter", cx))
        .expect("确认选择");
    cx.run_until_parked();
}

fn render(window: WindowHandle<Root>, cx: &mut TestAppContext) {
    snapshot(window, cx, |_| ());
}

fn snapshot<T>(
    window: WindowHandle<Root>,
    cx: &mut TestAppContext,
    read: impl FnOnce(&mut Window) -> T,
) -> T {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        read(window)
    })
    .expect("渲染窗口")
}

fn visible(window: WindowHandle<Root>, cx: &mut TestAppContext, id: &'static str) -> bool {
    cx.update_window(window.into(), |_, window, _| {
        window.try_find(id).is_some_and(|element| element.visible())
    })
    .expect("查找元素")
}

fn in_card(window: WindowHandle<Root>, cx: &mut TestAppContext, id: &'static str) -> bool {
    snapshot(window, cx, |window| {
        window
            .within(ElementId::from(CARD))
            .try_find(id)
            .is_some_and(|element| element.visible())
    })
}

#[cfg(unix)]
#[gpui_kit::test]
fn stale_entry_shows_amber_pill_and_registered_facts(cx: &mut TestAppContext) {
    if !require_isolated() {
        return;
    }
    let user_root = forge_ui::mcp_page::user_root();
    let forge_home = forge_ui::catalog::forge_home();
    let (ix, agent) = json_agent();
    write_executable(&forge_infra::forge_home::forge_cli_path(&forge_home));
    seed_entry(
        &mcp_file(agent, &user_root),
        Some("/old/bin/forge"),
        Some(&forge_home.display().to_string()),
    );

    let (window, _page) = open_page(cx, ix);
    assert!(
        in_card(window, cx, STALE_PILL),
        "用户级作用域行应显示「待更新」"
    );
    assert!(
        visible(window, cx, REASON_ROW),
        "过期条目展开态应有「说明」行"
    );
    let reason = detail_reason(&read_face(agent, &user_root, &forge_home));
    assert!(
        reason
            .as_deref()
            .is_some_and(|reason| reason.contains("/old/bin/forge")),
        "说明行内容来自读面带回的登记 command：{reason:?}"
    );
    assert!(
        !in_card(window, cx, REGISTERED_PILL),
        "过期条目不得显示「已登记」"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn current_entry_shows_registered_without_reason(cx: &mut TestAppContext) {
    if !require_isolated() {
        return;
    }
    let user_root = forge_ui::mcp_page::user_root();
    let forge_home = forge_ui::catalog::forge_home();
    let (ix, agent) = json_agent();
    let exe = forge_infra::forge_home::forge_cli_path(&forge_home);
    write_executable(&exe);
    seed_entry(
        &mcp_file(agent, &user_root),
        Some(&exe.display().to_string()),
        Some(&forge_home.display().to_string()),
    );

    let view = read_face(agent, &user_root, &forge_home);
    assert!(matches!(view.registered, Ok(McpRegistered::Registered(_))));
    assert_eq!(card_status(&view), McpStatus::Ready);

    let (window, _page) = open_page(cx, ix);
    assert!(
        in_card(window, cx, REGISTERED_PILL),
        "用户级作用域行应显示「已登记」"
    );
    assert!(
        !in_card(window, cx, STALE_PILL),
        "一致条目不得显示「待更新」"
    );
    assert!(!visible(window, cx, REASON_ROW), "一致条目不渲染「说明」行");
    assert!(
        visible(window, cx, SNIPPET_COPY),
        "已定位 Forge CLI 时渲染配置片段"
    );
}

#[gpui_kit::test]
fn missing_forge_cli_renders_snippet_hint_instead_of_commands(cx: &mut TestAppContext) {
    if !require_isolated() {
        return;
    }
    let user_root = forge_ui::mcp_page::user_root();
    let forge_home = forge_ui::catalog::forge_home();
    assert!(
        forge_ui::catalog::forge_cli_location(&forge_home).is_none(),
        "夹具前提：隔离环境内未定位 Forge CLI"
    );
    let (ix, agent) = json_agent();
    seed_entry(
        &mcp_file(agent, &user_root),
        Some("/old/bin/forge"),
        Some("/old/home"),
    );

    assert!(
        matches!(
            read_face(agent, &user_root, &forge_home).registered,
            Ok(McpRegistered::Registered(_))
        ),
        "未定位时不比对内容，读面维持已登记"
    );

    let (window, _page) = open_page(cx, ix);
    assert!(
        in_card(window, cx, REGISTERED_PILL),
        "用户级作用域行状态按读面给「已登记」"
    );
    assert!(
        visible(window, cx, REASON_ROW),
        "未定位时「说明」行写明现在登记的 command 与 FORGE_HOME"
    );
    assert!(
        visible(window, cx, SNIPPET_MISSING),
        "片段位应渲染「未找到 Forge CLI，无法生成配置片段」提示行"
    );
    assert!(!visible(window, cx, SNIPPET_COPY), "不渲染配置片段复制按钮");
    assert!(
        !visible(window, cx, "mcp-copy-register"),
        "不渲染占位登记命令"
    );
}

/// Windows 无合法假 CLI：文本 forge.exe 过不了 version 身份探针，隔离进程组只在 Unix 跑。
#[cfg(unix)]
#[test]
fn mcp_page_runs_in_isolated_process() {
    let exe = std::env::current_exe().expect("定位测试可执行文件");
    for name in INNER_TESTS {
        let home = tempfile::tempdir().expect("临时根");
        let empty_path = home.path().join("empty-path");
        std::fs::create_dir_all(&empty_path).expect("建空 PATH 目录");
        let status = Command::new(&exe)
            .arg("--exact")
            .arg(name)
            .arg("--nocapture")
            .env(ISOLATION_MARKER, "1")
            .env("FORGE_HOME", home.path())
            .env("USERPROFILE", home.path())
            .env("HOME", home.path())
            .env("CARGO_HOME", home.path())
            .env("PATH", &empty_path)
            .env_remove("FORGE_CLI_PATH")
            .status()
            .expect("启动隔离子进程");
        assert!(status.success(), "MCP 页集成测试 {name} 在隔离进程内失败");
    }
}

fn require_isolated() -> bool {
    std::env::var_os(ISOLATION_MARKER).is_some()
}
