pub const BUG_SUMMARY_MAX_CHARS: usize = 50;

#[must_use]
pub fn summary_exceeds_limit(summary: &str) -> bool {
    summary.chars().count() > BUG_SUMMARY_MAX_CHARS
}

#[must_use]
pub fn replace_field(current: &str, new: Option<&str>) -> Option<String> {
    new.filter(|value| *value != current).map(str::to_owned)
}

#[must_use]
pub fn append_field(current: &str, new: Option<&str>, timestamp: &str) -> Option<String> {
    match new {
        None => None,
        Some("") if current.is_empty() => None,
        Some("") => Some(String::new()),
        Some(text) => {
            let paragraph = format!("[{timestamp}] {text}");
            let appended = if current.is_empty() {
                paragraph
            } else {
                format!("{current}\n\n{paragraph}")
            };
            Some(appended)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecurrencePatch {
    Unchanged,
    Detach,
    Repoint(String),
}

#[must_use]
pub fn recurrence_patch(new: Option<&str>) -> RecurrencePatch {
    match new {
        None => RecurrencePatch::Unchanged,
        Some("") => RecurrencePatch::Detach,
        Some(id) => RecurrencePatch::Repoint(id.to_owned()),
    }
}
