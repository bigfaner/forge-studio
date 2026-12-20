pub fn sort_by_rank<T>(items: &mut [T], rank_of: impl Fn(&T) -> u8) {
    items.sort_by_key(|item| rank_of(item));
}

#[cfg(test)]
mod tests {
    use super::sort_by_rank;

    fn ranked(pairs: &[(u8, usize)]) -> Vec<usize> {
        let mut items: Vec<(u8, usize)> = pairs.to_vec();
        sort_by_rank(&mut items, |item| item.0);
        items.into_iter().map(|(_, seq)| seq).collect()
    }

    #[test]
    fn sorts_by_rank_ascending() {
        assert_eq!(ranked(&[(3, 0), (0, 1), (2, 2), (1, 3)]), vec![1, 3, 2, 0]);
    }

    #[test]
    fn same_rank_keeps_original_order() {
        assert_eq!(
            ranked(&[(1, 0), (0, 1), (1, 2), (0, 3), (1, 4)]),
            vec![1, 3, 0, 2, 4]
        );
    }

    #[test]
    fn empty_input_stays_empty() {
        assert_eq!(ranked(&[]), Vec::<usize>::new());
    }

    #[test]
    fn out_of_band_rank_sorts_numerically_without_panic() {
        assert_eq!(ranked(&[(9, 0), (1, 1), (200, 2)]), vec![1, 0, 2]);
    }
}
