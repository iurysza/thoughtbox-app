//! Window review mutation and navigation services: apply suggestion, resolve,
//! delete, and focus/pulse review anchors.

use std::collections::HashMap;

use gpui::*;

use crate::AppWindow;
use crate::control::review::{
    self, Kind as ReviewKind, ReviewItem, Scope as ReviewScope, Status as ReviewStatus,
};
use crate::control::workspace::Workspace as ControlWorkspace;
use crate::state::RightDrawer;

/// Computes disabled-apply guard reasons for every open suggestion whose anchor no longer
/// resolves cleanly in the current document.
pub(crate) fn compute_review_apply_guards(
    lines: &[editor::Line],
    full_text: &str,
    reviews: &[ReviewItem],
) -> HashMap<String, String> {
    let mut guards = HashMap::new();
    for item in reviews {
        if item.status != ReviewStatus::Open || item.kind != ReviewKind::Suggestion {
            continue;
        }
        if let Err(reason) = editor::review::resolve_byte_range(lines, full_text, item) {
            guards.insert(item.id.clone(), reason.to_string());
        }
    }
    guards
}

/// Next open review id after `removed` in visual sidebar order (general notes first,
/// then anchored notes sorted by `(block, start, created_at)`).
fn next_open_after_visual(reviews: &[ReviewItem], removed: &str) -> Option<String> {
    let open = review::partition(reviews, true);
    let index = open.iter().position(|item| item.id == removed).unwrap_or(0);
    let remaining: Vec<_> = open.into_iter().filter(|item| item.id != removed).collect();
    if remaining.is_empty() {
        return None;
    }
    Some(remaining[index.min(remaining.len() - 1)].id.clone())
}

impl AppWindow {
    fn with_workspace<T>(
        &self,
        context: &str,
        f: impl FnOnce(&mut ControlWorkspace) -> T,
    ) -> Option<T> {
        match self.app.workspace.lock() {
            Ok(mut ws) => Some(f(&mut ws)),
            Err(err) => {
                eprintln!("thoughtbox: workspace lock poisoned during {context}: {err}");
                None
            }
        }
    }

    /// Returns the currently active open review id, or falls back to the first open review
    /// in visual sidebar order when no open item is active.
    pub(crate) fn active_open_review_id(&self) -> Option<String> {
        self.with_workspace("active_open_review_id", |ws| {
            let win = ws.window(&self.window_id)?;
            if let Some(active) = win.active_id.as_deref()
                && win
                    .reviews
                    .iter()
                    .any(|r| r.id == active && r.status == ReviewStatus::Open)
            {
                return Some(active.to_string());
            }
            review::partition(&win.reviews, true)
                .first()
                .map(|r| r.id.clone())
        })
        .flatten()
    }

    /// Steps active review selection forward/backward through open items in visual sidebar order.
    pub(crate) fn step_review(&mut self, forward: bool, cx: &mut Context<Self>) {
        let next_id = self
            .with_workspace("step_review", |ws| {
                let win = ws.window(&self.window_id)?;
                let open_ids: Vec<String> = review::partition(&win.reviews, true)
                    .into_iter()
                    .map(|r| r.id.clone())
                    .collect();
                if open_ids.is_empty() {
                    return None;
                }
                let cur = win
                    .active_id
                    .as_deref()
                    .and_then(|id| open_ids.iter().position(|x| x == id));
                let next = match cur {
                    Some(i) if forward => (i + 1) % open_ids.len(),
                    Some(0) => open_ids.len() - 1,
                    Some(i) => i - 1,
                    None if forward => 0,
                    None => open_ids.len() - 1,
                };
                Some(open_ids[next].clone())
            })
            .flatten();
        if let Some(id) = next_id {
            self.focus_review_by_id(&id, cx);
        }
    }

    pub(crate) fn apply_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let target_item = self
            .with_workspace("apply_review_by_id", |ws| {
                let win = ws.window(&self.window_id)?;
                win.reviews
                    .iter()
                    .find(|r| r.id == id && r.status == ReviewStatus::Open)
                    .cloned()
            })
            .flatten();
        let Some(item) = target_item else {
            return;
        };
        let Some(replacement) = item.suggestion.clone() else {
            return;
        };
        let result: Result<(), &'static str> = self.editor.update(cx, |ed, cx| {
            let doc_lines = ed.doc().lines();
            let range = editor::review::resolve_byte_range(&doc_lines, ed.doc().text(), &item)?;
            let block = item.anchor.as_ref().map_or(0, |a| a.block);
            let pos = range.start;
            if !ed.doc_mut().replace_range(range, &replacement) {
                return Err("Could not apply suggestion to this paragraph");
            }
            ed.sync_list_len();
            let flash_range =
                (item.scope != ReviewScope::Paragraph).then_some(pos..pos + replacement.len());
            ed.trigger_review_applied_flash(block, flash_range, cx);
            cx.notify();
            Ok(())
        });
        match result {
            Ok(()) => {
                let rid = item.id;
                self.with_workspace("apply_review_by_id_mark", |ws| {
                    if let Some(win) = ws.window_mut(&self.window_id) {
                        let next_active = if win.active_id.as_deref() == Some(rid.as_str()) {
                            next_open_after_visual(&win.reviews, &rid)
                        } else {
                            win.active_id.clone()
                        };
                        for rev in &mut win.reviews {
                            if rev.id == rid {
                                rev.status = ReviewStatus::Applied;
                            }
                        }
                        win.active_id = next_active;
                    }
                });
                self.after_edit(cx);
            }
            Err(reason) => {
                self.set_error_note(reason, cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn resolve_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let changed = self
            .with_workspace("resolve_review_by_id", |ws| {
                let Some(win) = ws.window_mut(&self.window_id) else {
                    return false;
                };
                if !win
                    .reviews
                    .iter()
                    .any(|item| item.id == id && item.status == ReviewStatus::Open)
                {
                    return false;
                }
                let next_active = if win.active_id.as_deref() == Some(id) {
                    next_open_after_visual(&win.reviews, id)
                } else {
                    win.active_id.clone()
                };
                for item in &mut win.reviews {
                    if item.id == id && item.status == ReviewStatus::Open {
                        item.status = ReviewStatus::Resolved;
                    }
                }
                win.active_id = next_active;
                true
            })
            .unwrap_or(false);
        if changed {
            self.after_edit(cx);
        }
    }

    /// Deletes `ids` in order, as if one by one, then syncs the window once.
    pub(crate) fn delete_reviews_by_id(&mut self, ids: &[String], cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        self.with_workspace("delete_reviews_by_id", |ws| {
            if let Some(win) = ws.window_mut(&self.window_id) {
                for id in ids {
                    if win.active_id.as_deref() == Some(id.as_str()) {
                        win.active_id = next_open_after_visual(&win.reviews, id);
                    }
                    win.reviews.retain(|item| item.id != *id);
                }
            }
        });
        self.after_edit(cx);
    }

    pub(crate) fn focus_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let item = self
            .with_workspace("focus_review_by_id", |ws| {
                let win = ws.window_mut(&self.window_id)?;
                win.active_id = Some(id.to_string());
                win.reviews.iter().find(|r| r.id == id).cloned()
            })
            .flatten();
        if let Some(item) = item {
            self.editor.update(cx, |ed, cx| {
                if let Some(anchor) = &item.anchor
                    && !anchor.detached
                {
                    if item.scope == ReviewScope::Inline && !anchor.quote.is_empty() {
                        let lines = ed.doc().lines();
                        match editor::review::resolve_byte_range(&lines, ed.doc().text(), &item) {
                            Ok(range) => {
                                ed.doc_mut().select(range);
                                ed.reveal_caret();
                            }
                            Err(reason) => {
                                eprintln!(
                                    "thoughtbox: skipping focus selection for review {}: {reason}",
                                    item.id
                                );
                            }
                        }
                    }
                    ed.trigger_review_pulse(&item, cx);
                    cx.notify();
                }
            });
        }
        self.ui.read = false;
        self.ui.right_drawer = RightDrawer::Review;
        self.cached_active_review = Some(id.to_string());
        self.sync_sidebar_props(cx);
        self.sync_workspace(cx);
    }
}
