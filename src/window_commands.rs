//! Command dispatch, panel action handling, and overlay keyboard routing for [`AppWindow`].

use std::path::Path;

use editor::Scope;
use gpui::*;

use crate::panels::PanelAction;
use crate::state::{
    ActiveOverlay, CommandPaletteState, ExportFormat, LinkPopoverState, PaletteRow, PickerKind,
    ShareRow, SourceOverlayState,
};
use crate::ui::{palette, share as share_menu};
use crate::{AppWindow, open_document_window, share, updates, window_io};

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
                self.set_brief_note("Checking GitHub releases…", cx);
                let current = env!("CARGO_PKG_VERSION").to_string();
                let allow_live = self.app.effects.allow_update_check();
                let executor = cx.background_executor().clone();
                cx.spawn_in(w, async move |this, cx| {
                    let (msg, kind) = if allow_live {
                        window_io::check_updates_message(
                            executor,
                            updates::DEFAULT_FEED.into(),
                            current,
                        )
                        .await
                    } else {
                        (
                            format!("Thoughtbox {current} (offline)"),
                            crate::status_note::StatusNoteKind::Brief,
                        )
                    };
                    if let Err(err) = this.update(cx, |win, cx| {
                        win.set_status_note(msg, kind, cx);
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
                    let (md, title) = {
                        let doc = self.editor.read(cx).doc();
                        let saved_path = self
                            .storage
                            .as_ref()
                            .and_then(crate::storage::Storage::path);
                        (
                            doc.markdown(),
                            share::obsidian_note_title(doc.blocks(), saved_path),
                        )
                    };
                    let now = share::LocalDateTime::now();
                    if self.app.is_live()
                        && let Some(folder) = &self.prefs.obsidian_folder
                    {
                        match share::export_obsidian_note(
                            folder,
                            Some(&title),
                            share::DEFAULT_OBSIDIAN_NOTE_TITLE,
                            &md,
                            now,
                        ) {
                            Ok(path) => {
                                self.app
                                    .effects
                                    .open_url(&share::obsidian_path_uri(&path), cx);
                                self.set_brief_note(format!("Exported {}", path.display()), cx);
                            }
                            Err(err) => {
                                self.set_error_note(
                                    format!("Could not export to Obsidian: {err}"),
                                    cx,
                                );
                            }
                        }
                    } else {
                        let note = share::format_obsidian_note(&md, now, now);
                        self.write_clipboard(note, None, cx);
                        self.set_brief_note("Copied Obsidian note with frontmatter", cx);
                    }
                } else if let Some(platform) = share::SharePlatform::parse(&target) {
                    match share::post_action(platform, &plain) {
                        share::ShareAction::Open { url } => {
                            self.app.effects.open_url(&url, cx);
                            self.set_brief_note(
                                format!("Opened {} composer", platform.label()),
                                cx,
                            );
                        }
                        share::ShareAction::CopyThenOpen { text, url, notice } => {
                            self.write_clipboard(text, None, cx);
                            self.app.effects.open_url(&url, cx);
                            let subtitle = match platform {
                                share::SharePlatform::Twitter => "Copied for X",
                                share::SharePlatform::Threads => "Copied for Threads",
                                share::SharePlatform::LinkedIn => "Copied for LinkedIn",
                            };
                            self.app.effects.notify_user(
                                "Thoughtbox",
                                subtitle,
                                concat!(
                                    "Press ",
                                    crate::platform::primary_key!("V"),
                                    " to paste into the composer."
                                ),
                                cx,
                            );
                            let now = cx.background_executor().now();
                            self.tooltip.say(
                                crate::chrome::ChromeControl::Share,
                                notice,
                                crate::status_note::BRIEF_NOTE_TTL,
                                now,
                            );
                            self.set_brief_note(notice, cx);
                        }
                        share::ShareAction::TooLong { notice } => {
                            let now = cx.background_executor().now();
                            self.tooltip.say(
                                crate::chrome::ChromeControl::Share,
                                &notice,
                                crate::status_note::ERROR_NOTE_TTL,
                                now,
                            );
                            self.set_error_note(notice, cx);
                        }
                    }
                } else {
                    self.write_clipboard(plain, None, cx);
                    self.set_brief_note(format!("Copied formatted piece for {target}"), cx);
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
                    self.schedule_tooltip_wake(cx);
                }
                self.apply_effects(fx, w, cx);
            }
            "alternatives" => {
                if self.ui.left_drawer.is_some() {
                    self.cancel_alt_ai();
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
                        let place = ed.doc().group_place(&id);
                        let spot = place.map(|p| editor::Pos::new(p.block, p.start));
                        let phrase_span = (scope == Scope::Phrase)
                            .then(|| place.map(|p| (p.block, p.start, p.end)))
                            .flatten();
                        ed.doc_mut().exit_vim_visual();
                        Some((id, scope, single, active, spot, phrase_span))
                    });
                    if let Some((vid, scope, single, active, spot, phrase_span)) = created {
                        self.cancel_alt_ai();
                        let fx = self
                            .ui
                            .open_alternatives_at(vid.clone(), single, active, spot);
                        if let Some(alt) = self.ui.active_alternatives_mut() {
                            alt.set_scope_vid(scope, vid);
                            alt.phrase_span = phrase_span;
                        }
                        self.apply_effects(fx, w, cx);
                    }
                }
            }
            "alternatives.scope.word"
            | "alternatives.scope.phrase"
            | "alternatives.scope.sentence"
            | "alternatives.scope.paragraph" => {
                let scope = match command {
                    "alternatives.scope.phrase" => Scope::Phrase,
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
                    remembered_phrase_span,
                ) = match self.ui.active_alternatives() {
                    Some(alt) => (
                        Some(alt.vid.clone()),
                        alt.spot,
                        alt.scope_vid(scope).map(str::to_string),
                        alt.scope_vid(Scope::Sentence).map(str::to_string),
                        alt.scope_vid(Scope::Paragraph).map(str::to_string),
                        alt.phrase_span,
                    ),
                    None => (None, None, None, None, None, None),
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
                // Cancel any in-flight AI generation for the previous scope before switching tabs
                // so a Word response can never land inside Sentence or vice versa.
                self.cancel_alt_ai();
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
                        None if scope == Scope::Phrase => {
                            if let Some((blk, start, end)) = remembered_phrase_span {
                                ed.doc_mut().create_group_span_with_scope(
                                    editor::Pos::new(blk, start),
                                    editor::Pos::new(blk, end),
                                    Scope::Phrase,
                                )?
                            } else {
                                ed.doc_mut().create_group_with_scope(Scope::Phrase)?
                            }
                        }
                        None => match anchor_spot {
                            Some(mut pos) => {
                                // When narrowing into Word/Sentence after an outer variant
                                // shrank shorter than `anchor_spot`, clamp the lookup offset
                                // inside the active enclosing group so we never drift into
                                // a following sentence or word.
                                let enclosing = match scope {
                                    Scope::Word | Scope::Phrase => remembered_sentence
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
                    if ed.doc_mut().cycle(delta) {
                        let cycle = ed.doc_mut().take_last_cycle();
                        ed.mark_keyboard_led();
                        ed.sync_list_len();
                        cx.notify();
                        Some(cycle)
                    } else {
                        None
                    }
                });
                if let Some(cycle) = cycled {
                    if let Some(cycle) = cycle {
                        self.play_cycle_tick(&cycle.vid, cycle.from, &cycle.to);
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
            "list.task" => {
                let changed = self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_task_list();
                    if r {
                        ed.sync_list_len();
                        cx.notify();
                    }
                    r
                });
                if changed {
                    self.sync_alternatives_after_history(w, cx);
                    self.after_edit(cx);
                }
            }
            "task.toggle" => {
                let changed = self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().toggle_task_checked_at_selection();
                    if r {
                        ed.sync_list_len();
                        cx.notify();
                    }
                    r
                });
                if changed {
                    self.sync_alternatives_after_history(w, cx);
                    self.after_edit(cx);
                }
            }
            "format.markdown" => {
                let changed = self.editor.update(cx, |ed, cx| {
                    let r = ed.doc_mut().format_markdown();
                    if r {
                        ed.sync_list_len();
                        cx.notify();
                    }
                    r
                });
                if changed {
                    self.sync_alternatives_after_history(w, cx);
                    self.after_edit(cx);
                    self.set_brief_note("Formatted Markdown", cx);
                } else {
                    self.set_brief_note("Already formatted", cx);
                }
            }
            "stash" => self.stash_selection(w, cx),
            "overflow" => {
                let fx = self.ui.toggle_overflow(cur_focus);
                self.apply_effects(fx, w, cx);
            }
            "use" => {
                if !self.overflow_drawer_visibility().is_visible() {
                    return false;
                }
                let range = self.overflow_panel.read(cx).selection(cx);
                self.use_overflow_selection(range, w, cx);
            }
            "review" => {
                let fx = self.ui.toggle_review(cur_focus);
                self.apply_effects(fx, w, cx);
            }
            "review.next" | "review.previous" => {
                self.step_review(command == "review.next", cx);
            }
            "review.resolve" => {
                if let Some(id) = self.active_open_review_id() {
                    self.resolve_review_by_id(&id, cx);
                }
            }
            "review.apply" => {
                if let Some(id) = self.active_open_review_id() {
                    self.apply_review_by_id(&id, cx);
                }
            }
            "review.copySkill" => self.copy_review_skill(cx),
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
                    self.set_error_note(format!("Could not open Settings: {err}"), cx);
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
                if self.editor.update(cx, |ed, cx| ed.perform_undo(cx)) {
                    self.sync_alternatives_after_history(w, cx);
                    self.after_edit(cx);
                }
            }
            "redo" => {
                if self.editor.update(cx, |ed, cx| ed.perform_redo(cx)) {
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
            self.overflow_drawer_visibility(),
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

    pub(crate) fn share_rows(&self, cx: &App) -> Vec<ShareRow> {
        let plain = self.share_plain_text(cx);
        share_menu::rows(&self.prefs, &plain)
    }

    pub(crate) fn copy_review_skill(&mut self, cx: &mut Context<Self>) {
        // `web/src/doc/review-skill.ts:1-12` + `web/src/features/review.ts:793`.
        self.write_clipboard(crate::state::AGENT_SKILL_PROMPT.to_string(), None, cx);
        let ok = if self.app.is_live() {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .is_some_and(|t| t == crate::state::AGENT_SKILL_PROMPT)
        } else {
            true
        };
        self.review_panel
            .update(cx, |p, cx| p.set_skill_copy_result(ok, cx));
        if ok {
            self.set_brief_note("Review skill copied.", cx);
        } else {
            self.set_error_note("Could not copy review skill.", cx);
        }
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
                "<!doctype html><meta charset=\"utf-8\"><style>table{{border-collapse:collapse;margin:1em 0;width:100%}}th,td{{border:1px solid rgba(128,128,128,0.28);padding:6px 10px;text-align:left}}th{{background:rgba(128,128,128,0.08);font-weight:600}}</style><body>{}</body>",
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
        let executor = cx.background_executor().clone();
        cx.spawn_in(w, async move |this, cx| {
            let Some(dest) = path.await.ok().and_then(Result::ok).flatten() else {
                return;
            };
            let (msg, kind) = window_io::export_message(executor, dest, content).await;
            if let Err(err) = this.update(cx, |win, cx| {
                win.set_status_note(msg, kind, cx);
                cx.notify();
            }) {
                eprintln!("thoughtbox: export window closed: {err}");
            }
        })
        .detach();
    }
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
    editor::paste::blocks_to_semantic_html(&blocks)
}
