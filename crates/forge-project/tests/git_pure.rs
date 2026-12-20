//! commit_hash 形态校验与 worktree porcelain 解析单元测试。

use forge_project::git::{COMMIT_HASH_RE, parse_worktree_porcelain, validate_commit_hash};

const FULL_HASH: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn canonical_pattern_is_40_lowercase_hex() {
    assert_eq!(COMMIT_HASH_RE, "^[0-9a-f]{40}$");
}

#[test]
fn full_lowercase_hash_is_accepted() {
    validate_commit_hash(FULL_HASH).expect("full lowercase hash must pass");
}

#[test]
fn short_hash_is_rejected_with_typed_code() {
    let err = validate_commit_hash("0123abcd").expect_err("short hash must be rejected");
    assert_eq!(err.code(), "ERR_BUG_COMMIT_HASH_INVALID");
}

#[test]
fn uppercase_and_non_hex_are_rejected_with_typed_code() {
    let uppercase = FULL_HASH.replace('a', "A");
    assert_eq!(
        validate_commit_hash(&uppercase)
            .expect_err("uppercase must be rejected")
            .code(),
        "ERR_BUG_COMMIT_HASH_INVALID"
    );
    let non_hex = FULL_HASH.replace('a', "g");
    assert_eq!(
        validate_commit_hash(&non_hex)
            .expect_err("non-hex must be rejected")
            .code(),
        "ERR_BUG_COMMIT_HASH_INVALID"
    );
    assert_eq!(
        validate_commit_hash("")
            .expect_err("empty must be rejected")
            .code(),
        "ERR_BUG_COMMIT_HASH_INVALID"
    );
}

const PORCELAIN: &str = "worktree Z:\\repo\n\
HEAD 0123456789abcdef0123456789abcdef01234567\n\
branch refs/heads/main\n\
\n\
worktree Z:\\repo\\.forge\\worktrees\\plugins\n\
HEAD cccccccccccccccccccccccccccccccccccccccc\n\
branch refs/heads/plugins\n\
\n\
worktree Z:\\bare\n\
bare\n\
\n\
worktree Z:\\detached\n\
HEAD dddddddddddddddddddddddddddddddddddddddd\n\
detached\n";

#[test]
fn porcelain_blocks_parse_into_entries_with_short_branch() {
    let entries = parse_worktree_porcelain(PORCELAIN);
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].path, r"Z:\repo");
    assert_eq!(entries[0].head, "0123456789abcdef0123456789abcdef01234567");
    assert_eq!(entries[0].branch.as_deref(), Some("main"));
    assert_eq!(entries[1].branch.as_deref(), Some("plugins"));
}

#[test]
fn porcelain_bare_and_detached_entries_have_no_branch() {
    let entries = parse_worktree_porcelain(PORCELAIN);
    assert_eq!(entries[2].branch, None);
    assert_eq!(entries[3].branch, None);
    assert_eq!(entries[3].head, "dddddddddddddddddddddddddddddddddddddddd");
}

#[test]
fn porcelain_empty_output_yields_no_entries() {
    assert_eq!(parse_worktree_porcelain("").len(), 0);
    assert_eq!(parse_worktree_porcelain("\n\n").len(), 0);
}
