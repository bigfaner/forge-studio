use crate::repos::BugRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSort {
    Active,
    Created,
}

#[derive(Debug, Clone)]
pub struct BugCard {
    pub row: BugRow,
}

#[derive(Debug, Clone)]
pub struct BugListPage {
    pub cards: Vec<BugCard>,
    pub total: u64,
}
