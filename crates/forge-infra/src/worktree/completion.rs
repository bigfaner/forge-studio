use std::path::Path;

use crate::ports::{Canonicalize, CommandRunner};
use crate::project_key::{
    WorktreeEntry, branch_short_name, exact_path_key, parse_worktree_porcelain,
};

use super::{WorktreeDeps, WorktreeItem};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CompletionInputs {
    pub spec_slugs: Vec<String>,
    pub worktrees: Vec<WorktreeItem>,
    pub local_branches: Vec<String>,
    pub origin_branches: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionRole {
    CreateName,
    WorktreeTarget,
    RemoveTarget,
    BranchRef,
}

const ORIGIN_PREFIX: &str = "origin/";

fn origin_short_names(origin_branches: &[String]) -> Vec<String> {
    origin_branches
        .iter()
        .filter_map(|b| {
            let short = b.strip_prefix(ORIGIN_PREFIX)?;
            (!short.is_empty() && short != "HEAD").then(|| short.to_owned())
        })
        .collect()
}

fn dedup_sort(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names.dedup();
    names
}

/// 候选输入的一次探测：git worktree 清单 + 规格 slug + 本地 / origin 分支。
/// 非 git 仓库或零提交（worktree 清单为空）时为 None，调用方按空候选处理。
#[must_use]
pub fn probe_completion_inputs(cwd: &Path, deps: &WorktreeDeps<'_>) -> Option<CompletionInputs> {
    let entries = porcelain_entries(cwd, deps.runner)?;
    let main_root = deps
        .canonicalize
        .canonical(Path::new(&entries[0].path))
        .ok()?;
    let default_root = super::effective_worktrees_root(&main_root, None);
    let worktrees = entries
        .iter()
        .map(|entry| WorktreeItem {
            name: registered_name(entry, &default_root, deps.canonicalize),
            path: entry.path.clone(),
            branch: branch_short_name(entry).map(str::to_owned),
            head: entry.head.clone(),
            is_main: entry.path == entries[0].path,
            detached: entry.detached,
            bare: entry.bare,
            prunable: entry.prunable,
        })
        .collect();
    Some(CompletionInputs {
        spec_slugs: spec_slugs(&main_root),
        worktrees,
        local_branches: branch_refs(cwd, "refs/heads", deps.runner),
        origin_branches: branch_refs(cwd, "refs/remotes/origin", deps.runner),
    })
}

fn porcelain_entries(cwd: &Path, runner: &dyn CommandRunner) -> Option<Vec<WorktreeEntry>> {
    let output = runner
        .run("git", &["worktree", "list", "--porcelain"], Some(cwd))
        .ok()?;
    if output.code != 0 {
        return None;
    }
    let entries = parse_worktree_porcelain(&output.stdout);
    (!entries.is_empty()).then_some(entries)
}

fn registered_name(
    entry: &WorktreeEntry,
    default_root: &Path,
    canonicalize: &dyn Canonicalize,
) -> Option<String> {
    let path = canonicalize.canonical(Path::new(&entry.path)).ok()?;
    let path_str = path.to_string_lossy();
    let key = exact_path_key(&path_str);
    let prefix = format!("{}/", exact_path_key(&default_root.to_string_lossy()));
    let suffix_len = key.strip_prefix(&prefix)?.len();
    Some(path_str[path_str.len() - suffix_len..].to_owned())
}

fn spec_slugs(main_root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(main_root.join(".forge").join("specs")) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

fn branch_refs(cwd: &Path, pattern: &str, runner: &dyn CommandRunner) -> Vec<String> {
    let Ok(output) = runner.run(
        "git",
        &["for-each-ref", pattern, "--format=%(refname:short)"],
        Some(cwd),
    ) else {
        return Vec::new();
    };
    output
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[must_use]
pub fn collect_candidates(inputs: &CompletionInputs, role: CompletionRole) -> Vec<String> {
    match role {
        CompletionRole::CreateName => dedup_sort(
            [
                inputs.spec_slugs.clone(),
                inputs.local_branches.clone(),
                origin_short_names(&inputs.origin_branches),
            ]
            .concat(),
        ),
        CompletionRole::BranchRef => dedup_sort(
            [
                inputs.local_branches.clone(),
                origin_short_names(&inputs.origin_branches),
            ]
            .concat(),
        ),
        CompletionRole::WorktreeTarget => dedup_sort(
            inputs
                .worktrees
                .iter()
                .filter_map(|w| w.name.clone())
                .collect(),
        ),
        CompletionRole::RemoveTarget => dedup_sort(
            inputs
                .worktrees
                .iter()
                .filter(|w| !w.is_main)
                .filter_map(|w| w.name.clone())
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(
        spec_slugs: &[&str],
        worktrees: Vec<WorktreeItem>,
        local: &[&str],
        origin: &[&str],
    ) -> CompletionInputs {
        CompletionInputs {
            spec_slugs: spec_slugs.iter().map(|s| (*s).to_owned()).collect(),
            worktrees,
            local_branches: local.iter().map(|s| (*s).to_owned()).collect(),
            origin_branches: origin.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn item(name: Option<&str>, is_main: bool) -> WorktreeItem {
        WorktreeItem {
            name: name.map(str::to_owned),
            path: String::new(),
            branch: None,
            head: None,
            is_main,
            detached: false,
            bare: false,
            prunable: false,
        }
    }

    #[test]
    fn create_name_merges_slugs_local_and_origin_dedup_sorted() {
        let i = inputs(
            &["spec-b", "spec-a"],
            vec![],
            &["feat", "spec-a"],
            &["origin/feat", "origin/zeta"],
        );
        assert_eq!(
            collect_candidates(&i, CompletionRole::CreateName),
            vec![
                "feat".to_owned(),
                "spec-a".to_owned(),
                "spec-b".to_owned(),
                "zeta".to_owned()
            ]
        );
    }

    #[test]
    fn branch_ref_excludes_spec_slugs() {
        let i = inputs(
            &["spec-a"],
            vec![],
            &["feat"],
            &["origin/feat", "origin/origin-only"],
        );
        assert_eq!(
            collect_candidates(&i, CompletionRole::BranchRef),
            vec!["feat".to_owned(), "origin-only".to_owned()]
        );
    }

    #[test]
    fn worktree_target_lists_registered_names_only() {
        let i = inputs(
            &[],
            vec![
                item(Some("wt-b"), false),
                item(None, false),
                item(Some("wt-a"), false),
            ],
            &[],
            &[],
        );
        assert_eq!(
            collect_candidates(&i, CompletionRole::WorktreeTarget),
            vec!["wt-a".to_owned(), "wt-b".to_owned()]
        );
    }

    #[test]
    fn remove_target_excludes_main_checkout() {
        let i = inputs(
            &[],
            vec![
                item(Some("main"), true),
                item(Some("wt"), false),
                item(None, false),
            ],
            &[],
            &[],
        );
        assert_eq!(
            collect_candidates(&i, CompletionRole::RemoveTarget),
            vec!["wt".to_owned()]
        );
    }

    #[test]
    fn origin_symbolic_head_refs_are_excluded_from_candidates() {
        let i = inputs(
            &["spec-a"],
            vec![],
            &["main"],
            &["origin/HEAD", "origin", "origin/main", "origin/feat"],
        );
        assert_eq!(
            collect_candidates(&i, CompletionRole::CreateName),
            vec!["feat".to_owned(), "main".to_owned(), "spec-a".to_owned()]
        );
        assert_eq!(
            collect_candidates(&i, CompletionRole::BranchRef),
            vec!["feat".to_owned(), "main".to_owned()]
        );
    }

    #[test]
    fn empty_inputs_yield_empty_candidates_for_every_role() {
        let i = inputs(&[], vec![], &[], &[]);
        for role in [
            CompletionRole::CreateName,
            CompletionRole::WorktreeTarget,
            CompletionRole::RemoveTarget,
            CompletionRole::BranchRef,
        ] {
            assert_eq!(collect_candidates(&i, role), Vec::<String>::new());
        }
    }
}
