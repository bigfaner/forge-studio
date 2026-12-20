//! commit_hash 形态校验单元测试（40 位小写十六进制，short 拒收为 typed 码）。

use forge_project::git::{COMMIT_HASH_RE, validate_commit_hash};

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
