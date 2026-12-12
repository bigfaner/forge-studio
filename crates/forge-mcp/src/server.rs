//! 服务骨架：rmcp Server + stdio 的同步入口（自建 tokio runtime）。
//!
//! 装配点发现 forge 根、开规格服务并放进 `Arc<Mutex<SpecService>>`（见
//! [`crate::db`]），随上下文分发给各工具 handler；stdout 只有 MCP 协议帧。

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
use crate::tools::{dir_tools, milestone_tools, restore, roadmap_tools, spec_tools};

/// 生产装配参数：测试缝的生产实现由 forge-cli 注入。
#[derive(Clone)]
pub struct ServerDeps {
    /// 环境探针。
    pub probe: Arc<dyn EnvProbe>,
    /// 路径规范化。
    pub canonicalize: Arc<dyn Canonicalize>,
    /// 命令执行器。
    pub runner: Arc<dyn CommandRunner>,
    /// 时钟。
    pub clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for ServerDeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerDeps").finish_non_exhaustive()
    }
}

/// 服务共享上下文：阻塞库、逐调用寻径器与时钟。
#[derive(Clone)]
pub struct ServerCtx {
    /// 阻塞库包装（进程内单连接随服务对象私有持有）。
    pub db: BlockingDb,
    /// 项目寻径器。
    pub resolver: ProjectResolver,
    /// 时钟。
    pub clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for ServerCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerCtx").finish_non_exhaustive()
    }
}

impl ServerCtx {
    /// 装配点组装：规格服务在装配点开好传入。
    #[must_use]
    pub fn new(deps: ServerDeps, db: BlockingDb) -> Self {
        let resolver = ProjectResolver::new(deps.probe, deps.canonicalize, deps.runner);
        Self {
            db,
            resolver,
            clock: deps.clock,
        }
    }
}

/// forge MCP 服务：工具清单在装配时按组注册。
#[derive(Debug)]
pub struct ForgeServer {
    /// 共享上下文。
    pub ctx: ServerCtx,
    tool_router: ToolRouter<Self>,
}

impl ForgeServer {
    /// 组装服务：装配时按组注册工具，清单由契约测试钉住。
    ///
    /// # Errors
    /// 任一工具入参 schema 派生失败时返回 [`ForgeMcpError`]（fail-closed，
    /// 不落成允许任意参数的空 schema）。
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
        Ok(Self { ctx, tool_router })
    }
}

#[expect(
    clippy::unused_async_trait_impl,
    reason = "rmcp tool_handler 宏生成的 async handler 无 await 点，形状由 SDK 决定"
)]
#[tool_handler(router = self.tool_router, name = "forge", version = "0.1.0")]
impl ServerHandler for ForgeServer {}

/// forge 根发现与开库：库文件 `{forge_root}/db/forge/forge.db` 由规格服务私有打开。
///
/// # Errors
/// 开库失败（版本差、版本超前、备份失败、库文件 IO）映射为开库错误码。
pub fn open_service(deps: &ServerDeps) -> Result<SpecService, ForgeMcpError> {
    let home = forge_infra::forge_home::discover_forge_home(&ProbeRef(&deps.probe))
        .map_err(|e| ForgeMcpError::serve(format!("forge 根兜底目录创建失败：{e}")))?;
    SpecService::open(&home.root, deps.clock.as_ref()).map_err(|e| ForgeMcpError::from_open(&e))
}

/// `&Arc<dyn EnvProbe>` → [`EnvProbe`] 的委托适配（`discover_forge_home` 收具体实现引用）。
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

/// 同步入口：自建 tokio runtime 驱动 rmcp 的 stdio 服务，stdin 关闭即返回。
///
/// # Errors
/// runtime 建立或服务装配失败时返回 [`ForgeMcpError`]（装配点按退出码 2 收口）。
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
