use std::path::Path;

use forge_infra::ports::CommandRunner;

use crate::errors::ProjectError;

pub const COMMIT_HASH_RE: &str = "^[0-9a-f]{40}$";

#[must_use]
pub fn is_full_commit_hash(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub fn validate_commit_hash(s: &str) -> Result<(), ProjectError> {
    if is_full_commit_hash(s) {
        Ok(())
    } else {
        Err(ProjectError::CommitHashInvalid(s.to_owned()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FixEvidence {
    pub worktree: Option<String>,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreePorcelainEntry {
    pub path: String,
    pub head: String,
    pub branch: Option<String>,
}

pub fn parse_worktree_porcelain(output: &str) -> Vec<WorktreePorcelainEntry> {
    let mut entries = Vec::new();
    let mut current: Option<WorktreePorcelainEntry> = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            continue;
        }
        let (key, value) = match trimmed.split_once(' ') {
            Some((key, value)) => (key, value),
            None => (trimmed, ""),
        };
        match key {
            "worktree" => {
                if let Some(entry) = current.take() {
                    entries.push(entry);
                }
                current = Some(WorktreePorcelainEntry {
                    path: value.to_owned(),
                    head: String::new(),
                    branch: None,
                });
            }
            "HEAD" => {
                if let Some(entry) = current.as_mut() {
                    value.clone_into(&mut entry.head);
                }
            }
            "branch" => {
                if let Some(entry) = current.as_mut() {
                    entry.branch = value.strip_prefix("refs/heads/").map(str::to_owned);
                }
            }
            _ => {}
        }
    }
    if let Some(entry) = current.take() {
        entries.push(entry);
    }
    entries
}

fn run_git(runner: &dyn CommandRunner, cwd: Option<&Path>, args: &[&str]) -> Option<String> {
    let output = runner.run("git", args, cwd).ok()?;
    (output.code == 0)
        .then_some(output.stdout)
        .filter(|stdout| !stdout.is_empty())
}

pub fn resolve_fix_evidence(
    runner: &dyn CommandRunner,
    cwd: Option<&Path>,
    commit_hash: &str,
    on_soft_fail: &dyn Fn(&str),
) -> FixEvidence {
    let hash = commit_hash.trim().to_ascii_lowercase();
    if let Some(porcelain) = run_git(runner, cwd, &["worktree", "list", "--porcelain"])
        && let Some(entry) = parse_worktree_porcelain(&porcelain)
            .into_iter()
            .find(|entry| !entry.head.is_empty() && entry.head.eq_ignore_ascii_case(&hash))
    {
        return FixEvidence {
            worktree: Some(entry.path),
            branch: entry.branch,
        };
    }
    if let Some(contains) = run_git(runner, cwd, &["branch", "--contains", &hash]) {
        let line = contains.lines().map(str::trim).find(|l| !l.is_empty());
        let branch = line
            .and_then(|l| l.strip_prefix("* "))
            .or(line)
            .map(str::trim)
            .filter(|branch| !branch.is_empty())
            .map(str::to_owned);
        if let Some(branch) = branch {
            return FixEvidence {
                worktree: None,
                branch: Some(branch),
            };
        }
    }
    on_soft_fail(
        "git fix evidence lookup failed: worktree porcelain and branch --contains both unavailable",
    );
    FixEvidence::default()
}
