use forge_infra::ports::{Canonicalize, Clock, CommandRunner, EnvProbe};
use forge_spec::service::SpecService;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::service::serve_server;
use rmcp::transport::io::stdio;
use rmcp::{ServerHandler, tool_handler};
use std::path::PathBuf;
use std::sync::Arc;

use crate::db::BlockingDb;
use crate::errors::ForgeMcpError;
use crate::tools::context::ProjectResolver;
use crate::tools::{
    checkpoint_tools, dir_tools, milestone_tools, restore, roadmap_tools, schedule_tools,
    spec_tools, task_cards_tools, task_query_tools, task_settle_tools, task_transition_tools,
};

#[derive(Clone)]
pub struct ServerDeps {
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
}

impl std::fmt::Debug for ServerCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerCtx").finish_non_exhaustive()
    }
}

impl ServerCtx {
    #[must_use]
    pub fn new(deps: ServerDeps, db: BlockingDb) -> Self {
        let resolver =
            ProjectResolver::new(deps.probe, deps.canonicalize, Arc::clone(&deps.runner));
        let task_conn = db.shared_conn();
        Self {
            db,
            task_conn,
            resolver,
            clock: deps.clock,
            runner: deps.runner,
        }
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
        Ok(Self { ctx, tool_router })
    }
}

#[expect(
    clippy::unused_async_trait_impl,
    reason = "rmcp tool_handler 宏生成的 async handler 无 await 点，形状由 SDK 决定"
)]
#[tool_handler(router = self.tool_router, name = "forge", version = "0.1.0")]
impl ServerHandler for ForgeServer {}

pub fn open_service(deps: &ServerDeps) -> Result<SpecService, ForgeMcpError> {
    let home = forge_infra::forge_home::discover_forge_home(&ProbeRef(&deps.probe))
        .map_err(|e| ForgeMcpError::serve(format!("forge 根兜底目录创建失败：{e}")))?;
    let shared = crate::db::open_forge_db(&home.root, deps.clock.as_ref())?;
    Ok(SpecService::from_shared(shared))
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
