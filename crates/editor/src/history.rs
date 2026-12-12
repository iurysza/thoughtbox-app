//! Undo and redo (the original's `doc/history.ts`). Steps with the same coalescing key that
//! follow each other within `BURST_MS` are one step.

pub const BURST_MS: u64 = 700;
pub const LIMIT: usize = 500;

#[derive(Clone, Debug)]
pub struct History<S> {
    undo: Vec<S>,
    redo: Vec<S>,
    group: Option<(String, u64)>,
}

impl<S> Default for History<S> {
    fn default() -> Self {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            group: None,
        }
    }
}

impl<S> History<S> {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Call with the current state just before changing it.
    pub fn record(&mut self, state: S, key: Option<&str>, now: u64) {
        let continues = match (&self.group, key) {
            (Some((open, at)), Some(k)) => open == k && now.saturating_sub(*at) < BURST_MS,
            _ => false,
        };
        self.group = key.map(|k| (k.to_string(), now));
        self.redo.clear();
        if continues {
            return;
        }
        self.undo.push(state);
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
    }

    pub fn undo(&mut self, current: S) -> Option<S> {
        let entry = self.undo.pop()?;
        self.redo.push(current);
        self.group = None;
        Some(entry)
    }

    pub fn redo(&mut self, current: S) -> Option<S> {
        let entry = self.redo.pop()?;
        self.undo.push(current);
        self.group = None;
        Some(entry)
    }

    pub fn break_group(&mut self) {
        self.group = None;
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.group = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bursts_coalesce() {
        let mut h = History::default();
        h.record(0, Some("type"), 0);
        h.record(1, Some("type"), 500);
        h.record(2, Some("type"), 1300);
        assert_eq!(h.undo(3), Some(2));
        assert_eq!(h.undo(2), Some(0));
        assert_eq!(h.undo(0), None);
        assert_eq!(h.redo(0), Some(2));
    }
}
