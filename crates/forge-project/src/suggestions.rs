use std::collections::BTreeMap;

use crate::repos::BugRow;

#[must_use]
pub fn error_type_suggestions(rows: &[BugRow], limit: usize) -> Vec<String> {
    let mut by_key: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for row in rows {
        if let Some(label) = row.error_type.as_deref().filter(|l| !l.is_empty()) {
            let faces = by_key.entry(normalize_key(label)).or_default();
            *faces.entry(label.to_owned()).or_insert(0) += 1;
        }
    }
    let mut ranked: Vec<(usize, String, String)> = by_key
        .into_iter()
        .map(|(key, faces)| {
            let (face, total) = faces
                .into_iter()
                .max_by_key(|(face, count)| (*count, std::cmp::Reverse(face.clone())))
                .unwrap_or_default();
            (total, key, face)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    ranked
        .into_iter()
        .take(limit)
        .map(|(_, _, face)| face)
        .collect()
}

fn normalize_key(label: &str) -> String {
    label
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | '/' | ' '))
        .flat_map(char::to_lowercase)
        .collect()
}
