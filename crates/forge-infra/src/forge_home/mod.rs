mod cli_locate;
mod placement;
pub mod settings;
pub mod user_path;
pub mod zshrc;

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::ports::EnvProbe;

pub use cli_locate::*;
pub use placement::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundLevel {
    EnvForgeHome,
    GlobalPointer,
    UserDefault,
    AppData,
}

impl FoundLevel {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::EnvForgeHome => "FORGE_HOME",
            Self::GlobalPointer => "global-pointer",
            Self::UserDefault => "user-default",
            Self::AppData => "AppData",
        }
    }
}

#[must_use]
pub fn forge_db_path(root: &Path) -> PathBuf {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeDbCandidate {
    pub root: PathBuf,
    pub db_path: PathBuf,
    pub level: FoundLevel,
}

const DB_SUBDIR: [&str; 2] = ["db", "forge"];
const DB_FILE: &str = "forge.db";
const GLOBAL_POINTER_FILE: &str = "forge-home";

fn user_home_dir(probe: &impl EnvProbe) -> PathBuf {
    non_empty_env(probe, "USERPROFILE")
        .or_else(|| non_empty_env(probe, "HOME"))
        .map_or_else(|| probe.cwd(), PathBuf::from)
}

#[must_use]
pub fn user_default_root(probe: &impl EnvProbe) -> PathBuf {
    user_home_dir(probe).join(".dsh").join("forge")
}

#[must_use]
pub fn global_pointer_path(probe: &impl EnvProbe) -> PathBuf {
    user_home_dir(probe).join(".dsh").join(GLOBAL_POINTER_FILE)
}

pub fn read_global_pointer(probe: &impl EnvProbe) -> io::Result<Option<PathBuf>> {
    let path = global_pointer_path(probe);
    match fs::read_to_string(&path) {
        Ok(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let candidate = PathBuf::from(trimmed);
            Ok(candidate.is_absolute().then_some(candidate))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn write_global_pointer(probe: &impl EnvProbe, root: &Path) -> io::Result<()> {
    if !root.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "forge_home 路径必须为绝对路径",
        ));
    }
    let content = format!("{}\n", root.to_string_lossy());
    settings::write_atomic(&global_pointer_path(probe), content.as_bytes())
}

pub fn clear_global_pointer(probe: &impl EnvProbe) -> io::Result<()> {
    match fs::remove_file(global_pointer_path(probe)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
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

fn app_data_root(probe: &impl EnvProbe) -> Option<PathBuf> {
    app_data_base(probe).map(|base| base.join("dsh-desktop").join("harness").join("forge"))
}

fn candidate_roots(probe: &impl EnvProbe) -> [(FoundLevel, Option<PathBuf>); 4] {
    [
        (
            FoundLevel::EnvForgeHome,
            non_empty_env(probe, "FORGE_HOME").map(PathBuf::from),
        ),
        (
            FoundLevel::GlobalPointer,
            read_global_pointer(probe).ok().flatten(),
        ),
        (FoundLevel::UserDefault, Some(user_default_root(probe))),
        (FoundLevel::AppData, app_data_root(probe)),
    ]
}

#[must_use]
pub fn detect_forge_db_candidates(probe: &impl EnvProbe) -> Vec<ForgeDbCandidate> {
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for (level, root) in candidate_roots(probe) {
        let Some(root) = root else {
            continue;
        };
        let db_path = forge_db_path(&root);
        if !probe.path_exists(&db_path) {
            continue;
        }
        let dedup_key = fs::canonicalize(&db_path).unwrap_or_else(|_| db_path.clone());
        if seen.insert(dedup_key) {
            candidates.push(ForgeDbCandidate {
                root,
                db_path,
                level,
            });
        }
    }
    candidates
}

fn create_db_dir(root: &Path) -> io::Result<()> {
    let db_dir = DB_SUBDIR
        .iter()
        .fold(root.to_path_buf(), |p, part| p.join(part));
    fs::create_dir_all(&db_dir)
}

fn ensure_explicit_root(
    probe: &impl EnvProbe,
    root: PathBuf,
    level: FoundLevel,
) -> io::Result<ForgeHome> {
    if probe.path_exists(&forge_db_path(&root)) {
        return Ok(ForgeHome {
            root,
            level,
            created: false,
        });
    }
    create_db_dir(&root)?;
    Ok(ForgeHome {
        root,
        level,
        created: true,
    })
}

pub fn discover_forge_home(probe: &impl EnvProbe) -> Result<ForgeHome, io::Error> {
    match resolve_forge_home_root(probe) {
        Some((root, level @ (FoundLevel::EnvForgeHome | FoundLevel::GlobalPointer))) => {
            ensure_explicit_root(probe, root, level)
        }
        Some((root, level)) => Ok(ForgeHome {
            root,
            level,
            created: false,
        }),
        None => {
            let root = user_default_root(probe);
            create_db_dir(&root)?;
            Ok(ForgeHome {
                root,
                level: FoundLevel::UserDefault,
                created: true,
            })
        }
    }
}

/// 重启后将生效的根：与 `discover_forge_home` 同一解析顺序，只读不建目录，
/// 供设置页在保存根指针后显示待生效值。
#[must_use]
pub fn preview_forge_home_root(probe: &impl EnvProbe) -> PathBuf {
    resolve_forge_home_root(probe).map_or_else(|| user_default_root(probe), |(root, _)| root)
}

fn resolve_forge_home_root(probe: &impl EnvProbe) -> Option<(PathBuf, FoundLevel)> {
    if let Some(root) = non_empty_env(probe, "FORGE_HOME").map(PathBuf::from) {
        return Some((root, FoundLevel::EnvForgeHome));
    }
    if let Some(root) = read_global_pointer(probe).ok().flatten() {
        return Some((root, FoundLevel::GlobalPointer));
    }
    [
        (FoundLevel::UserDefault, Some(user_default_root(probe))),
        (FoundLevel::AppData, app_data_root(probe)),
    ]
    .into_iter()
    .find_map(|(level, root)| {
        let root = root?;
        probe
            .path_exists(&forge_db_path(&root))
            .then_some((root, level))
    })
}
