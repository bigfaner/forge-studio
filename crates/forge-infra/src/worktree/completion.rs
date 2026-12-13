use super::WorktreeItem;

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
        .map(|b| b.strip_prefix(ORIGIN_PREFIX).unwrap_or(b).to_owned())
        .collect()
}

fn dedup_sort(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names.dedup();
    names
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
