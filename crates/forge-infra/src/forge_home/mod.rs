use std::fs;
use std::io;
use std::path::PathBuf;

use crate::ports::EnvProbe;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundLevel {
    EnvForgeHome,
    EnvDshHome,
    AppData,
    UserDefault,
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
