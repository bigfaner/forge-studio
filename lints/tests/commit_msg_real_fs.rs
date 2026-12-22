use forge_lints::FsProbe;
use forge_lints::commit_msg::check_commit_msg;

fn repo_root() -> std::path::PathBuf {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir.parent().unwrap_or(manifest_dir).to_path_buf();
    assert!(
        root.join("Cargo.toml").is_file() && root.join("lints").is_dir(),
        "workspace root not found at {}",
        root.display()
    );
    root
}

fn real_probe() -> FsProbe {
    FsProbe::new(repo_root())
}

#[test]
fn real_layout_accepts_existing_crates() {
    let probe = real_probe();
    for owner in ["forge-db", "forge-cli", "forge-agents", "forge-infra"] {
        let line = format!("feat({owner}): real layout probe");
        let errors = check_commit_msg(&line, &probe);
        assert!(
            errors.is_empty(),
            "expected `{line}` to pass, got {errors:?}"
        );
    }
}

#[test]
fn real_layout_accepts_existing_spec_slug() {
    let probe = real_probe();
    for owner in ["forge-studio", "commit-owner-key-hook"] {
        let line = format!("fix({owner}): real layout probe");
        let errors = check_commit_msg(&line, &probe);
        assert!(
            errors.is_empty(),
            "expected `{line}` to pass, got {errors:?}"
        );
    }
}

#[test]
fn real_layout_accepts_task_card_of_existing_spec() {
    let probe = real_probe();
    let errors = check_commit_msg("fix(forge-studio/1.1): real layout probe", &probe);
    assert!(
        errors.is_empty(),
        "expected task card to pass, got {errors:?}"
    );
}

#[test]
fn real_layout_rejects_missing_crate_spec_and_spike() {
    let probe = real_probe();
    for line in [
        "feat(missing-crate-x): real layout probe",
        "fix(missing-spec-x): real layout probe",
        "feat(spike-missing-x): real layout probe",
        "chore(missing-spec-x/1.1): real layout probe",
    ] {
        let errors = check_commit_msg(line, &probe);
        assert_eq!(errors.len(), 1, "expected `{line}` to fail, got {errors:?}");
        assert!(
            errors[0].message.contains("不在允许集合")
                || errors[0].message.contains("不是已存在的 spec")
                || errors[0].message.contains("不存在"),
            "{}",
            errors[0].message
        );
    }
}

#[test]
fn real_layout_accepts_forge_lints_root_layout() {
    let probe = real_probe();
    let errors = check_commit_msg("lint(forge-lints): real layout probe", &probe);
    assert!(
        errors.is_empty(),
        "expected `lint(forge-lints)` to pass, got {errors:?}"
    );
}

#[test]
fn real_layout_rejects_unknown_lint_owner() {
    let probe = real_probe();
    let errors = check_commit_msg("lint(forge-nope): real layout probe", &probe);
    assert_eq!(errors.len(), 1, "expected lint(forge-nope) to fail");
    assert!(
        errors[0]
            .message
            .contains("owner `forge-nope` 不在允许集合"),
        "{errors:?}"
    );
}

#[test]
fn real_layout_rejects_wrong_case_crate_even_on_case_insensitive_fs() {
    let probe = real_probe();
    let errors = check_commit_msg("feat(Forge-Db): real layout probe", &probe);
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].message.contains("owner `Forge-Db` 不在允许集合"),
        "{errors:?}"
    );
}

#[test]
fn repo_root_from_locates_workspace_root_from_lints_dir() {
    let root =
        forge_lints::commit_msg::repo_root_from(std::path::Path::new(env!("CARGO_MANIFEST_DIR")));
    assert_eq!(root.as_deref(), Some(repo_root().as_path()));
}
