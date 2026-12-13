use std::path::Path;
use std::time::Duration;

use crate::ports::RunSpec;

use super::{WorktreeDeps, WorktreeError};

pub(crate) const FETCH_PRUNE_TIMEOUT: Duration = Duration::from_secs(60);

pub(crate) fn origin_configured(
    deps: &WorktreeDeps<'_>,
    cwd: &Path,
) -> Result<bool, WorktreeError> {
    let output = deps
        .runner
        .run("git", &["remote"], Some(cwd))
        .map_err(|_| WorktreeError::GitCommandFailed)?;
    if output.code != 0 {
        return Err(WorktreeError::GitCommandFailed);
    }
    Ok(output
        .stdout
        .split_whitespace()
        .any(|name| name == "origin"))
}

pub(crate) fn fetch_prune_origin(deps: &WorktreeDeps<'_>, cwd: &Path) -> Result<(), WorktreeError> {
    let spec = RunSpec {
        program: "git",
        args: &["fetch", "--prune", "origin"],
        cwd: Some(cwd),
        timeout: Some(FETCH_PRUNE_TIMEOUT),
        env_overrides: &[],
    };
    let output = deps
        .runner
        .run_spec(&spec)
        .map_err(|_| WorktreeError::GitCommandFailed)?;
    if output.code != 0 {
        return Err(WorktreeError::GitCommandFailed);
    }
    Ok(())
}

pub(crate) fn ref_exists(
    deps: &WorktreeDeps<'_>,
    cwd: &Path,
    full_ref: &str,
) -> Result<bool, WorktreeError> {
    let output = deps
        .runner
        .run(
            "git",
            &["rev-parse", "--verify", "--quiet", full_ref],
            Some(cwd),
        )
        .map_err(|_| WorktreeError::GitCommandFailed)?;
    Ok(output.code == 0)
}
