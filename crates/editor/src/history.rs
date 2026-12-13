//! Undo and redo (the original's `doc/history.ts`). Steps with the same coalescing key that
//! follow each other within `BURST_MS` are one step.

use std::collections::VecDeque;
use std::sync::Arc;

pub const BURST_MS: u64 = 700;
pub const LIMIT: usize = 500;

#[derive(Clone, Debug)]
pub struct History<S> {
    undo: VecDeque<Arc<S>>,
    redo: VecDeque<Arc<S>>,
    group: Option<(String, u64)>,
}

impl<S> Default for History<S> {
    fn default() -> Self {
        History {
            undo: VecDeque::new(),
            redo: VecDeque::new(),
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
        self.record_with(|| state, key, now);
    }

    /// Lazy variant of [`History::record`]: `make` is only called when this edit starts a new
    /// undo step, skipping snapshot construction completely during coalesced typing bursts.
    pub fn record_with(&mut self, make: impl FnOnce() -> S, key: Option<&str>, now: u64) {
        let continues = match (&self.group, key) {
            (Some((open, at)), Some(k)) => open == k && now.saturating_sub(*at) < BURST_MS,
            _ => false,
        };
        self.group = key.map(|k| (k.to_string(), now));
        self.redo.clear();
        if continues {
            return;
        }
        self.undo.push_back(Arc::new(make()));
        if self.undo.len() > LIMIT {
            self.undo.pop_front();
        }
    }

    pub fn undo(&mut self, current: S) -> Option<S>
    where
        S: Clone,
    {
        self.undo_shared(current).map(Arc::unwrap_or_clone)
    }

    pub fn redo(&mut self, current: S) -> Option<S>
    where
        S: Clone,
    {
        self.redo_shared(current).map(Arc::unwrap_or_clone)
    }

    pub(crate) fn undo_shared(&mut self, current: S) -> Option<Arc<S>> {
        let entry = self.undo.pop_back()?;
        self.redo.push_back(Arc::new(current));
        self.group = None;
        Some(entry)
    }

    pub(crate) fn redo_shared(&mut self, current: S) -> Option<Arc<S>> {
        let entry = self.redo.pop_back()?;
        self.undo.push_back(Arc::new(current));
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

    #[test]
    fn record_with_skips_closure_during_coalesced_burst() {
        let mut h = History::default();
        let mut built = 0usize;
        h.record_with(
            || {
                built += 1;
                10
            },
            Some("type"),
            0,
        );
        h.record_with(
            || {
                built += 1;
                20
            },
            Some("type"),
            100,
        );
        h.record_with(
            || {
                built += 1;
                30
            },
            Some("type"),
            200,
        );
        assert_eq!(built, 1);
        assert_eq!(h.undo(99), Some(10));
    }
}
