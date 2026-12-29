use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use super::non_empty_env;
use crate::ports::{EnvProbe, spawn_and_collect};

const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";
const IDENTITY_PROBE_TIMEOUT: Duration = Duration::from_secs(2);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgeCliLevel {
    Explicit,
    EnvForgeCliPath,
    ForgeRootBin,
    CargoBin,
    ProcessPath,
    LoginShellPath,
    StudioDir,
}

impl ForgeCliLevel {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Explicit => "explicit",
            Self::EnvForgeCliPath => "FORGE_CLI_PATH",
            Self::ForgeRootBin => "forge-root-bin",
            Self::CargoBin => "cargo-bin",
            Self::ProcessPath => "PATH",
            Self::LoginShellPath => "login-shell-PATH",
            Self::StudioDir => "studio-dir",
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
    if probe.is_forge_cli(&root_bin) {
        return Some(ForgeCliLocation {
            path: root_bin,
            level: ForgeCliLevel::ForgeRootBin,
        });
    }
    if let Some(cargo_bin) = cargo_bin_candidate(probe)
        && probe.is_forge_cli(&cargo_bin)
    {
        return Some(ForgeCliLocation {
            path: cargo_bin,
            level: ForgeCliLevel::CargoBin,
        });
    }
    if let Some(path_var) = non_empty_env(probe, "PATH")
        && let Some(hit) = search_path_entries(probe, &path_var)
    {
        return Some(ForgeCliLocation {
            path: hit,
            level: ForgeCliLevel::ProcessPath,
        });
    }
    if let Some(shell_path) = probe.login_shell_path()
        && let Some(hit) = search_path_entries(probe, &shell_path)
    {
        return Some(ForgeCliLocation {
            path: hit,
            level: ForgeCliLevel::LoginShellPath,
        });
    }
    if let Some(sibling) = studio_dir.map(forge_cli_sibling)
        && probe.is_forge_cli(&sibling)
    {
        return Some(ForgeCliLocation {
            path: sibling,
            level: ForgeCliLevel::StudioDir,
        });
    }
    None
}

#[must_use]
pub fn validate_explicit(path: Option<&Path>, probe: &impl EnvProbe) -> bool {
    path.is_none_or(|path| user_candidate(probe, path).is_some())
}

#[must_use]
pub fn is_single_line_semver(stdout: &str) -> bool {
    let trimmed = stdout.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() || trimmed.contains(['\r', '\n']) {
        return false;
    }
    let (without_build, build) = match trimmed.split_once('+') {
        Some((head, b)) => (head, Some(b)),
        None => (trimmed, None),
    };
    if build.is_some_and(|b| !is_semver_ident_list(b)) {
        return false;
    }
    let (core, pre) = match without_build.split_once('-') {
        Some((head, p)) => (head, Some(p)),
        None => (without_build, None),
    };
    if pre.is_some_and(|p| !is_semver_ident_list(p)) {
        return false;
    }
    let mut parts = core.split('.');
    let valid_core = (0..3).all(|_| {
        parts
            .next()
            .is_some_and(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
    });
    valid_core && parts.next().is_none()
}

fn is_semver_ident_list(s: &str) -> bool {
    !s.is_empty()
        && s.split('.').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

#[must_use]
pub fn probe_forge_cli_identity(path: &Path) -> bool {
    let mut command = Command::new(path);
    command.arg("version");
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    match spawn_and_collect(command, Some(IDENTITY_PROBE_TIMEOUT)) {
        Ok(output) => output.code == 0 && is_single_line_semver(&output.stdout),
        Err(_) => false,
    }
}

#[cfg(not(windows))]
fn user_candidate(probe: &impl EnvProbe, path: &Path) -> Option<PathBuf> {
    (path.is_absolute() && probe.is_forge_cli(path)).then(|| path.to_path_buf())
}

#[cfg(windows)]
fn user_candidate(probe: &impl EnvProbe, path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    if probe.is_forge_cli(path) {
        return Some(path.to_path_buf());
    }
    pathext_candidates(path, non_empty_env(probe, "PATHEXT").as_deref())
        .into_iter()
        .find(|candidate| probe.is_forge_cli(candidate))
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

fn cargo_bin_candidate(probe: &impl EnvProbe) -> Option<PathBuf> {
    if let Some(cargo_home) = non_empty_env(probe, "CARGO_HOME") {
        return Some(
            PathBuf::from(cargo_home)
                .join("bin")
                .join(forge_file_name()),
        );
    }
    let home = if cfg!(windows) {
        non_empty_env(probe, "USERPROFILE").or_else(|| non_empty_env(probe, "HOME"))
    } else {
        non_empty_env(probe, "HOME")
    }?;
    Some(
        PathBuf::from(home)
            .join(".cargo")
            .join("bin")
            .join(forge_file_name()),
    )
}

fn search_path_entries(probe: &impl EnvProbe, path_var: &str) -> Option<PathBuf> {
    std::env::split_paths(path_var)
        .map(|dir| forge_cli_sibling(&dir))
        .find(|candidate| probe.is_forge_cli(candidate))
}
