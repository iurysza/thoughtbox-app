//! Window construction (`WindowInit`, `build_app_window`) and entity subscriptions.

use editor::Editor;
use gpui::*;

use crate::anim::Tween;
use crate::design::dialog::DialogFocus;
use crate::editor_view::{
    CaretVisibility, EditorMode, EditorView, EditorViewEvent, EditorViewOptions, RenderMode,
};
use crate::panels::{
    AlternativesPanelState, CommandPaletteState, ContextMenuState, LinkPopoverState, PanelAction,
    SettingsState, SettingsTab, SourceOverlayState,
};
use crate::state::{ActiveDrawer, ActiveOverlay, LabPhase, UiState};
use crate::text_field::{TextField, TextFieldEvent};
use crate::{AppWindow, SharedApp, chrome, panels, prefs, sound, state, storage, studio};

pub(crate) struct WindowInit {
    pub app: SharedApp,
    pub doc: Editor,
    pub store: Option<storage::Storage>,
    pub loaded_prefs: prefs::Prefs,
    pub window_id: String,
    pub initial_read: bool,
    pub initial_panel: Option<String>,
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
                    let (target_label, has_target, is_ghosted, can_ghost, can_stash) =
                        win.editor.read_with(cx, |ed, _| {
                            let sel = ed.doc().selection();
                            let has_sel = !sel.is_empty();
                            let i = sel.start;
                            let ghosted = ed
                                .doc()
                                .spans()
                                .into_iter()
                                .any(|s| s.ghost && s.range.start <= i && i < s.range.end);
                            let target = ed.doc().target();
                            (
                                target.as_ref().map(|t| t.text.clone()),
                                target.is_some(),
                                ghosted,
                                has_sel || ghosted,
                                has_sel,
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
                    let fx = win
                        .ui
                        .open_overlay(ActiveOverlay::ContextMenu { menu, selected: 0 }, cur_focus);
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
                        let count = panels::filtered_commands(&st.query).len();
                        if count > 0 {
                            st.selected_index = (st.selected_index + 1) % count;
                        }
                    }
                    TextFieldEvent::Up => {
                        let count = panels::filtered_commands(&st.query).len();
                        if count > 0 {
                            st.selected_index = if st.selected_index == 0 {
                                count - 1
                            } else {
                                st.selected_index - 1
                            };
                        }
                    }
                    TextFieldEvent::Submit => {
                        let cmds = panels::filtered_commands(&st.query);
                        if let Some(def) = cmds.get(st.selected_index) {
                            let cmd = def.command.to_string();
                            let fx = win.ui.close_overlay();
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

        let alt_field = cx.new(|cx| {
            let mut f = TextField::new(&palette, cx);
            f.set_placeholder("new or ??");
            f.set_wrap(false);
            f
        });
        let alt_sub = cx.subscribe_in(&alt_field, w, |win: &mut AppWindow, _, ev, w, cx| {
            let Some(vid) = win.ui.active_alternatives().map(|a| a.vid.clone()) else {
                return;
            };
            let variant_count = win
                .editor
                .read(cx)
                .doc()
                .groups()
                .get(&vid)
                .map_or(0, |g| g.variants.len());
            // Total rows = existing variants + 1 empty draft row (ORIGINAL-BEHAVIOUR.md §1–2).
            let row_count = variant_count + 1;
            match ev {
                TextFieldEvent::Changed(text) => {
                    let row = win.ui.active_alternatives().map_or(0, |a| a.focused_row);
                    if row < variant_count {
                        win.editor.update(cx, |ed, cx| {
                            if ed.doc_mut().edit_variant(&vid, row, text) {
                                ed.sync_list_len();
                                cx.notify();
                            }
                        });
                    } else {
                        win.alts_state.draft_input = text.clone();
                    }
                }
                TextFieldEvent::Up => {
                    let prev_row = win.ui.active_alternatives().map_or(0, |a| a.focused_row);
                    if prev_row >= variant_count {
                        win.alts_state.draft_input.clear();
                    }
                    if let Some(alt) = win.ui.active_alternatives_mut() {
                        let next = alt.step_row(-1, row_count);
                        if next < variant_count {
                            win.editor.update(cx, |ed, cx| {
                                ed.doc_mut().activate(&vid, next);
                                cx.notify();
                            });
                        }
                    }
                    win.sync_alt_field_text(cx);
                }
                TextFieldEvent::Down => {
                    if let Some(alt) = win.ui.active_alternatives_mut() {
                        let next = alt.step_row(1, row_count);
                        if next < variant_count {
                            win.editor.update(cx, |ed, cx| {
                                ed.doc_mut().activate(&vid, next);
                                cx.notify();
                            });
                        }
                    }
                    win.sync_alt_field_text(cx);
                }
                TextFieldEvent::Submit => {
                    let row = win.ui.active_alternatives().map_or(0, |a| a.focused_row);
                    if row < variant_count {
                        // Return on an existing variant row moves to the empty draft row
                        // without adding stale draft text (web/src/features/panel.ts:456-466).
                        if let Some(alt) = win.ui.active_alternatives_mut() {
                            alt.focused_row = variant_count;
                        }
                        win.alts_state.draft_input.clear();
                        win.alt_field.update(cx, |f, cx| f.set_text_to_end("", cx));
                    } else {
                        let txt = win.alt_field.read(cx).text().trim().to_string();
                        if txt == "??" {
                            win.add_ai_alternatives(w, cx);
                        } else if !txt.is_empty() {
                            win.handle_panel_action(PanelAction::AddVariantText(txt), w, cx);
                            let next_draft_row = win
                                .editor
                                .read(cx)
                                .doc()
                                .groups()
                                .get(&vid)
                                .map_or(0, |g| g.variants.len());
                            if let Some(alt) = win.ui.active_alternatives_mut() {
                                alt.focused_row = next_draft_row;
                            }
                            win.alts_state.draft_input.clear();
                            win.alt_field.update(cx, |f, cx| f.set_text_to_end("", cx));
                        }
                    }
                }
                TextFieldEvent::Cancel => {
                    win.alts_state.draft_input.clear();
                    let fx = win.ui.close_drawer();
                    win.apply_effects(fx, w, cx);
                }
                _ => {}
            }
            cx.notify();
        });

        let initial_overflow_text = editor.read(cx).doc().overflow().to_string();
        let overflow_field = cx.new(|cx| {
            let mut f = TextField::new(&palette, cx);
            f.set_placeholder("Drop lines here…");
            f.set_multiline(true);
            f.set_wrap(true);
            f.set_text_to_end(initial_overflow_text, cx);
            f
        });
        let overflow_sub =
            cx.subscribe_in(&overflow_field, w, |win: &mut AppWindow, _, ev, _w, cx| {
                if let TextFieldEvent::Changed(text) = ev {
                    win.editor.update(cx, |ed, _| {
                        ed.doc_mut().set_overflow(text.clone());
                    });
                    win.after_edit(cx);
                    cx.notify();
                }
            });

        let mut ui = UiState {
            read: initial_read,
            alternates_on: true,
            ..UiState::default()
        };
        match initial_panel.as_deref() {
            Some("alternatives") => {
                let vid = editor
                    .read(cx)
                    .doc()
                    .alternatives()
                    .first()
                    .map(|g| g.id.clone())
                    .unwrap_or_default();
                ui.drawer = ActiveDrawer::Alternatives(state::AltPanelState::open(vid, false));
            }
            Some("overflow") => ui.drawer = ActiveDrawer::Overflow,
            Some("review") => ui.drawer = ActiveDrawer::Review,
            Some("palette") => {
                ui.overlay = ActiveOverlay::Palette(CommandPaletteState::default());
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

        let panel_init = if matches!(ui.drawer, ActiveDrawer::Alternatives(_)) {
            1.0
        } else {
            0.0
        };
        let overflow_init = if matches!(ui.drawer, ActiveDrawer::Overflow) {
            1.0
        } else {
            0.0
        };
        let review_init = if matches!(ui.drawer, ActiveDrawer::Review) {
            1.0
        } else {
            0.0
        };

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
            drawer_focus: cx.focus_handle(),
            palette_scroll: ScrollHandle::new(),
            palette_field,
            _palette_sub: palette_sub,
            link_field,
            _link_sub: link_sub,
            alt_field,
            _alt_sub: alt_sub,
            overflow_field,
            _overflow_sub: overflow_sub,
            cached_reviews: Vec::new(),
            cached_active_review: None,
            selected_overflow: None,
            alts_state: AlternativesPanelState::default(),
            lab_scan_started: init_now,
            panel_anim: Tween::settled_at(panel_init, init_now),
            overflow_anim: Tween::settled_at(overflow_init, init_now),
            review_anim: Tween::settled_at(review_init, init_now),
            overlay_anim: Tween::settled_at(overlay_init, init_now),
            last_overlay_kind: initial_overlay_kind,
            sound: if app.is_hermetic {
                sound::Sound::silent()
            } else {
                sound::Sound::new(loaded_prefs.sound)
            },
            tone: sound::ToneSession::new(),
            caret_enabled: initial_caret,
            message: String::new(),
        };
        win.style_fields(cx);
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
