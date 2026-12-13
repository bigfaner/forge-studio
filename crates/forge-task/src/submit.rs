//! 结算判据同序对齐：语义对齐 dsh-forge `plugins/task-loop/host/domain/tasks/ac-match.ts`（钉在提交 `91a4736d`）。
//! 归一化两步（trim + 全半角折叠，折叠后再 trim）后相等即对齐；否则互为前缀且短边 ≥ 长边归一化后长度的六成（含等于）。
//! 结算门按裁决收紧为「同条数同序」逐条对齐、条数不符与对齐不符即拒；定义侧判据集含真前缀对时整体只走相等对齐（任务级，照 dsh `hasProperPrefixPair`）。

/// 短边 ≥ 长边的 60%（含等于），以整数五分之三表达，避免浮点误差。
const PREFIX_RATIO_NUMERATOR: usize = 3;
const PREFIX_RATIO_DENOMINATOR: usize = 5;

/// 判据归一化：① trim 去首尾空白；② 全半角折叠——FF01–FF5E 全角 ASCII 折半角、
/// U+3000 表意空格折半角空格——折叠后再次去首尾空白，内部空白不动。
#[must_use]
pub fn normalize_criterion(text: &str) -> String {
    let folded: String = text
        .trim()
        .chars()
        .map(|ch| match ch as u32 {
            code @ 0xff01..=0xff5e => char::from_u32(code - 0xfee0).unwrap_or(ch),
            0x3000 => ' ',
            _ => ch,
        })
        .collect();
    folded.trim().to_owned()
}

/// 定义侧判据集是否含互为前缀对（真前缀，长度不等且前缀成立）→ 整体只启用相等对齐。
#[must_use]
pub fn has_proper_prefix_pair(criteria: &[&str]) -> bool {
    let keys: Vec<String> = criteria.iter().map(|c| normalize_criterion(c)).collect();
    for (i, a) in keys.iter().enumerate() {
        for (j, b) in keys.iter().enumerate() {
            if i != j
                && a.len() != b.len()
                && (a.starts_with(b.as_str()) || b.starts_with(a.as_str()))
            {
                return true;
            }
        }
    }
    false
}

/// 单条提交判据 → 定义侧判据的下标对齐：相等优先于前缀；归一化后为空不可对齐；
/// `allow_prefix` 为否时只走相等对齐。
#[must_use]
pub fn align_settled_criterion(
    item: &str,
    definition_criteria: &[&str],
    item_index: usize,
    allow_prefix: bool,
) -> Option<usize> {
    let ni = normalize_criterion(item);
    if ni.is_empty() {
        return None;
    }
    let keys: Vec<String> = definition_criteria
        .iter()
        .map(|c| normalize_criterion(c))
        .collect();
    if let Some(eq) = keys.iter().position(|k| *k == ni) {
        return Some(eq);
    }
    if !allow_prefix {
        return None;
    }
    let prefix_len_of = |key: &str| -> usize {
        let (shorter, longer) = if ni.len() <= key.len() {
            (ni.as_str(), key)
        } else {
            (key, ni.as_str())
        };
        if longer.starts_with(shorter) && short_side_covers_sixty_percent(shorter, longer) {
            shorter.len()
        } else {
            0
        }
    };
    let mut best_idx = None;
    let mut best_len = 0;
    for (i, key) in keys.iter().enumerate() {
        let len = prefix_len_of(key);
        if len > best_len {
            best_len = len;
            best_idx = Some(i);
        }
    }
    let best_idx = best_idx?;
    let tie_idx = keys
        .get(item_index)
        .filter(|tie| prefix_len_of(tie) == best_len)
        .map(|_| item_index);
    Some(tie_idx.unwrap_or(best_idx))
}

fn short_side_covers_sixty_percent(shorter: &str, longer: &str) -> bool {
    shorter.len() * PREFIX_RATIO_DENOMINATOR >= longer.len() * PREFIX_RATIO_NUMERATOR
}

/// 同序对齐核的失败形态：条数不符，或第 `index` 条与定义侧同下标判据对齐不上。
/// 结算门接线时映射错误码 `ERR_AC_CRITERIA_MISMATCH`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcAlignmentError {
    CountMismatch { expected: usize, actual: usize },
    Unaligned { index: usize },
}

/// 结算判据同序对齐核：同条数、逐条与同下标定义判据对齐（相等或短边 ≥ 六成的互为前缀）。
pub fn align_submit_criteria(
    definition: &[&str],
    submitted: &[&str],
) -> Result<(), AcAlignmentError> {
    if definition.len() != submitted.len() {
        return Err(AcAlignmentError::CountMismatch {
            expected: definition.len(),
            actual: submitted.len(),
        });
    }
    let allow_prefix = !has_proper_prefix_pair(definition);
    for (index, item) in submitted.iter().enumerate() {
        let single = std::slice::from_ref(&definition[index]);
        if align_settled_criterion(item, single, 0, allow_prefix).is_none() {
            return Err(AcAlignmentError::Unaligned { index });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        AcAlignmentError, align_settled_criterion, align_submit_criteria, has_proper_prefix_pair,
        normalize_criterion,
    };

    #[test]
    fn normalize_trims_and_folds_fullwidth() {
        let cases: [(&str, &str); 5] = [
            ("  平平 ", "平平"),
            ("ａｂｃ１２３", "abc123"),
            ("Ａ！？：", "A!?:"),
            ("\u{3000}判据\u{3000}", "判据"),
            ("全角Ａ半角A", "全角A半角A"),
        ];
        for (input, expected) in cases {
            assert_eq!(normalize_criterion(input), expected, "input = {input:?}");
        }
    }

    #[test]
    fn normalize_keeps_internal_whitespace_verbatim() {
        assert_eq!(normalize_criterion("a  b"), "a  b");
        assert_eq!(normalize_criterion("首 中 尾 "), "首 中 尾");
    }

    #[test]
    fn whitespace_and_fullwidth_only_diff_aligns() {
        let cases: [(&str, &str); 3] = [
            ("判据一", "  判据一\t"),
            ("AC 1", "ＡＣ\u{3000}１"),
            ("混合Ａb", "混合Ab"),
        ];
        for (definition, submitted) in cases {
            assert_eq!(
                align_submit_criteria(&[definition], &[submitted]),
                Ok(()),
                "definition = {definition:?}, submitted = {submitted:?}"
            );
        }
    }

    #[test]
    fn mutual_prefix_with_short_side_at_or_above_sixty_percent_aligns() {
        let long = "完整判据文本带后缀细节";
        for keep in [7, 9] {
            let short: String = long.chars().take(keep).collect();
            assert_eq!(align_submit_criteria(&[long], &[&short]), Ok(()));
        }
    }

    #[test]
    fn short_side_below_sixty_percent_rejects() {
        let long = "十二个字的定义侧判据文本";
        assert_eq!(long.chars().count(), 12);
        let short: String = long.chars().take(7).collect();
        assert_eq!(
            align_submit_criteria(&[long], &[&short]),
            Err(AcAlignmentError::Unaligned { index: 0 })
        );
    }

    #[test]
    fn short_side_exactly_sixty_percent_aligns() {
        let long = "十个字的定义侧判据哦";
        assert_eq!(long.chars().count(), 10);
        let short: String = long.chars().take(6).collect();
        assert_eq!(align_submit_criteria(&[long], &[&short]), Ok(()));
    }

    #[test]
    fn prefix_alignment_works_in_both_directions() {
        let submitted_long = "定义侧判据文本补尾";
        let definition = "定义侧判据文本";
        assert_eq!(
            align_submit_criteria(&[definition], &[submitted_long]),
            Ok(())
        );
    }

    #[test]
    fn count_mismatch_rejects() {
        assert_eq!(
            align_submit_criteria(&["甲", "乙"], &["甲"]),
            Err(AcAlignmentError::CountMismatch {
                expected: 2,
                actual: 1
            })
        );
    }

    #[test]
    fn per_index_alignment_is_enforced() {
        assert_eq!(
            align_submit_criteria(&["判据甲", "判据乙"], &["判据乙", "判据甲"]),
            Err(AcAlignmentError::Unaligned { index: 0 })
        );
    }

    #[test]
    fn empty_normalized_submitted_criterion_rejects() {
        assert_eq!(
            align_submit_criteria(&["判据"], &["\u{3000}"]),
            Err(AcAlignmentError::Unaligned { index: 0 })
        );
    }

    #[test]
    fn proper_prefix_pair_in_definition_disables_prefix_alignment() {
        assert!(has_proper_prefix_pair(&["判据甲", "判据甲之补充"]));
        assert_eq!(
            align_submit_criteria(&["判据甲", "判据甲之补充"], &["判据甲之", "判据甲之补充"]),
            Err(AcAlignmentError::Unaligned { index: 0 })
        );
        assert_eq!(
            align_submit_criteria(&["判据甲", "判据甲之补充"], &["判据甲", "判据甲之补充"]),
            Ok(())
        );
    }

    #[test]
    fn align_settled_criterion_prefers_equality_and_index_tiebreak() {
        assert_eq!(
            align_settled_criterion("乙", &["甲", "乙"], 0, true),
            Some(1)
        );
        assert_eq!(
            align_settled_criterion("共同前缀甲", &["共同前缀甲之补充", "共同前缀乙"], 0, true),
            Some(0)
        );
        assert_eq!(align_settled_criterion("", &["甲"], 0, true), None);
        assert_eq!(
            align_settled_criterion("共同前缀甲", &["共同前缀甲之补充"], 0, false),
            None
        );
    }
}
