//! Window side-effect services: prefs sync, workspace sync, Lab scanning/apply,
//! disk open/save, AI alternatives, Overflow stash/use, and Review mutations.

use std::ops::Range;
use std::path::{Path, PathBuf};

use editor::VimMode;
use gpui::*;

use crate::control::review::{ReviewItem, Status as ReviewStatus};
use crate::design::motion::{self, Easing};
use crate::state::{ActiveDrawer, ActiveOverlay, FocusTarget, LabPhase, UiEffect};
use crate::{AppWindow, ai_client, chrome, open_document_window, prefs, sound, studio};

impl AppWindow {
    pub(crate) fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64)
    }

    pub(crate) fn play_cycle_tick(&mut self, from: String, to: &str) {
        let tone = self.tone.change(from, &to.to_string(), Self::now_ms());
        self.app
            .effects
            .play_tick(self.prefs.sound, &self.sound, tone);
    }

    pub(crate) fn ai_client(&self) -> ai_client::AiClient {
        let provider = ai_client::Provider::parse(&self.prefs.ai_provider)
            .unwrap_or(ai_client::Provider::Offline);
        let mut cfg = ai_client::AiConfig::for_provider(provider);
        if !self.prefs.ai_model.trim().is_empty() {
            cfg.model = Some(self.prefs.ai_model.clone());
        }
        if !self.prefs.ai_endpoint.trim().is_empty() {
            cfg.endpoint = Some(self.prefs.ai_endpoint.clone());
        }
        self.app.effects.ai_client(&cfg)
    }

    pub(crate) fn current_focus_target(&self, w: &Window, cx: &App) -> FocusTarget {
        if self.palette_field.read(cx).focus_handle().is_focused(w) {
            FocusTarget::PaletteField
        } else if self.link_field.read(cx).focus_handle().is_focused(w) {
            FocusTarget::LinkField
        } else if self.alt_field.read(cx).focus_handle().is_focused(w) {
            match &self.ui.drawer {
                ActiveDrawer::Alternatives(alt) => FocusTarget::AlternativesRow(alt.focused_row),
                _ => FocusTarget::Editor,
            }
        } else if self.overflow_field.read(cx).focus_handle().is_focused(w) {
            FocusTarget::OverflowField
        } else if self.drawer_focus.contains_focused(w, cx) {
            match &self.ui.drawer {
                ActiveDrawer::Overflow => FocusTarget::OverflowField,
                ActiveDrawer::Alternatives(alt) => FocusTarget::AlternativesRow(alt.focused_row),
                ActiveDrawer::Review | ActiveDrawer::None => FocusTarget::OverlayCard,
            }
        } else if self.editor.read(cx).is_focused(w) {
            FocusTarget::Editor
        } else {
            FocusTarget::OverlayCard
        }
    }

    pub(crate) fn apply_effects(
        &mut self,
        effects: Vec<UiEffect>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for fx in effects {
            match fx {
                UiEffect::ReleaseSingletonGroup(vid) => {
                    self.editor.update(cx, |ed, _| {
                        ed.doc_mut().release_singleton_group(&vid);
                    });
                }
                UiEffect::Focus(target) => match target {
                    FocusTarget::Editor => {
                        self.editor.update(cx, |ed, cx| ed.focus(w, cx));
                    }
                    FocusTarget::PaletteField => {
                        self.palette_field.update(cx, |f, cx| f.focus_end(w, cx));
                    }
                    FocusTarget::LinkField => {
                        self.link_field.update(cx, |f, cx| f.focus_end(w, cx));
                    }
                    FocusTarget::OverlayCard => {
                        self.overlay_focus.handle.focus(w, cx);
                    }
                    FocusTarget::AlternativesRow(row) => {
                        if let Some(alt) = self.ui.active_alternatives_mut() {
                            alt.focused_row = row;
                        }
                        self.sync_alt_field_text(cx);
                        self.alt_field.update(cx, |f, cx| f.focus_end(w, cx));
                    }
                    FocusTarget::OverflowField => {
                        self.overflow_field.update(cx, |f, cx| f.focus_end(w, cx));
                    }
                },
            }
        }
        self.sync_motion_tweens(cx);
    }

    pub(crate) fn sync_alt_field_text(&mut self, cx: &mut Context<Self>) {
        let text = if let Some(alt) = self.ui.active_alternatives() {
            let vid = alt.vid.clone();
            let row = alt.focused_row;
            self.editor
                .read(cx)
                .doc()
                .groups()
                .get(&vid)
                .and_then(|g| g.variants.get(row))
                .cloned()
                .unwrap_or_default()
        } else {
            String::new()
        };
        self.alt_field
            .update(cx, |f, cx| f.set_text_to_end(text, cx));
    }

    pub(crate) fn sync_motion_tweens(&mut self, cx: &App) {
        let now = cx.background_executor().now();
        let (p, o, r) = match self.ui.drawer {
            ActiveDrawer::None => (0.0, 0.0, 0.0),
            ActiveDrawer::Alternatives(_) => (1.0, 0.0, 0.0),
            ActiveDrawer::Overflow => (0.0, 1.0, 0.0),
            ActiveDrawer::Review => (0.0, 0.0, 1.0),
        };
        self.panel_anim.animate_to_at(
            p,
            if p > 0.5 {
                motion::DRAWER_IN
            } else {
                motion::DRAWER_OUT
            },
            Easing::Drawer,
            now,
        );
        self.overflow_anim.animate_to_at(
            o,
            if o > 0.5 {
                motion::DRAWER_IN
            } else {
                motion::DRAWER_OUT
            },
            Easing::Drawer,
            now,
        );
        self.review_anim.animate_to_at(
            r,
            if r > 0.5 {
                motion::DRAWER_IN
            } else {
                motion::DRAWER_OUT
            },
            Easing::Drawer,
            now,
        );

        let kind = self.ui.overlay.kind_name();
        if kind != self.last_overlay_kind {
            let prev_kind = self.last_overlay_kind;
            self.last_overlay_kind = kind;
            match &self.ui.overlay {
                ActiveOverlay::None => {
                    let out = match prev_kind {
                        "share" | "link" => motion::POPOVER_OUT,
                        "palette" => motion::PALETTE_OUT,
                        _ => motion::OVERLAY_OUT,
                    };
                    if out.is_zero() {
                        self.overlay_anim.set_settled_at(0.0, now);
                    } else {
                        self.overlay_anim
                            .animate_to_at(0.0, out, Easing::EaseOut, now);
                    }
                }
                ActiveOverlay::Palette(_) => {
                    self.overlay_anim.set_settled_at(0.0, now);
                    self.overlay_anim
                        .animate_to_at(1.0, motion::PALETTE_IN, Easing::EaseOut, now);
                }
                ActiveOverlay::Share { .. } | ActiveOverlay::Link(_) => {
                    self.overlay_anim.set_settled_at(0.0, now);
                    self.overlay_anim
                        .animate_to_at(1.0, motion::POPOVER_IN, Easing::EaseOut, now);
                }
                ActiveOverlay::Shortcuts
                | ActiveOverlay::SettingsModal(_)
                | ActiveOverlay::Source(_)
                | ActiveOverlay::ContextMenu { .. } => {
                    self.overlay_anim.set_settled_at(0.0, now);
                    self.overlay_anim
                        .animate_to_at(1.0, motion::OVERLAY_IN, Easing::EaseOut, now);
                }
            }
        }
    }

    pub(crate) fn apply_shared_prefs(&mut self, next: &prefs::Prefs, cx: &mut Context<Self>) {
        let vim_changed = self.prefs.vim_mode != next.vim_mode;
        self.prefs = next.clone();
        self.app
            .effects
            .sync_sound_enabled(&mut self.sound, next.sound);
        let ai_live = self.ai_client().is_live();
        if let ActiveOverlay::SettingsModal(st) = &mut self.ui.overlay {
            st.sound_enabled = next.sound;
            st.ai_provider = next.ai_provider.clone();
            st.ai_model = next.ai_model.clone();
            st.ai_endpoint = next.ai_endpoint.clone();
            st.ai_key_configured = ai_live;
        }
        if vim_changed {
            self.editor.update(cx, |ed, cx| {
                ed.doc_mut().set_vim(next.vim_mode);
                cx.notify();
            });
        }
        self.style_fields(cx);
    }

    pub(crate) fn style_fields(&mut self, cx: &mut Context<Self>) {
        let palette = chrome::palette_from_theme(self.prefs.current_theme());
        let scale = self.prefs.ui_scale.max(0.5);
        self.palette_field.update(cx, |f, _| {
            f.apply_palette(
                &palette,
                chrome::MONO_FONT,
                14.0 * scale,
                22.0 * scale,
                palette.text_hsla(),
                palette.dim_text_hsla(),
            );
        });
        self.link_field.update(cx, |f, _| {
            f.apply_palette(
                &palette,
                chrome::MONO_FONT,
                12.5 * scale,
                20.0 * scale,
                palette.text_hsla(),
                palette.dim_text_hsla(),
            );
        });
        self.alt_field.update(cx, |f, _| {
            f.apply_palette(
                &palette,
                chrome::MONO_FONT,
                13.0 * scale,
                20.0 * scale,
                palette.text_hsla(),
                palette.dim_text_hsla(),
            );
        });
        self.overflow_field.update(cx, |f, _| {
            f.apply_palette(
                &palette,
                chrome::MONO_FONT,
                13.0 * scale,
                20.0 * scale,
                palette.text_hsla(),
                palette.dim_text_hsla(),
            );
        });
    }

    pub(crate) fn commit_prefs(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        w.set_background_appearance(if self.prefs.translucent {
            WindowBackgroundAppearance::Blurred
        } else {
            WindowBackgroundAppearance::Opaque
        });
        let updated = self.prefs.clone();
        self.apply_shared_prefs(&updated, cx);
        self.app.sync_all_windows(cx.entity_id(), &updated, cx);
    }

    pub(crate) fn sync_workspace(&self, cx: &App) {
        let doc = self.editor.read(cx).doc().clone();
        if let Ok(mut ws) = self.app.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            win.set_editor(doc.clone());
            win.ui.read = self.ui.read;
            win.ui.alternates = self.ui.alternates_on;
            win.ui.panel = matches!(self.ui.drawer, ActiveDrawer::Alternatives(_));
            win.ui.overflow = matches!(self.ui.drawer, ActiveDrawer::Overflow);
            win.ui.review = matches!(self.ui.drawer, ActiveDrawer::Review);
            win.ui.lab = self.ui.lab.is_open();
            win.ui.source = matches!(self.ui.overlay, ActiveOverlay::Source(_));
            win.ui.vim = doc.vim_mode() != VimMode::Off;
        }
    }

    pub(crate) fn pull_workspace_reviews(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (Vec<ReviewItem>, Option<String>) {
        let pulled = self.app.workspace.lock().ok().and_then(|ws| {
            ws.window(&self.window_id)
                .map(|win| (win.ui.review, win.reviews.clone(), win.active_id.clone()))
        });
        if let Some((want_review, reviews, active)) = pulled {
            if want_review && !matches!(self.ui.drawer, ActiveDrawer::Review) {
                self.ui.read = false;
                self.ui.drawer = ActiveDrawer::Review;
                self.sync_motion_tweens(cx);
            }
            self.editor.update(cx, |ed, _| {
                if reviews != ed.doc().reviews() {
                    ed.doc_mut().set_reviews(reviews.clone());
                }
            });
            self.cached_reviews = reviews.clone();
            self.cached_active_review = active.clone();
            return (reviews, active);
        }
        (
            self.cached_reviews.clone(),
            self.cached_active_review.clone(),
        )
    }

    pub(crate) fn after_edit(&mut self, cx: &mut Context<Self>) {
        let _ = self.pull_workspace_reviews(cx);
        let encoded = self.editor.read(cx).doc().encode();
        if let Some(storage) = &mut self.storage
            && let Err(err) = storage.draft(&encoded)
        {
            self.message = format!("Draft failed: {err}");
        }
        if self.ui.lab.is_open() && !self.ui.lab.is_scanning() {
            self.refresh_lab(cx);
        }
        self.sync_workspace(cx);
    }

    pub(crate) fn refresh_lab(&mut self, cx: &App) {
        let mode = self.ui.lab.mode().to_string();
        let trim_percent = self.ui.lab.trim_percent();
        let ed = self.editor.read(cx);
        let doc = ed.doc();
        let sel = doc.selection();
        let text = doc.text().to_string();
        let sel_opt = (!sel.is_empty()).then_some(sel);
        let ghost_ranges: Vec<Range<usize>> = doc
            .spans()
            .into_iter()
            .filter(|s| s.ghost)
            .map(|s| s.range)
            .collect();
        let raw = if mode == "trim" {
            studio::trim(&text, trim_percent, sel_opt.clone())
        } else if let Some(range) = sel_opt.clone() {
            studio::scoped_suggestions(&text, &mode, range)
        } else {
            studio::suggestions(&text, &mode)
        };
        let suggestions: Vec<studio::Suggestion> = raw
            .into_iter()
            .filter(|sug| {
                !ghost_ranges
                    .iter()
                    .any(|g| sug.range.start < g.end && g.start < sug.range.end)
            })
            .collect();
        let scope_words = sel_opt
            .as_ref()
            .map(|r| studio::selection_words(&text, r.clone()))
            .filter(|&n| n >= studio::SCOPED_LAB_MIN_WORDS);
        self.ui.lab = LabPhase::Active {
            mode,
            trim_percent,
            suggestions,
            walk_index: None,
            scope_words,
            total_words: doc.word_count(),
        };
    }

    pub(crate) fn apply_lab_all(&mut self, cx: &mut Context<Self>) {
        let suggestions = self.ui.lab.suggestions().to_vec();
        if suggestions.is_empty() {
            return;
        }
        let mut sorted = suggestions;
        sorted.sort_by_key(|b| std::cmp::Reverse(b.range.start));
        let applied = self.editor.update(cx, |ed, cx| {
            let mut count = 0usize;
            for sug in sorted {
                if sug.range.end <= ed.doc().text().len()
                    && ed.doc().text()[sug.range.clone()] != sug.replacement
                {
                    ed.doc_mut().select(sug.range);
                    ed.doc_mut().insert(&sug.replacement);
                    count += 1;
                }
            }
            ed.sync_list_len();
            cx.notify();
            count
        });
        self.refresh_lab(cx);
        if applied > 0 {
            self.after_edit(cx);
            self.message = format!("Applied {applied} Lab suggestions");
        }
    }

    pub(crate) fn walk_lab(&mut self, cx: &mut Context<Self>) {
        let target_range = if let LabPhase::Active {
            suggestions,
            walk_index,
            ..
        } = &mut self.ui.lab
        {
            if suggestions.is_empty() {
                return;
            }
            let next = match *walk_index {
                Some(i) => (i + 1) % suggestions.len(),
                None => 0,
            };
            *walk_index = Some(next);
            Some(suggestions[next].range.clone())
        } else {
            None
        };
        if let Some(r) = target_range {
            self.editor.update(cx, |ed, cx| {
                if r.end <= ed.doc().text().len() {
                    ed.doc_mut().select(r);
                    ed.reveal_caret();
                    cx.notify();
                }
            });
        }
    }

    pub(crate) fn accept_lab_walk(&mut self, cx: &mut Context<Self>) {
        let Some(idx) = self.ui.lab.walk_index() else {
            return;
        };
        let Some(sug) = self.ui.lab.suggestions().get(idx).cloned() else {
            return;
        };
        let changed = self.editor.update(cx, |ed, cx| {
            if sug.range.end <= ed.doc().text().len()
                && ed.doc().text()[sug.range.clone()] != sug.replacement
            {
                ed.doc_mut().select(sug.range);
                ed.doc_mut().insert(&sug.replacement);
                ed.sync_list_len();
                cx.notify();
                true
            } else {
                false
            }
        });
        if changed {
            self.after_edit(cx);
            if let LabPhase::Active {
                suggestions,
                walk_index,
                ..
            } = &mut self.ui.lab
                && !suggestions.is_empty()
            {
                *walk_index = Some(idx.min(suggestions.len() - 1));
            }
        }
    }

    pub(crate) fn save(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.pull_workspace_reviews(cx);
        let Some(storage) = &mut self.storage else {
            return;
        };
        if storage.path().is_none() {
            self.save_as_dialog(w, cx);
            return;
        }
        let encoded = self.editor.read(cx).doc().encode();
        self.message = match storage.save(&encoded) {
            Ok(()) => "Saved".into(),
            Err(err) => err.to_string(),
        };
    }

    pub(crate) fn save_as_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let existing_path = self
            .storage
            .as_ref()
            .and_then(crate::storage::Storage::path);
        let dir = existing_path
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| {
                let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
                PathBuf::from(home).join("Documents")
            });
        let suggested = existing_path
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled.md".to_string());
        if !self.app.effects.allow_prompt_save() {
            return;
        }
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn_in(w, async move |this, cx| {
            let Some(dest) = rx.await.ok().and_then(Result::ok).flatten() else {
                return;
            };
            if let Err(err) = this.update(cx, |win, cx| {
                let _ = win.pull_workspace_reviews(cx);
                let encoded = win.editor.read(cx).doc().encode();
                if let Some(storage) = &mut win.storage {
                    win.message = match storage.save_as(dest.clone(), &encoded) {
                        Ok(()) => {
                            if let Ok(mut ws) = win.app.workspace.lock()
                                && let Some(w_state) = ws.window_mut(&win.window_id)
                            {
                                w_state.path = Some(dest);
                            }
                            "Saved".into()
                        }
                        Err(err) => err.to_string(),
                    };
                }
                cx.notify();
            }) {
                eprintln!("thoughtbox: save_as window closed: {err}");
            }
        })
        .detach();
    }

    pub(crate) fn open_file_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.app.effects.allow_prompt_open() {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
            extensions: Some(vec!["md".into(), "markdown".into(), "txt".into()]),
        });
        let app = self.app.clone();
        cx.spawn_in(w, async move |_this, cx| {
            let Some(paths) = rx.await.ok().and_then(Result::ok).flatten() else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            if let Err(err) = cx.update(|_w, cx| {
                open_document_window(app, Some(path), false, cx);
            }) {
                eprintln!("thoughtbox: open_file_dialog window closed: {err}");
            }
        })
        .detach();
    }

    pub(crate) fn add_ai_alternatives(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (text, sel) = self.editor.read_with(cx, |ed, _| {
            (ed.doc().text().to_string(), ed.doc().selection())
        });
        let client = self.ai_client();
        let alts = match client.alternatives(&text, sel.clone()) {
            Ok(res) => res.suggestions,
            Err(_) => studio::scoped_suggestions(&text, "alternatives", sel),
        };
        if alts.is_empty() {
            self.alts_state.status_message = Some("No AI alternatives for selection".into());
            self.message = "No AI alternatives for selection".into();
            return;
        }
        let created = self.editor.update(cx, |ed, cx| {
            let id = ed.doc_mut().create_group()?;
            for sug in alts {
                ed.doc_mut()
                    .add_variant_with(&id, &sug.replacement, true, false);
            }
            cx.notify();
            Some(id)
        });
        if let Some(vid) = created {
            let fx = self.ui.open_alternatives(vid, false);
            self.apply_effects(fx, w, cx);
            self.alts_state.status_message = None;
            self.app
                .effects
                .play_tick(self.prefs.sound, &self.sound, sound::Tone::High);
            self.after_edit(cx);
        }
    }

    pub(crate) fn stash_selection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let stashed = self.editor.update(cx, |ed, cx| {
            let Some(cut) = ed.doc_mut().cut() else {
                return false;
            };
            let trimmed = cut.trim();
            if trimmed.is_empty() {
                return false;
            }
            let existing = ed.doc().overflow().trim();
            let next = if existing.is_empty() {
                trimmed.to_string()
            } else {
                format!("{trimmed}\n\n{existing}")
            };
            ed.doc_mut().set_overflow(next);
            ed.sync_list_len();
            cx.notify();
            true
        });
        if stashed {
            if !matches!(self.ui.drawer, ActiveDrawer::Overflow) {
                let fx = self.ui.toggle_overflow();
                self.apply_effects(fx, w, cx);
            }
            self.after_edit(cx);
        }
    }

    pub(crate) fn use_overflow_chunk(&mut self, index: usize, cx: &mut Context<Self>) {
        let used = self.editor.update(cx, |ed, cx| {
            let chunks: Vec<String> = ed
                .doc()
                .overflow()
                .split("\n\n")
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty())
                .collect();
            let Some(chosen) = chunks.get(index).cloned() else {
                return false;
            };
            let remaining: Vec<String> = chunks
                .into_iter()
                .enumerate()
                .filter_map(|(i, c)| (i != index).then_some(c))
                .collect();
            ed.doc_mut().set_overflow(remaining.join("\n\n"));
            ed.doc_mut().insert(&chosen);
            ed.sync_list_len();
            ed.reveal_caret();
            cx.notify();
            true
        });
        if used {
            self.selected_overflow = None;
            self.after_edit(cx);
        }
    }

    pub(crate) fn apply_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let apply_info = if let Ok(ws) = self.app.workspace.lock()
            && let Some(win) = ws.window(&self.window_id)
        {
            win.reviews
                .iter()
                .find(|r| r.id == id && r.status == ReviewStatus::Open)
                .and_then(|r| {
                    let rep = r.suggestion.clone()?;
                    let quote = r.anchor.as_ref()?.quote.clone();
                    Some((r.id.clone(), quote, rep))
                })
        } else {
            None
        };
        if let Some((rid, quote, replacement)) = apply_info {
            let applied = self.editor.update(cx, |ed, cx| {
                let Some(pos) = ed.doc().text().find(&quote) else {
                    return false;
                };
                ed.doc_mut().select(pos..pos + quote.len());
                ed.doc_mut().insert(&replacement);
                ed.sync_list_len();
                cx.notify();
                true
            });
            if applied {
                if let Ok(mut ws) = self.app.workspace.lock()
                    && let Some(win) = ws.window_mut(&self.window_id)
                {
                    for item in &mut win.reviews {
                        if item.id == rid {
                            item.status = ReviewStatus::Applied;
                        }
                    }
                }
                self.after_edit(cx);
            }
        }
    }

    pub(crate) fn resolve_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Ok(mut ws) = self.app.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            for item in &mut win.reviews {
                if item.id == id {
                    item.status = ReviewStatus::Resolved;
                }
            }
        }
        self.after_edit(cx);
    }

    pub(crate) fn delete_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Ok(mut ws) = self.app.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            win.reviews.retain(|item| item.id != id);
            if win.active_id.as_deref() == Some(id) {
                win.active_id = win.reviews.first().map(|r| r.id.clone());
            }
        }
        self.after_edit(cx);
    }

    pub(crate) fn focus_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let quote = if let Ok(mut ws) = self.app.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            win.active_id = Some(id.to_string());
            win.reviews
                .iter()
                .find(|r| r.id == id)
                .and_then(|r| r.anchor.as_ref().map(|a| a.quote.clone()))
        } else {
            None
        };
        if let Some(quote) = quote {
            self.editor.update(cx, |ed, cx| {
                if let Some(pos) = ed.doc().text().find(&quote) {
                    ed.doc_mut().select(pos..pos + quote.len());
                    ed.reveal_caret();
                    cx.notify();
                }
            });
        }
        self.ui.read = false;
        self.ui.drawer = ActiveDrawer::Review;
        self.sync_motion_tweens(cx);
        self.sync_workspace(cx);
    }
}
