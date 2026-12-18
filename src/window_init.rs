//! Window construction (`WindowInit`, `build_app_window`) and entity subscriptions.

use editor::Editor;
use gpui::*;

use crate::editor_view::{
    CaretVisibility, ClipboardMode, EditorMode, EditorView, EditorViewEvent, EditorViewOptions,
    RenderMode,
};
use crate::panels::PanelAction;
use crate::state::{
    ActiveOverlay, AltPanelState, CommandPaletteState, ContextMenuState, LabPhase, PickerKind,
    QuickPickerState, RightDrawer, SourceOverlayState, UiState,
};
use crate::text_field::{TextField, TextFieldEvent};
use crate::ui::lab::{LabCardEvent, LabCardView, LabMenuEvent, LabMenuView};
use crate::ui::{
    AlternativesEvent, AlternativesPanel, OverflowEvent, OverflowPanel, ReviewEvent, ReviewPanel,
};
use crate::ui::{
    context_menu::ContextMenu, export::Export, lab_guide::LabGuide, link::Link, overlay::Motion,
    palette::Palette, picker::QuickPicker, share::Share, shortcuts::Shortcuts,
};
use crate::{AppWindow, SharedApp, chrome, prefs, sound, startup_trace, state, storage};

pub(crate) struct WindowInit {
    pub app: SharedApp,
    pub doc: Editor,
    pub store: Option<storage::Storage>,
    pub loaded_prefs: prefs::Prefs,
    pub window_id: String,
    pub initial_read: bool,
    pub initial_panel: Option<String>,
    pub initial_palette_query: Option<String>,
    pub initial_lab: Option<String>,
    pub initial_scan: bool,
    pub initial_scan_progress: Option<f32>,
    pub initial_lab_elapsed: Option<u64>,
    pub initial_selection_morph: Option<f32>,
    pub initial_walk: bool,
    pub initial_caret: bool,
}

pub(crate) fn build_app_window(
    init: WindowInit,
    w: &mut Window,
    cx: &mut App,
) -> Entity<AppWindow> {
    startup_trace::mark("build_app_window_enter");
    let WindowInit {
        app,
        doc,
        store,
        loaded_prefs,
        window_id,
        initial_read,
        initial_panel,
        initial_palette_query,
        initial_lab,
        initial_scan,
        initial_scan_progress,
        initial_lab_elapsed,
        initial_selection_morph,
        initial_walk,
        initial_caret,
    } = init;
    if app.is_live() {
        let shared = app.clone();
        w.observe_window_appearance(move |w, cx| shared.follow_system_look(w.appearance(), cx))
            .detach();
    }

    cx.new(|cx| {
        let palette = chrome::palette_from_theme(loaded_prefs.current_theme());
        let editor = cx.new(|cx| {
            let mut ed = EditorView::new(
                doc,
                EditorViewOptions {
                    prefs: loaded_prefs.clone(),
                    mode: if initial_read {
                        EditorMode::ReadMode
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
                    clipboard: if app.is_live() {
                        ClipboardMode::Live
                    } else {
                        ClipboardMode::Hermetic
                    },
                    ..EditorViewOptions::default()
                },
                cx,
            );
            ed.focus(w, cx);
            ed
        });

        // The context menu and active Lab card keep editor focus, so their keys must be taken
        // before GPUI matches editor keybindings or Vim Normal mode swallows them.
        let this_window = w.window_handle();
        let me: WeakEntity<AppWindow> = cx.entity().downgrade();
        let context_menu_keys = cx.intercept_keystrokes(move |ev, w, cx| {
            if w.window_handle() != this_window {
                return;
            }
            let Some(me) = me.upgrade() else { return };
            me.update(cx, |this, cx| this.intercept_input(&ev.keystroke, w, cx));
        });

        let editor_sub = cx.subscribe_in(&editor, w, |win: &mut AppWindow, _, ev, w, cx| {
            match ev {
                EditorViewEvent::Edited => win.after_edit(cx),
                EditorViewEvent::SelectionChanged => {
                    if win.ui.lab.is_open() {
                        win.sync_lab_views(cx);
                    }
                    win.sync_workspace(cx);
                }
                EditorViewEvent::InvokeCommand(cmd) => {
                    win.run_command(cmd, w, cx);
                }
                EditorViewEvent::CycleTone { vid, from, to } => {
                    win.play_cycle_tick(vid, from.clone(), to);
                }
                EditorViewEvent::ClickedLabPassage { offset } => {
                    win.on_lab_passage_clicked(*offset, w, cx);
                }
                EditorViewEvent::ClickedWhilePanelOpen => {
                    // Clicking anywhere on the main editor canvas outside the Alternatives drawer
                    // closes Alternatives immediately without swallowing the editor's caret click.
                    win.dismiss_alternatives_on_outside_click(false, w, cx);
                }
                EditorViewEvent::ContextMenu { position } => {
                    win.dismiss_alternatives_on_outside_click(false, w, cx);
                    win.open_context_menu_at(*position, w, cx);
                }
                EditorViewEvent::HoveredLinkChanged => {}
                EditorViewEvent::OpenLink(href) => {
                    win.dismiss_alternatives_on_outside_click(false, w, cx);
                    win.app.effects.open_url(href, cx);
                }
                EditorViewEvent::HoveredReviewChanged(id) => {
                    if win.hovered_review_id != *id {
                        win.hovered_review_id = id.clone();
                        win.sync_sidebar_props(cx);
                    }
                }
                EditorViewEvent::ClickedReviewBar(id) => {
                    win.dismiss_alternatives_on_outside_click(false, w, cx);
                    win.focus_review_by_id(id, cx);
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
                if !matches!(win.ui.overlay, ActiveOverlay::Palette(_)) {
                    return;
                }
                match ev {
                    TextFieldEvent::Changed(query) => {
                        if let ActiveOverlay::Palette(st) = &mut win.ui.overlay {
                            st.query.clone_from(query);
                        }
                        let next = crate::ui::palette::first_enabled(&win.palette_rows(cx));
                        if let ActiveOverlay::Palette(st) = &mut win.ui.overlay {
                            st.selected_index = next;
                        }
                        win.palette_view
                            .read(cx)
                            .scroll
                            .set_offset(point(px(0.), px(0.)));
                    }
                    TextFieldEvent::Down => win.step_palette(true, cx),
                    TextFieldEvent::Up => win.step_palette(false, cx),
                    TextFieldEvent::Submit => win.submit_palette(w, cx),
                    TextFieldEvent::Cancel => {
                        win.handle_panel_action(PanelAction::CloseOverlays, w, cx)
                    }
                    _ => {}
                }
                cx.notify();
            });

        let picker_field = cx.new(|cx| {
            let mut f = TextField::new(&palette, cx);
            f.set_placeholder("Search themes…");
            f.set_wrap(false);
            f
        });
        let picker_sub =
            cx.subscribe_in(&picker_field, w, |win: &mut AppWindow, _, ev, w, cx| {
                if !matches!(win.ui.overlay, ActiveOverlay::QuickPicker(_)) {
                    return;
                }
                match ev {
                    TextFieldEvent::Changed(query) => {
                        if let ActiveOverlay::QuickPicker(st) = &mut win.ui.overlay {
                            st.query.clone_from(query);
                        }
                        let rows = win.picker_rows();
                        let next = if query.trim().is_empty() {
                            crate::ui::picker::initial_selected(&rows)
                        } else {
                            0
                        };
                        if let ActiveOverlay::QuickPicker(st) = &mut win.ui.overlay {
                            st.selected_index = next;
                        }
                        win.picker_view
                            .read(cx)
                            .scroll
                            .set_offset(point(px(0.), px(0.)));
                        if next > 0 {
                            win.picker_view.read(cx).scroll.scroll_to_item(next);
                        }
                    }
                    TextFieldEvent::Down => win.step_picker(true, cx),
                    TextFieldEvent::Up => win.step_picker(false, cx),
                    TextFieldEvent::Submit => win.apply_picker_selection(w, cx),
                    TextFieldEvent::Cancel => {
                        win.handle_panel_action(PanelAction::CloseOverlays, w, cx)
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
                        let edited = win.editor.update(cx, |ed, cx| {
                            if ed.doc_mut().edit_variant(vid, *row, text) {
                                ed.sync_list_len();
                                cx.notify();
                                true
                            } else {
                                false
                            }
                        });
                        if edited {
                            win.sync_alt_spot(cx);
                            win.sync_sidebar_props(cx);
                            win.after_edit(cx);
                        }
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
                            if let Some(alt) = win.ui.active_alternatives_mut() {
                                if variant_count <= 1 {
                                    alt.has_draft = true;
                                }
                                let row_count = variant_count + usize::from(alt.has_draft);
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
                            win.sync_alt_spot(cx);
                            win.sync_sidebar_props(cx);
                            win.sync_alt_field_text(cx);
                            win.after_edit(cx);
                        }
                    }
                    AlternativesEvent::RemoveVariantToDraft {
                        vid,
                        row,
                        kept_text,
                    } => {
                        let removed = win.editor.update(cx, |ed, cx| {
                            let ok = ed.doc_mut().remove_variant(vid, *row).is_some();
                            if ok {
                                let trimmed = kept_text.trim();
                                if !trimmed.is_empty()
                                    && let Some(match_idx) = ed
                                        .doc()
                                        .groups()
                                        .get(vid)
                                        .and_then(|g| g.variants.iter().position(|v| v == trimmed))
                                {
                                    ed.doc_mut().activate(vid, match_idx);
                                }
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
                            if let Some(alt) = win.ui.active_alternatives_mut() {
                                alt.has_draft = true;
                                alt.focused_row = variant_count;
                            }
                            win.alternatives_panel.update(cx, |p, cx| {
                                p.set_draft_buffer(kept_text.clone());
                                p.set_field_text(kept_text.clone(), cx);
                                p.focus_field(w, cx);
                            });
                            win.sync_alt_spot(cx);
                            win.sync_sidebar_props(cx);
                            win.after_edit(cx);
                        }
                    }
                    AlternativesEvent::AddVariant { vid, text } => {
                        let trimmed = text.trim();
                        if trimmed == "??" {
                            win.add_ai_alternatives(w, cx);
                        } else if !trimmed.is_empty() {
                            let added = win.editor.update(cx, |ed, cx| {
                                let idx = ed.doc_mut().add_variant(vid, trimmed)?;
                                ed.sync_list_len();
                                cx.notify();
                                Some(idx)
                            });
                            if added.is_some() {
                                let next_draft_row = win
                                    .editor
                                    .read(cx)
                                    .doc()
                                    .groups()
                                    .get(vid)
                                    .map_or(0, |g| g.variants.len());
                                if let Some(alt) = win.ui.active_alternatives_mut() {
                                    alt.has_draft = true;
                                    alt.focused_row = next_draft_row;
                                }
                                win.alternatives_panel.update(cx, |p, cx| {
                                    p.clear_draft_buffer();
                                    p.set_field_text("", cx);
                                });
                                win.sync_alt_spot(cx);
                                win.sync_sidebar_props(cx);
                                win.after_edit(cx);
                            }
                        }
                    }
                    AlternativesEvent::PromoteDraft { vid, text } => {
                        let before = win
                            .editor
                            .read(cx)
                            .doc()
                            .groups()
                            .get(vid)
                            .map_or(0, |g| g.variants.len());
                        let added = win.editor.update(cx, |ed, cx| {
                            let idx = ed.doc_mut().add_variant(vid, text)?;
                            ed.sync_list_len();
                            cx.notify();
                            Some(idx)
                        });
                        if let Some(idx) = added {
                            if let Some(alt) = win.ui.active_alternatives_mut() {
                                alt.has_draft = false;
                                alt.focused_row = idx.min(before);
                            }
                            win.sync_alt_spot(cx);
                            win.sync_sidebar_props(cx);
                            win.after_edit(cx);
                        }
                    }
                    AlternativesEvent::ActivateRow { vid, row } => {
                        let (variant_count, cycled) = win.editor.update(cx, |ed, cx| {
                            let cycled = ed.doc_mut().activate_cycle(vid, *row);
                            cx.notify();
                            let count = ed.doc().groups().get(vid).map_or(0, |g| g.variants.len());
                            (count, cycled)
                        });
                        if let Some(cycle) = cycled {
                            win.play_cycle_tick(&cycle.vid, cycle.from, &cycle.to);
                        }
                        let draft_empty = win.alternatives_panel.read(cx).draft_buffer().is_empty();
                        if let Some(alt) = win.ui.active_alternatives_mut() {
                            alt.focused_row = *row;
                            if variant_count > 1 && draft_empty {
                                alt.has_draft = false;
                            }
                        }
                        win.sync_alt_spot(cx);
                        win.sync_sidebar_props(cx);
                        win.sync_alt_field_text(cx);
                        win.alternatives_panel
                            .update(cx, |p, cx| p.focus_field(w, cx));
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
                            let was_open_draft = win
                                .ui
                                .active_alternatives()
                                .is_some_and(|alt| alt.has_draft);
                            if let Some(alt) = win.ui.active_alternatives_mut() {
                                alt.has_draft = true;
                                alt.focused_row = variant_count;
                            }
                            win.alternatives_panel.update(cx, |p, cx| {
                                if !was_open_draft {
                                    p.clear_draft_buffer();
                                    p.set_field_text("", cx);
                                } else {
                                    let buf = p.draft_buffer().to_string();
                                    p.set_field_text(buf, cx);
                                }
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
                            let draft_empty =
                                win.alternatives_panel.read(cx).draft_buffer().is_empty();
                            let cycled = if let Some(alt) = win.ui.active_alternatives_mut() {
                                let row_count = variant_count + usize::from(alt.has_draft);
                                let next = alt.step_row(*delta, row_count);
                                if next < variant_count {
                                    if variant_count > 1 && draft_empty {
                                        alt.has_draft = false;
                                    }
                                    win.editor.update(cx, |ed, cx| {
                                        let cycled = ed.doc_mut().activate_cycle(&vid, next);
                                        cx.notify();
                                        cycled
                                    })
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                            if let Some(cycle) = cycled {
                                win.play_cycle_tick(&cycle.vid, cycle.from, &cycle.to);
                            }
                            win.sync_alt_spot(cx);
                            win.sync_sidebar_props(cx);
                            win.sync_alt_field_text(cx);
                        }
                    }
                    AlternativesEvent::AskAi => {
                        win.add_ai_alternatives(w, cx);
                    }
                    AlternativesEvent::Rescope(scope) => {
                        let cmd = match scope {
                            editor::Scope::Word => "alternatives.scope.word",
                            editor::Scope::Phrase => "alternatives.scope.phrase",
                            editor::Scope::Sentence => "alternatives.scope.sentence",
                            editor::Scope::Paragraph => "alternatives.scope.paragraph",
                        };
                        win.run_command(cmd, w, cx);
                    }
                    AlternativesEvent::StepScope(delta) => {
                        if let Some((vid, has_phrase_slot)) = win
                            .ui
                            .active_alternatives()
                            .map(|a| (a.vid.clone(), a.has_phrase_slot))
                        {
                            let cur = win
                                .editor
                                .read(cx)
                                .doc()
                                .groups()
                                .get(&vid)
                                .map_or(editor::Scope::Word, |g| g.scope);
                            let next = AltPanelState::next_scope_for(cur, has_phrase_slot, *delta);
                            let cmd = match next {
                                editor::Scope::Word => "alternatives.scope.word",
                                editor::Scope::Phrase => "alternatives.scope.phrase",
                                editor::Scope::Sentence => "alternatives.scope.sentence",
                                editor::Scope::Paragraph => "alternatives.scope.paragraph",
                            };
                            win.run_command(cmd, w, cx);
                        }
                    }
                    AlternativesEvent::Close => {
                        win.cancel_alt_ai();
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
                    OverflowEvent::SelectionChanged | OverflowEvent::FocusChanged => {
                        // Re-render AppWindow so EditorView updates live Overflow landing preview.
                    }
                    OverflowEvent::PointerDown => {
                        win.dismiss_alternatives_on_outside_click(false, w, cx);
                    }
                    OverflowEvent::UseSelection(range) => {
                        win.use_overflow_selection(range.clone(), w, cx);
                    }
                    OverflowEvent::Close => {
                        let fx = win.ui.close_right_drawer(crate::state::FocusTarget::OverflowField);
                        win.apply_effects(fx, w, cx);
                        win.sync_workspace(cx);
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
                    ReviewEvent::Hover(id) => {
                        if win.hovered_review_id != *id {
                            win.hovered_review_id = id.clone();
                            win.sync_sidebar_props(cx);
                        }
                    }
                    ReviewEvent::Apply(id) => {
                        win.handle_panel_action(PanelAction::ApplyReview(id.clone()), w, cx);
                    }
                    ReviewEvent::ApplyActive => {
                        win.run_command("review.apply", w, cx);
                    }
                    ReviewEvent::Dismiss(id) | ReviewEvent::Resolve(id) => {
                        win.handle_panel_action(PanelAction::ResolveReview(id.clone()), w, cx);
                    }
                    ReviewEvent::ResolveActive => {
                        win.run_command("review.resolve", w, cx);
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
                        win.copy_review_skill(cx);
                    }
                    ReviewEvent::Close => {
                        let fx = win
                            .ui
                            .close_right_drawer(crate::state::FocusTarget::ReviewPanel);
                        win.apply_effects(fx, w, cx);
                        win.sync_workspace(cx);
                    }
                    ReviewEvent::GlobalCommand(cmd) => {
                        win.run_command(cmd, w, cx);
                    }
                    ReviewEvent::PointerDown => {
                        win.dismiss_alternatives_on_outside_click(false, w, cx);
                    }
                }
                cx.notify();
            },
        );

        let lab_menu_view = cx.new(|cx| LabMenuView::new(&loaded_prefs, &palette, cx));
        let lab_menu_sub = cx.subscribe_in(
            &lab_menu_view,
            w,
            |win: &mut AppWindow, _, ev: &LabMenuEvent, w, cx| {
                win.on_lab_menu_event(ev, w, cx);
            },
        );
        let lab_card_view = cx.new(|cx| LabCardView::new(&loaded_prefs, &palette, cx));
        let lab_card_sub = cx.subscribe_in(
            &lab_card_view,
            w,
            |win: &mut AppWindow, _, ev: &LabCardEvent, w, cx| {
                win.on_lab_card_event(ev, w, cx);
            },
        );

        let mut ui = UiState {
            read: initial_read,
            alternates_on: true,
            ..UiState::default()
        };
        match initial_panel.as_deref() {
            Some("alternatives") => {
                // Target the first word-scope alternative group (`"experiment"` in `welcome.md`)
                // so smoke captures open a populated multi-variant Alternatives sidebar.
                let alts = editor.read(cx).doc().alternatives();
                let vid = alts
                    .iter()
                    .find(|g| g.scope == editor::Scope::Word)
                    .or_else(|| alts.first())
                    .map(|g| g.id.clone())
                    .unwrap_or_default();
                ui.left_drawer = Some(state::AltPanelState::open(vid, false));
            }
            Some("alternatives-asking") => {
                let vid = editor
                    .update(cx, |ed, _| ed.doc_mut().create_group())
                    .or_else(|| {
                        editor
                            .read(cx)
                            .doc()
                            .alternatives()
                            .first()
                            .map(|g| g.id.clone())
                    })
                    .unwrap_or_default();
                let count = editor
                    .read(cx)
                    .doc()
                    .groups()
                    .get(&vid)
                    .map_or(1, |g| g.variants.len());
                let mut st = state::AltPanelState::open(vid, true);
                st.set_asking();
                st.focused_row = count;
                ui.left_drawer = Some(st);
            }
            Some("alternatives-arrived") => {
                let vid = editor
                    .update(cx, |ed, _| {
                        let id = ed.doc_mut().create_group()?;
                        for suggestion in [
                            "Seeing where the current is flowing helps you prepare for what comes next.",
                            "Mapping out the direction of travel is the best way to stay ready.",
                            "Knowing where things are headed keeps you ahead of the next shift.",
                        ] {
                            ed.doc_mut().add_variant_with(&id, suggestion, true, false);
                        }
                        Some(id)
                    })
                    .unwrap_or_default();
                ui.left_drawer = Some(state::AltPanelState::open(vid, false));
            }
            Some("overflow") => ui.right_drawer = RightDrawer::Overflow,
            Some("overflow-select" | "overflow-vim" | "overflow-vim-visual") => {
                ui.right_drawer = RightDrawer::Overflow;
            }
            Some("review") => ui.right_drawer = RightDrawer::Review,
            Some("palette") => {
                // Place the caret on the leading empty block so no word target biases the
                // Command Palette rows in smoke captures.
                editor.update(cx, |view, _| {
                    view.doc_mut().select(0..0);
                });
                let query = initial_palette_query.unwrap_or_default();
                if !query.is_empty() {
                    palette_field.update(cx, |f, cx| f.set_text_to_end(query.clone(), cx));
                }
                ui.overlay = ActiveOverlay::Palette(CommandPaletteState {
                    query,
                    selected_index: 0,
                });
            }
            Some("pick-theme") | Some("pick-font") => {
                let kind = if initial_panel.as_deref() == Some("pick-theme") {
                    PickerKind::Theme
                } else {
                    PickerKind::Font
                };
                let query = initial_palette_query.unwrap_or_default();
                picker_field.update(cx, |f, cx| {
                    f.set_placeholder(crate::ui::picker::placeholder(kind));
                    if !query.is_empty() {
                        f.set_text_to_end(query.clone(), cx);
                    }
                });
                let rows = crate::ui::picker::rows(kind, &query, &loaded_prefs);
                let selected_index = if query.trim().is_empty() {
                    crate::ui::picker::initial_selected(&rows)
                } else {
                    0
                };
                ui.overlay = ActiveOverlay::QuickPicker(QuickPickerState {
                    kind,
                    query,
                    selected_index,
                });
            }
            Some("shortcuts") => ui.overlay = ActiveOverlay::Shortcuts,
            Some("lab-guide") => ui.overlay = ActiveOverlay::LabGuide,
            Some("source") => ui.overlay = ActiveOverlay::Source(SourceOverlayState::default()),
            Some("share") => {
                let plain =
                    editor::format::plain_text(editor.read(cx).doc().blocks(), true, false, false);
                let rows = crate::ui::share::rows(&loaded_prefs, &plain);
                let selected = rows.iter().position(|r| r.enabled).unwrap_or(0);
                ui.overlay = ActiveOverlay::Share { selected };
            }
            // The link fixture opens the actual link once the editor has been laid out.
            Some("link") => {
                editor.update(cx, |view, _| {
                    if let Some(span) = view
                        .doc()
                        .spans()
                        .into_iter()
                        .find(|span| span.href.is_some())
                    {
                        view.doc_mut().select(span.range.start..span.range.start);
                    }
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
            Some("context-hover") => {
                ui.overlay = ActiveOverlay::ContextMenu {
                    menu: ContextMenuState {
                        x: 420.0,
                        y: 280.0,
                        target_label: None,
                        has_target: true,
                        is_ghosted: false,
                        can_ghost: true,
                        can_stash: true,
                    },
                    selected: 1,
                };
            }
            _ => {}
        }

        let initial_lab_kind = initial_lab
            .as_deref()
            .and_then(|id| crate::lab::LabKind::parse(id, crate::lab::TrimLevel::Slight))
            .or_else(|| {
                (initial_scan || matches!(initial_panel.as_deref(), Some("lab")))
                    .then_some(crate::lab::LabKind::Trim(crate::lab::TrimLevel::Slight))
            });
        let initial_scope = if initial_lab_kind.is_some() {
            let (text, sel) = editor.read_with(cx, |ed, _| {
                (ed.doc().text().to_string(), ed.doc().selection())
            });
            crate::lab::MenuScope::from_selection(&text, sel).chosen_range()
        } else {
            None
        };
        if let Some(kind) = initial_lab_kind {
            if initial_scan {
                ui.lab = LabPhase::Reading {
                    kind,
                    scope: initial_scope.clone(),
                };
            } else if initial_lab.is_none() && matches!(initial_panel.as_deref(), Some("lab")) {
                let (text, sel) = editor.read_with(cx, |ed, _| {
                    (ed.doc().text().to_string(), ed.doc().selection())
                });
                let scope = crate::lab::MenuScope::from_selection(&text, sel.clone());
                ui.lab_menu = Some(crate::lab::LabMenu::open(0, scope, sel));
            } else {
                ui.lab = LabPhase::Reading {
                    kind,
                    scope: initial_scope.clone(),
                };
            }
        }

        let mut window_prefs = loaded_prefs.clone();
        window_prefs.read_mode = initial_read;
        let init_now = cx.background_executor().now();
        let me_close = cx.entity().downgrade();
        w.on_window_should_close(cx, move |_w, cx| {
            if let Some(win) = me_close.upgrade() {
                win.update(cx, |this, cx| this.flush_pending_draft(cx));
            }
            true
        });
        cx.on_release(|this: &mut AppWindow, cx: &mut App| {
            this.flush_pending_draft(cx);
        })
        .detach();
        let quit_sub = cx.on_app_quit(|this: &mut AppWindow, cx: &mut Context<AppWindow>| {
            this.flush_pending_draft(cx);
            async {}
        });
        let mut win = AppWindow {
            app: app.clone(),
            window_id,
            storage: store,
            draft_pending: false,
            draft_task: None,
            draft_delay: crate::window_services::DRAFT_DEBOUNCE,
            _quit_sub: quit_sub,
            word_count_cache: chrome::WordCountCache::default(),
            applied_translucency: window_prefs.translucent,
            prefs: window_prefs,
            ui,
            editor,
            _editor_sub: editor_sub,
            _context_menu_keys: context_menu_keys,
            overlay_kind: None,
            overlay_return_focus: None,
            settings_focus: cx.focus_handle(),
            palette_view: cx.new(|cx| Palette::new(cx)),
            picker_view: cx.new(|cx| QuickPicker::new(cx)),
            shortcuts_view: cx.new(|cx| Shortcuts::new(cx)),
            lab_guide_view: cx.new(|cx| LabGuide::new(cx)),
            export_view: cx.new(|cx| Export::new(cx)),
            share_view: cx.new(|cx| Share::new(cx)),
            link_view: cx.new(|cx| Link::new(cx)),
            context_view: cx.new(|cx| ContextMenu::new(cx)),
            palette_recent: Vec::new(),
            export_format: Default::default(),
            palette_field,
            _palette_sub: palette_sub,
            picker_field,
            _picker_sub: picker_sub,
            link_field,
            _link_sub: link_sub,
            alternatives_panel,
            _alternatives_sub: alternatives_sub,
            overflow_panel,
            _overflow_sub: overflow_sub,
            review_panel,
            _review_sub: review_sub,
            lab_menu_view,
            _lab_menu_sub: lab_menu_sub,
            lab_card_view,
            _lab_card_sub: lab_card_sub,
            lab_run: 0,
            lab_cancel: None,
            lab_reading_started_at: initial_scan.then_some(init_now),
            lab_reading_model: initial_scan
                .then(|| crate::window_lab::configured_lab_model(&loaded_prefs))
                .flatten(),
            lab_smoke_elapsed_secs: initial_lab_elapsed,
            alt_request_seq: 0,
            alt_cancel: None,
            alt_ai_task: None,
            #[cfg(feature = "test-support")]
            last_alt_request: None,
            cached_reviews: Vec::new(),
            cached_active_review: None,
            hovered_review_id: None,
            overlay_motion: Motion::Hidden,
            tooltip: chrome::TooltipState::new(init_now),
            _tooltip_timer: None,
            tooltip_wake_at: None,
            linkedin: chrome::LinkedInGag::new(loaded_prefs.linkedin_joke, init_now),
            explosions: crate::fx_explosion::ExplosionFx::new(),
            theme_transition: crate::theme_transition::ThemeTransitionState::new(&loaded_prefs),
            sound: app.effects.sound_backend(loaded_prefs.sound),
            tone: sound::ToneSession::new(),
            tone_vid: None,
            caret_enabled: initial_caret,
            status_note: crate::status_note::StatusNoteState::default(),
            lab_reveal: None,
            lab_hovered_mark: None,
            lab_pinned_mark: None,
        };
        if initial_panel.as_deref() == Some("link") {
            let win = cx.entity().downgrade();
            w.on_next_frame(move |w, cx| {
                if let Some(window) = win.upgrade() {
                    window.update(cx, |this, cx| {
                        this.run_command("link", w, cx);
                    });
                }
            });
        }
        if initial_panel.as_deref() == Some("link-hover") {
            let win = cx.entity().downgrade();
            w.on_next_frame(move |_, cx| {
                if let Some(window) = win.upgrade() {
                    window.update(cx, |this, cx| {
                        this.editor.update(cx, |ed, cx| {
                            if ed.hover_first_link() {
                                cx.notify();
                            }
                        });
                        cx.notify();
                    });
                }
            });
        }
        win.sound.prepare();
        win.style_fields(cx);
        drop(win.pull_workspace_reviews(cx));
        win.sync_sidebar_props(cx);
        if win.ui.left_drawer.is_some() {
            win.sync_alt_field_text(cx);
        }
        if initial_scan_progress.is_some() {
            win.editor.update(cx, |ed, _| {
                ed.set_smoke_scan_progress(initial_scan_progress)
            });
        }
        if app.is_smoke && initial_selection_morph.is_some() {
            win.editor.update(cx, |ed, _| {
                ed.set_smoke_selection_morph(initial_selection_morph)
            });
        }
        if app.is_smoke {
            win.editor.update(cx, |ed, _| {
                if let Some(yank) = ed.doc_mut().take_last_yank() {
                    ed.set_smoke_yank_flash(yank.range, yank.linewise, 0.30, init_now);
                }
            });
        }
        if let Some(kind) = initial_lab_kind
            && !initial_scan
            && initial_lab.is_some()
        {
            let text = win.editor.read(cx).doc().text().to_string();
            let found = crate::lab::offline_suggestions(&text, kind, initial_scope);
            win.deliver_lab(found, cx);
            if initial_walk {
                let fx = win.ui.lab.walk();
                win.run_lab_effect(fx, cx);
            }
        }
        if app.is_smoke {
            match initial_panel.as_deref() {
                Some("overflow-select") => {
                    // Select "Every sentence is a choice" inside the second Overflow paragraph.
                    let ovf = win.overflow_panel.read(cx).input_text(cx);
                    let sel = ovf
                        .find("Every sentence is a choice")
                        .or_else(|| ovf.find("every sentence is a choice"))
                        .map(|s| s..(s + "Every sentence is a choice".len()))
                        .or_else(|| (!ovf.is_empty()).then_some(0..ovf.len().min(22)));
                    win.overflow_panel.update(cx, |p, cx| {
                        p.set_smoke_focus(true, sel, false, cx);
                    });
                }
                Some("overflow-vim") => {
                    let ovf = win.overflow_panel.read(cx).input_text(cx);
                    let pos = ovf
                        .find("Every sentence")
                        .or_else(|| ovf.find("An opening"))
                        .unwrap_or(0);
                    win.overflow_panel.update(cx, |p, cx| {
                        p.set_smoke_focus(true, Some(pos..pos), false, cx);
                    });
                }
                Some("overflow-vim-visual") => {
                    let ovf = win.overflow_panel.read(cx).input_text(cx);
                    let sel = ovf
                        .find("Spare lines wait here.")
                        .map(|s| s..(s + "Spare lines wait here.".len()))
                        .or_else(|| (!ovf.is_empty()).then_some(0..ovf.len()));
                    win.overflow_panel.update(cx, |p, cx| {
                        p.set_smoke_focus(true, sel, true, cx);
                    });
                }
                _ => {}
            }
        }
        win.sync_lab_views(cx);
        win.sync_workspace(cx);
        startup_trace::mark("build_app_window_done");
        win
    })
}
