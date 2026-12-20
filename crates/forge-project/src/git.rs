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
