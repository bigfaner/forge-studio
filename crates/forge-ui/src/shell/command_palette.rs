#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandEntry {
    pub id: String,
    pub label: String,
    pub keywords: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandMatch {
    pub index: usize,
    pub score: u32,
}

const PREFIX_BONUS: u32 = 8;
const WORD_START_BONUS: u32 = 4;
const CONSECUTIVE_BONUS: u32 = 2;
const SHORT_LABEL_BONUS_CAP: u32 = 4;

fn is_word_boundary(previous: Option<char>, current: char) -> bool {
    previous.is_none_or(|previous| !previous.is_alphanumeric()) && current.is_alphanumeric()
}

fn subsequence_score(query: &[char], text: &str) -> Option<u32> {
    let haystack: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let mut score = 0;
    let mut text_index = 0;
    let mut previous_hit: Option<usize> = None;
    for &query_char in query {
        let hit = (text_index..haystack.len()).find(|&i| haystack[i] == query_char)?;
        let previous_char = hit.checked_sub(1).map(|i| haystack[i]);
        if hit == 0 {
            score += PREFIX_BONUS;
        }
        if hit > 0 && previous_hit == Some(hit - 1) {
            score += CONSECUTIVE_BONUS;
        }
        if is_word_boundary(previous_char, haystack[hit]) {
            score += WORD_START_BONUS;
        }
        previous_hit = Some(hit);
        text_index = hit + 1;
    }
    Some(score)
}

#[must_use]
pub fn rank(query: &str, entries: &[CommandEntry]) -> Vec<CommandMatch> {
    let query: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if query.is_empty() {
        return (0..entries.len())
            .map(|index| CommandMatch { index, score: 0 })
            .collect();
    }
    let mut matches: Vec<CommandMatch> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let label = subsequence_score(&query, &entry.label);
            let keywords = subsequence_score(&query, entry.keywords);
            let score = label
                .zip(keywords)
                .map_or_else(|| label.or(keywords), |(l, k)| Some(l.max(k)))?;
            let short_label_bonus = SHORT_LABEL_BONUS_CAP
                .min(u32::try_from(entry.label.chars().count() / 4).unwrap_or(u32::MAX));
            Some(CommandMatch {
                index,
                score: score + short_label_bonus,
            })
        })
        .collect();
    matches.sort_by(|a, b| b.score.cmp(&a.score).then(a.index.cmp(&b.index)));
    matches
}

#[cfg(test)]
mod tests {
    use super::{CommandEntry, rank};

    fn entries() -> Vec<CommandEntry> {
        [
            ("roadmap", "路线图", "roadmap milestone"),
            ("bugs", "Bug 台账", "bug ledger"),
            ("settings", "设置", "settings preferences"),
            ("switch-alpha", "切换到 alpha", "switch project"),
        ]
        .into_iter()
        .map(|(id, label, keywords)| CommandEntry {
            id: id.into(),
            label: label.into(),
            keywords,
        })
        .collect()
    }

    #[test]
    fn empty_query_keeps_every_entry_in_original_order() {
        let ranked = rank("", &entries());
        assert_eq!(
            ranked.iter().map(|m| m.index).collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
    }

    #[test]
    fn non_matching_query_returns_nothing() {
        assert_eq!(rank("zzz", &entries()).len(), 0);
    }

    #[test]
    fn match_is_case_insensitive_subsequence() {
        let ranked = rank("bg", &entries());
        assert_eq!(ranked.iter().map(|m| m.index).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn prefix_match_outranks_scattered_subsequence() {
        let ranked = rank("se", &entries());
        assert_eq!(ranked[0].index, 2, "设置 via keywords prefix");
        assert_eq!(
            ranked.iter().map(|m| m.index).collect::<Vec<_>>(),
            [2, 3, 0],
            "milestone also contains s then e, but ranks below the prefix hit"
        );
    }

    #[test]
    fn consecutive_and_word_start_hits_outrank_plain_subsequence() {
        let ranked = rank("sw", &entries());
        assert_eq!(ranked[0].index, 3);
    }

    #[test]
    fn equal_scores_keep_original_order() {
        let entries = [
            CommandEntry {
                id: "a".into(),
                label: "ab".into(),
                keywords: "",
            },
            CommandEntry {
                id: "b".into(),
                label: "ab".into(),
                keywords: "",
            },
        ];
        let ranked = rank("ab", &entries);
        assert_eq!(ranked[0].score, ranked[1].score);
        assert_eq!(ranked.iter().map(|m| m.index).collect::<Vec<_>>(), [0, 1]);
    }
}
