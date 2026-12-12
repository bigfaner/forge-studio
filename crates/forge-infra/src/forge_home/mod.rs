//! forge 根四级发现。
//!
//! 按序探测，前三级以库文件 `{候选}/db/forge/forge.db` 已存在为命中条件，
//! 都不命中落到第四级并新建；第四级建目录失败带原因上抛，不折叠为未创建：
//!
//! 1. 环境变量 `FORGE_HOME`
//! 2. 环境变量 `DSH_HOME` 下的 `forge`
//! 3. `%APPDATA%\dsh-desktop\harness\forge`
//! 4. `~/.dsh/forge`

use std::fs;
use std::io;
use std::path::PathBuf;

use crate::ports::EnvProbe;

/// 命中的发现层级。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundLevel {
    /// 环境变量 `FORGE_HOME`。
    EnvForgeHome,
    /// 环境变量 `DSH_HOME` 下的 `forge`。
    EnvDshHome,
    /// `%APPDATA%\dsh-desktop\harness\forge`。
    AppData,
    /// `~/.dsh/forge`（兜底新建）。
    UserDefault,
}

/// 发现结果：根路径、层级与是否新建。
#[derive(Debug, Clone)]
pub struct ForgeHome {
    /// 解析到的 forge 根。
    pub root: PathBuf,
    /// 命中的层级。
    pub level: FoundLevel,
    /// 本级是否为新建（第四级建目录树时为真）。
    pub created: bool,
}

const DB_SUBDIR: [&str; 2] = ["db", "forge"];
const DB_FILE: &str = "forge.db";

/// 兜底根：主目录下的 `~/.dsh/forge`，无主目录时退进程工作目录。
#[must_use]
pub fn user_default_root(probe: &impl EnvProbe) -> PathBuf {
    probe
        .env_var("USERPROFILE")
        .or_else(|| probe.env_var("HOME"))
        .map_or_else(|| probe.cwd(), PathBuf::from)
        .join(".dsh")
        .join("forge")
}

/// forge 根四级发现。探测顺序与命中条件经 `EnvProbe` 注入。
///
/// # Errors
///
/// 前三级都不命中、落到第四级新建时，`create_dir_all` 失败原样上抛。
pub fn discover_forge_home(probe: &impl EnvProbe) -> Result<ForgeHome, io::Error> {
    let db_path = |root: &PathBuf| {
        let mut p = root.clone();
        for part in DB_SUBDIR {
            p.push(part);
        }
        p.join(DB_FILE)
    };

    let candidates = [
        (
            FoundLevel::EnvForgeHome,
            probe.env_var("FORGE_HOME").map(PathBuf::from),
        ),
        (
            FoundLevel::EnvDshHome,
            probe
                .env_var("DSH_HOME")
                .map(|home| PathBuf::from(home).join("forge")),
        ),
        (
            FoundLevel::AppData,
            probe.env_var("APPDATA").map(|base| {
                PathBuf::from(base)
                    .join("dsh-desktop")
                    .join("harness")
                    .join("forge")
            }),
        ),
    ];

    for (level, root) in candidates {
        if let Some(root) = root
            && probe.path_exists(&db_path(&root))
        {
            return Ok(ForgeHome {
                root,
                level,
                created: false,
            });
        }
    }

    let root = user_default_root(probe);
    let mut db_dir = root.clone();
    for part in DB_SUBDIR {
        db_dir.push(part);
    }
    fs::create_dir_all(&db_dir)?;
    Ok(ForgeHome {
        root,
        level: FoundLevel::UserDefault,
        created: true,
    })
}
