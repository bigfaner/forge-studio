//! 台账筛选状态机（architecture §1/§3）：四路筛选收敛为可哈希描述符，
//! 任何筛选变化 → page=1；描述符转 ListBugsInput / BugStatsInput，
//! sort=active 交内核（UI 不重排）；BugStats → 三图分段纯函数。

use std::collections::BTreeSet;

use forge_dispatch::studio_read::{BugSort, BugStats, BugStatsInput, ListBugsInput};

pub const PAGE_SIZE: u64 = 10;

const STATUS_SEGMENT_KEYS: [&str; 4] = ["open", "fixed", "unresolved", "closed"];

const STATUS_OPEN: &str = "open";

const STATUS_SEGMENT_LABELS: [&str; 4] = ["待修复", "已修复", "无法复现", "已关闭"];

/// 四路筛选的投影：筛选语义身份，可哈希——页面据它判「是否真的变了」。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FilterDescriptor {
    pub status: Option<String>,
    pub error_types: BTreeSet<String>,
    pub recurrence_only: bool,
    pub search: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerFilter {
    pub status: Option<String>,
    pub error_types: BTreeSet<String>,
    pub recurrence_only: bool,
    pub search: String,
    pub page: u64,
}

impl Default for LedgerFilter {
    /// 进页默认「待修复」：未闭环优先，已闭环经分段 / 环形图回看。
    fn default() -> Self {
        Self {
            status: Some(STATUS_OPEN.to_owned()),
            error_types: BTreeSet::new(),
            recurrence_only: false,
            search: String::new(),
            page: 1,
        }
    }
}

impl LedgerFilter {
    #[must_use]
    pub fn descriptor(&self) -> FilterDescriptor {
        FilterDescriptor {
            status: self.status.clone(),
            error_types: self.error_types.clone(),
            recurrence_only: self.recurrence_only,
            search: self.search.clone(),
        }
    }

    pub fn set_status(&mut self, status: Option<String>) {
        self.status = status;
        self.reset_page();
    }

    pub fn toggle_error_type(&mut self, error_type: &str) {
        if !self.error_types.remove(error_type) {
            self.error_types.insert(error_type.to_owned());
        }
        self.reset_page();
    }

    pub fn set_recurrence_only(&mut self, on: bool) {
        self.recurrence_only = on;
        self.reset_page();
    }

    pub fn set_search(&mut self, search: impl Into<String>) {
        self.search = search.into();
        self.reset_page();
    }

    pub fn go_to_page(&mut self, page: u64) {
        self.page = page.max(1);
    }

    fn reset_page(&mut self) {
        self.page = 1;
    }

    #[must_use]
    pub fn to_list_input(&self, project_key: &str) -> ListBugsInput {
        ListBugsInput {
            project_key: project_key.to_owned(),
            status: self.status.iter().cloned().collect(),
            search: trimmed(&self.search),
            error_types: self.error_types.iter().cloned().collect(),
            recurrence_only: self.recurrence_only.then_some(true),
            sort: BugSort::Active,
            offset: self.page.saturating_sub(1) * PAGE_SIZE,
            limit: Some(PAGE_SIZE),
        }
    }

    /// 聚合入参只带搜索与复发：状态 / 类型两个 facet 是筛选的「选项面」，若随自身
    /// 筛选收敛，选中一项后其余选项计数归零、类型多选只剩已选项，无法再选别的。
    #[must_use]
    pub fn to_stats_input(&self, project_key: &str) -> BugStatsInput {
        BugStatsInput {
            project_key: project_key.to_owned(),
            status: Vec::new(),
            search: trimmed(&self.search),
            error_types: Vec::new(),
            recurrence_only: self.recurrence_only.then_some(true),
        }
    }
}

fn trimmed(search: &str) -> Option<String> {
    let trimmed = search.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[must_use]
pub fn status_segments(stats: &BugStats) -> Vec<(&'static str, u64)> {
    STATUS_SEGMENT_KEYS
        .iter()
        .zip(STATUS_SEGMENT_LABELS)
        .map(|(key, label)| (label, status_count(stats, key)))
        .collect()
}

fn status_count(stats: &BugStats, key: &str) -> u64 {
    stats
        .by_status
        .iter()
        .find(|(status, _)| status.as_str() == key)
        .map_or(0, |(_, &count)| count)
}

/// 复发链环形图两段：复发（链上非首环）与首发。
#[must_use]
pub fn recurrence_segments(stats: &BugStats) -> Vec<(&'static str, u64)> {
    vec![
        ("复发链", stats.recurrence.recurrence),
        ("首发", stats.recurrence.first_occurrence),
    ]
}

/// 类型条形图窗口（ui-shape §6.2）：计数降序取前 10 行，其余类目归 `overflow`
/// 由调用方渲染「其余 N 类合计」行（可点展开）。单色渲染，不再带调色板序号。
pub const TYPE_CHART_MAX_ROWS: usize = 10;

/// 类型横向条形图数据：shown 按计数降序（同名稳定），overflow = 第 10 行之后的其余类目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeBarChart {
    pub shown: Vec<(String, u64)>,
    pub overflow: Vec<(String, u64)>,
}

#[must_use]
pub fn type_bar_chart(stats: &BugStats) -> TypeBarChart {
    let mut rows: Vec<(String, u64)> = stats
        .by_error_type
        .iter()
        .map(|row| (row.error_type.clone(), row.total))
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let (shown, overflow) = match rows.split_at_checked(TYPE_CHART_MAX_ROWS) {
        Some(split) => split,
        None => (rows.as_slice(), [].as_slice()),
    };
    TypeBarChart {
        shown: shown.to_vec(),
        overflow: overflow.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_mutations_reset_page_and_page_turn_keeps_it() {
        let mut filter = LedgerFilter {
            page: 3,
            ..LedgerFilter::default()
        };
        filter.set_status(Some("open".to_owned()));
        assert_eq!(filter.page, 1);
        filter.go_to_page(2);
        assert_eq!(filter.page, 2);
        filter.toggle_error_type("clippy");
        assert_eq!(filter.page, 1);
        filter.go_to_page(4);
        filter.set_recurrence_only(true);
        assert_eq!(filter.page, 1);
        filter.go_to_page(5);
        filter.set_search("  复发  ");
        assert_eq!(filter.page, 1);
        filter.go_to_page(0);
        assert_eq!(filter.page, 1, "非法页码夹界到 1");
    }

    #[test]
    fn descriptor_tracks_semantics_not_page() {
        let mut filter = LedgerFilter::default();
        filter.go_to_page(2);
        let baseline = filter.descriptor();
        filter.go_to_page(3);
        assert_eq!(filter.descriptor(), baseline, "翻页不改筛选语义");
        filter.set_status(Some("fixed".to_owned()));
        assert_ne!(filter.descriptor(), baseline);
    }

    #[test]
    fn list_input_carries_page_window_and_active_sort() {
        let mut filter = LedgerFilter {
            status: Some("open".to_owned()),
            error_types: BTreeSet::from(["clippy".to_owned(), "panic".to_owned()]),
            recurrence_only: true,
            search: "  复发链  ".to_owned(),
            page: 3,
        };
        let input = filter.to_list_input("proj");
        assert_eq!(input.project_key, "proj");
        assert_eq!(input.status, vec!["open".to_owned()]);
        assert_eq!(
            input.error_types,
            vec!["clippy".to_owned(), "panic".to_owned()]
        );
        assert_eq!(input.search.as_deref(), Some("复发链"));
        assert_eq!(input.recurrence_only, Some(true));
        assert_eq!(input.sort, BugSort::Active, "排序交内核");
        assert_eq!(input.offset, PAGE_SIZE * 2, "第 3 页 offset=20");
        assert_eq!(input.limit, Some(PAGE_SIZE));

        filter.set_search("");
        assert_eq!(filter.to_list_input("proj").search, None, "空白搜索=全量");
        assert_eq!(
            filter.to_stats_input("proj").search,
            None,
            "聚合与全表共享搜索语义"
        );
    }

    #[test]
    fn default_filter_shows_open_bugs_first() {
        let filter = LedgerFilter::default();
        assert_eq!(filter.status.as_deref(), Some("open"));
        assert_eq!(filter.to_list_input("proj").status, vec!["open".to_owned()]);
    }

    #[test]
    fn stats_input_keeps_facets_unfiltered_by_themselves() {
        let filter = LedgerFilter {
            status: Some("open".to_owned()),
            error_types: BTreeSet::from(["clippy".to_owned()]),
            recurrence_only: true,
            search: "panic".to_owned(),
            page: 1,
        };
        let stats = filter.to_stats_input("proj");
        assert!(stats.status.is_empty(), "状态 facet 不随状态筛选收敛");
        assert!(stats.error_types.is_empty(), "类型 facet 不随类型筛选收敛");
        assert_eq!(stats.search.as_deref(), Some("panic"));
        assert_eq!(stats.recurrence_only, Some(true));
    }
}
