mod cli_locate;
mod placement;
pub mod settings;
pub mod zshrc;

use std::fs;
use std::io;
use std::path::PathBuf;

use crate::ports::EnvProbe;

pub use cli_locate::*;
pub use placement::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundLevel {
    EnvForgeHome,
    EnvDshHome,
    AppData,
    UserDefault,
}

impl FoundLevel {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::EnvForgeHome => "FORGE_HOME",
            Self::EnvDshHome => "DSH_HOME/forge",
            Self::AppData => "AppData",
            Self::UserDefault => "user-default",
        }
    }
}

#[must_use]
pub fn forge_db_path(root: &std::path::Path) -> PathBuf {
    DB_SUBDIR
        .iter()
        .fold(root.to_path_buf(), |p, part| p.join(part))
        .join(DB_FILE)
}

#[derive(Debug, Clone)]
pub struct ForgeHome {
    pub root: PathBuf,
    pub level: FoundLevel,
    pub created: bool,
}

const DB_SUBDIR: [&str; 2] = ["db", "forge"];
const DB_FILE: &str = "forge.db";

#[must_use]
pub fn user_default_root(probe: &impl EnvProbe) -> PathBuf {
    probe
        .env_var("USERPROFILE")
        .or_else(|| probe.env_var("HOME"))
        .map_or_else(|| probe.cwd(), PathBuf::from)
        .join(".dsh")
        .join("forge")
}

fn non_empty_env(probe: &impl EnvProbe, name: &str) -> Option<String> {
    probe.env_var(name).filter(|v| !v.trim().is_empty())
}

fn app_data_base(probe: &impl EnvProbe) -> Option<PathBuf> {
    if let Some(appdata) = non_empty_env(probe, "APPDATA") {
        return Some(PathBuf::from(appdata));
    }
    #[cfg(target_os = "macos")]
    {
        non_empty_env(probe, "HOME").map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
        })
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        non_empty_env(probe, "XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                non_empty_env(probe, "HOME").map(|home| PathBuf::from(home).join(".config"))
            })
    }
    #[cfg(not(unix))]
    {
        None
    }
}

pub fn discover_forge_home(probe: &impl EnvProbe) -> Result<ForgeHome, io::Error> {
    let candidates = [
        (
            FoundLevel::EnvForgeHome,
            non_empty_env(probe, "FORGE_HOME").map(PathBuf::from),
        ),
        (
            FoundLevel::EnvDshHome,
            non_empty_env(probe, "DSH_HOME").map(|home| PathBuf::from(home).join("forge")),
        ),
        (
            FoundLevel::AppData,
            app_data_base(probe).map(|base| base.join("dsh-desktop").join("harness").join("forge")),
        ),
    ];

    for (level, root) in candidates {
        if let Some(root) = root
            && probe.path_exists(&forge_db_path(&root))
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
