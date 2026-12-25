#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use chrono::{DateTime, TimeZone, Utc};
use forge_infra::ports::{Canonicalize, Clock, CommandRunner, EnvProbe, RunError, RunOutput};
use forge_mcp::db::BlockingDb;
use forge_mcp::server::{ForgeServer, ServerCtx, ServerDeps};
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use rmcp::model::{CallToolRequestParams, InitializeResult};
use rmcp::service::{RoleClient, RoleServer, RunningService, serve_directly};
use serde_json::{Value, json};

pub(crate) fn test_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 15, 8, 0, 0)
        .single()
        .expect("固定时刻非法")
}

static TEST_NOW: LazyLock<DateTime<Utc>> = LazyLock::new(test_now);

pub(crate) struct TestProbe {
    pub forge_home: PathBuf,
    pub cwd: PathBuf,
}

impl EnvProbe for TestProbe {
    fn env_var(&self, name: &str) -> Option<String> {
        (name == "FORGE_HOME").then(|| self.forge_home.to_string_lossy().into_owned())
    }

    fn path_exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn cwd(&self) -> PathBuf {
        self.cwd.clone()
    }
}

pub(crate) struct TestCanonicalize;

impl Canonicalize for TestCanonicalize {
    fn canonical(&self, path: &Path) -> std::io::Result<PathBuf> {
        fs::canonicalize(path)
    }
}

pub(crate) struct TestRunner;

impl CommandRunner for TestRunner {
    fn run(
        &self,
        _program: &str,
        _args: &[&str],
        _cwd: Option<&Path>,
    ) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "test runner always fails".to_owned(),
            timed_out: false,
        })
    }
}

pub(crate) struct TestClock;

impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> {
        *TEST_NOW
    }
}

pub(crate) struct TestSession {
    _guard: tempfile::TempDir,
    pub forge_home: PathBuf,
    pub project_root: PathBuf,
    pub client: RunningService<RoleClient, ()>,
    pub _server: RunningService<RoleServer, ForgeServer>,
}

pub(crate) fn session_with_deps(
    guard: tempfile::TempDir,
    forge_home: PathBuf,
    project_root: PathBuf,
    deps: ServerDeps,
) -> TestSession {
    // 预建临时库使 discover_forge_home 命中 FORGE_HOME，避免回退写入用户真实目录。
    forge_spec::service::SpecService::open(&forge_home, deps.clock.as_ref()).expect("预建库失败");
    let service = forge_mcp::server::open_service(&deps).expect("开库失败");
    let ctx = ServerCtx::new(deps, BlockingDb::new(service));
    let server = ForgeServer::new(ctx).expect("服务装配失败");
    let (server_end, client_end) = tokio::io::duplex(64 * 1024);
    let server = serve_directly::<RoleServer, _, _, _, _>(
        server,
        server_end,
        Some(rmcp::ClientHandler::get_info(&())),
    );
    let client = serve_directly::<RoleClient, _, _, _, _>(
        (),
        client_end,
        Some(InitializeResult::default().into()),
    );
    TestSession {
        _guard: guard,
        forge_home,
        project_root,
        client,
        _server: server,
    }
}

pub(crate) fn session() -> TestSession {
    let guard = tempfile::tempdir().expect("临时目录创建失败");
    #[cfg(unix)]
    let base = fs::canonicalize(guard.path()).expect("临时目录规范化失败");
    #[cfg(not(unix))]
    let base = guard.path().to_path_buf();
    let forge_home = base.join("forge-home");
    let project_root = base.join("project");
    fs::create_dir_all(&project_root).expect("项目根创建失败");
    let probe = Arc::new(TestProbe {
        forge_home: forge_home.clone(),
        cwd: project_root.clone(),
    });
    let deps = ServerDeps {
        expert_probe: fixed_expert_probe(&[]),
        probe,
        canonicalize: Arc::new(TestCanonicalize),
        runner: Arc::new(TestRunner),
        clock: Arc::new(TestClock),
    };
    session_with_deps(guard, forge_home, project_root, deps)
}

/// 专家探针替身注入的会话：装配点在测试侧组合根换装专家探针（生产装配恒用宿主探针）。
pub(crate) fn session_with_expert_probe(installed: &[&str]) -> TestSession {
    let guard = tempfile::tempdir().expect("临时目录创建失败");
    #[cfg(unix)]
    let base = fs::canonicalize(guard.path()).expect("临时目录规范化失败");
    #[cfg(not(unix))]
    let base = guard.path().to_path_buf();
    let forge_home = base.join("forge-home");
    let project_root = base.join("project");
    fs::create_dir_all(&project_root).expect("项目根创建失败");
    let probe = Arc::new(TestProbe {
        forge_home: forge_home.clone(),
        cwd: project_root.clone(),
    });
    let deps = ServerDeps {
        expert_probe: fixed_expert_probe(&[]),
        probe,
        canonicalize: Arc::new(TestCanonicalize),
        runner: Arc::new(TestRunner),
        clock: Arc::new(TestClock),
    };
    // 预建临时库使 discover_forge_home 命中 FORGE_HOME，避免回退写入用户真实目录。
    forge_spec::service::SpecService::open(&forge_home, &TestClock).expect("预建库失败");
    let service = forge_mcp::server::open_service(&deps).expect("开库失败");
    let mut ctx = ServerCtx::new(deps, BlockingDb::new(service));
    ctx.expert_probe = fixed_expert_probe(installed);
    let server = ForgeServer::new(ctx).expect("服务装配失败");
    let (server_end, client_end) = tokio::io::duplex(64 * 1024);
    let server = serve_directly::<RoleServer, _, _, _, _>(
        server,
        server_end,
        Some(rmcp::ClientHandler::get_info(&())),
    );
    let client = serve_directly::<RoleClient, _, _, _, _>(
        (),
        client_end,
        Some(InitializeResult::default().into()),
    );
    TestSession {
        _guard: guard,
        forge_home,
        project_root,
        client,
        _server: server,
    }
}

/// 专家探针固定替身：按注入清单回答存在性。
pub(crate) fn fixed_expert_probe(installed: &[&str]) -> Arc<dyn forge_mcp::render::ExpertProbe> {
    Arc::new(FixedExpertProbe {
        installed: installed.iter().map(|name| (*name).to_owned()).collect(),
    })
}

struct FixedExpertProbe {
    installed: Vec<String>,
}

impl forge_mcp::render::ExpertProbe for FixedExpertProbe {
    fn is_installed(&self, expert: &str, _ctx: &forge_mcp::render::ProbeContext<'_>) -> bool {
        self.installed.iter().any(|name| name == expert)
    }
}

pub(crate) fn project_key_of(project_root: &Path) -> String {
    let deps = forge_infra::project_key::ProjectKeyDeps {
        canonicalize: &TestCanonicalize,
        runner: &TestRunner,
    };
    forge_infra::project_key::resolve_project_key(project_root, &deps)
        .expect("项目键派生失败")
        .key
}

pub(crate) type ToolOutcome = Result<String, ToolError>;

#[derive(Debug)]
pub(crate) struct ToolError {
    pub code: String,
    pub message: String,
    pub data: Value,
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {} ({})", self.code, self.message, self.data)
    }
}

pub(crate) async fn call_tool(session: &TestSession, name: &str, arguments: Value) -> ToolOutcome {
    assert!(arguments.is_object(), "参数必须是 JSON 对象：{arguments}");
    let params: CallToolRequestParams =
        serde_json::from_value(json!({ "name": name, "arguments": arguments }))
            .expect("调用参数反序列化失败");
    match session.client.call_tool(params).await {
        Ok(result) => {
            let text = result
                .content
                .first()
                .and_then(|block| block.as_text().map(|t| t.text.clone()))
                .expect("回执应为文本块");
            Ok(text)
        }
        Err(rmcp::service::ServiceError::McpError(err)) => {
            let payload = err.data.unwrap_or(json!({}));
            Err(ToolError {
                code: payload
                    .get("code")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                message: err.message.to_string(),
                data: payload.get("data").cloned().unwrap_or(json!({})),
            })
        }
        Err(other) => panic!("未预期的服务错误：{other}"),
    }
}

pub(crate) fn ui_transition(session: &TestSession, slug: &str, to: SpecStatus, note: &str) {
    let key = project_key_of(&session.project_root);
    let service = forge_spec::service::SpecService::open(&session.forge_home, &TestClock)
        .expect("夹具服务开库失败");
    let writer = FsDocWriter {
        project_root: session.project_root.clone(),
    };
    service
        .transition_spec(
            &forge_spec::specs::TransitionSpecInput {
                project_key: key,
                slug: slug.to_owned(),
                to,
                note: Some(note.to_owned()),
                actor: forge_spec::specs::TransitionActor::Ui,
            },
            &writer,
            test_now(),
        )
        .expect("UI 流转失败");
}

/// 提取回执文本中 `marker` 后首个花括号平衡的 JSON 对象并解析为 `Value`，
/// 供按键序无关的按值断言使用——serde_json `preserve_order` 特性随构建所选
/// 包集合开关，回执内 JSON 对象键序会漂移，硬编码任一键序都会在另一种调用
/// 方式下复发。值内含花括号的字符串会破坏平衡扫描，仅适用于占位/路径值。
pub(crate) fn json_object_after(text: &str, marker: &str) -> Value {
    let from = text
        .find(marker)
        .unwrap_or_else(|| panic!("回执缺少 {marker}：{text}"));
    let open = from
        + marker.len()
        + text[from + marker.len()..].find('{').unwrap_or_else(|| {
            panic!("回执 {marker} 后缺少 JSON 对象：{text}");
        });
    let mut depth = 0usize;
    let mut close = None;
    for (i, ch) in text[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + i + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let raw = &text[open..close.expect("JSON 对象未闭合：{text}")];
    serde_json::from_str(raw).expect("回执内 JSON 解析失败")
}
