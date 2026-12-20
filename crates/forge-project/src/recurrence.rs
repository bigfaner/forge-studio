pub const RECURRENCE_CYCLE_MAX_DEPTH: usize = 256;

#[must_use]
pub fn parse_bug_ref(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.len() != 36 {
        return None;
    }
    trimmed
        .chars()
        .all(|c| c.is_ascii_hexdigit() || c == '-')
        .then(|| trimmed.to_owned())
}
