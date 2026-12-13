//! Window construction (`WindowInit`, `build_app_window`) and entity subscriptions.

use editor::Editor;
use gpui::*;

use crate::anim::Tween;
use crate::design::dialog::DialogFocus;
use crate::editor_view::{
    CaretVisibility, EditorMode, EditorView, EditorViewEvent, EditorViewOptions, RenderMode,
};
use crate::panels::{
    CommandPaletteState, ContextMenuState, LinkPopoverState, PanelAction, SettingsState,
    SettingsTab, SourceOverlayState,
};
use crate::state::{ActiveOverlay, AltPanelState, LabPhase, RightDrawer, UiState};
use crate::text_field::{TextField, TextFieldEvent};
use crate::ui::{
    AlternativesEvent, AlternativesPanel, OverflowEvent, OverflowPanel, ReviewEvent, ReviewPanel,
};
use crate::{AppWindow, SharedApp, chrome, panels, prefs, sound, state, storage, studio};

pub(crate) struct WindowInit {
    pub app: SharedApp,
    pub doc: Editor,
    pub store: Option<storage::Storage>,
    pub loaded_prefs: prefs::Prefs,
    pub window_id: String,
    pub initial_read: bool,
    pub initial_panel: Option<String>,
    pub initial_palette_query: Option<String>,
    pub initial_settings_tab: SettingsTab,
    pub initial_lab: Option<String>,
    pub initial_scan: bool,
    pub initial_walk: bool,
    pub initial_caret: bool,
}

pub(crate) fn build_app_window(
    init: WindowInit,
    w: &mut Window,
    cx: &mut App,
) -> Entity<AppWindow> {
    let WindowInit {
        app,
        doc,
        store,
        loaded_prefs,
        window_id,
        initial_read,
        initial_panel,
        initial_palette_query,
        initial_settings_tab,
        initial_lab,
        initial_scan,
        initial_walk,
        initial_caret,
    } = init;
    cx.new(|cx| {
        let palette = chrome::palette_from_theme(loaded_prefs.current_theme());
        let editor = cx.new(|cx| {
            let mut ed = EditorView::new(
                doc,
                EditorViewOptions {
                    prefs: loaded_prefs.clone(),
                    mode: if initial_read {
                        EditorMode::ReadOnly
                    } else {
                        EditorMode::Edit
                    },
                    caret: if initial_caret {
                        CaretVisibility::Shown
                    } else {
                        CaretVisibility::Hidden
                    },
                    render_mode: if app.is_smoke {
                        RenderMode::SmokeSnapshot
                    } else {
                        RenderMode::Interactive
                    },
                    ..EditorViewOptions::default()
                },
                cx,
            );
            ed.focus(w, cx);
            ed
        });

        let editor_sub = cx.subscribe_in(&editor, w, |win: &mut AppWindow, _, ev, w, cx| {
            match ev {
                EditorViewEvent::Edited => win.after_edit(cx),
                EditorViewEvent::SelectionChanged => win.sync_workspace(cx),
                EditorViewEvent::InvokeCommand(cmd) => {
                    win.run_command(cmd, w, cx);
                }
                EditorViewEvent::CycleTone { from, to } => {
                    win.play_cycle_tick(from.clone(), to);
                }
                EditorViewEvent::ClickedWhilePanelOpen => {
                    if let Some(old_vid) = win.ui.active_alternatives().map(|a| a.vid.clone()) {
                        // `web/src/features/panel.ts:493` — clicking inside the SAME already-open
                        // Alternatives group (including a singleton group) returns early without
                        // releasing/recreating it or resetting draft input.
                        let still_same_group = win.editor.read_with(cx, |ed, _| {
                            let caret = ed.doc().selection().start;
                            ed.doc().spans().into_iter().any(|s| {
                                s.group.as_deref() == Some(old_vid.as_str())
                                    && s.range.start <= caret
                                    && caret <= s.range.end
                            })
                        });
                        if still_same_group {
                            win.alternatives_panel
                                .update(cx, |p, cx| p.focus_field(w, cx));
                            cx.notify();
                            return;
                        }
                        win.editor.update(cx, |ed, _| {
                            ed.doc_mut().release_singleton_group(&old_vid);
                        });
                        let created = win.editor.update(cx, |ed, _| {
                            let id = ed.doc_mut().create_group()?;
                            let single = ed
                                .doc()
                                .groups()
                                .get(&id)
                                .is_some_and(|g| g.variants.len() == 1);
                            Some((id, single))
                        });
                        if let Some((new_vid, single)) = created {
                            let fx = win.ui.open_alternatives(new_vid, single);
                            win.apply_effects(fx, w, cx);
                        }
                    }
                }
                EditorViewEvent::ContextMenu { position } => {
                    let cur_focus = win.current_focus_target(w, cx);
                    // `web/src/features/contextmenu.ts:47-60`, `doc/ghost.ts:32-66`, `doc/overflow.ts:27-47`.
                    let (target_label, has_target, is_ghosted, can_ghost, can_stash) =
                        win.editor.read_with(cx, |ed, _| {
                            let doc = ed.doc();
                            let sel = doc.selection();
                            let has_sel = !sel.is_empty();
                            let i = sel.start;
                            let ghosted = doc
                                .spans()
                                .into_iter()
                                .any(|s| s.ghost && s.range.start <= i && i < s.range.end);
                            let target = doc.target();
                            let word_here = !doc.word_range_at(i).is_empty();
                            let non_blank_block = doc.lines().into_iter().any(|l| {
                                l.range.start <= i
                                    && i <= l.range.end
                                    && doc.text()[l.range.clone()]
                                        .chars()
                                        .any(|c| !c.is_whitespace())
                            });
                            let sel_non_ws = has_sel
                                && doc.text()[sel.clone()].chars().any(|c| !c.is_whitespace());
                            // Multi-word/ranged selections use generic " for selection" (`target_label: None`).
                            let label = if has_sel {
                                None
                            } else {
                                target.as_ref().map(|t| t.text.clone())
                            };
                            (
                                label,
                                target.is_some(),
                                ghosted,
                                ghosted || sel_non_ws || (!has_sel && word_here),
                                sel_non_ws || (!has_sel && non_blank_block),
                            )
                        });
                    let vw = f32::from(w.viewport_size().width);
                    let vh = f32::from(w.viewport_size().height);
                    let menu = ContextMenuState {
                        x: f32::from(position.x).min((vw - 392.0).max(8.0)),
                        y: f32::from(position.y).min((vh - 160.0).max(8.0)),
                        target_label,
                        has_target,
                        is_ghosted,
                        can_ghost,
                        can_stash,
                    };
                    let enabled = [has_target, has_target, can_ghost, can_stash];
                    let selected = enabled.iter().position(|&e| e).unwrap_or(0);
                    let fx = win
                        .ui
                        .open_overlay(ActiveOverlay::ContextMenu { menu, selected }, cur_focus);
                    win.apply_effects(fx, w, cx);
                }
            }
            cx.notify();
        });

        let palette_field = cx.new(|cx| {
            let mut f = TextField::new(&palette, cx);
            f.set_placeholder("Search commands…");
            f.set_wrap(false);
            f
        });
        let palette_sub =
            cx.subscribe_in(&palette_field, w, |win: &mut AppWindow, _, ev, w, cx| {
                let ActiveOverlay::Palette(st) = &mut win.ui.overlay else {
                    return;
                };
                match ev {
                    TextFieldEvent::Changed(q) => {
                        st.query = q.clone();
                        st.selected_index = 0;
                    }
                    TextFieldEvent::Down => {
                        let q = st.query.clone();
                        let count = panels::build_palette_rows(
                            &q,
                            &win.prefs,
                            win.editor.read(cx).doc(),
                            win.cached_reviews.len(),
                            &win.ui.lab,
                            false,
                        )
                        .len();
                        if count > 0
                            && let ActiveOverlay::Palette(st) = &mut win.ui.overlay
                        {
                            st.selected_index = (st.selected_index + 1) % count;
                        }
                    }
                    TextFieldEvent::Up => {
                        let q = st.query.clone();
                        let count = panels::build_palette_rows(
                            &q,
                            &win.prefs,
                            win.editor.read(cx).doc(),
                            win.cached_reviews.len(),
                            &win.ui.lab,
                            false,
                        )
                        .len();
                        if count > 0
                            && let ActiveOverlay::Palette(st) = &mut win.ui.overlay
                        {
                            st.selected_index = if st.selected_index == 0 {
                                count - 1
                            } else {
                                st.selected_index - 1
                            };
                        }
                    }
                    TextFieldEvent::Submit => {
                        let q = st.query.clone();
                        let idx = st.selected_index;
                        let rows = panels::build_palette_rows(
                            &q,
                            &win.prefs,
                            win.editor.read(cx).doc(),
                            win.cached_reviews.len(),
                            &win.ui.lab,
                            false,
                        );
                        if let Some(row) = rows.get(idx).filter(|r| r.enabled) {
                            let cmd = row.command.clone();
                            let fx = win.ui.close_overlay();
                            win.overlay_focus.sync_tag(None, w, cx);
                            win.apply_effects(fx, w, cx);
                            win.run_command(&cmd, w, cx);
                        }
                    }
                    TextFieldEvent::Cancel => {
                        let fx = win.ui.close_overlay();
                        win.apply_effects(fx, w, cx);
                    }
                    _ => {}
                }
                cx.notify();
            });

        let link_field = cx.new(|cx| {
            let mut f = TextField::new(&palette, cx);
            f.set_placeholder("Paste or type a link…");
            f.set_wrap(false);
            f
        });
        let link_sub = cx.subscribe_in(&link_field, w, |win: &mut AppWindow, _, ev, w, cx| {
            let ActiveOverlay::Link(st) = &mut win.ui.overlay else {
                return;
            };
            match ev {
                TextFieldEvent::Changed(url) => {
                    st.url = url.clone();
                    st.error = None;
                }
                TextFieldEvent::Submit => {
                    let url = st.url.clone();
                    win.handle_panel_action(PanelAction::SetLink(url), w, cx);
                }
                TextFieldEvent::Cancel => {
                    let fx = win.ui.close_overlay();
                    win.apply_effects(fx, w, cx);
                }
                _ => {}
            }
            cx.notify();
        });

        let alternatives_panel = cx.new(|cx| AlternativesPanel::new(&loaded_prefs, &palette, cx));
        let alternatives_sub = cx.subscribe_in(
            &alternatives_panel,
            w,
            |win: &mut AppWindow, _, ev: &AlternativesEvent, w, cx| {
                match ev {
                    AlternativesEvent::EditVariant { vid, row, text } => {
                        win.editor.update(cx, |ed, cx| {
                            if ed.doc_mut().edit_variant(vid, *row, text) {
                                ed.sync_list_len();
                                cx.notify();
                            }
                        });
                    }
                    AlternativesEvent::RemoveVariant {
                        vid,
                        row,
                        step_after,
                    } => {
                        let removed = win.editor.update(cx, |ed, cx| {
                            let ok = ed.doc_mut().remove_variant(vid, *row).is_some();
                            if ok {
                                ed.sync_list_len();
                                cx.notify();
                            }
                            ok
                        });
                        if removed {
                            let variant_count = win
                                .editor
                                .read(cx)
                                .doc()
                                .groups()
                                .get(vid)
                                .map_or(0, |g| g.variants.len());
                            let row_count = variant_count + 1;
                            if let Some(alt) = win.ui.active_alternatives_mut() {
                                let base = (*row).min(row_count.saturating_sub(1));
                                alt.focused_row = if *step_after < 0 {
                                    base.saturating_sub(step_after.unsigned_abs())
                                } else {
                                    base.saturating_add(*step_after as usize)
                                        .min(row_count.saturating_sub(1))
                                };
                                if alt.focused_row < variant_count {
                                    let idx = alt.focused_row;
                                    win.editor.update(cx, |ed, cx| {
                                        ed.doc_mut().activate(vid, idx);
                                        cx.notify();
                                    });
                                }
                            }
                            win.sync_alt_field_text(cx);
                            win.sync_sidebar_props(cx);
                            win.after_edit(cx);
                        }
                    }
                    AlternativesEvent::AddVariant { vid, text } => {
                        win.handle_panel_action(PanelAction::AddVariantText(text.clone()), w, cx);
                        let next_draft_row = win
                            .editor
                            .read(cx)
                            .doc()
                            .groups()
                            .get(vid)
                            .map_or(0, |g| g.variants.len());
                        if let Some(alt) = win.ui.active_alternatives_mut() {
                            alt.focused_row = next_draft_row;
                        }
                        win.alternatives_panel.update(cx, |p, cx| {
                            p.clear_draft_buffer();
                            p.set_field_text("", cx);
                        });
                        win.sync_sidebar_props(cx);
                    }
                    AlternativesEvent::ActivateRow { vid, row } => {
                        win.editor.update(cx, |ed, cx| {
                            ed.doc_mut().activate(vid, *row);
                            cx.notify();
                        });
                        if let Some(alt) = win.ui.active_alternatives_mut() {
                            alt.focused_row = *row;
                        }
                        win.sync_alt_field_text(cx);
                        win.alternatives_panel
                            .update(cx, |p, cx| p.focus_field(w, cx));
                        win.sync_sidebar_props(cx);
                    }
                    AlternativesEvent::FocusDraftRow => {
                        if let Some(vid) = win.ui.active_alternatives().map(|a| a.vid.clone()) {
                            let variant_count = win
                                .editor
                                .read(cx)
                                .doc()
                                .groups()
                                .get(&vid)
                                .map_or(0, |g| g.variants.len());
                            if let Some(alt) = win.ui.active_alternatives_mut() {
                                alt.focused_row = variant_count;
                            }
                            win.alternatives_panel.update(cx, |p, cx| {
                                p.clear_draft_buffer();
                                p.set_field_text("", cx);
                                p.focus_field(w, cx);
                            });
                            win.sync_sidebar_props(cx);
                        }
                    }
                    AlternativesEvent::StepRow(delta) => {
                        if let Some(vid) = win.ui.active_alternatives().map(|a| a.vid.clone()) {
                            let variant_count = win
                                .editor
                                .read(cx)
                                .doc()
                                .groups()
                                .get(&vid)
                                .map_or(0, |g| g.variants.len());
                            let row_count = variant_count + 1;
                            if let Some(alt) = win.ui.active_alternatives_mut() {
                                let next = alt.step_row(*delta, row_count);
                                if next < variant_count {
                                    win.editor.update(cx, |ed, cx| {
                                        ed.doc_mut().activate(&vid, next);
                                        cx.notify();
                                    });
                                }
                            }
                            win.sync_alt_field_text(cx);
                            win.sync_sidebar_props(cx);
                        }
                    }
                    AlternativesEvent::AskAi => {
                        if let Some(alt) = win.ui.active_alternatives_mut() {
                            alt.set_asking();
                        }
                        win.add_ai_alternatives(w, cx);
                    }
                    AlternativesEvent::Rescope(scope) => {
                        let cmd = match scope {
                            editor::Scope::Word => "alternatives.scope.word",
                            editor::Scope::Sentence => "alternatives.scope.sentence",
                            editor::Scope::Paragraph => "alternatives.scope.paragraph",
                        };
                        win.run_command(cmd, w, cx);
                    }
                    AlternativesEvent::StepScope(delta) => {
                        if let Some(vid) = win.ui.active_alternatives().map(|a| a.vid.clone()) {
                            let cur = win
                                .editor
                                .read(cx)
                                .doc()
                                .groups()
                                .get(&vid)
                                .map_or(editor::Scope::Word, |g| g.scope);
                            let next = AltPanelState::next_scope(cur, *delta);
                            let cmd = match next {
                                editor::Scope::Word => "alternatives.scope.word",
                                editor::Scope::Sentence => "alternatives.scope.sentence",
                                editor::Scope::Paragraph => "alternatives.scope.paragraph",
                            };
                            win.run_command(cmd, w, cx);
                        }
                    }
                    AlternativesEvent::Close => {
                        let fx = win.ui.close_alternatives();
                        win.apply_effects(fx, w, cx);
                    }
                    AlternativesEvent::GlobalCommand(cmd) => {
                        win.run_command(cmd, w, cx);
                    }
                }
                cx.notify();
            },
        );

        let initial_overflow_text = editor.read(cx).doc().overflow().to_string();
        let overflow_panel =
            cx.new(|cx| OverflowPanel::new(&loaded_prefs, &palette, initial_overflow_text, cx));
        let overflow_sub = cx.subscribe_in(
            &overflow_panel,
            w,
            |win: &mut AppWindow, _, ev: &OverflowEvent, w, cx| {
                match ev {
                    OverflowEvent::Changed(text) => {
                        win.editor.update(cx, |ed, _| {
                            ed.doc_mut().set_overflow(text.clone());
                        });
                        win.after_edit(cx);
                    }
                    OverflowEvent::UseSelection(range) => {
                        win.use_overflow_selection(range.clone(), w, cx);
                    }
                    OverflowEvent::GlobalCommand(cmd) => {
                        win.run_command(cmd, w, cx);
                    }
                }
                cx.notify();
            },
        );

        let review_panel = cx.new(|cx| ReviewPanel::new(&loaded_prefs, &palette, cx));
        let review_sub = cx.subscribe_in(
            &review_panel,
            w,
            |win: &mut AppWindow, _, ev: &ReviewEvent, w, cx| {
                match ev {
                    ReviewEvent::Select(id) => {
                        win.handle_panel_action(PanelAction::FocusReview(id.clone()), w, cx);
                    }
                    ReviewEvent::Apply(id) => {
                        win.handle_panel_action(PanelAction::ApplyReview(id.clone()), w, cx);
                    }
                    ReviewEvent::Dismiss(id) | ReviewEvent::Resolve(id) => {
                        win.handle_panel_action(PanelAction::ResolveReview(id.clone()), w, cx);
                    }
                    ReviewEvent::ClearResolved => {
                        let all_ids: Vec<String> =
                            win.cached_reviews.iter().map(|r| r.id.clone()).collect();
                        for id in all_ids {
                            win.delete_review_by_id(&id, cx);
                        }
                        win.sync_sidebar_props(cx);
                    }
                    ReviewEvent::CopySkill => {
                        // `web/src/doc/review-skill.ts:1-12` + `web/src/features/review.ts:793`.
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            state::AGENT_SKILL_PROMPT.to_string(),
                        ));
                        let ok = cx
                            .read_from_clipboard()
                            .and_then(|item| item.text())
                            .is_some_and(|t| t == state::AGENT_SKILL_PROMPT);
                        win.review_panel
                            .update(cx, |p, cx| p.set_skill_copy_result(ok, cx));
                    }
                }
                cx.notify();
            },
        );

        let mut ui = UiState {
            read: initial_read,
            alternates_on: true,
            ..UiState::default()
        };
        match initial_panel.as_deref() {
            Some("alternatives") => {
                // `scripts/orig_baselines.js:50` targets the word group `"keeps"` (Word scope,
                // 3 variants + empty draft row) when capturing `03-alternatives-3rows.png`.
                let alts = editor.read(cx).doc().alternatives();
                let vid = alts
                    .iter()
                    .find(|g| g.scope == editor::Scope::Word)
                    .or_else(|| alts.first())
                    .map(|g| g.id.clone())
                    .unwrap_or_default();
                ui.left_drawer = Some(state::AltPanelState::open(vid, false));
            }
            Some("overflow") => ui.right_drawer = RightDrawer::Overflow,
            Some("review") => ui.right_drawer = RightDrawer::Review,
            Some("palette") => {
                let query = initial_palette_query.unwrap_or_default();
                if !query.is_empty() {
                    palette_field.update(cx, |f, cx| f.set_text_to_end(query.clone(), cx));
                }
                ui.overlay = ActiveOverlay::Palette(CommandPaletteState {
                    query,
                    selected_index: 0,
                });
            }
            Some("shortcuts") => ui.overlay = ActiveOverlay::Shortcuts,
            Some("settings") => {
                ui.overlay = ActiveOverlay::SettingsModal(SettingsState {
                    tab: initial_settings_tab,
                    sound_enabled: loaded_prefs.sound,
                    ai_provider: loaded_prefs.ai_provider.clone(),
                    ai_model: loaded_prefs.ai_model.clone(),
                    ai_endpoint: loaded_prefs.ai_endpoint.clone(),
                    ..SettingsState::default()
                });
            }
            Some("source") => ui.overlay = ActiveOverlay::Source(SourceOverlayState::default()),
            Some("share") => ui.overlay = ActiveOverlay::Share { selected: 0 },
            Some("link") => {
                ui.overlay = ActiveOverlay::Link(LinkPopoverState {
                    url: "https://thoughtbox.app".into(),
                    has_existing_link: true,
                    x: 360.0,
                    y: 260.0,
                    error: None,
                });
            }
            Some("context") => {
                ui.overlay = ActiveOverlay::ContextMenu {
                    menu: ContextMenuState {
                        x: 420.0,
                        y: 280.0,
                        target_label: Some("workbench".into()),
                        has_target: true,
                        is_ghosted: false,
                        can_ghost: true,
                        can_stash: true,
                    },
                    selected: 0,
                };
            }
            _ => {}
        }

        let lab_open = initial_lab.is_some()
            || initial_scan
            || matches!(initial_panel.as_deref(), Some("lab"));
        if lab_open {
            let mode = initial_lab.unwrap_or_else(|| "trim".to_string());
            ui.lab = if initial_scan {
                LabPhase::Scanning {
                    mode,
                    trim_percent: studio::DEFAULT_TRIM_PERCENT,
                }
            } else {
                LabPhase::Active {
                    mode,
                    trim_percent: studio::DEFAULT_TRIM_PERCENT,
                    suggestions: Vec::new(),
                    walk_index: None,
                    scope_words: None,
                    total_words: 0,
                }
            };
        }

        let init_now = cx.background_executor().now();
        let initial_overlay_kind = ui.overlay.kind_name();
        let overlay_init = if ui.overlay.is_open() { 1.0 } else { 0.0 };
        let mut win = AppWindow {
            app: app.clone(),
            window_id,
            storage: store,
            prefs: loaded_prefs.clone(),
            ui,
            editor,
            _editor_sub: editor_sub,
            overlay_focus: DialogFocus::new(cx),
            palette_scroll: ScrollHandle::new(),
            palette_field,
            _palette_sub: palette_sub,
            link_field,
            _link_sub: link_sub,
            alternatives_panel,
            _alternatives_sub: alternatives_sub,
            overflow_panel,
            _overflow_sub: overflow_sub,
            review_panel,
            _review_sub: review_sub,
            cached_reviews: Vec::new(),
            cached_active_review: None,
            lab_scan_started: init_now,
            overlay_anim: Tween::settled_at(overlay_init, init_now),
            last_overlay_kind: initial_overlay_kind,
            sound: app.effects.sound_backend(loaded_prefs.sound),
            tone: sound::ToneSession::new(),
            caret_enabled: initial_caret,
            message: String::new(),
        };
        win.style_fields(cx);
        drop(win.pull_workspace_reviews(cx));
        win.sync_sidebar_props(cx);
        if win.ui.lab.is_open() && !win.ui.lab.is_scanning() {
            win.refresh_lab(cx);
            if initial_walk
                && let LabPhase::Active {
                    suggestions,
                    walk_index,
                    ..
                } = &mut win.ui.lab
                && !suggestions.is_empty()
            {
                *walk_index = Some(0);
            }
        }
        win.sync_workspace(cx);
        win
    })
}
