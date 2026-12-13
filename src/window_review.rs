//! Window review mutation and navigation services: apply suggestion, resolve,
//! delete, and focus/pulse review anchors.

use gpui::*;

use crate::AppWindow;
use crate::control::review::{Scope as ReviewScope, Status as ReviewStatus};
use crate::control::workspace::Workspace as ControlWorkspace;
use crate::state::RightDrawer;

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

    pub(crate) fn apply_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let apply_info = self
            .with_workspace("apply_review_by_id", |ws| {
                let win = ws.window(&self.window_id)?;
                win.reviews
                    .iter()
                    .find(|r| r.id == id && r.status == ReviewStatus::Open)
                    .and_then(|r| {
                        let rep = r.suggestion.clone()?;
                        let anchor = r.anchor.as_ref()?;
                        Some((
                            r.id.clone(),
                            r.scope,
                            anchor.block,
                            anchor.quote.clone(),
                            rep,
                        ))
                    })
            })
            .flatten();
        if let Some((rid, scope, block, quote, replacement)) = apply_info {
            let applied = self.editor.update(cx, |ed, cx| {
                let doc_lines = ed.doc().lines();
                let target_range = if scope == ReviewScope::Paragraph {
                    doc_lines.get(block).map(|l| l.range.clone())
                } else {
                    doc_lines
                        .get(block)
                        .and_then(|line| {
                            ed.doc().text()[line.range.clone()].find(&quote).map(|rel| {
                                (line.range.start + rel)..(line.range.start + rel + quote.len())
                            })
                        })
                        .or_else(|| {
                            ed.doc()
                                .text()
                                .find(&quote)
                                .map(|pos| pos..pos + quote.len())
                        })
                };
                let Some(range) = target_range else {
                    return false;
                };
                let pos = range.start;
                ed.doc_mut().select(range);
                ed.doc_mut().insert(&replacement);
                ed.sync_list_len();
                let flash_range =
                    (scope != ReviewScope::Paragraph).then_some(pos..pos + replacement.len());
                ed.trigger_review_applied_flash(block, flash_range, cx);
                cx.notify();
                true
            });
            if applied {
                self.with_workspace("apply_review_by_id_mark", |ws| {
                    if let Some(win) = ws.window_mut(&self.window_id) {
                        for item in &mut win.reviews {
                            if item.id == rid {
                                item.status = ReviewStatus::Applied;
                            }
                        }
                        if win.active_id.as_deref() == Some(rid.as_str()) {
                            win.active_id = win
                                .reviews
                                .iter()
                                .find(|r| r.status == ReviewStatus::Open)
                                .map(|r| r.id.clone());
                        }
                    }
                });
                self.after_edit(cx);
                self.sync_sidebar_props(cx);
            }
        }
    }

    pub(crate) fn resolve_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        self.with_workspace("resolve_review_by_id", |ws| {
            if let Some(win) = ws.window_mut(&self.window_id) {
                for item in &mut win.reviews {
                    if item.id == id {
                        item.status = ReviewStatus::Resolved;
                    }
                }
                if win.active_id.as_deref() == Some(id) {
                    win.active_id = win
                        .reviews
                        .iter()
                        .find(|r| r.status == ReviewStatus::Open)
                        .map(|r| r.id.clone());
                }
            }
        });
        self.after_edit(cx);
        self.sync_sidebar_props(cx);
    }

    pub(crate) fn delete_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        self.with_workspace("delete_review_by_id", |ws| {
            if let Some(win) = ws.window_mut(&self.window_id) {
                win.reviews.retain(|item| item.id != id);
                if win.active_id.as_deref() == Some(id) {
                    win.active_id = win.reviews.first().map(|r| r.id.clone());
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
                        let found = lines
                            .get(anchor.block)
                            .and_then(|line| {
                                ed.doc().text()[line.range.clone()]
                                    .find(&anchor.quote)
                                    .map(|rel| line.range.start + rel)
                            })
                            .or_else(|| ed.doc().text().find(&anchor.quote));
                        if let Some(pos) = found {
                            ed.doc_mut().select(pos..pos + anchor.quote.len());
                            ed.reveal_caret();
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
