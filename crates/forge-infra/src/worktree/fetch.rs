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

pub(crate) fn fetch_prune_origin(deps: &WorktreeDeps<'_>, cwd: &Path) -> Result<(), String> {
    let spec = RunSpec {
        program: "git",
        args: &["fetch", "--prune", "origin"],
        cwd: Some(cwd),
        timeout: Some(FETCH_PRUNE_TIMEOUT),
        env_overrides: &[],
    };
    match deps.runner.run_spec(&spec) {
        Ok(output) if output.code == 0 => Ok(()),
        Ok(output) => Err(exit_failure_reason(&output.stderr, output.code)),
        Err(error) => Err(error.message),
    }
}

fn exit_failure_reason(stderr: &str, code: i32) -> String {
    let trimmed = stderr.trim();
    if trimmed.is_empty() {
        format!("git fetch --prune origin 以退出码 {code} 失败")
    } else {
        trimmed.to_owned()
    }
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
