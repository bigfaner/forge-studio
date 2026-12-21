use forge_infra::ports::{Canonicalize, Clock, CommandRunner, EnvProbe};
use forge_project::service::BugService;
use forge_spec::service::SpecService;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::service::serve_server;
use rmcp::transport::io::stdio;
use rmcp::{ServerHandler, tool_handler};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use crate::db::BlockingDb;
use crate::errors::ForgeMcpError;
use crate::tools::claim_tools::ExpertProbe;
use crate::tools::context::ProjectResolver;
use crate::tools::{
    bug_tools, checkpoint_tools, claim_tools, dir_tools, milestone_tools, restore, roadmap_tools,
    schedule_tools, spec_tools, task_cards_tools, task_query_tools, task_settle_tools,
    task_transition_tools, triage_tools,
};

#[derive(Clone)]
pub struct ServerDeps {
    pub expert_probe: Arc<dyn ExpertProbe>,
    pub probe: Arc<dyn EnvProbe>,
    pub canonicalize: Arc<dyn Canonicalize>,
    pub runner: Arc<dyn CommandRunner>,
    pub clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for ServerDeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerDeps").finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct ServerCtx {
    pub db: BlockingDb,
    pub task_conn: forge_db::SharedConn,
    pub resolver: ProjectResolver,
    pub clock: Arc<dyn Clock>,
    pub runner: Arc<dyn CommandRunner>,
    /// agent 应用专家存在性探针：由装配层注入，claim 回执据此改派通用 worker。
    pub expert_probe: Arc<dyn ExpertProbe>,
    /// bug 台账服务：共享同一连接；工具层 `spawn_blocking` 直调，不经 `task_db_call!`。
    pub bug_service: Arc<BugService>,
}

impl std::fmt::Debug for ServerCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerCtx").finish_non_exhaustive()
    }
}

impl ServerCtx {
    #[must_use]
    pub fn new(deps: ServerDeps, db: BlockingDb) -> Self {
        let resolver = ProjectResolver::new(
            Arc::clone(&deps.probe),
            deps.canonicalize,
            Arc::clone(&deps.runner),
        );
        let expert_probe = deps.expert_probe;
        let task_conn = db.shared_conn();
        let mut bug_service = BugService::from_parts(
            db.shared_conn(),
            Arc::clone(&deps.runner),
            Arc::clone(&deps.clock),
        );
        // reporter 缺席的 fail-soft 留痕走 stderr 缝（stdio 传输面 stderr 不承载协议帧）。
        bug_service.set_on_git_soft_fail(Some(Box::new(|message| {
            let mut stderr = std::io::stderr();
            let _ = stderr.write_all(format!("bug service git soft-fail: {message}\n").as_bytes());
        })));
        let bug_service = Arc::new(bug_service);
        Self {
            db,
            task_conn,
            resolver,
            clock: deps.clock,
            runner: deps.runner,
            expert_probe,
            bug_service,
        }
    }

    /// 装配点换装专家探针（测试侧组合根注入替身；生产装配恒用 agent 应用 agents 目录探针）。
    #[must_use]
    pub fn with_expert_probe(mut self, probe: Arc<dyn ExpertProbe>) -> Self {
        self.expert_probe = probe;
        self
    }
}

#[derive(Debug)]
pub struct ForgeServer {
    pub ctx: ServerCtx,
    tool_router: ToolRouter<Self>,
}

impl ForgeServer {
    pub fn new(ctx: ServerCtx) -> Result<Self, ForgeMcpError> {
        let mut tool_router = ToolRouter::new();
        for route in spec_tools::spec_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in roadmap_tools::roadmap_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in milestone_tools::milestone_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in restore::restore_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in dir_tools::dir_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in task_cards_tools::task_card_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in task_query_tools::task_query_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in task_settle_tools::task_settle_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in task_transition_tools::task_transition_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in checkpoint_tools::checkpoint_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in schedule_tools::schedule_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in claim_tools::claim_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in triage_tools::triage_tool_routes()? {
            tool_router.add_route(route);
        }
        for route in bug_tools::bug_tool_routes()? {
            tool_router.add_route(route);
        }
        Ok(Self { ctx, tool_router })
    }
}

#[expect(
    clippy::unused_async_trait_impl,
    reason = "rmcp tool_handler 宏生成的 async handler 无 await 点，形状由 SDK 决定"
)]
#[tool_handler(router = self.tool_router, name = "forge", version = "0.5.0")]
impl ServerHandler for ForgeServer {}

pub fn open_service(deps: &ServerDeps) -> Result<SpecService, ForgeMcpError> {
    let home = forge_infra::forge_home::discover_forge_home(&ProbeRef(&deps.probe))
        .map_err(|e| ForgeMcpError::serve(format!("forge 根兜底目录创建失败：{e}")))?;
    report_forge_home(deps, &home);
    let shared = forge_compose::open_forge_db(&home.root, deps.clock.as_ref())
        .map_err(|e| ForgeMcpError::from_open(&e))?;
    Ok(SpecService::from_shared(shared))
}

/// 启动期把生效的 forge 根与来源打到标准错误（宿主日志）：
/// `FORGE_HOME` 只有在其下 db 已存在时才被采用，否则静默回退到宿主真实库——
/// 隔离是否成立只有这里能看见。
#[expect(
    clippy::print_stderr,
    reason = "启动诊断写标准错误，供宿主日志核对 forge 根来源"
)]
fn report_forge_home(deps: &ServerDeps, home: &forge_infra::forge_home::ForgeHome) {
    let db = forge_infra::forge_home::forge_db_path(&home.root);
    eprintln!(
        "forge mcp: FORGE_HOME 生效={}（来源={}，新建={}) db={}",
        home.root.display(),
        home.level.label(),
        home.created,
        db.display()
    );
    if home.level != forge_infra::forge_home::FoundLevel::EnvForgeHome
        && let Some(requested) = deps
            .probe
            .env_var("FORGE_HOME")
            .filter(|v| !v.trim().is_empty())
    {
        eprintln!(
            "forge mcp: 警告——FORGE_HOME={requested} 已设置但未采用：其下 db/forge/forge.db 不存在，已回退到上述来源。隔离场景请先在该目录预建空库或删除该变量。"
        );
    }
}

struct ProbeRef<'a>(&'a Arc<dyn EnvProbe>);

impl EnvProbe for ProbeRef<'_> {
    fn env_var(&self, name: &str) -> Option<String> {
        self.0.env_var(name)
    }

    fn path_exists(&self, path: &std::path::Path) -> bool {
        self.0.path_exists(path)
    }

    fn cwd(&self) -> PathBuf {
        self.0.cwd()
    }
}

pub fn serve_stdio(deps: ServerDeps) -> Result<(), ForgeMcpError> {
    let service = open_service(&deps)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| ForgeMcpError::serve(e.to_string()))?;
    runtime.block_on(async move {
        let server = ForgeServer::new(ServerCtx::new(deps, BlockingDb::new(service)))?;
        match serve_server(server, stdio()).await {
            Ok(running) => running
                .waiting()
                .await
                .map(|_| ())
                .map_err(|e| ForgeMcpError::serve(e.to_string())),
            Err(e) => Err(ForgeMcpError::serve(e.to_string())),
        }
    })
}
