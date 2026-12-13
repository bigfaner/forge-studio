//! 局部键分配纯函数。
//!
//! 语义逐行对齐 dsh `plugins/task-loop/host/domain/tasks/add.ts@91a4736d` 的
//! `allocateLocalId`：
//! 计数作用域 = 项目 + 容器（`uq_task_tasks_project_slug_local` 的键空间），
//! 最大值查询归仓储，本模块只对传入的同容器局部键集合做分配。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalKeyPrefix {
    Numeric,
    Fix,
    Disc,
}

#[must_use]
pub fn allocate_local_id(existing: &[&str], prefix: LocalKeyPrefix) -> String {
    match prefix {
        LocalKeyPrefix::Numeric => allocate_numeric(existing),
        LocalKeyPrefix::Fix => allocate_prefixed(existing, "fix-"),
        LocalKeyPrefix::Disc => allocate_prefixed(existing, "disc-"),
    }
}

fn allocate_numeric(existing: &[&str]) -> String {
    let mut max_major = 0;
    let mut max_minor = 0;
    let mut seen = false;
    for local_id in existing {
        let Some((major, minor)) = parse_major_minor(local_id) else {
            continue;
        };
        if !seen || major > max_major || (major == max_major && minor > max_minor) {
            seen = true;
            max_major = major;
            max_minor = minor;
        }
    }
    if seen {
        format!("{max_major}.{}", max_minor + 1)
    } else {
        "1.1".to_string()
    }
}

fn parse_major_minor(local_id: &str) -> Option<(u64, u64)> {
    let (major, minor) = match local_id.split_once('.') {
        Some((major, minor)) => (major, minor),
        None => (local_id, "0"),
    };
    if major.is_empty() || minor.is_empty() || !minor.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((major.parse().ok()?, minor.parse().ok()?))
}

fn allocate_prefixed(existing: &[&str], head: &str) -> String {
    let max_n = existing
        .iter()
        .filter_map(|local_id| local_id.strip_prefix(head))
        .filter_map(|rest| rest.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    format!("{head}{}", max_n + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_empty_container_starts_at_first_major() {
        assert_eq!(allocate_local_id(&[], LocalKeyPrefix::Numeric), "1.1");
    }

    #[test]
    fn numeric_advances_minor_of_max_major() {
        assert_eq!(
            allocate_local_id(&["1.1", "1.9", "2.3"], LocalKeyPrefix::Numeric),
            "2.4"
        );
    }

    #[test]
    fn numeric_single_segment_counts_as_minor_zero() {
        assert_eq!(allocate_local_id(&["3"], LocalKeyPrefix::Numeric), "3.1");
        assert_eq!(
            allocate_local_id(&["3", "2.9"], LocalKeyPrefix::Numeric),
            "3.1"
        );
    }

    #[test]
    fn numeric_non_major_keys_do_not_advance() {
        assert_eq!(
            allocate_local_id(&["fix-9", "disc-3"], LocalKeyPrefix::Numeric),
            "1.1"
        );
    }

    #[test]
    fn numeric_ignores_malformed_keys() {
        assert_eq!(
            allocate_local_id(&["2.x", "x.4", "1..2", "-1.3"], LocalKeyPrefix::Numeric),
            "1.1"
        );
    }

    #[test]
    fn numeric_advances_past_large_minor_gap() {
        assert_eq!(
            allocate_local_id(&["1.99"], LocalKeyPrefix::Numeric),
            "1.100"
        );
    }

    #[test]
    fn fix_takes_max_and_adds_one() {
        assert_eq!(
            allocate_local_id(&["fix-1", "fix-3"], LocalKeyPrefix::Fix),
            "fix-4"
        );
    }

    #[test]
    fn fix_counts_independently_of_disc_and_numeric() {
        assert_eq!(
            allocate_local_id(&["disc-2", "2.7"], LocalKeyPrefix::Fix),
            "fix-1"
        );
        assert_eq!(
            allocate_local_id(&["fix-5", "2.7"], LocalKeyPrefix::Disc),
            "disc-1"
        );
    }

    #[test]
    fn fix_ignores_non_numeric_suffixes() {
        assert_eq!(
            allocate_local_id(&["fix-x", "fix-"], LocalKeyPrefix::Fix),
            "fix-1"
        );
    }

    #[test]
    fn scope_is_whatever_the_caller_passes_per_container() {
        assert_eq!(allocate_local_id(&["2.9"], LocalKeyPrefix::Numeric), "2.10");
        assert_eq!(
            allocate_local_id(&["2.9", "3.1"], LocalKeyPrefix::Numeric),
            "3.2"
        );
    }
}
