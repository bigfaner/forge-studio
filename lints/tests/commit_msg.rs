use std::collections::{BTreeMap, BTreeSet};

use forge_lints::commit_msg::{CommitMsgError, PathProbe, check_commit_msg};

#[derive(Default)]
struct FakeProbe {
    paths: BTreeSet<String>,
    dirs: BTreeMap<String, Vec<String>>,
}

impl FakeProbe {
    fn with_paths(mut self, paths: &[&str]) -> Self {
        self.paths.extend(paths.iter().map(|p| (*p).to_owned()));
        self
    }

    fn with_dir(mut self, dir: &str, names: &[&str]) -> Self {
        self.dirs.insert(
            dir.to_owned(),
            names.iter().map(|n| (*n).to_owned()).collect(),
        );
        self
    }
}

impl PathProbe for FakeProbe {
    fn exists(&self, relative: &str) -> bool {
        self.paths.contains(relative)
    }

    fn entry_names(&self, dir: &str) -> Vec<String> {
        self.dirs.get(dir).cloned().unwrap_or_default()
    }
}

fn fixture() -> FakeProbe {
    FakeProbe::default()
        .with_dir("crates", &["forge-db", "forge-cli", "forge-infra"])
        .with_dir("lints", &["forge-lint-extra"])
        .with_paths(&[
            "crates/forge-db/Cargo.toml",
            "crates/forge-cli/Cargo.toml",
            "crates/forge-infra/Cargo.toml",
            "crates/FORGE-DB/Cargo.toml",
            "lints/Cargo.toml",
            "lints/forge-lint-extra/Cargo.toml",
            ".forge/specs/commit-owner-key-hook/spec.md",
            ".forge/specs/forge-studio/spec.md",
            ".forge/spikes/gpui-windows",
        ])
}

fn assert_pass(line: &str) {
    let errors = check_commit_msg(line, &fixture());
    assert!(
        errors.is_empty(),
        "expected `{line}` to pass, got {errors:?}"
    );
}

#[cfg(test)]
fn assert_fail(line: &str) -> CommitMsgError {
    let errors = check_commit_msg(line, &fixture());
    let error = errors.into_iter().next().expect("expected line to fail");
    assert_ne!(error.message, "");
    assert!(error.column >= 1);
    error
}

#[test]
fn typed_form_with_each_owner_class_passes() {
    assert_pass("feat(forge-db): add index on spec_transitions");
    assert_pass("fix(forge-cli, forge-db): fix lookup race");
    assert_pass("docs(adr): record hook decision");
    assert_pass("docs(architecture)!: rework layering");
    assert_pass("docs(references)!: reindex design docs");
    assert_pass("docs(roadmap): mark milestone done");
    assert_pass("docs(agents): update agent contract");
    assert_pass("docs(specs): revise spec document");
    assert_pass("chore(lints): bump rule severity");
    assert_pass("chore(hooks): add commit-msg shell");
    assert_pass("chore(deps): bump rmcp");
    assert_pass("chore(release): cut version");
    assert_pass("chore(workspace): adjust lint table");
    assert_pass("chore(scripts): regen snapshots");
    assert_pass("chore(gitignore): ignore tmp");
    assert_pass("chore(lock): refresh lockfile");
    assert_pass("specs(commit-owner-key-hook): define hook spec");
    assert_pass("spike(spike-gpui-windows): probe font fallback");
    assert_pass("test(forge-infra): cover migration rollback");
    assert_pass("build(workspace): pin toolchain");
    assert_pass("lint(forge-lints): tighten rule");
}

#[test]
fn accepts_crate_under_lints_dir() {
    assert_pass("lint(forge-lint-extra): tighten rule");
}

#[test]
fn rejects_unknown_lint_owner() {
    let err = assert_fail("lint(forge-nope): tighten rule");
    assert!(
        err.message.contains("owner `forge-nope` 不在允许集合"),
        "{}",
        err.message
    );
}

#[test]
fn rejects_lints_crate_owner_with_wrong_case() {
    let err = assert_fail("lint(Forge-Lint-Extra): tighten rule");
    assert!(
        err.message
            .contains("owner `Forge-Lint-Extra` 不在允许集合"),
        "{}",
        err.message
    );
}

#[test]
fn task_card_form_passes() {
    assert_pass("chore(commit-owner-key-hook/1.1): implement checker");
    assert_pass("fix(forge-studio/12.3): fix dispatch");
    assert_pass("chore(forge-studio/fix-7): fix hook shell");
    assert_pass("chore(forge-studio/disc-4): discuss scope");
    assert_pass("chore(forge-studio/arch-1): fix by named card");
    assert_pass("chore(forge-studio/align-g1-1): alignment card");
    assert_pass("chore(forge-studio/nbl-12): follow-up card");
}

#[test]
fn pass_through_prefixes_are_allowed() {
    assert_pass("Revert \"feat(forge-db): add index\"");
    assert_pass("Merge branch 'main' into plugins");
    assert_pass("fixup! feat(forge-db): add index");
    assert_pass("squash! chore(lints): bump rule");
    assert_pass("amend! docs(adr): record decision");
}

#[test]
fn rejects_empty_first_line() {
    assert_eq!(assert_fail("").message, "首行为空");
}

#[test]
fn rejects_missing_separator_and_empty_subject() {
    let err = assert_fail("feat(forge-db) add index");
    assert!(err.message.contains("缺少 `: ` 分隔"), "{}", err.message);

    let err = assert_fail("feat(forge-db):");
    assert!(err.message.contains("subject 为空"), "{}", err.message);
}

#[test]
fn rejects_missing_owner() {
    let err = assert_fail("feat: add index");
    assert!(err.message.contains("缺少 owner"), "{}", err.message);
}

#[test]
fn rejects_type_not_in_enum() {
    let err = assert_fail("style(forge-db): reformat");
    assert!(
        err.message.contains("type `style` 不在允许枚举"),
        "{}",
        err.message
    );
}

#[test]
fn rejects_type_and_reserved_words_with_wrong_case() {
    let err = assert_fail("Feat(forge-db): add index");
    assert!(err.message.contains("type `Feat`"), "{}", err.message);

    let err = assert_fail("docs(ADR): record decision");
    assert!(
        err.message.contains("owner `ADR` 不在允许集合"),
        "{}",
        err.message
    );
}

#[test]
fn rejects_unknown_owner() {
    let err = assert_fail("feat(nope): add index");
    assert!(
        err.message.contains("owner `nope` 不在允许集合"),
        "{}",
        err.message
    );
}

#[test]
fn rejects_crate_owner_with_wrong_case_even_when_fs_is_case_insensitive() {
    let err = assert_fail("feat(FORGE-DB): add index");
    assert!(
        err.message.contains("owner `FORGE-DB` 不在允许集合"),
        "{}",
        err.message
    );
}

#[test]
fn rejects_empty_owner_segment_in_multi_owner_list() {
    let err = assert_fail("feat(forge-db,): add index");
    assert!(err.message.contains("owner 段为空"), "{}", err.message);
}

#[test]
fn rejects_mixed_owner_list_with_one_invalid_segment() {
    let err = assert_fail("feat(forge-db, nope): add index");
    assert!(
        err.message.contains("owner `nope` 不在允许集合"),
        "{}",
        err.message
    );
}

#[test]
fn accepts_multi_owner_list_with_all_valid_segments() {
    assert_pass("feat(forge-db, forge-cli, adr, hooks, commit-owner-key-hook): multi");
}

#[test]
fn rejects_task_card_with_bad_id() {
    for id in [
        "abc",
        "fix-1.2",
        "1",
        "Arch-1",
        "arch-",
        "arch-01-x",
        "arch-1-",
    ] {
        let err = assert_fail(&format!("chore(forge-studio/{id}): x"));
        assert!(
            err.message.contains(&format!("任务卡 id `{id}` 不匹配")),
            "{}",
            err.message
        );
    }
}

#[test]
fn rejects_task_card_with_unknown_slug() {
    let err = assert_fail("chore(missing-spec/1.1): x");
    assert!(
        err.message
            .contains("任务卡 slug `missing-spec` 不是已存在的 spec"),
        "{}",
        err.message
    );
}

#[test]
fn rejects_spike_with_missing_directory() {
    let err = assert_fail("feat(spike-missing): x");
    assert!(
        err.message
            .contains("Spike 目录 `.forge/spikes/missing/` 不存在"),
        "{}",
        err.message
    );
}

#[test]
fn pass_through_prefix_must_be_at_line_start() {
    assert_fail("not really Revert \"x\"");
}

#[test]
fn real_fs_probe_accepts_repo_crate_and_rejects_wrong_case() {
    let cwd = std::env::current_dir().expect("cwd");
    let root = cwd.join("..").canonicalize().expect("workspace root");
    assert!(
        root.join("Cargo.toml").is_file(),
        "workspace root not found at {root:?}"
    );
    let probe = forge_lints::FsProbe::new(root);

    assert!(check_commit_msg("feat(forge-db): real probe", &probe).is_empty());
    let errors = check_commit_msg("feat(Forge-Db): real probe", &probe);
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message.contains("不在允许集合"), "{errors:?}");
}
