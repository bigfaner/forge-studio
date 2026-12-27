use std::path::{Path, PathBuf};

use super::non_empty_env;
use crate::ports::EnvProbe;

const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgeCliLevel {
    Explicit,
    EnvForgeCliPath,
    ForgeRootBin,
    StudioDir,
    ProcessPath,
}

impl ForgeCliLevel {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Explicit => "explicit",
            Self::EnvForgeCliPath => "FORGE_CLI_PATH",
            Self::ForgeRootBin => "forge-root-bin",
            Self::StudioDir => "studio-dir",
            Self::ProcessPath => "PATH",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeCliLocation {
    pub path: PathBuf,
    pub level: ForgeCliLevel,
}

#[must_use]
pub fn forge_cli_path(forge_home: &Path) -> PathBuf {
    forge_home.join("bin").join(forge_file_name())
}

#[must_use]
pub fn forge_cli_sibling(dir: &Path) -> PathBuf {
    dir.join(forge_file_name())
}

fn forge_file_name() -> String {
    format!("forge{}", std::env::consts::EXE_SUFFIX)
}

#[must_use]
pub fn locate_forge_cli(
    explicit: Option<&Path>,
    forge_home: &Path,
    probe: &impl EnvProbe,
    studio_dir: Option<&Path>,
) -> Option<ForgeCliLocation> {
    if let Some(path) = explicit {
        return user_candidate(probe, path).map(|path| ForgeCliLocation {
            path,
            level: ForgeCliLevel::Explicit,
        });
    }
    if let Some(raw) = non_empty_env(probe, "FORGE_CLI_PATH") {
        return user_candidate(probe, Path::new(&raw)).map(|path| ForgeCliLocation {
            path,
            level: ForgeCliLevel::EnvForgeCliPath,
        });
    }
    let root_bin = forge_cli_path(forge_home);
    if probe.path_is_executable(&root_bin) {
        return Some(ForgeCliLocation {
            path: root_bin,
            level: ForgeCliLevel::ForgeRootBin,
        });
    }
    if let Some(sibling) = studio_dir.map(forge_cli_sibling)
        && probe.path_is_executable(&sibling)
    {
        return Some(ForgeCliLocation {
            path: sibling,
            level: ForgeCliLevel::StudioDir,
        });
    }
    search_path(probe).map(|path| ForgeCliLocation {
        path,
        level: ForgeCliLevel::ProcessPath,
    })
}

#[must_use]
pub fn validate_explicit(path: Option<&Path>, probe: &impl EnvProbe) -> bool {
    path.is_none_or(|path| user_candidate(probe, path).is_some())
}

#[cfg(not(windows))]
fn user_candidate(probe: &impl EnvProbe, path: &Path) -> Option<PathBuf> {
    (path.is_absolute() && probe.path_is_executable(path)).then(|| path.to_path_buf())
}

#[cfg(windows)]
fn user_candidate(probe: &impl EnvProbe, path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    if probe.path_is_executable(path) {
        return Some(path.to_path_buf());
    }
    pathext_candidates(path, non_empty_env(probe, "PATHEXT").as_deref())
        .into_iter()
        .find(|candidate| probe.path_is_executable(candidate))
}

#[must_use]
pub fn pathext_candidates(path: &Path, pathext: Option<&str>) -> Vec<PathBuf> {
    pathext
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(DEFAULT_PATHEXT)
        .split(';')
        .map(str::trim)
        .filter(|ext| !ext.is_empty())
        .map(|ext| {
            let mut candidate = path.as_os_str().to_owned();
            candidate.push(ext);
            PathBuf::from(candidate)
        })
        .collect()
}

fn search_path(probe: &impl EnvProbe) -> Option<PathBuf> {
    let path_var = non_empty_env(probe, "PATH")?;
    std::env::split_paths(&path_var)
        .map(|dir| forge_cli_sibling(&dir))
        .find(|candidate| probe.path_is_executable(candidate))
}
