//! 目录工具：forge_dirs（目录事实单源与键发现面）与 forge_resolve_path（带参键解析）。
//!
//! 名字与参数同 dsh 内置工具（参照 forge-paths.ts @ 91a4736d）；目录数据单源
//! forge-infra::forge_dirs 注册表，本文件不含第二份目录数据。只读。

use forge_infra::forge_dirs::{DirParams, DirSources, registry, resolve};
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::errors::ForgeMcpError;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::spec_tools::{dyn_tool_route, non_empty};

/// forge_dirs 的注册名。
pub const DIRS_TOOL_NAME: &str = "forge_dirs";
/// forge_resolve_path 的注册名。
pub const RESOLVE_TOOL_NAME: &str = "forge_resolve_path";

/// 两个目录工具的注册名清单（顺序 = 注册序）。
pub const DIR_TOOL_NAMES: [&str; 2] = [DIRS_TOOL_NAME, RESOLVE_TOOL_NAME];

/// 目录双工具的路由装配（处理器同步无 await，闭包内直包 `ready` future）。
pub(crate) fn dir_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![
        dyn_tool_route::<ForgeDirsArgs>(
            DIRS_TOOL_NAME,
            "Query forge directory facts — the single source of truth for directory paths and the discovery face for every declared directory key. Omit dirKey to list all declared keys: parameterless entries come with their absolute dir; parameterized entries list the params they need and are resolved with forge_resolve_path. Give dirKey for one entry. Read-only.",
            |server, args| Box::pin(std::future::ready(handle_forge_dirs(&server.ctx, args))),
        )?,
        dyn_tool_route::<ForgeResolvePathArgs>(
            RESOLVE_TOOL_NAME,
            "Resolve a parameterized forge directory key to its absolute form. dest is a controlled enum generated from the declared entries with params; give slug/localId as the entry declares. The dependency chain (base dir of a parameterized key) resolves through the same registry — you cannot pick an anchor or pass a free-form path. Read-only.",
            |server, args| {
                Box::pin(std::future::ready(handle_forge_resolve_path(
                    &server.ctx,
                    args,
                )))
            },
        )?,
    ])
}

fn dir_error(message: impl Into<String>) -> ForgeMcpError {
    ForgeMcpError::spec_with("ERR_DIR_PATH_INVALID", message, json!({}))
}

/// 目录键（注册序）描述（`ERR_DIR_PATH_INVALID` 拒绝时点名合法集）。
fn describe_destinations(entries: &[forge_infra::forge_dirs::DirKeyEntry]) -> String {
    entries
        .iter()
        .filter(|e| !e.params.is_empty())
        .map(|e| format!("{} (requires: {})", e.key, e.params.join(", ")))
        .collect::<Vec<_>>()
        .join("; ")
}

/// 本次调用的目录事实来源（forge 根取发现链，workspaceRoot = 规范化检出根）。
fn dir_sources(ctx: &ServerCtx, address: &crate::tools::context::ProjectAddress) -> DirSources {
    DirSources {
        forge_home: ctx.resolver.forge_home(),
        workspace_root: address.workspace_root.clone(),
        project_root: address.project_root.clone(),
    }
}

/// forge 目录参数校验：不得含路径分隔符或 `..`。
fn is_valid_dir_param(value: &str) -> bool {
    !value.is_empty() && !value.contains(['/', '\\']) && !value.contains("..")
}

fn handle_forge_dirs(ctx: &ServerCtx, args: ForgeDirsArgs) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let dir_key = non_empty(args.dir_key);
    let entries = registry();
    if let Some(key) = dir_key.as_deref()
        && !entries.iter().any(|e| e.key == key)
    {
        return Err(dir_error(format!(
            "unknown dirKey '{key}' — legal keys: {}",
            entries.iter().map(|e| e.key).collect::<Vec<_>>().join(", ")
        )));
    }
    let sources = dir_sources(ctx, &address);
    // 无参形态解析：带参条目参数缺席被解析器跳过（不报错）——行集仍逐键列出。
    let resolved =
        resolve(&entries, &sources, &DirParams::new()).map_err(|e| dir_error(e.to_string()))?;
    let paths: Vec<Value> = resolved
        .dirs
        .iter()
        .filter(|d| dir_key.as_deref().is_none_or(|k| d.key == k))
        .map(|d| {
            if d.params.is_empty() {
                json!({
                    "dirKey": d.key,
                    "dir": d.dir.as_ref().map_or(Value::Null, |p| json!(p.to_string_lossy())),
                    "description": d.description,
                })
            } else {
                json!({
                    "dirKey": d.key,
                    "dir": Value::Null,
                    "params": d.params,
                    "description": d.description,
                })
            }
        })
        .collect();
    let receipt = json!({ "ok": true, "paths": paths });
    serde_json::to_string_pretty(&receipt).map_err(|e| ForgeMcpError::serve(e.to_string()))
}

fn handle_forge_resolve_path(
    ctx: &ServerCtx,
    args: ForgeResolvePathArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let entries = registry();
    let entry = entries.iter().find(|e| e.key == args.dest);
    let entry = match entry {
        Some(e) if !e.params.is_empty() => e,
        _ => {
            return Err(dir_error(format!(
                "unknown dest '{}' — legal destinations: {}",
                args.dest,
                describe_destinations(&entries)
            )));
        }
    };
    let slug = non_empty(args.slug);
    let local_id = non_empty(args.local_id);
    let mut params = DirParams::new();
    for name in entry.params {
        let value = match *name {
            "slug" => slug.as_ref(),
            "localId" => local_id.as_ref(),
            _ => None,
        };
        let Some(value) = value else {
            return Err(dir_error(format!(
                "{} requires: {} (missing: {name})",
                entry.key,
                entry.params.join(", ")
            )));
        };
        if !is_valid_dir_param(value) {
            return Err(dir_error(format!(
                "forge 目录参数不合法：{name}={value:?}（不得含路径分隔符或 '..'）"
            )));
        }
        params.insert((*name).to_owned(), value.to_owned());
    }
    let sources = dir_sources(ctx, &address);
    let resolved = resolve(&entries, &sources, &params).map_err(|e| dir_error(e.to_string()))?;
    let dir = match resolved.get(entry.key).and_then(|d| d.dir.clone()) {
        Some(path) => path.to_string_lossy().into_owned(),
        None => String::new(),
    };
    let used: Value = params
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect::<serde_json::Map<String, Value>>()
        .into();
    let receipt = json!({ "ok": true, "dest": entry.key, "params": used, "dir": dir });
    serde_json::to_string_pretty(&receipt).map_err(|e| ForgeMcpError::serve(e.to_string()))
}

// ── 入参结构体（serde 派生 + schemars 派生 inputSchema，字段逐项对齐 dsh schema）──

/// forge_dirs 入参。
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ForgeDirsArgs {
    /// 目录键。
    #[schemars(
        with = "String",
        description = "Directory key to look up (any key from the full listing); omitted = list all entries."
    )]
    #[serde(default, rename = "dirKey")]
    pub dir_key: Option<String>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

/// forge_resolve_path 入参。
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ForgeResolvePathArgs {
    /// 带参目录键。
    #[schemars(
        with = "String",
        description = "Directory key with params — controlled enum generated from the declared entries: spec.dir (requires: slug); spec.dossier_dir (requires: slug, localId). Unknown dest is rejected with the legal set."
    )]
    pub dest: String,
    /// 容器 slug。
    #[schemars(
        with = "String",
        description = "Container slug (feature directory name or proposal slug) — required by entries listing slug."
    )]
    #[serde(default)]
    pub slug: Option<String>,
    /// 任务局部 id。
    #[schemars(
        with = "String",
        description = "Task local id (e.g. 1.1 / fix-1) — required by entries listing localId."
    )]
    #[serde(default, rename = "localId")]
    pub local_id: Option<String>,
    /// 项目检出根。
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}
