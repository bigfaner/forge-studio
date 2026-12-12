//! MCP 契约测试共用装配：测试缝替身、进程内传输会话与库直查助手。
//!
//! 经 rmcp 的进程内传输（tokio duplex 双端）驱动真实 ForgeServer，
//! 断言回执与错误码；台账与状态用第二连接直查临时库核对。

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

/// 固定测试时刻（UTC）。
pub(crate) fn test_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 15, 8, 0, 0)
        .single()
        .expect("固定时刻非法")
}

/// 固定时刻的懒加载缓存（Clock 替身返回值）。
static TEST_NOW: LazyLock<DateTime<Utc>> = LazyLock::new(test_now);

/// 环境探针替身：`FORGE_HOME` 指临时根，cwd 指临时项目根。
pub(crate) struct TestProbe {
    /// forge 根。
    pub forge_home: PathBuf,
    /// 进程工作目录。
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

/// 路径规范化替身：真实 `fs::canonicalize`。
pub(crate) struct TestCanonicalize;

impl Canonicalize for TestCanonicalize {
    fn canonical(&self, path: &Path) -> std::io::Result<PathBuf> {
        fs::canonicalize(path)
    }
}

/// 命令执行器替身：恒失败（非 worktree 路径不触达，worktree 路径按设计回退）。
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
        })
    }
}

/// 固定时钟替身。
pub(crate) struct TestClock;

impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> {
        *TEST_NOW
    }
}

/// 一次契约测试会话：临时 forge 根 + 临时项目根 + 进程内传输的客户端句柄。
pub(crate) struct TestSession {
    _guard: tempfile::TempDir,
    /// forge 根（库文件在 `db/forge/forge.db`）。
    pub forge_home: PathBuf,
    /// 项目检出根（作为 project_path 传入）。
    pub project_root: PathBuf,
    /// MCP 客户端句柄。
    pub client: RunningService<RoleClient, ()>,
    /// 服务端句柄（保持传输存活）。
    pub _server: RunningService<RoleServer, ForgeServer>,
}

/// 建会话：开库装配 + 服务组装 + duplex 双端 serve。
pub(crate) async fn session() -> TestSession {
    let guard = tempfile::tempdir().expect("临时目录创建失败");
    let forge_home = guard.path().join("forge-home");
    let project_root = guard.path().join("project");
    fs::create_dir_all(&project_root).expect("项目根创建失败");
    let probe = Arc::new(TestProbe {
        forge_home: forge_home.clone(),
        cwd: project_root.clone(),
    });
    let deps = ServerDeps {
        probe,
        canonicalize: Arc::new(TestCanonicalize),
        runner: Arc::new(TestRunner),
        clock: Arc::new(TestClock),
    };
    // 预建库文件：forge 根发现以前三级 `{候选}/db/forge/forge.db` 存在为命中条件，
    // 先在 FORGE_HOME 候选处开一次库（迁移到 v3）使其命中，保证服务写进临时根。
    forge_spec::service::SpecService::open(&forge_home, deps.clock.as_ref()).expect("预建库失败");
    let service = forge_mcp::server::open_service(&deps).expect("开库失败");
    let ctx = ServerCtx::new(deps, BlockingDb::new(service));
    let server = ForgeServer::new(ctx).expect("服务装配失败");
    let (server_end, client_end) = tokio::io::duplex(64 * 1024);
    // 进程内传输跳过初始化握手（serve_directly）：双端各自携带对端信息直连。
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

/// 项目键：与 ProjectResolver 同源派生（临时项目根，非 worktree → 回退键）。
pub(crate) fn project_key_of(project_root: &Path) -> String {
    let deps = forge_infra::project_key::ProjectKeyDeps {
        canonicalize: &TestCanonicalize,
        runner: &TestRunner,
    };
    forge_infra::project_key::resolve_project_key(project_root, &deps)
        .expect("项目键派生失败")
        .key
}

/// 工具调用结果：成功回执文本，或失败时的结构化错误。
pub(crate) type ToolOutcome = Result<String, ToolError>;

/// 工具调用失败形态。
#[derive(Debug)]
pub(crate) struct ToolError {
    /// 业务错误码（`ERR_*`）。
    pub code: String,
    /// 人读消息。
    pub message: String,
    /// 随码负载。
    pub data: Value,
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {} ({})", self.code, self.message, self.data)
    }
}

/// 调用工具：参数为 serde_json 值，反序列化为 `CallToolRequestParams`（non-exhaustive）。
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

/// UI 通道夹具流转：另开一个规格服务实例（同库 WAL 第二连接），
/// 经生产写径（actor=Ui，人专边合法通道）把规格推到目标态。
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
