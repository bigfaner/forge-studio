#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavHistory<T> {
    entries: Vec<T>,
    cursor: usize,
}

impl<T: PartialEq> NavHistory<T> {
    #[must_use]
    pub fn new(root: T) -> Self {
        Self {
            entries: vec![root],
            cursor: 0,
        }
    }

    #[must_use]
    pub fn current(&self) -> &T {
        &self.entries[self.cursor]
    }

    #[must_use]
    pub fn can_back(&self) -> bool {
        self.cursor > 0
    }

    #[must_use]
    pub fn can_forward(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    pub fn push(&mut self, entry: T) {
        if self.entries[self.cursor] == entry {
            return;
        }
        self.entries.truncate(self.cursor + 1);
        self.entries.push(entry);
        self.cursor = self.entries.len() - 1;
    }

    pub fn back(&mut self) -> bool {
        if !self.can_back() {
            return false;
        }
        self.cursor -= 1;
        true
    }

    pub fn forward(&mut self) -> bool {
        if !self.can_forward() {
            return false;
        }
        self.cursor += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::NavHistory;

    #[test]
    fn fresh_history_has_no_back_or_forward() {
        let mut history = NavHistory::new("root");
        assert_eq!(history.current(), &"root");
        assert!(!history.can_back());
        assert!(!history.can_forward());
        assert!(!history.back(), "no history: back is disabled");
        assert!(!history.forward());
    }

    #[test]
    fn push_moves_forward_and_enables_back_only() {
        let mut history = NavHistory::new("a");
        history.push("b");
        history.push("c");
        assert_eq!(history.current(), &"c");
        assert!(history.can_back());
        assert!(!history.can_forward());
    }

    #[test]
    fn back_and_forward_walk_the_stack() {
        let mut history = NavHistory::new("a");
        history.push("b");
        history.push("c");

        assert!(history.back());
        assert_eq!(history.current(), &"b");
        assert!(history.back());
        assert_eq!(history.current(), &"a");
        assert!(!history.back(), "no history: back is a no-op");
        assert_eq!(history.current(), &"a");

        assert!(history.forward());
        assert_eq!(history.current(), &"b");
        assert!(history.forward());
        assert_eq!(history.current(), &"c");
        assert!(!history.forward(), "at the tip: forward is a no-op");
        assert_eq!(history.current(), &"c");
    }

    #[test]
    fn push_after_back_truncates_the_forward_branch() {
        let mut history = NavHistory::new("a");
        history.push("b");
        history.push("c");
        assert!(history.back());
        history.push("d");

        assert_eq!(history.current(), &"d");
        assert!(!history.can_forward());
        assert!(history.back());
        assert_eq!(history.current(), &"b");
        assert!(history.back());
        assert_eq!(history.current(), &"a");
        assert!(!history.back());
    }

    #[test]
    fn pushing_the_current_entry_is_a_no_op() {
        let mut history = NavHistory::new("a");
        history.push("b");
        assert!(history.back());
        history.push("a");

        assert!(history.can_forward(), "forward branch is kept");
        assert!(history.forward());
        assert_eq!(history.current(), &"b");
    }
}
