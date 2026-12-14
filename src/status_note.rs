//! Pure state machine for floating window status notes (`#status-message`).
//!
//! Brief confirmations (`"Saved"`, `"Copied..."`, `"Review skill copied."`) stay snappy at
//! [`BRIEF_NOTE_TTL`] (3 s), while errors, failures, and fallbacks (e.g. Lens offline fallback,
//! failed AI/export/save requests) remain visible for [`ERROR_NOTE_TTL`] (10 s) and support
//! hover-to-pause and click-to-dismiss.

use std::time::{Duration, Instant};

/// Auto-dismiss duration for brief confirmation status notes.
pub const BRIEF_NOTE_TTL: Duration = Duration::from_secs(3);

/// Auto-dismiss duration for error, failure, and fallback status notes.
pub const ERROR_NOTE_TTL: Duration = Duration::from_secs(10);

/// Severity/lifetime class of a floating status note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusNoteKind {
    /// Short confirmation (`"Saved"`, `"Copied..."`, `"Fixed 3"`).
    Brief,
    /// Error, failure, or fallback (`"Lens used the offline model..."`, export/save/AI errors).
    Error,
}

impl StatusNoteKind {
    pub const fn duration(self) -> Duration {
        match self {
            Self::Brief => BRIEF_NOTE_TTL,
            Self::Error => ERROR_NOTE_TTL,
        }
    }

    pub const fn is_error(self) -> bool {
        matches!(self, Self::Error)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Countdown {
    Running { expires_at: Instant },
    Paused { remaining: Duration },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveNote {
    text: String,
    kind: StatusNoteKind,
    countdown: Countdown,
}

/// Pure timer and hover-pause state machine for the floating status note pill.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusNoteState {
    active: Option<ActiveNote>,
}

impl StatusNoteState {
    /// Shows `text` with the duration for `kind`, restarting the countdown from `now`.
    /// Empty text clears any active note.
    pub fn show(&mut self, text: impl Into<String>, kind: StatusNoteKind, now: Instant) {
        let text = text.into();
        if text.is_empty() {
            self.active = None;
            return;
        }
        self.active = Some(ActiveNote {
            text,
            kind,
            countdown: Countdown::Running {
                expires_at: now + kind.duration(),
            },
        });
    }

    /// Immediately clears any active note. Returns `true` if a note was dismissed.
    pub fn dismiss(&mut self) -> bool {
        self.active.take().is_some()
    }

    /// Pauses an active error note's countdown while hovered and resumes cleanly on leave.
    /// Brief confirmation notes are unaffected so they never linger.
    /// Returns `true` if visible or wake-timer state changed.
    pub fn set_hovered(&mut self, hovered: bool, now: Instant) -> bool {
        let expired = self.tick(now);
        let Some(note) = self.active.as_mut() else {
            return expired;
        };
        if !note.kind.is_error() {
            return expired;
        }
        match (&note.countdown, hovered) {
            (Countdown::Running { expires_at }, true) => {
                let remaining = expires_at.saturating_duration_since(now);
                if remaining.is_zero() {
                    self.active = None;
                } else {
                    note.countdown = Countdown::Paused { remaining };
                }
                true
            }
            (Countdown::Paused { remaining }, false) => {
                let remaining = *remaining;
                note.countdown = Countdown::Running {
                    expires_at: now + remaining,
                };
                true
            }
            _ => expired,
        }
    }

    /// Clears an active running note whose deadline has elapsed. Returns `true` if cleared.
    pub fn tick(&mut self, now: Instant) -> bool {
        let expired = matches!(
            &self.active,
            Some(ActiveNote {
                countdown: Countdown::Running { expires_at },
                ..
            }) if now >= *expires_at
        );
        if expired {
            self.active = None;
        }
        expired
    }

    /// Next deadline at which the window must wake to auto-clear the active note, if running.
    pub fn next_wake_at(&self, now: Instant) -> Option<Instant> {
        let note = self.active.as_ref()?;
        match note.countdown {
            Countdown::Running { expires_at } if expires_at > now => Some(expires_at),
            Countdown::Running { .. } | Countdown::Paused { .. } => None,
        }
    }

    /// Active status note text, if any.
    pub fn text(&self) -> Option<&str> {
        self.active.as_ref().map(|n| n.text.as_str())
    }

    /// Whether the active note is an error/fallback note.
    pub fn is_error(&self) -> bool {
        self.active.as_ref().is_some_and(|n| n.kind.is_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brief_note_expires_at_brief_ttl_and_does_not_pause_on_hover() {
        let t0 = Instant::now();
        let mut st = StatusNoteState::default();

        st.show("Saved", StatusNoteKind::Brief, t0);
        assert_eq!(st.text(), Some("Saved"));
        assert!(!st.is_error());
        assert_eq!(st.next_wake_at(t0), Some(t0 + BRIEF_NOTE_TTL));

        // Hovering a brief confirmation never pauses its countdown.
        assert!(!st.set_hovered(true, t0 + Duration::from_secs(1)));
        assert_eq!(
            st.next_wake_at(t0 + Duration::from_secs(1)),
            Some(t0 + BRIEF_NOTE_TTL)
        );

        let just_before = t0 + BRIEF_NOTE_TTL - Duration::from_millis(1);
        assert!(!st.tick(just_before));
        assert_eq!(st.text(), Some("Saved"));
        assert_eq!(st.next_wake_at(just_before), Some(t0 + BRIEF_NOTE_TTL));

        assert!(st.tick(t0 + BRIEF_NOTE_TTL));
        assert_eq!(st.text(), None);
        assert_eq!(st.next_wake_at(t0 + BRIEF_NOTE_TTL), None);
    }

    #[test]
    fn error_note_stays_visible_for_ten_seconds() {
        let t0 = Instant::now();
        let mut st = StatusNoteState::default();

        st.show(
            "Lens used the offline model. The request was refused (404).",
            StatusNoteKind::Error,
            t0,
        );
        assert!(st.is_error());
        assert_eq!(st.next_wake_at(t0), Some(t0 + ERROR_NOTE_TTL));

        // Still active well past the 3 s confirmation timeout (at 3 s, 5 s, 9 s, 9.999 s).
        for secs in [3, 5, 9] {
            let t = t0 + Duration::from_secs(secs);
            assert!(!st.tick(t), "error note must stay active at {secs}s");
            assert_eq!(
                st.text(),
                Some("Lens used the offline model. The request was refused (404).")
            );
            assert_eq!(st.next_wake_at(t), Some(t0 + ERROR_NOTE_TTL));
        }

        let just_before = t0 + ERROR_NOTE_TTL - Duration::from_millis(1);
        assert!(!st.tick(just_before));
        assert_eq!(st.next_wake_at(just_before), Some(t0 + ERROR_NOTE_TTL));

        // Auto-clears at 10 s.
        assert!(st.tick(t0 + ERROR_NOTE_TTL));
        assert_eq!(st.text(), None);
        assert!(!st.is_error());
        assert_eq!(st.next_wake_at(t0 + ERROR_NOTE_TTL), None);
    }

    #[test]
    fn hovering_error_note_pauses_countdown_and_resumes_cleanly_on_leave() {
        let t0 = Instant::now();
        let mut st = StatusNoteState::default();

        st.show("Export failed: disk full", StatusNoteKind::Error, t0);

        // Hover after 3 s -> 7 s remaining, wake timer disarms.
        let t_hover = t0 + Duration::from_secs(3);
        assert!(st.set_hovered(true, t_hover));
        assert_eq!(st.next_wake_at(t_hover), None);

        // Even 20 s later (way past the original 10 s), the hovered error note stays visible.
        let t_still_hovered = t_hover + Duration::from_secs(20);
        assert!(!st.tick(t_still_hovered));
        assert_eq!(st.text(), Some("Export failed: disk full"));
        assert_eq!(st.next_wake_at(t_still_hovered), None);

        // Leaving hover resumes the exact 7 s remaining countdown.
        assert!(st.set_hovered(false, t_still_hovered));
        let expected_expiry = t_still_hovered + Duration::from_secs(7);
        assert_eq!(st.next_wake_at(t_still_hovered), Some(expected_expiry));

        // Still visible at +6.9 s, expires at +7 s.
        assert!(!st.tick(expected_expiry - Duration::from_millis(100)));
        assert_eq!(st.text(), Some("Export failed: disk full"));
        assert!(st.tick(expected_expiry));
        assert_eq!(st.text(), None);
    }

    #[test]
    fn click_dismiss_clears_error_note_immediately_even_while_paused() {
        let t0 = Instant::now();
        let mut st = StatusNoteState::default();

        st.show("Draft failed: permission denied", StatusNoteKind::Error, t0);
        assert!(st.set_hovered(true, t0 + Duration::from_secs(2)));
        assert!(st.dismiss());
        assert_eq!(st.text(), None);
        assert!(!st.is_error());
        assert_eq!(st.next_wake_at(t0 + Duration::from_secs(2)), None);
        // Dismissing when empty is a no-op.
        assert!(!st.dismiss());
    }

    #[test]
    fn replacement_note_restarts_clock_and_empty_clears() {
        let t0 = Instant::now();
        let mut st = StatusNoteState::default();

        st.show("First error", StatusNoteKind::Error, t0);
        assert!(st.set_hovered(true, t0 + Duration::from_secs(2)));

        let t1 = t0 + Duration::from_secs(5);
        st.show("Copied", StatusNoteKind::Brief, t1);
        assert_eq!(st.text(), Some("Copied"));
        assert!(!st.is_error());
        assert_eq!(st.next_wake_at(t1), Some(t1 + BRIEF_NOTE_TTL));

        st.show("", StatusNoteKind::Brief, t1 + Duration::from_secs(1));
        assert_eq!(st.text(), None);
    }
}
