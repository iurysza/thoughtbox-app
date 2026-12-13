//! Command dispatch, panel action handling, and overlay keyboard routing for [`AppWindow`].

use std::path::Path;
use std::thread;

use editor::Scope;
use gpui::*;

use crate::control::review::Status as ReviewStatus;
use crate::panels::PanelAction;
use crate::state::{
    ActiveOverlay, CommandPaletteState, ExportFormat, LinkPopoverState, PaletteRow, PickerKind,
    ShareRow, SourceOverlayState,
};
use crate::ui::{context_menu, palette, share as share_menu};
use crate::{AppWindow, keystroke_to_chord, open_document_window, share, sound, updates};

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
            PanelAction::CheckUpdatesNow => {
                self.message = "Checking GitHub releases…".into();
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
                        win.message = msg;
                        cx.notify();
                    }) {
                        eprintln!("thoughtbox: update check window closed: {err}");
                    }
                })
                .detach();
            }
            PanelAction::FocusReview(id) => self.focus_review_by_id(&id, cx),
            PanelAction::ApplyReview(id) => self.apply_review_by_id(&id, cx),
            PanelAction::ResolveReview(id) => self.resolve_review_by_id(&id, cx),
            PanelAction::HoverPaletteRow(index) => {
                if let ActiveOverlay::Palette(st) = &mut self.ui.overlay {
                    st.selected_index = index;
                }
            }
            PanelAction::HoverPickerRow(index) => {
                if let ActiveOverlay::QuickPicker(st) = &mut self.ui.overlay {
                    st.selected_index = index;
                }
            }
            PanelAction::ApplyPickerItem(index) => {
                self.apply_picker_at(index, w, cx);
            }
            PanelAction::HoverContextMenuRow(index) => {
                if let ActiveOverlay::ContextMenu { menu, selected } = &mut self.ui.overlay {
                    let enabled = [
                        menu.has_target,
                        menu.has_target,
                        menu.can_ghost,
                        menu.can_stash,
                    ];
                    if enabled.get(index).copied().unwrap_or(false) {
                        *selected = index;
                    }
                }
            }
            PanelAction::RunCommand(cmd) => {
                if matches!(self.ui.overlay, ActiveOverlay::Source(_))
                    && cmd.starts_with("source.format.")
                {
                    self.run_command(&cmd, w, cx);
                    return;
                }
                if matches!(self.ui.overlay, ActiveOverlay::Palette(_)) {
                    palette::record_recent(&mut self.palette_recent, &cmd);
                }
                let fx = self.ui.close_overlay();
                self.apply_effects(fx, w, cx);
                self.run_command(&cmd, w, cx);
            }
            PanelAction::ShareTo(target) => {
                let plain = self.share_plain_text(cx);
                if plain.trim().is_empty() {
                    return;
                }
                let fx = self.ui.close_overlay();
                self.apply_effects(fx, w, cx);
                if target.eq_ignore_ascii_case("obsidian") {
                    let md = self.editor.read(cx).doc().markdown();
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
                    if self.app.is_live()
                        && let Some(folder) = &self.prefs.obsidian_folder
                    {
                        match share::export_note(folder, Some(&title), "Thought Box Note", &note) {
                            Ok(path) => {
                                self.app
                                    .effects
                                    .open_url(&share::obsidian_path_uri(&path), cx);
                                self.message = format!("Exported {}", path.display());
                            }
                            Err(err) => {
                                self.message = format!("Could not export to Obsidian: {err}")
                            }
                        }
                    } else {
                        self.write_clipboard(note, None, cx);
                        self.message = "Copied Obsidian note with frontmatter".into();
                    }
                } else if let Some(platform) = share::SharePlatform::parse(&target) {
                    match share::post_action(platform, &plain) {
                        share::ShareAction::Open { url } => {
                            self.app.effects.open_url(&url, cx);
                            self.message = format!("Opened {} composer", platform.label());
                        }
                        share::ShareAction::CopyThenOpen { text, url, notice } => {
                            self.write_clipboard(text, None, cx);
                            self.app.effects.open_url(&url, cx);
                            let now = cx.background_executor().now();
                            self.tooltip.say(
                                crate::chrome::ChromeControl::Share,
                                notice,
                                std::time::Duration::from_secs(4),
                                now,
                            );
                            self.message = notice.to_string();
                        }
                        share::ShareAction::TooLong { notice } => {
                            let now = cx.background_executor().now();
                            self.tooltip.say(
                                crate::chrome::ChromeControl::Share,
                                &notice,
                                std::time::Duration::from_secs(4),
                                now,
                            );
                            self.message = notice;
                        }
                    }
                } else {
                    self.write_clipboard(plain, None, cx);
                    self.message = format!("Copied formatted piece for {target}");
                }
            }
            PanelAction::ExportCopy => {
                if let ActiveOverlay::Source(st) = &mut self.ui.overlay {
                    let format = st.format;
                    st.copied = true;
                    let doc = self.editor.read(cx).doc();
                    let text = export_text(doc, format);
                    let html = (format == ExportFormat::RichText).then(|| export_html(doc));
                    self.write_clipboard(text, html, cx);
                }
            }
            PanelAction::ExportSave => self.export_file(w, cx),
            PanelAction::SetLink(url) => {
                let ActiveOverlay::Link(link) = &self.ui.overlay else {
                    return;
                };
                if url.trim().is_empty() && link.has_existing_link {
                    self.handle_panel_action(PanelAction::RemoveLink, w, cx);
                } else if let Some(href) = editor::links::normalize_link_href(&url, true) {
                    self.commit_link(Some(&href), w, cx);
                } else if let ActiveOverlay::Link(link) = &mut self.ui.overlay {
                    link.error = Some("Enter a valid URL".into());
                    self.link_field.update(cx, |f, cx| f.select_all(cx));
                }
            }
            PanelAction::RemoveLink => self.commit_link(None, w, cx),
        }
        cx.notify();
    }

    pub(crate) fn run_command(
        &mut self,
        command: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let was_read = self.ui.read;
        let cur_focus = self.current_focus_target(w, cx);
        match command {
            "read" => {
                let fx = self.ui.set_read(!self.ui.read);
                if self.ui.read {
                    let now = cx.background_executor().now();
                    self.tooltip.clear_hover(now);
                    self._tooltip_timer = None;
                }
                self.apply_effects(fx, w, cx);
            }
            "alternatives" => {
                if self.ui.left_drawer.is_some() {
                    let fx = self.ui.close_alternatives();
                    self.apply_effects(fx, w, cx);
                } else {
                    let created = self.editor.update(cx, |ed, _| {
                        let id = ed.doc_mut().create_group()?;
                        let (scope, single, active) = ed
                            .doc()
                            .groups()
                            .get(&id)
                            .map_or((Scope::Word, true, 0), |g| {
                                (g.scope, g.variants.len() == 1, g.active)
                            });
                        let spot = ed
                            .doc()
                            .group_place(&id)
                            .map(|p| editor::Pos::new(p.block, p.start));
                        ed.doc_mut().exit_vim_visual();
                        Some((id, scope, single, active, spot))
                    });
                    if let Some((vid, scope, single, active, spot)) = created {
                        let fx = self
                            .ui
                            .open_alternatives_at(vid.clone(), single, active, spot);
                        if let Some(alt) = self.ui.active_alternatives_mut() {
                            alt.set_scope_vid(scope, vid);
                        }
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
                let (
                    old_vid,
                    existing_spot,
                    remembered_target,
                    remembered_sentence,
                    remembered_para,
                ) = match self.ui.active_alternatives() {
                    Some(alt) => (
                        Some(alt.vid.clone()),
                        alt.spot,
                        alt.scope_vid(scope).map(str::to_string),
                        alt.scope_vid(Scope::Sentence).map(str::to_string),
                        alt.scope_vid(Scope::Paragraph).map(str::to_string),
                    ),
                    None => (None, None, None, None, None),
                };
                let already_same_scope = old_vid.as_deref().is_some_and(|vid| {
                    self.editor
                        .read(cx)
                        .doc()
                        .groups()
                        .get(vid)
                        .is_some_and(|g| g.scope == scope)
                });
                if already_same_scope {
                    return true;
                }
                let anchor_spot = existing_spot.or_else(|| {
                    old_vid.as_deref().and_then(|vid| {
                        self.editor
                            .read(cx)
                            .doc()
                            .group_place(vid)
                            .map(|p| editor::Pos::new(p.block, p.start))
                    })
                });
                // Resolve/create the target scope BEFORE releasing any previous singleton so
                // inner multi-variant groups remain intact and a failed lookup never leaves a
                // dangling panel vid. `rescope_alternatives_at` releases `old_vid` if singleton.
                let created = self.editor.update(cx, |ed, _| {
                    // 1. If this panel session already visited a group at `scope` that is
                    //    currently live on the page (e.g. a Sentence whose active variant
                    //    shrank to `"what"` or an inner Word restored by switching Sentence
                    //    back to variant 0), return directly to that exact group.
                    let reused = remembered_target.as_deref().and_then(|vid| {
                        let g = ed.doc().groups().get(vid)?;
                        (g.scope == scope && ed.doc().group_place(vid).is_some())
                            .then(|| vid.to_string())
                    });
                    let id = match reused {
                        Some(vid) => vid,
                        None => match anchor_spot {
                            Some(mut pos) => {
                                // When narrowing into Word/Sentence after an outer variant
                                // shrank shorter than `anchor_spot`, clamp the lookup offset
                                // inside the active enclosing group so we never drift into
                                // a following sentence or word.
                                let enclosing = match scope {
                                    Scope::Word => remembered_sentence
                                        .as_deref()
                                        .and_then(|v| ed.doc().group_place(v))
                                        .or_else(|| {
                                            old_vid.as_deref().and_then(|v| ed.doc().group_place(v))
                                        })
                                        .or_else(|| {
                                            remembered_para
                                                .as_deref()
                                                .and_then(|v| ed.doc().group_place(v))
                                        }),
                                    Scope::Sentence => old_vid
                                        .as_deref()
                                        .and_then(|v| ed.doc().group_place(v))
                                        .or_else(|| {
                                            remembered_para
                                                .as_deref()
                                                .and_then(|v| ed.doc().group_place(v))
                                        }),
                                    Scope::Paragraph => None,
                                };
                                if let Some(bound) = enclosing
                                    && bound.block == pos.block
                                    && (pos.offset < bound.start || pos.offset > bound.end)
                                {
                                    pos.offset = bound.start;
                                }
                                ed.doc_mut().create_group_at_with_scope(pos, scope)?
                            }
                            None => ed.doc_mut().create_group_with_scope(scope)?,
                        },
                    };
                    let (single, active) = ed
                        .doc()
                        .groups()
                        .get(&id)
                        .map_or((true, 0), |g| (g.variants.len() == 1, g.active));
                    let next_spot = anchor_spot.or_else(|| {
                        ed.doc()
                            .group_place(&id)
                            .map(|p| editor::Pos::new(p.block, p.start))
                    });
                    Some((id, single, active, next_spot))
                });
                if let Some((vid, single, active, next_spot)) = created {
                    let fx = self
                        .ui
                        .rescope_alternatives_at(vid, scope, single, active, next_spot);
                    self.apply_effects(fx, w, cx);
                }
            }
            "ai-alternatives" => self.add_ai_alternatives(w, cx),
            "alternatives.next" | "alternatives.previous" => {
                let delta = if command == "alternatives.next" {
                    1
                } else {
                    -1
                };
                let cycled = self.editor.update(cx, |ed, cx| {
                    let from = ed.doc().target().map(|t| t.text);
                    let ok = ed.doc_mut().cycle(delta);
                    if ok {
                        let to = ed.doc().target().map(|t| t.text);
                        ed.mark_keyboard_led();
                        ed.sync_list_len();
                        cx.notify();
                        Some((from, to))
                    } else {
                        None
                    }
                });
                if let Some((from, to)) = cycled {
                    match (from, to) {
                        (Some(f), Some(t)) => self.play_cycle_tick(f, &t),
                        _ => {
                            let tone = if delta > 0 {
                                sound::Tone::High
                            } else {
                                sound::Tone::Low
                            };
                            self.app.effects.play_cycle(&self.prefs, &self.sound, tone);
                        }
                    }
                    self.after_edit(cx);
                }
            }
            "alternates" => self.ui.alternates_on = !self.ui.alternates_on,
            "ghost" => {
                let will_revive = self
                    .editor
                    .read(cx)
                    .doc()
                    .ghost_will_revive()
                    .unwrap_or(false);
                let ok = self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_ghost();
                    if r {
                        cx.notify();
                    }
                    r
                });
                if ok {
                    if will_revive {
                        self.app.effects.play_revive(&self.prefs, &self.sound);
                    } else {
                        self.app.effects.play_ghost(&self.prefs, &self.sound);
                    }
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
                } else if let Some((_, existing)) = self.editor.read(cx).doc().link_target() {
                    let clip = self.app.effects.read_clipboard_text(cx);
                    if existing.is_none()
                        && !self.app.is_smoke
                        && let Some(href) = editor::links::safe_href(&clip)
                    {
                        self.commit_link(Some(&href), w, cx);
                    } else {
                        let url = existing.clone().unwrap_or_default();
                        self.link_field.update(cx, |f, cx| {
                            f.set_text_to_end(url.clone(), cx);
                            f.select_all(cx);
                        });
                        let fx = self.ui.open_overlay(
                            ActiveOverlay::Link(LinkPopoverState {
                                url,
                                has_existing_link: existing.is_some(),
                                error: None,
                                ..LinkPopoverState::default()
                            }),
                            cur_focus,
                        );
                        self.apply_effects(fx, w, cx);
                    }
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
                self.tooltip
                    .set_right_drawer_open(self.ui.right_drawer != crate::state::RightDrawer::None);
                self.apply_effects(fx, w, cx);
            }
            "use" => {
                let range = self.overflow_panel.read(cx).selection(cx);
                self.use_overflow_selection(range, w, cx);
            }
            "review" => {
                let fx = self.ui.toggle_review(cur_focus);
                self.tooltip
                    .set_right_drawer_open(self.ui.right_drawer != crate::state::RightDrawer::None);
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
                    self.ui.read = false;
                    let fx = self.ui.open_overlay(
                        ActiveOverlay::Source(SourceOverlayState {
                            format: self.export_format,
                            ..SourceOverlayState::default()
                        }),
                        cur_focus,
                    );
                    self.apply_effects(fx, w, cx);
                }
            }
            "source.format.markdown" | "source.format.plain" | "source.format.rich" => {
                if let ActiveOverlay::Source(st) = &mut self.ui.overlay {
                    let format = match command {
                        "source.format.plain" => ExportFormat::PlainText,
                        "source.format.rich" => ExportFormat::RichText,
                        _ => ExportFormat::Markdown,
                    };
                    if st.format != format {
                        st.format = format;
                        st.copied = false;
                        self.export_format = format;
                        self.export_view
                            .read(cx)
                            .scroll
                            .set_offset(point(px(0.), px(0.)));
                    }
                }
            }
            "save" => self.save(w, cx),
            "save-as" => self.save_as_dialog(w, cx),
            "open" => self.open_file_dialog(w, cx),
            "new" => {
                self.flush_pending_draft(cx);
                open_document_window(self.app.clone(), None, false, cx);
            }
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
                    if self.ui.read {
                        return true;
                    }
                    let selected = self
                        .share_rows(cx)
                        .iter()
                        .position(|row| row.enabled)
                        .unwrap_or(0);
                    let fx = self
                        .ui
                        .open_overlay(ActiveOverlay::Share { selected }, cur_focus);
                    self.apply_effects(fx, w, cx);
                }
            }
            "lab" => self.toggle_lab_menu(w, cx),
            "lab.apply" => self.lab_card_action(crate::lab::CardActionKind::ApplyAll, w, cx),
            "lab.walk" => self.lab_card_action(crate::lab::CardActionKind::Walk, w, cx),
            "palette" => {
                if matches!(self.ui.overlay, ActiveOverlay::Palette(_)) {
                    let fx = self.ui.close_overlay();
                    self.apply_effects(fx, w, cx);
                } else {
                    self.palette_view
                        .read(cx)
                        .scroll
                        .set_offset(point(px(0.), px(0.)));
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
                    // `card.scrollTop = 0` on every open.
                    self.shortcuts_view.update(cx, |view, _| {
                        view.scroll.set_offset(point(px(0.0), px(0.0)));
                    });
                    let fx = self.ui.open_overlay(ActiveOverlay::Shortcuts, cur_focus);
                    self.apply_effects(fx, w, cx);
                }
            }
            "settings" => {
                if let Err(err) = crate::ui::settings::open(self.app.clone(), cx) {
                    self.message = format!("Could not open Settings: {err}");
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
            "view.pickTheme" => self.open_picker(PickerKind::Theme, cur_focus, w, cx),
            "view.pickFont" => self.open_picker(PickerKind::Font, cur_focus, w, cx),
            "undo" => {
                if self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().undo();
                    if r {
                        ed.sync_list_len();
                        cx.notify();
                    }
                    r
                }) {
                    self.sync_alternatives_after_history(w, cx);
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
                    self.sync_alternatives_after_history(w, cx);
                    self.after_edit(cx);
                }
            }
            "paste.plain" => {
                self.editor.update(cx, |ed, cx| {
                    ed.perform_paste(true, cx);
                });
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
            "close" => {
                self.flush_pending_draft(cx);
                w.remove_window();
            }
            "quit" => {
                self.flush_pending_draft(cx);
                cx.quit();
            }
            _ => return false,
        }
        self.sync_read_pref(was_read, w, cx);
        self.sync_workspace(cx);
        cx.notify();
        true
    }

    pub(crate) fn palette_rows(&self, cx: &App) -> Vec<PaletteRow> {
        let ActiveOverlay::Palette(st) = &self.ui.overlay else {
            return Vec::new();
        };
        palette::rows(
            &st.query,
            &self.prefs,
            self.editor.read(cx).doc(),
            self.cached_reviews.len(),
            &self.ui.lab,
            self.ui.saved_focus == crate::state::FocusTarget::OverflowField,
            &self.palette_recent,
        )
    }

    pub(crate) fn step_palette(&mut self, forward: bool, cx: &mut Context<Self>) {
        let rows = self.palette_rows(cx);
        if let ActiveOverlay::Palette(st) = &mut self.ui.overlay {
            st.selected_index = palette::step(&rows, st.selected_index, forward);
            self.palette_view
                .read(cx)
                .scroll
                .scroll_to_item(st.selected_index);
        }
    }

    pub(crate) fn submit_palette(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let ActiveOverlay::Palette(st) = &self.ui.overlay else {
            return;
        };
        if let Some(row) = self
            .palette_rows(cx)
            .get(st.selected_index)
            .filter(|r| r.enabled)
        {
            self.handle_panel_action(PanelAction::RunCommand(row.command.clone()), w, cx);
        }
    }

    pub(crate) fn share_plain_text(&self, cx: &App) -> String {
        let doc = self.editor.read(cx).doc();
        editor::format::plain_text(doc.blocks(), true, false, false)
    }

    pub(crate) fn share_check(&self, cx: &App) -> share::XShareCheck {
        share::x_share_check(&self.share_plain_text(cx))
    }

    pub(crate) fn share_rows(&self, cx: &App) -> Vec<ShareRow> {
        let check = self.share_check(cx);
        share_menu::rows(&self.prefs, &check)
    }

    fn write_clipboard(&self, text: String, html: Option<String>, cx: &mut App) {
        let item = if let Some(html) = html {
            ClipboardItem::from(ClipboardEntry::String(
                ClipboardString::new(text.clone()).with_html(html),
            ))
        } else {
            ClipboardItem::new_string(text.clone())
        };
        self.app.effects.write_clipboard(text, item, cx);
    }

    fn commit_link(&mut self, href: Option<&str>, w: &mut Window, cx: &mut Context<Self>) {
        let fx = self.ui.close_overlay();
        self.apply_effects(fx, w, cx);
        if self.editor.update(cx, |ed, cx| {
            let changed = ed.doc_mut().set_link(href);
            if changed {
                cx.notify();
            }
            changed
        }) {
            self.after_edit(cx);
        }
    }

    fn export_file(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let ActiveOverlay::Source(st) = &self.ui.overlay else {
            return;
        };
        let doc = self.editor.read(cx).doc();
        let ext = match st.format {
            ExportFormat::Markdown => "md",
            ExportFormat::PlainText => "txt",
            ExportFormat::RichText => "html",
        };
        let plain = export_text(doc, ExportFormat::PlainText);
        let name = plain
            .lines()
            .find(|line| !line.trim().is_empty())
            .map(|line| {
                line.trim()
                    .chars()
                    .take(64)
                    .map(|c| {
                        if matches!(c, '/' | ':' | '\\') {
                            '-'
                        } else {
                            c
                        }
                    })
                    .collect::<String>()
            });
        if !self.app.effects.allow_export(ext, name.as_deref()) {
            return;
        }
        let content = match st.format {
            ExportFormat::RichText => format!(
                "<!doctype html><meta charset=\"utf-8\"><body>{}</body>",
                export_html(doc)
            ),
            format => export_text(doc, format),
        };
        let filename = format!("{}.{ext}", name.as_deref().unwrap_or("Untitled"));
        let dir = self
            .storage
            .as_ref()
            .and_then(crate::storage::Storage::path)
            .and_then(Path::parent)
            .unwrap_or(Path::new("."));
        let path = cx.prompt_for_new_path(dir, Some(&filename));
        cx.spawn_in(w, async move |this, cx| {
            let Some(dest) = path.await.ok().and_then(Result::ok).flatten() else {
                return;
            };
            let result = std::fs::write(dest, content);
            let _ = this.update(cx, |win, cx| {
                win.message = match result {
                    Ok(()) => "Exported".into(),
                    Err(err) => format!("Export failed: {err}"),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn handle_overlay_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        let plain = !m.platform && !m.control && !m.alt && !m.shift;
        let cmd = m.platform && !m.control && !m.alt && !m.shift;
        let ctrl = m.control && !m.platform && !m.alt && !m.shift;
        let swallow = |w: &mut Window, cx: &mut App| {
            w.prevent_default();
            cx.stop_propagation();
        };

        if k == "escape" && plain {
            self.handle_panel_action(PanelAction::CloseOverlays, w, cx);
            swallow(w, cx);
            return;
        }
        if matches!(&self.ui.overlay, ActiveOverlay::Palette(_)) {
            if cmd && k == "p" {
                self.handle_panel_action(PanelAction::CloseOverlays, w, cx);
            } else if ctrl && matches!(k, "n" | "p" | "j" | "k") {
                self.step_palette(matches!(k, "n" | "j"), cx);
                cx.notify();
            } else if cmd && k == "," {
                self.run_command("settings", w, cx);
            } else if is_palette_passthrough_key(k, m) {
                return;
            }
            swallow(w, cx);
            return;
        }
        if matches!(&self.ui.overlay, ActiveOverlay::QuickPicker(_)) {
            if let Some(chord) = keystroke_to_chord(&e.keystroke)
                && let Some(command) = self
                    .prefs
                    .keybindings
                    .command_for(&chord)
                    .map(str::to_owned)
                && matches!(
                    command.as_str(),
                    "view.pickTheme" | "view.pickFont" | "palette"
                )
            {
                self.run_command(&command, w, cx);
                swallow(w, cx);
                return;
            }
            if ctrl && matches!(k, "n" | "p" | "j" | "k") {
                self.step_picker(matches!(k, "n" | "j"), cx);
                cx.notify();
            } else if cmd && k == "," {
                self.run_command("settings", w, cx);
            } else if is_palette_passthrough_key(k, m) {
                return;
            }
            swallow(w, cx);
            return;
        }
        if let ActiveOverlay::Link(st) = &self.ui.overlay {
            let action = match (cmd, k) {
                (true, "l") => Some(PanelAction::CloseOverlays),
                (true, "enter" | "return") => Some(PanelAction::SetLink(st.url.clone())),
                (true, "backspace") if st.has_existing_link => Some(PanelAction::RemoveLink),
                _ => None,
            };
            if let Some(action) = action {
                self.handle_panel_action(action, w, cx);
                swallow(w, cx);
                return;
            }
        }
        if let ActiveOverlay::ContextMenu { menu, selected } = &mut self.ui.overlay {
            let enabled = [
                menu.has_target,
                menu.has_target,
                menu.can_ghost,
                menu.can_stash,
            ];
            if plain && matches!(k, "down" | "up") {
                if let Some(next) = crate::design::menu::step(enabled, *selected, k == "down") {
                    *selected = next;
                }
                cx.notify();
                swallow(w, cx);
            } else if plain && matches!(k, "enter" | "return") {
                if let Some((&command, true)) = context_menu::COMMANDS
                    .get(*selected)
                    .zip(enabled.get(*selected).copied())
                {
                    self.handle_panel_action(PanelAction::RunCommand(command.into()), w, cx);
                }
                swallow(w, cx);
            } else {
                self.handle_panel_action(PanelAction::CloseOverlays, w, cx);
            }
            return;
        }
        if let ActiveOverlay::Share { selected } = self.ui.overlay
            && plain
        {
            let rows = self.share_rows(cx);
            let next = match k {
                "down" | "up" => crate::design::menu::step(
                    rows.iter().map(|row| row.enabled),
                    selected,
                    k == "down",
                ),
                "home" => rows.iter().position(|row| row.enabled),
                "end" => rows.iter().rposition(|row| row.enabled),
                _ => None,
            };
            if let Some(next) = next {
                self.ui.overlay = ActiveOverlay::Share { selected: next };
                cx.notify();
                swallow(w, cx);
                return;
            }
            if matches!(k, "enter" | "return" | "space") {
                if let Some(row) = rows.get(selected).filter(|row| row.enabled) {
                    if row.id == "export" {
                        self.run_command("source", w, cx);
                    } else {
                        self.handle_panel_action(PanelAction::ShareTo(row.id.clone()), w, cx);
                    }
                }
                swallow(w, cx);
                return;
            }
        }
        if let Some(chord) = keystroke_to_chord(&e.keystroke)
            && let Some(command) = self
                .prefs
                .keybindings
                .command_for(&chord)
                .map(str::to_owned)
            && (matches!(
                command.as_str(),
                "palette"
                    | "source"
                    | "shortcuts"
                    | "settings"
                    | "read"
                    | "link"
                    | "share"
                    | "view.pickTheme"
                    | "view.pickFont"
            ) || (matches!(self.ui.overlay, ActiveOverlay::None)
                && matches!(command.as_str(), "overflow" | "review" | "lab")))
        {
            self.run_command(&command, w, cx);
            swallow(w, cx);
        }
    }
}

fn is_palette_passthrough_key(k: &str, m: Modifiers) -> bool {
    let ctrl = m.control && !m.platform && !m.alt && !m.shift;
    (!m.platform && !m.control && !m.alt && k != "tab")
        || (m.platform
            && !m.control
            && ((!m.alt
                && matches!(
                    k,
                    "q" | "w"
                        | "m"
                        | "h"
                        | "a"
                        | "c"
                        | "v"
                        | "x"
                        | "z"
                        | "left"
                        | "right"
                        | "backspace"
                ))
                || m.alt && k == "h"))
        || (m.alt
            && !m.control
            && !m.platform
            && matches!(k, "left" | "right" | "backspace" | "delete"))
        || (ctrl && matches!(k, "a" | "e" | "w" | "h" | "d" | "b" | "f"))
}

fn export_text(doc: &editor::Editor, format: ExportFormat) -> String {
    match format {
        ExportFormat::Markdown => doc.markdown(),
        _ => editor::format::plain_text(doc.blocks(), true, false, false),
    }
}

fn export_html(doc: &editor::Editor) -> String {
    let mut blocks = doc.blocks().to_vec();
    for block in &mut blocks {
        block.runs.retain(|run| !run.ghost);
    }
    editor::format::blocks_to_html(&blocks)
}
