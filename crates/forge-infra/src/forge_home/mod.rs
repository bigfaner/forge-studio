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
