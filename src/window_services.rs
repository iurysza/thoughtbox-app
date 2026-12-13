//! Window side-effect services: prefs sync, workspace sync, Lab scanning/apply,
//! disk open/save, AI alternatives, Overflow stash/use, and Review mutations.

use std::ops::Range;
use std::path::{Path, PathBuf};

use editor::VimMode;
use gpui::*;

use crate::control::review::{ReviewItem, Status as ReviewStatus};
use crate::design::motion::{self, Easing};
use crate::state::{
    ActiveOverlay, FocusTarget, LabPhase, RightDrawer, UiEffect, take_overflow_selection,
};
use crate::ui::{AlternativesProps, DrawerVisibility, OverflowProps, ReviewProps};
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
        } else if self.alternatives_panel.read(cx).is_focused(w, cx) {
            match &self.ui.left_drawer {
                Some(alt) => FocusTarget::AlternativesRow(alt.focused_row),
                None => FocusTarget::Editor,
            }
        } else if self.overflow_panel.read(cx).is_focused(w, cx) {
            FocusTarget::OverflowField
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
                        self.alternatives_panel
                            .update(cx, |p, cx| p.focus_field(w, cx));
                    }
                    FocusTarget::OverflowField => {
                        self.overflow_panel.update(cx, |p, cx| p.focus_field(w, cx));
                    }
                },
            }
        }
        self.sync_motion_tweens(cx);
        self.sync_sidebar_props(cx);
    }

    pub(crate) fn sync_alt_field_text(&mut self, cx: &mut App) {
        let text = if let Some(alt) = self.ui.active_alternatives() {
            let vid = alt.vid.clone();
            let row = alt.focused_row;
            let variant = self
                .editor
                .read(cx)
                .doc()
                .groups()
                .get(&vid)
                .and_then(|g| g.variants.get(row))
                .cloned();
            match variant {
                Some(t) => t,
                None => self.alternatives_panel.read(cx).draft_buffer().to_string(),
            }
        } else {
            String::new()
        };
        self.alternatives_panel
            .update(cx, |p, cx| p.set_field_text(text, cx));
    }

    pub(crate) fn sync_sidebar_props(&mut self, cx: &mut App) {
        let palette = chrome::palette_from_theme(self.prefs.current_theme());
        let is_smoke = self.app.is_smoke;
        let (alt_props, overflow_text, para_map, apply_guards) = {
            let ed = self.editor.read(cx);
            let doc = ed.doc();
            let alt_props = match &self.ui.left_drawer {
                Some(alt) if !self.ui.read => {
                    let group = doc.groups().get(&alt.vid);
                    let variants = group.map(|g| g.variants.clone()).unwrap_or_default();
                    let ai_flags = group
                        .map(|g| (0..g.variants.len()).map(|i| g.is_ai(i)).collect())
                        .unwrap_or_default();
                    let active_variant = group.map_or(0, |g| g.active);
                    let scope = group.map(|g| g.scope);
                    AlternativesProps {
                        visibility: DrawerVisibility::Open,
                        is_smoke,
                        prefs: self.prefs.clone(),
                        palette,
                        vid: Some(alt.vid.clone()),
                        scope,
                        variants,
                        ai_flags,
                        active_variant,
                        focused_row: alt.focused_row,
                        asking: alt.is_asking(),
                        status_message: alt.status_message.clone(),
                    }
                }
                _ => AlternativesProps {
                    visibility: DrawerVisibility::Closed,
                    is_smoke,
                    prefs: self.prefs.clone(),
                    palette,
                    ..AlternativesProps::default()
                },
            };
            // `web/src/features/review.ts:344`: 1-based non-blank paragraph ordinal per raw block.
            let lines = doc.lines();
            let mut ordinal = 0usize;
            let para_map: Vec<usize> = lines
                .iter()
                .map(|l| {
                    if l.kind != editor::LineKind::Blank {
                        ordinal += 1;
                    }
                    ordinal.max(1)
                })
                .collect();
            let mut apply_guards = std::collections::HashMap::new();
            let full_text = doc.text();
            for item in &self.cached_reviews {
                if item.status != ReviewStatus::Open
                    || item.kind != crate::control::review::Kind::Suggestion
                {
                    continue;
                }
                if let Some(a) = &item.anchor {
                    if a.detached {
                        apply_guards.insert(
                            item.id.clone(),
                            "Quote detached after the paragraph changed".to_string(),
                        );
                    } else if let Some(line) = lines.get(a.block) {
                        if !a.quote.is_empty() && !full_text[line.range.clone()].contains(&a.quote)
                        {
                            apply_guards.insert(
                                item.id.clone(),
                                "Quote no longer matches this paragraph".to_string(),
                            );
                        }
                    } else {
                        apply_guards.insert(
                            item.id.clone(),
                            "Target paragraph no longer exists".to_string(),
                        );
                    }
                }
            }
            (
                alt_props,
                doc.overflow().to_string(),
                para_map,
                apply_guards,
            )
        };
        self.alternatives_panel
            .update(cx, |p, cx| p.sync_props(alt_props, cx));

        let overflow_props = OverflowProps {
            visibility: DrawerVisibility::from_open(
                self.ui.right_drawer == RightDrawer::Overflow && !self.ui.read,
            ),
            is_smoke,
            prefs: self.prefs.clone(),
            palette,
            text: overflow_text,
        };
        self.overflow_panel
            .update(cx, |p, cx| p.sync_props(overflow_props, cx));

        let review_props = ReviewProps {
            visibility: DrawerVisibility::from_open(
                self.ui.right_drawer == RightDrawer::Review && !self.ui.read,
            ),
            is_smoke,
            prefs: self.prefs.clone(),
            palette,
            reviews: self.cached_reviews.clone(),
            active_id: self.cached_active_review.clone(),
            para_map,
            apply_guards,
        };
        self.review_panel
            .update(cx, |p, cx| p.sync_props(review_props, cx));
    }

    pub(crate) fn sync_motion_tweens(&mut self, cx: &App) {
        let now = cx.background_executor().now();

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
        self.sync_sidebar_props(cx);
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
            win.ui.panel = self.ui.left_drawer.is_some();
            win.ui.overflow = self.ui.right_drawer == RightDrawer::Overflow;
            win.ui.review = self.ui.right_drawer == RightDrawer::Review;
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
            let mut changed = reviews != self.cached_reviews || active != self.cached_active_review;
            if want_review && self.ui.right_drawer != RightDrawer::Review {
                self.ui.read = false;
                self.ui.right_drawer = RightDrawer::Review;
                self.sync_motion_tweens(cx);
                changed = true;
            }
            self.editor.update(cx, |ed, _| {
                if reviews != ed.doc().reviews() {
                    ed.doc_mut().set_reviews(reviews.clone());
                }
            });
            self.cached_reviews = reviews.clone();
            self.cached_active_review = active.clone();
            if changed {
                self.sync_sidebar_props(cx);
            }
            return (reviews, active);
        }
        (
            self.cached_reviews.clone(),
            self.cached_active_review.clone(),
        )
    }

    pub(crate) fn after_edit(&mut self, cx: &mut Context<Self>) {
        let _ = self.pull_workspace_reviews(cx);
        self.sync_sidebar_props(cx);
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
        let (text, sel, target_phrase) = self.editor.read_with(cx, |ed, _| {
            let doc = ed.doc();
            let text = doc.text().to_string();
            let sel = doc.selection();
            let phrase = self
                .ui
                .active_alternatives()
                .and_then(|a| doc.groups().get(&a.vid))
                .and_then(|g| g.variants.get(g.active).cloned())
                .or_else(|| doc.target().map(|t| t.text))
                .unwrap_or_else(|| text[sel.clone()].to_string());
            (text, sel, phrase)
        });
        if self.app.effects.intercept_ai_request(&target_phrase) {
            // In hermetic windows the outside request is recorded and the panel remains in
            // `AltPanelPhase::AskingAi` until a synthetic suggestion is delivered.
            self.sync_sidebar_props(cx);
            cx.notify();
            return;
        }
        let client = self.ai_client();
        let existing_vid = self.ui.active_alternatives().map(|a| a.vid.clone());
        // Keep asking glyphs alive immediately and run the AI request off the UI thread.
        self.sync_sidebar_props(cx);
        cx.notify();
        let bg_task = cx.background_executor().spawn(async move {
            match client.alternatives(&text, sel.clone()) {
                Ok(res) => res.suggestions,
                Err(_) => studio::scoped_suggestions(&text, "alternatives", sel),
            }
        });
        cx.spawn_in(w, async move |this, cx| {
            let alts = bg_task.await;
            if let Err(err) = this.update_in(cx, |win, w, cx| {
                if alts.is_empty() {
                    if let Some(alt) = win.ui.active_alternatives_mut() {
                        alt.finish_asking(Some("No AI alternatives for selection".into()));
                    }
                    win.message = "No AI alternatives for selection".into();
                    win.sync_sidebar_props(cx);
                    cx.notify();
                    return;
                }
                let target_vid = win.editor.update(cx, |ed, cx| {
                    let id = existing_vid.or_else(|| ed.doc_mut().create_group())?;
                    for sug in alts {
                        ed.doc_mut()
                            .add_variant_with(&id, &sug.replacement, true, false);
                    }
                    ed.sync_list_len();
                    cx.notify();
                    Some(id)
                });
                if let Some(vid) = target_vid {
                    if win.ui.left_drawer.is_none() {
                        let fx = win.ui.open_alternatives(vid, false);
                        win.apply_effects(fx, w, cx);
                    }
                    if let Some(alt) = win.ui.active_alternatives_mut() {
                        alt.finish_asking(None);
                    }
                    win.sync_sidebar_props(cx);
                    win.app
                        .effects
                        .play_tick(win.prefs.sound, &win.sound, sound::Tone::High);
                    win.after_edit(cx);
                }
                cx.notify();
            }) {
                eprintln!("thoughtbox: async AI alternatives window closed: {err}");
            }
        })
        .detach();
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn deliver_ai_suggestion_text(&mut self, text: &str, cx: &mut App) {
        let Some(vid) = self.ui.active_alternatives().map(|a| a.vid.clone()) else {
            return;
        };
        let next_draft_row = self.editor.update(cx, |ed, cx| {
            ed.doc_mut().add_variant_with(&vid, text, true, false);
            ed.sync_list_len();
            cx.notify();
            ed.doc().groups().get(&vid).map_or(0, |g| g.variants.len())
        });
        if let Some(alt) = self.ui.active_alternatives_mut() {
            alt.finish_asking(None);
            alt.focused_row = next_draft_row;
        }
        self.sync_alt_field_text(cx);
        self.sync_sidebar_props(cx);
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn seed_review_items(
        &mut self,
        items: Vec<crate::app::test_support::SeedReview>,
        cx: &mut App,
    ) {
        if let Ok(mut ws) = self.app.workspace.lock() {
            for item in items {
                let mut params = serde_json::Map::new();
                params.insert("body".into(), serde_json::json!(item.body));
                if let Some(author) = item.author {
                    params.insert("author".into(), serde_json::json!(author));
                }
                let (method, params) = if let Some(quote) = item.quote {
                    params.insert("quote".into(), serde_json::json!(quote));
                    if let Some(replace) = item.replace {
                        params.insert("replace".into(), serde_json::json!(replace));
                        ("review.suggest", params)
                    } else {
                        ("review.comment", params)
                    }
                } else {
                    ("review.note", params)
                };
                if let Err(err) = ws.handle(method, &params) {
                    eprintln!("thoughtbox: seed_review_items {method} failed: {err:?}");
                }
            }
            if let Some(win) = ws.window(&self.window_id) {
                self.cached_reviews = win.reviews.clone();
                self.cached_active_review = win.active_id.clone();
            }
        }
        let reviews = self.cached_reviews.clone();
        self.editor.update(cx, |ed, cx| {
            ed.doc_mut().set_reviews(reviews);
            cx.notify();
        });
        self.sync_sidebar_props(cx);
    }

    pub(crate) fn stash_selection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let stashed = self.editor.update(cx, |ed, cx| {
            let ok = ed.doc_mut().stash_selection();
            if ok {
                ed.sync_list_len();
                cx.notify();
            }
            ok
        });
        if stashed {
            if self.ui.right_drawer != RightDrawer::Overflow {
                let cur_focus = self.current_focus_target(w, cx);
                let fx = self.ui.toggle_overflow(cur_focus);
                self.apply_effects(fx, w, cx);
            }
            self.sync_sidebar_props(cx);
            self.after_edit(cx);
        }
    }

    pub(crate) fn use_overflow_selection(
        &mut self,
        range: Range<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let used = self.editor.update(cx, |ed, cx| {
            let Some((taken, remaining)) = take_overflow_selection(ed.doc().overflow(), range)
            else {
                return false;
            };
            let ok = ed.doc_mut().apply_overflow_use(&taken, remaining);
            if ok {
                ed.sync_list_len();
                ed.reveal_caret();
                cx.notify();
            }
            ok
        });
        if used {
            self.editor.update(cx, |ed, cx| ed.focus(w, cx));
            self.sync_sidebar_props(cx);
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
                    if win.active_id.as_deref() == Some(rid.as_str()) {
                        win.active_id = win
                            .reviews
                            .iter()
                            .find(|r| r.status == ReviewStatus::Open)
                            .map(|r| r.id.clone());
                    }
                }
                self.after_edit(cx);
                self.sync_sidebar_props(cx);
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
            if win.active_id.as_deref() == Some(id) {
                win.active_id = win
                    .reviews
                    .iter()
                    .find(|r| r.status == ReviewStatus::Open)
                    .map(|r| r.id.clone());
            }
        }
        self.after_edit(cx);
        self.sync_sidebar_props(cx);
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
        self.ui.right_drawer = RightDrawer::Review;
        self.cached_active_review = Some(id.to_string());
        self.sync_motion_tweens(cx);
        self.sync_sidebar_props(cx);
        self.sync_workspace(cx);
    }
}
