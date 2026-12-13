//! Command dispatch, panel action handling, and overlay keyboard routing for [`AppWindow`].

use std::path::Path;
use std::thread;

use editor::Scope;
use gpui::*;

use crate::control::review::Status as ReviewStatus;
use crate::panels::{
    CommandPaletteState, LinkPopoverState, PanelAction, SettingsState, SourceOverlayState,
};
use crate::state::{ActiveOverlay, LabPhase, OverlayKeyPolicy};
use crate::{AppWindow, keystroke_to_chord, open_document_window, share, sound, studio, updates};

impl AppWindow {
    pub(crate) fn handle_panel_action(
        &mut self,
        action: PanelAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            PanelAction::CloseOverlays => {
                let fx = self.ui.close_overlay();
                self.apply_effects(fx, w, cx);
            }
            PanelAction::SelectTheme(id) => {
                self.prefs.set_theme(&id);
                self.commit_prefs(w, cx);
            }
            PanelAction::SelectAppearance(appearance) => {
                let sys_dark = matches!(
                    w.appearance(),
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                );
                self.prefs.set_appearance(appearance, sys_dark);
                self.commit_prefs(w, cx);
            }
            PanelAction::SelectFont(font) => {
                self.prefs.set_font(&font);
                self.commit_prefs(w, cx);
            }
            PanelAction::FontLarger => {
                self.prefs.larger_text();
                self.commit_prefs(w, cx);
            }
            PanelAction::FontSmaller => {
                self.prefs.smaller_text();
                self.commit_prefs(w, cx);
            }
            PanelAction::FontReset => {
                self.prefs.reset_text();
                self.commit_prefs(w, cx);
            }
            PanelAction::SelectWidth(width) => {
                self.prefs.width = width;
                self.prefs.sanitize();
                self.commit_prefs(w, cx);
            }
            PanelAction::SelectUiScale(scale) => {
                self.prefs.ui_scale = scale;
                self.prefs.sanitize();
                self.commit_prefs(w, cx);
            }
            PanelAction::SelectSidebarWidth(width) => {
                self.prefs.sidebar_width = width;
                self.prefs.sanitize();
                self.commit_prefs(w, cx);
            }
            PanelAction::ToggleVim => {
                self.prefs.vim_mode = !self.prefs.vim_mode;
                self.editor
                    .update(cx, |ed, _| ed.doc_mut().set_vim(self.prefs.vim_mode));
                self.commit_prefs(w, cx);
            }
            PanelAction::ToggleVimWrapped => {
                self.prefs.vim_wrapped_lines = !self.prefs.vim_wrapped_lines;
                self.commit_prefs(w, cx);
            }
            PanelAction::ToggleTranslucent => {
                self.prefs.translucent = !self.prefs.translucent;
                self.commit_prefs(w, cx);
            }
            PanelAction::SetTranslucentStrength(val) => {
                self.prefs.translucent_strength = val.clamp(0.0, 100.0).round();
                self.commit_prefs(w, cx);
            }
            PanelAction::ToggleSound => {
                self.prefs.sound = !self.prefs.sound;
                self.app
                    .effects
                    .sync_sound_enabled(&mut self.sound, self.prefs.sound);
                self.commit_prefs(w, cx);
            }
            PanelAction::ToggleCheckUpdates => {
                self.prefs.check_updates = !self.prefs.check_updates;
                self.commit_prefs(w, cx);
            }
            PanelAction::CheckUpdatesNow => {
                if let ActiveOverlay::SettingsModal(st) = &mut self.ui.overlay {
                    st.update_status = Some("Checking GitHub releases…".into());
                }
                let current = env!("CARGO_PKG_VERSION").to_string();
                let allow_live = self.app.effects.allow_update_check();
                cx.spawn_in(w, async move |this, cx| {
                    let msg = if !allow_live {
                        format!("Thought Box RS {current} (offline)")
                    } else {
                        let (tx, rx) = std::sync::mpsc::channel();
                        let cur_copy = current.clone();
                        thread::spawn(move || {
                            let state = updates::check_updates(updates::DEFAULT_FEED, &cur_copy);
                            if let Err(err) = tx.send(state) {
                                eprintln!("thoughtbox: update check channel closed: {err}");
                            }
                        });
                        match rx.recv() {
                            Ok(updates::UpdateState::UpToDate) => {
                                format!("Thought Box RS {current} is up to date.")
                            }
                            Ok(updates::UpdateState::Available { version, .. }) => {
                                format!("Update {version} available on GitHub Releases.")
                            }
                            Ok(updates::UpdateState::Failed(err)) => format!("Update check: {err}"),
                            _ => "Update check complete.".into(),
                        }
                    };
                    if let Err(err) = this.update(cx, |win, cx| {
                        if let ActiveOverlay::SettingsModal(st) = &mut win.ui.overlay {
                            st.update_status = Some(msg);
                        }
                        cx.notify();
                    }) {
                        eprintln!("thoughtbox: update check window closed: {err}");
                    }
                })
                .detach();
            }
            PanelAction::SelectSettingsTab(tab) => {
                if let ActiveOverlay::SettingsModal(st) = &mut self.ui.overlay {
                    st.tab = tab;
                    st.recording_command = None;
                }
            }
            PanelAction::TriggerAiAlternatives => self.add_ai_alternatives(w, cx),
            PanelAction::AddVariantText(text) => {
                let trimmed = text.trim();
                if trimmed == "??" {
                    self.add_ai_alternatives(w, cx);
                } else if !trimmed.is_empty() {
                    let added = self.editor.update(cx, |ed, cx| {
                        let id = ed.doc_mut().create_group()?;
                        ed.doc_mut().add_variant(&id, trimmed);
                        ed.sync_list_len();
                        cx.notify();
                        Some(())
                    });
                    if added.is_some() {
                        self.after_edit(cx);
                    }
                }
            }
            PanelAction::SelectLabMode(mode) => {
                let trim_percent = self.ui.lab.trim_percent();
                self.ui.lab = LabPhase::Active {
                    mode,
                    trim_percent,
                    suggestions: Vec::new(),
                    walk_index: None,
                    scope_words: None,
                    total_words: 0,
                };
                self.refresh_lab(cx);
            }
            PanelAction::SelectTrimPercent(pct) => {
                self.ui.lab = LabPhase::Active {
                    mode: "trim".into(),
                    trim_percent: pct,
                    suggestions: Vec::new(),
                    walk_index: None,
                    scope_words: None,
                    total_words: 0,
                };
                self.refresh_lab(cx);
            }
            PanelAction::ApplyLabAll => self.apply_lab_all(cx),
            PanelAction::WalkLabNext | PanelAction::SkipLabWalk => self.walk_lab(cx),
            PanelAction::AcceptLabWalk => self.accept_lab_walk(cx),
            PanelAction::FocusReview(id) => self.focus_review_by_id(&id, cx),
            PanelAction::ApplyReview(id) => self.apply_review_by_id(&id, cx),
            PanelAction::ResolveReview(id) => self.resolve_review_by_id(&id, cx),
            PanelAction::RunCommand(cmd) => {
                let fx = self.ui.close_overlay();
                self.apply_effects(fx, w, cx);
                self.run_command(&cmd, w, cx);
            }
            PanelAction::ShareTo(target) => {
                let fx = self.ui.close_overlay();
                self.apply_effects(fx, w, cx);
                let doc = self.editor.read(cx).doc();
                if target.eq_ignore_ascii_case("obsidian") {
                    let md = doc.markdown();
                    let title = self
                        .storage
                        .as_ref()
                        .and_then(crate::storage::Storage::path)
                        .and_then(Path::file_stem)
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "Thought Box Note".to_string());
                    let note = share::format_obsidian_note::<&str>(
                        &md,
                        &title,
                        share::LocalDate::today(),
                        &[],
                    );
                    cx.write_to_clipboard(ClipboardItem::new_string(note));
                    self.message = "Copied Obsidian note with frontmatter".into();
                } else if let Some(platform) = share::SharePlatform::parse(&target) {
                    let text = doc.encode_readable();
                    match share::post_action(platform, &text) {
                        share::ShareAction::Open { url } => {
                            self.app.effects.open_url(&url, cx);
                            self.message = format!("Opened {} composer", platform.label());
                        }
                        share::ShareAction::CopyThenOpen { text, url, notice } => {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            self.app.effects.open_url(&url, cx);
                            self.message = notice.to_string();
                        }
                    }
                } else {
                    let text = doc.encode_readable();
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.message = format!("Copied formatted piece for {target}");
                }
            }
            PanelAction::ExportCopy => {
                let md = self.editor.read(cx).doc().markdown();
                cx.write_to_clipboard(ClipboardItem::new_string(md));
                if let ActiveOverlay::Source(st) = &mut self.ui.overlay {
                    st.copied = true;
                }
                self.message = "Copied Markdown to clipboard".into();
            }
            PanelAction::ExportSave => {
                let fx = self.ui.close_overlay();
                self.apply_effects(fx, w, cx);
                self.save_as_dialog(w, cx);
            }
            PanelAction::SetLink(url) => {
                let actual = if url.is_empty() {
                    self.link_field.read(cx).text().to_string()
                } else {
                    url
                };
                let ok = self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().set_link(Some(&actual));
                    if r {
                        cx.notify();
                    }
                    r
                });
                if ok {
                    let fx = self.ui.close_overlay();
                    self.apply_effects(fx, w, cx);
                    self.after_edit(cx);
                } else if let ActiveOverlay::Link(st) = &mut self.ui.overlay {
                    st.error = Some("Enter a valid https:// or http:// URL".into());
                }
            }
            PanelAction::RemoveLink => {
                self.editor.update(cx, |ed, cx| {
                    ed.doc_mut().set_link(None);
                    cx.notify();
                });
                let fx = self.ui.close_overlay();
                self.apply_effects(fx, w, cx);
                self.after_edit(cx);
            }
            PanelAction::StartRecordKey(cmd) => {
                if let ActiveOverlay::SettingsModal(st) = &mut self.ui.overlay {
                    st.recording_command = Some(cmd);
                }
            }
            PanelAction::ResetKey(cmd) => {
                self.prefs.keybindings.reset(&cmd);
                if let ActiveOverlay::SettingsModal(st) = &mut self.ui.overlay {
                    st.recording_command = None;
                }
                self.commit_prefs(w, cx);
            }
            PanelAction::ResetAllKeys => {
                self.prefs.keybindings.reset_all();
                if let ActiveOverlay::SettingsModal(st) = &mut self.ui.overlay {
                    st.recording_command = None;
                }
                self.commit_prefs(w, cx);
            }
            PanelAction::SetAiProvider(provider) => {
                self.prefs.ai_provider = provider;
                self.commit_prefs(w, cx);
            }
            PanelAction::SetAiModel(model) => {
                self.prefs.ai_model = model;
                self.commit_prefs(w, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn run_command(
        &mut self,
        command: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let cur_focus = self.current_focus_target(w, cx);
        match command {
            "read" => {
                let fx = self.ui.set_read(!self.ui.read);
                self.apply_effects(fx, w, cx);
            }
            "alternatives" => {
                if self.ui.left_drawer.is_some() {
                    let fx = self.ui.close_alternatives();
                    self.apply_effects(fx, w, cx);
                } else {
                    let created = self.editor.update(cx, |ed, _| {
                        let id = ed.doc_mut().create_group()?;
                        let single = ed
                            .doc()
                            .groups()
                            .get(&id)
                            .is_some_and(|g| g.variants.len() == 1);
                        Some((id, single))
                    });
                    if let Some((vid, single)) = created {
                        let fx = self.ui.open_alternatives(vid, single);
                        self.apply_effects(fx, w, cx);
                    }
                }
            }
            "alternatives.scope.word"
            | "alternatives.scope.sentence"
            | "alternatives.scope.paragraph" => {
                let scope = match command {
                    "alternatives.scope.sentence" => Scope::Sentence,
                    "alternatives.scope.paragraph" => Scope::Paragraph,
                    _ => Scope::Word,
                };
                if let Some(old) = self.ui.active_alternatives().map(|a| a.vid.clone()) {
                    self.editor
                        .update(cx, |ed, _| ed.doc_mut().release_singleton_group(&old));
                }
                let created = self.editor.update(cx, |ed, _| {
                    let id = ed.doc_mut().create_group_with_scope(scope)?;
                    let single = ed
                        .doc()
                        .groups()
                        .get(&id)
                        .is_some_and(|g| g.variants.len() == 1);
                    Some((id, single))
                });
                if let Some((vid, single)) = created {
                    let fx = self.ui.open_alternatives(vid, single);
                    self.apply_effects(fx, w, cx);
                }
            }
            "ai-alternatives" => self.add_ai_alternatives(w, cx),
            "alternatives.next" => {
                let cycled = self.editor.update(cx, |ed, cx| {
                    let ok = ed.doc_mut().cycle(1);
                    if ok {
                        ed.sync_list_len();
                        cx.notify();
                    }
                    ok
                });
                if cycled {
                    self.app
                        .effects
                        .play_tick(self.prefs.sound, &self.sound, sound::Tone::High);
                    self.after_edit(cx);
                }
            }
            "alternatives.previous" => {
                let cycled = self.editor.update(cx, |ed, cx| {
                    let ok = ed.doc_mut().cycle(-1);
                    if ok {
                        ed.sync_list_len();
                        cx.notify();
                    }
                    ok
                });
                if cycled {
                    self.app
                        .effects
                        .play_tick(self.prefs.sound, &self.sound, sound::Tone::Low);
                    self.after_edit(cx);
                }
            }
            "alternates" => self.ui.alternates_on = !self.ui.alternates_on,
            "ghost" => {
                let ok = self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_ghost();
                    if r {
                        cx.notify();
                    }
                    r
                });
                if ok {
                    self.app.effects.play_thump(self.prefs.sound, &self.sound);
                    self.after_edit(cx);
                }
            }
            "bold" => {
                if self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_bold();
                    if r {
                        cx.notify();
                    }
                    r
                }) {
                    self.after_edit(cx);
                }
            }
            "italic" => {
                if self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_italic();
                    if r {
                        cx.notify();
                    }
                    r
                }) {
                    self.after_edit(cx);
                }
            }
            "underline" => {
                if self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_underline();
                    if r {
                        cx.notify();
                    }
                    r
                }) {
                    self.after_edit(cx);
                }
            }
            "code" => {
                if self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_code();
                    if r {
                        cx.notify();
                    }
                    r
                }) {
                    self.after_edit(cx);
                }
            }
            "link" => {
                if matches!(self.ui.overlay, ActiveOverlay::Link(_)) {
                    let fx = self.ui.close_overlay();
                    self.apply_effects(fx, w, cx);
                } else {
                    let (existing, pos) = self.editor.read_with(cx, |ed, _| {
                        let sel = ed.doc().selection();
                        let ex = ed
                            .doc()
                            .spans()
                            .into_iter()
                            .find(|s| s.range.start <= sel.start && sel.start < s.range.end)
                            .and_then(|s| s.href);
                        let p = ed
                            .caret_window_position()
                            .unwrap_or(point(px(320.0), px(200.0)));
                        (ex, p)
                    });
                    let url_str = existing.clone().unwrap_or_default();
                    self.link_field
                        .update(cx, |f, cx| f.set_text_to_end(url_str.clone(), cx));
                    let fx = self.ui.open_overlay(
                        ActiveOverlay::Link(LinkPopoverState {
                            url: url_str,
                            has_existing_link: existing.is_some(),
                            x: f32::from(pos.x),
                            y: f32::from(pos.y) + self.prefs.line_height(),
                            error: None,
                        }),
                        cur_focus,
                    );
                    self.apply_effects(fx, w, cx);
                }
            }
            "heading.1" | "heading.2" | "heading.3" => {
                let lvl = match command {
                    "heading.1" => 1,
                    "heading.2" => 2,
                    _ => 3,
                };
                if self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_heading(lvl);
                    if r {
                        cx.notify();
                    }
                    r
                }) {
                    self.after_edit(cx);
                }
            }
            "codeblock" => {
                if self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_code_block();
                    if r {
                        cx.notify();
                    }
                    r
                }) {
                    self.after_edit(cx);
                }
            }
            "quote" => {
                if self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_quote();
                    if r {
                        cx.notify();
                    }
                    r
                }) {
                    self.after_edit(cx);
                }
            }
            "list.bullet" => {
                if self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_bullet_list();
                    if r {
                        cx.notify();
                    }
                    r
                }) {
                    self.after_edit(cx);
                }
            }
            "list.number" => {
                if self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_numbered_list();
                    if r {
                        cx.notify();
                    }
                    r
                }) {
                    self.after_edit(cx);
                }
            }
            "stash" => self.stash_selection(w, cx),
            "overflow" => {
                let fx = self.ui.toggle_overflow(cur_focus);
                self.apply_effects(fx, w, cx);
            }
            "use" => {
                let range = self.overflow_panel.read(cx).selection(cx);
                self.use_overflow_selection(range, w, cx);
            }
            "review" => {
                let fx = self.ui.toggle_review(cur_focus);
                self.apply_effects(fx, w, cx);
            }
            "review.next" | "review.previous" => {
                let forward = command == "review.next";
                let next_id = if let Ok(ws) = self.app.workspace.lock()
                    && let Some(win) = ws.window(&self.window_id)
                {
                    let open_ids: Vec<String> = win
                        .reviews
                        .iter()
                        .filter(|r| r.status == ReviewStatus::Open)
                        .map(|r| r.id.clone())
                        .collect();
                    if open_ids.is_empty() {
                        None
                    } else {
                        let cur = win
                            .active_id
                            .as_deref()
                            .and_then(|id| open_ids.iter().position(|x| x == id));
                        let next = match cur {
                            Some(i) if forward => (i + 1) % open_ids.len(),
                            Some(0) => open_ids.len() - 1,
                            Some(i) => i - 1,
                            None => 0,
                        };
                        Some(open_ids[next].clone())
                    }
                } else {
                    None
                };
                if let Some(id) = next_id {
                    self.focus_review_by_id(&id, cx);
                }
            }
            "review.resolve" => {
                let target = self.cached_active_review.clone().or_else(|| {
                    self.cached_reviews
                        .iter()
                        .find(|r| r.status == ReviewStatus::Open)
                        .map(|r| r.id.clone())
                });
                if let Some(id) = target {
                    self.resolve_review_by_id(&id, cx);
                    self.sync_sidebar_props(cx);
                }
            }
            "review.apply" => {
                let target = self.cached_active_review.clone().or_else(|| {
                    self.cached_reviews
                        .iter()
                        .find(|r| r.status == ReviewStatus::Open)
                        .map(|r| r.id.clone())
                });
                if let Some(id) = target {
                    self.apply_review_by_id(&id, cx);
                    self.sync_sidebar_props(cx);
                }
            }
            "source" => {
                if matches!(self.ui.overlay, ActiveOverlay::Source(_)) {
                    let fx = self.ui.close_overlay();
                    self.apply_effects(fx, w, cx);
                } else {
                    let fx = self.ui.open_overlay(
                        ActiveOverlay::Source(SourceOverlayState::default()),
                        cur_focus,
                    );
                    self.apply_effects(fx, w, cx);
                }
            }
            "save" => self.save(w, cx),
            "save-as" => self.save_as_dialog(w, cx),
            "open" => self.open_file_dialog(w, cx),
            "new" => open_document_window(self.app.clone(), None, false, cx),
            "post" => self.handle_panel_action(PanelAction::ShareTo("Twitter".into()), w, cx),
            "post.threads" => {
                self.handle_panel_action(PanelAction::ShareTo("Threads".into()), w, cx)
            }
            "post.linkedin" => {
                self.handle_panel_action(PanelAction::ShareTo("LinkedIn".into()), w, cx)
            }
            "export.obsidian" => {
                self.handle_panel_action(PanelAction::ShareTo("Obsidian".into()), w, cx)
            }
            "share" => {
                if matches!(self.ui.overlay, ActiveOverlay::Share { .. }) {
                    let fx = self.ui.close_overlay();
                    self.apply_effects(fx, w, cx);
                } else {
                    let fx = self
                        .ui
                        .open_overlay(ActiveOverlay::Share { selected: 0 }, cur_focus);
                    self.apply_effects(fx, w, cx);
                }
            }
            "lab" => {
                if self.ui.lab.is_open() {
                    self.ui.lab = LabPhase::Closed;
                } else {
                    self.ui.read = false;
                    self.lab_scan_started = cx.background_executor().now();
                    // Passive Lab menu on `Cmd+K`: never auto-run trim cuts on open.
                    self.ui.lab = LabPhase::Active {
                        mode: "trim".into(),
                        trim_percent: studio::DEFAULT_TRIM_PERCENT,
                        suggestions: Vec::new(),
                        walk_index: None,
                        scope_words: None,
                        total_words: 0,
                    };
                }
            }
            "lab.apply" => self.apply_lab_all(cx),
            "lab.walk" => self.walk_lab(cx),
            "palette" => {
                if matches!(self.ui.overlay, ActiveOverlay::Palette(_)) {
                    let fx = self.ui.close_overlay();
                    self.apply_effects(fx, w, cx);
                } else {
                    self.palette_field
                        .update(cx, |f, cx| f.set_text_to_end(String::new(), cx));
                    let fx = self.ui.open_overlay(
                        ActiveOverlay::Palette(CommandPaletteState::default()),
                        cur_focus,
                    );
                    self.apply_effects(fx, w, cx);
                }
            }
            "shortcuts" => {
                if matches!(self.ui.overlay, ActiveOverlay::Shortcuts) {
                    let fx = self.ui.close_overlay();
                    self.apply_effects(fx, w, cx);
                } else {
                    let fx = self.ui.open_overlay(ActiveOverlay::Shortcuts, cur_focus);
                    self.apply_effects(fx, w, cx);
                }
            }
            "settings" => {
                if matches!(self.ui.overlay, ActiveOverlay::SettingsModal(_)) {
                    let fx = self.ui.close_overlay();
                    self.apply_effects(fx, w, cx);
                } else {
                    let st = SettingsState {
                        sound_enabled: self.prefs.sound,
                        ai_provider: self.prefs.ai_provider.clone(),
                        ai_model: self.prefs.ai_model.clone(),
                        ai_endpoint: self.prefs.ai_endpoint.clone(),
                        ai_key_configured: self.ai_client().is_live(),
                        ..SettingsState::default()
                    };
                    let fx = self
                        .ui
                        .open_overlay(ActiveOverlay::SettingsModal(st), cur_focus);
                    self.apply_effects(fx, w, cx);
                }
            }
            "view.fontLarger" => {
                self.prefs.larger_text();
                self.commit_prefs(w, cx);
            }
            "view.fontSmaller" => {
                self.prefs.smaller_text();
                self.commit_prefs(w, cx);
            }
            "view.fontReset" => {
                self.prefs.reset_text();
                self.commit_prefs(w, cx);
            }
            "undo" => {
                if self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().undo();
                    if r {
                        ed.sync_list_len();
                        cx.notify();
                    }
                    r
                }) {
                    self.sync_sidebar_props(cx);
                    self.after_edit(cx);
                }
            }
            "redo" => {
                if self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().redo();
                    if r {
                        ed.sync_list_len();
                        cx.notify();
                    }
                    r
                }) {
                    self.sync_sidebar_props(cx);
                    self.after_edit(cx);
                }
            }
            "vim.toggle" => {
                self.prefs.vim_mode = !self.prefs.vim_mode;
                self.editor
                    .update(cx, |ed, _| ed.doc_mut().set_vim(self.prefs.vim_mode));
                self.commit_prefs(w, cx);
            }
            "text.tab" => {
                self.editor
                    .update(cx, |ed, cx| ed.replace_selection(None, "\t", cx));
            }
            "text.tabBack" => {}
            "minimize" => w.minimize_window(),
            "close" => w.remove_window(),
            "quit" => cx.quit(),
            _ => return false,
        }
        self.sync_workspace(cx);
        true
    }

    /// Overlay-layer key handler: runs ONLY when an overlay has focus (via `DialogFocus` trap),
    /// ensuring keys NEVER reach `EditorView`.
    pub(crate) fn handle_overlay_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;

        // Keybinding recorder in Settings > Shortcuts.
        if let ActiveOverlay::SettingsModal(st) = &mut self.ui.overlay
            && let Some(target_cmd) = st.recording_command.clone()
        {
            if k == "escape" {
                st.recording_command = None;
            } else if let Some(chord) = keystroke_to_chord(&e.keystroke) {
                match self.prefs.keybindings.set_replacing(&target_cmd, &[&chord]) {
                    Ok(()) => {
                        st.recording_command = None;
                        self.commit_prefs(w, cx);
                    }
                    Err(err) => {
                        self.message = err.to_string();
                    }
                }
            }
            w.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        if k == "escape" && !m.platform && !m.control && !m.alt {
            let fx = self.ui.close_overlay();
            self.apply_effects(fx, w, cx);
            w.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // ContextMenu keyboard navigation (`web/src/features/contextmenu.ts:157-182`).
        if let ActiveOverlay::ContextMenu { menu, selected } = &mut self.ui.overlay {
            let enabled = [
                menu.has_target,
                menu.has_target,
                menu.can_ghost,
                menu.can_stash,
            ];
            let live: Vec<usize> = enabled
                .iter()
                .enumerate()
                .filter_map(|(i, &ok)| ok.then_some(i))
                .collect();
            if !m.platform && !m.control && !m.alt && matches!(k, "down" | "up") {
                if !live.is_empty() {
                    let cur_pos = live.iter().position(|&i| i == *selected);
                    let next_pos = match (cur_pos, k == "down") {
                        (Some(p), true) => (p + 1) % live.len(),
                        (Some(p), false) => (p + live.len() - 1) % live.len(),
                        (None, true) => 0,
                        (None, false) => live.len() - 1,
                    };
                    *selected = live[next_pos];
                }
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if !m.platform && !m.control && !m.alt && matches!(k, "enter" | "return") {
                let chosen = *selected;
                let is_live = enabled.get(chosen).copied().unwrap_or(false);
                if is_live {
                    let fx = self.ui.close_overlay();
                    self.overlay_focus.sync_tag(None, w, cx);
                    self.apply_effects(fx, w, cx);
                    self.ui.read = false;
                    match chosen {
                        0 => {
                            self.run_command("alternatives", w, cx);
                        }
                        1 => {
                            self.handle_panel_action(
                                crate::panels::PanelAction::TriggerAiAlternatives,
                                w,
                                cx,
                            );
                        }
                        2 => {
                            self.run_command("ghost", w, cx);
                        }
                        3 => {
                            self.run_command("stash", w, cx);
                        }
                        _ => {}
                    }
                }
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            // Any other unmodified key dismisses the menu (`contextmenu.ts:172-175`).
            if !m.platform && !m.control && !m.alt {
                let fx = self.ui.close_overlay();
                self.apply_effects(fx, w, cx);
                cx.notify();
                return;
            }
        }

        match self.ui.overlay.key_policy() {
            OverlayKeyPolicy::SwallowExceptNative => {
                // Palette: Cmd+P closes it; native Cmd+Q/W/,/M/H pass; plain typing and
                // standard text-editing chords reach `palette_field`; all other modified chords
                // (Cmd+S, Ctrl+Shift+D/C, Cmd+K, Ctrl+U, Tab) are swallowed.
                if m.platform && !m.control && !m.shift && !m.alt && k == "p" {
                    let fx = self.ui.close_overlay();
                    self.apply_effects(fx, w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                let is_native = m.platform
                    && !m.control
                    && !m.shift
                    && ((!m.alt && matches!(k, "q" | "w" | "," | "m" | "h"))
                        || (m.alt && k == "h"));
                let is_plain_typing = !m.platform && !m.control && !m.alt && k != "tab";
                let is_field_edit = (m.platform
                    && !m.control
                    && !m.alt
                    && matches!(
                        k,
                        "a" | "c" | "v" | "x" | "z" | "left" | "right" | "backspace"
                    ))
                    || (m.alt
                        && !m.platform
                        && !m.control
                        && matches!(k, "left" | "right" | "backspace" | "delete"));
                if is_plain_typing || is_field_edit || is_native {
                    // Let plain typing and text-field edit chords propagate so GPUI dispatches
                    // them to `palette_field`'s `EntityInputHandler` (and native chords to OS).
                } else {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }
            OverlayKeyPolicy::AllowGlobals => {
                if let Some(chord) = keystroke_to_chord(&e.keystroke)
                    && let Some(command) = self
                        .prefs
                        .keybindings
                        .command_for(&chord)
                        .map(str::to_string)
                    && matches!(
                        command.as_str(),
                        "palette"
                            | "source"
                            | "shortcuts"
                            | "settings"
                            | "overflow"
                            | "review"
                            | "lab"
                    )
                {
                    self.run_command(&command, w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }
            }
        }
    }
}
