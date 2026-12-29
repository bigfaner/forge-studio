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

/// 登记现场：发现 bug 时所在分支与 HEAD commit；非 git 仓库或零提交时两者皆空。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiscoveryEvidence {
    pub branch: Option<String>,
    pub commit_hash: Option<String>,
}

/// 调用方给了分支 / commit 就用调用方的，缺省在 `cwd` 取
/// `git rev-parse --abbrev-ref HEAD` / `git rev-parse HEAD`；任一失败只留空，不阻断登记。
#[must_use]
pub fn resolve_discovery_evidence(
    runner: &dyn CommandRunner,
    cwd: Option<&Path>,
    branch: Option<&str>,
    commit_hash: Option<&str>,
) -> DiscoveryEvidence {
    let branch = branch
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            run_git(runner, cwd, &["rev-parse", "--abbrev-ref", "HEAD"])
                .map(|out| out.trim().to_owned())
                .filter(|value| !value.is_empty())
        });
    let commit_hash = commit_hash
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_ascii_lowercase)
        .or_else(|| {
            run_git(runner, cwd, &["rev-parse", "HEAD"])
                .map(|out| out.trim().to_ascii_lowercase())
                .filter(|value| is_full_commit_hash(value))
        });
    DiscoveryEvidence {
        branch,
        commit_hash,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreePorcelainEntry {
    pub path: String,
    pub head: String,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeEntry {
    pub path: String,
    pub head: String,
    pub branch: Option<String>,
    pub dirty: bool,
    pub prunable: bool,
}

#[derive(Debug, Default)]
struct ParsedWorktreeStanza {
    path: String,
    head: String,
    branch: Option<String>,
    prunable: bool,
    bare: bool,
}

fn parse_worktree_stanzas(output: &str) -> Vec<ParsedWorktreeStanza> {
    let mut entries = Vec::new();
    let mut current: Option<ParsedWorktreeStanza> = None;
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
                current = Some(ParsedWorktreeStanza {
                    path: value.to_owned(),
                    ..Default::default()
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
            "prunable" => {
                if let Some(entry) = current.as_mut() {
                    entry.prunable = true;
                }
            }
            "bare" => {
                if let Some(entry) = current.as_mut() {
                    entry.bare = true;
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

#[must_use]
pub fn parse_worktree_porcelain(output: &str) -> Vec<WorktreePorcelainEntry> {
    parse_worktree_stanzas(output)
        .into_iter()
        .map(|entry| WorktreePorcelainEntry {
            path: entry.path,
            head: entry.head,
            branch: entry.branch,
        })
        .collect()
}

#[must_use]
pub fn list_worktree_entries(
    runner: &dyn CommandRunner,
    project_root: &Path,
) -> Vec<WorktreeEntry> {
    if project_root.as_os_str().is_empty() {
        return Vec::new();
    }
    let Some(porcelain) = run_git(
        runner,
        Some(project_root),
        &["worktree", "list", "--porcelain"],
    ) else {
        return Vec::new();
    };
    parse_worktree_stanzas(&porcelain)
        .into_iter()
        .map(|stanza| {
            let (dirty, prunable) = if stanza.prunable {
                (false, true)
            } else if stanza.bare {
                (false, false)
            } else {
                match runner.run(
                    "git",
                    &["status", "--porcelain"],
                    Some(Path::new(&stanza.path)),
                ) {
                    Ok(output) if output.code == 0 => (!output.stdout.trim().is_empty(), false),
                    Ok(_) | Err(_) => (false, true),
                }
            };
            WorktreeEntry {
                path: stanza.path,
                head: stanza.head,
                branch: stanza.branch,
                dirty,
                prunable,
            }
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Mutex;

    use forge_infra::ports::{RunError, RunOutput};

    use super::*;

    type ResponseMap = HashMap<(Option<PathBuf>, String), Result<RunOutput, RunError>>;

    #[derive(Default)]
    struct StubRunner {
        responses: Mutex<ResponseMap>,
    }

    impl StubRunner {
        fn ok(&self, cwd: Option<&Path>, args: &str, stdout: &str) {
            self.responses.lock().expect("lock").insert(
                (cwd.map(Path::to_path_buf), args.to_owned()),
                Ok(RunOutput {
                    stdout: stdout.to_owned(),
                    stderr: String::new(),
                    code: 0,
                }),
            );
        }

        fn err(&self, cwd: Option<&Path>, args: &str, message: &str) {
            self.responses.lock().expect("lock").insert(
                (cwd.map(Path::to_path_buf), args.to_owned()),
                Err(RunError {
                    message: message.to_owned(),
                    timed_out: false,
                }),
            );
        }
    }

    impl CommandRunner for StubRunner {
        fn run(
            &self,
            _program: &str,
            args: &[&str],
            cwd: Option<&Path>,
        ) -> Result<RunOutput, RunError> {
            let key = (cwd.map(Path::to_path_buf), args.join(" "));
            let guard = self.responses.lock().expect("lock");
            match guard.get(&key) {
                Some(Ok(out)) => Ok(RunOutput {
                    stdout: out.stdout.clone(),
                    stderr: out.stderr.clone(),
                    code: out.code,
                }),
                Some(Err(err)) => Err(RunError {
                    message: err.message.clone(),
                    timed_out: err.timed_out,
                }),
                None => Err(RunError {
                    message: format!("unscripted command: {key:?}"),
                    timed_out: false,
                }),
            }
        }
    }

    #[test]
    fn list_worktree_entries_enumerates_clean_dirty_detached_and_degrades_prunable() {
        let root = PathBuf::from("/repo");
        let wt_dirty = PathBuf::from("/repo/.forge/worktrees/feat-a");
        let wt_detached = PathBuf::from("/repo/.forge/worktrees/detached-b");
        let wt_prunable = PathBuf::from("/repo/.forge/worktrees/gone-c");
        let wt_missing = PathBuf::from("/repo/.forge/worktrees/missing-d");

        let porcelain = format!(
            "worktree {root}\nHEAD 1111111111111111111111111111111111111111\nbranch refs/heads/main\n\n\
             worktree {dirty}\nHEAD 2222222222222222222222222222222222222222\nbranch refs/heads/feat-a\n\n\
             worktree {detached}\nHEAD 3333333333333333333333333333333333333333\ndetached\n\n\
             worktree {prunable}\nHEAD 4444444444444444444444444444444444444444\nbranch refs/heads/gone\nprunable gitdir file points to non-existent location\n\n\
             worktree {missing}\nHEAD 5555555555555555555555555555555555555555\nbranch refs/heads/missing\n",
            root = root.display(),
            dirty = wt_dirty.display(),
            detached = wt_detached.display(),
            prunable = wt_prunable.display(),
            missing = wt_missing.display(),
        );

        let runner = StubRunner::default();
        runner.ok(Some(&root), "worktree list --porcelain", &porcelain);
        runner.ok(Some(&root), "status --porcelain", "");
        runner.ok(Some(&wt_dirty), "status --porcelain", " M src/lib.rs\n");
        runner.ok(Some(&wt_detached), "status --porcelain", "");
        runner.err(
            Some(&wt_missing),
            "status --porcelain",
            "No such file or directory",
        );

        let entries = list_worktree_entries(&runner, &root);
        assert_eq!(entries.len(), 5);
        assert_eq!(
            entries[0],
            WorktreeEntry {
                path: root.display().to_string(),
                head: "1111111111111111111111111111111111111111".to_owned(),
                branch: Some("main".to_owned()),
                dirty: false,
                prunable: false,
            }
        );
        assert_eq!(
            entries[1],
            WorktreeEntry {
                path: wt_dirty.display().to_string(),
                head: "2222222222222222222222222222222222222222".to_owned(),
                branch: Some("feat-a".to_owned()),
                dirty: true,
                prunable: false,
            }
        );
        assert_eq!(
            entries[2],
            WorktreeEntry {
                path: wt_detached.display().to_string(),
                head: "3333333333333333333333333333333333333333".to_owned(),
                branch: None,
                dirty: false,
                prunable: false,
            }
        );
        assert_eq!(
            entries[3],
            WorktreeEntry {
                path: wt_prunable.display().to_string(),
                head: "4444444444444444444444444444444444444444".to_owned(),
                branch: Some("gone".to_owned()),
                dirty: false,
                prunable: true,
            }
        );
        assert_eq!(
            entries[4],
            WorktreeEntry {
                path: wt_missing.display().to_string(),
                head: "5555555555555555555555555555555555555555".to_owned(),
                branch: Some("missing".to_owned()),
                dirty: false,
                prunable: true,
            }
        );
    }

    #[test]
    fn list_worktree_entries_returns_empty_on_empty_or_non_git_root() {
        let runner = StubRunner::default();
        assert_eq!(list_worktree_entries(&runner, Path::new("")), Vec::new());

        let non_git = Path::new("/not-a-git-repo");
        runner.err(
            Some(non_git),
            "worktree list --porcelain",
            "not a git repository",
        );
        assert_eq!(list_worktree_entries(&runner, non_git), Vec::new());
    }
}
