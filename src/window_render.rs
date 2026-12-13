//! Window layout composition (`Render for AppWindow`) and window construction (`build_app_window`).

use std::sync::Arc;

use editor::VimMode;
use gpui::{prelude::*, *};

use crate::chrome::{ChromeState, VimModeLabel};
use crate::control::review::Status as ReviewStatus;
use crate::editor_view::{
    AlternateMarks, CaretVisibility, EditorLabView, EditorMode, EditorViewOptions, RenderMode,
};
use crate::panels::{LabState, PanelAction, PanelCallback};
use crate::state::{ActiveDrawer, ActiveOverlay, LabPhase};
use crate::{AppWindow, chrome, design, menubar, open_document_window, panels};

impl Render for AppWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let (reviews, active_review_id) = self.pull_workspace_reviews(cx);
        let palette = chrome::palette_from_theme(self.prefs.current_theme());
        design::set_palette(palette);

        // Register overlay autofocus targets BEFORE syncing `overlay_focus` so the scope
        // owns initial focus, overlay switches, and restore without any competing UiEffect.
        design::focus::clear_autofocus();
        match &self.ui.overlay {
            ActiveOverlay::Palette(_) => self.palette_field.read(cx).autofocus(),
            ActiveOverlay::Link(_) => self.link_field.read(cx).autofocus(),
            _ => {}
        }
        let overlay_tag = self
            .ui
            .overlay
            .is_open()
            .then_some(self.ui.overlay.kind_name());
        self.overlay_focus.sync_tag(overlay_tag, w, cx);

        let panel_t = if self.app.is_smoke {
            if matches!(self.ui.drawer, ActiveDrawer::Alternatives(_)) {
                1.0
            } else {
                0.0
            }
        } else {
            self.panel_anim.value_at(now)
        };
        let overflow_t = if self.app.is_smoke {
            if matches!(self.ui.drawer, ActiveDrawer::Overflow) {
                1.0
            } else {
                0.0
            }
        } else {
            self.overflow_anim.value_at(now)
        };
        let review_t = if self.app.is_smoke {
            if matches!(self.ui.drawer, ActiveDrawer::Review) {
                1.0
            } else {
                0.0
            }
        } else {
            self.review_anim.value_at(now)
        };

        if !self.app.is_smoke
            && (self.panel_anim.is_active_at(now)
                || self.overflow_anim.is_active_at(now)
                || self.review_anim.is_active_at(now)
                || self.overlay_anim.is_active_at(now))
        {
            w.request_animation_frame();
        }

        let left_inset = panel_t * self.prefs.sidebar_width;
        let right_inset =
            (review_t * self.prefs.review_width()).max(overflow_t * self.prefs.sidebar_width);

        // Push current render options into the EditorView entity.
        let lab_view = match &self.ui.lab {
            LabPhase::Closed => EditorLabView::Closed,
            LabPhase::Scanning { .. } => EditorLabView::Scanning {
                started: self.lab_scan_started,
            },
            LabPhase::Active { suggestions, .. } => EditorLabView::Active {
                suggestions: suggestions.clone(),
            },
        };
        let opts = EditorViewOptions {
            prefs: self.prefs.clone(),
            mode: if self.ui.read {
                EditorMode::ReadOnly
            } else {
                EditorMode::Edit
            },
            marks: if self.ui.alternates_on {
                AlternateMarks::Shown
            } else {
                AlternateMarks::Hidden
            },
            left_inset,
            right_inset,
            active_panel_vid: self.ui.active_alternatives().map(|a| a.vid.clone()),
            panel_dim_t: panel_t,
            reviews: reviews.clone(),
            active_review: active_review_id.clone(),
            lab: lab_view,
            caret: if self.caret_enabled {
                CaretVisibility::Shown
            } else {
                CaretVisibility::Hidden
            },
            render_mode: if self.app.is_smoke {
                RenderMode::SmokeSnapshot
            } else {
                RenderMode::Interactive
            },
        };
        self.editor.update(cx, |ed, _| {
            ed.set_options_silent(opts);
        });

        let doc_snapshot = self.editor.read(cx).doc().clone();
        let review_open_count = reviews
            .iter()
            .filter(|r| r.status == ReviewStatus::Open)
            .count();
        let doc_sel = doc_snapshot.selection();
        let selection_active = !doc_sel.is_empty();
        let words: usize = if selection_active {
            doc_snapshot.text()[doc_sel.clone()]
                .split_whitespace()
                .count()
        } else {
            doc_snapshot
                .blocks()
                .iter()
                .map(|b| b.text().split_whitespace().count())
                .sum()
        };
        let chars: usize = if selection_active {
            doc_snapshot.text()[doc_sel].chars().count()
        } else {
            doc_snapshot
                .blocks()
                .iter()
                .map(|b| b.text().chars().count())
                .sum()
        };
        let vim_mode = match doc_snapshot.vim_mode() {
            VimMode::Off => None,
            VimMode::Insert => Some(VimModeLabel::Insert),
            VimMode::Normal => Some(VimModeLabel::Normal),
            VimMode::Visual => Some(VimModeLabel::Visual),
            VimMode::VisualLine => Some(VimModeLabel::VisualLine),
        };
        let chrome_state = ChromeState {
            dark: palette.dark,
            read: self.ui.read,
            words,
            chars: Some(chars),
            selection_active,
            alternates_on: self.ui.alternates_on,
            drawer: self.ui.drawer.clone(),
            lab: self.ui.lab.clone(),
            review_open_count,
            vim_mode,
            ui_scale: self.prefs.ui_scale,
        };

        let win_entity = cx.entity();
        let on_action: PanelCallback = Arc::new(move |action, w, cx| {
            win_entity.update(cx, |this, cx| this.handle_panel_action(action, w, cx));
        });

        let bg =
            palette.bg_hsla_translucent(self.prefs.translucent, self.prefs.translucent_strength);

        let mut root = design::focus::root(div().relative().size_full().overflow_hidden().bg(bg))
            // Native macOS menu bar action dispatch.
            .on_action(cx.listener(|this, _: &menubar::AboutApp, _, cx| {
                this.message = "Thought Box RS 0.1.0 (Rust + GPUI)".into();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::CheckForUpdates, w, cx| {
                this.run_command("settings", w, cx);
                this.handle_panel_action(PanelAction::CheckUpdatesNow, w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::OpenSettings, w, cx| {
                this.run_command("settings", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::NewWindow, w, cx| {
                this.run_command("new", w, cx);
            }))
            .on_action(cx.listener(|this, _: &menubar::OpenFile, w, cx| {
                this.run_command("open", w, cx);
            }))
            .on_action(cx.listener(|this, _: &menubar::CloseWindow, w, cx| {
                this.run_command("close", w, cx);
            }))
            .on_action(cx.listener(|this, _: &menubar::SaveFile, w, cx| {
                this.run_command("save", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::SaveFileAs, w, cx| {
                this.run_command("save-as", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::PostTwitter, w, cx| {
                this.run_command("post", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::PostThreads, w, cx| {
                this.run_command("post.threads", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::PostLinkedIn, w, cx| {
                this.run_command("post.linkedin", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ExportObsidian, w, cx| {
                this.run_command("export.obsidian", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::UndoAction, w, cx| {
                this.run_command("undo", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::RedoAction, w, cx| {
                this.run_command("redo", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleBold, w, cx| {
                this.run_command("bold", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleItalic, w, cx| {
                this.run_command("italic", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleUnderline, w, cx| {
                this.run_command("underline", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleCode, w, cx| {
                this.run_command("code", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::EditLink, w, cx| {
                this.run_command("link", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::Heading1, w, cx| {
                this.run_command("heading.1", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::Heading2, w, cx| {
                this.run_command("heading.2", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::Heading3, w, cx| {
                this.run_command("heading.3", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleCodeBlock, w, cx| {
                this.run_command("codeblock", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleQuote, w, cx| {
                this.run_command("quote", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleBulletList, w, cx| {
                this.run_command("list.bullet", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleNumberedList, w, cx| {
                this.run_command("list.number", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::TogglePalette, w, cx| {
                this.run_command("palette", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleReadMode, w, cx| {
                this.run_command("read", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleAlternates, w, cx| {
                this.run_command("alternates", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleOverflow, w, cx| {
                this.run_command("overflow", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleReview, w, cx| {
                this.run_command("review", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleSource, w, cx| {
                this.run_command("source", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::FontLarger, w, cx| {
                this.run_command("view.fontLarger", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::FontSmaller, w, cx| {
                this.run_command("view.fontSmaller", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::FontReset, w, cx| {
                this.run_command("view.fontReset", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleVim, w, cx| {
                this.run_command("vim.toggle", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleTranslucent, w, cx| {
                this.handle_panel_action(PanelAction::ToggleTranslucent, w, cx);
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleAlternatives, w, cx| {
                this.run_command("alternatives", w, cx);
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &menubar::TriggerAiAlternatives, w, cx| {
                    this.run_command("ai-alternatives", w, cx);
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|this, _: &menubar::ToggleGhost, w, cx| {
                this.run_command("ghost", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::StashOverflow, w, cx| {
                this.run_command("stash", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ToggleLab, w, cx| {
                this.run_command("lab", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::MinimizeWindow, w, cx| {
                this.run_command("minimize", w, cx);
            }))
            .on_action(cx.listener(|_, _: &menubar::ZoomWindow, w, _| {
                w.zoom_window();
            }))
            .on_action(cx.listener(|_, _: &menubar::BringAllToFront, _, cx| {
                cx.activate(true);
            }))
            .on_action(cx.listener(|this, _: &menubar::ShowShortcuts, w, cx| {
                this.run_command("shortcuts", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::ShowWelcome, _, cx| {
                open_document_window(this.app.clone(), None, true, cx);
            }))
            // LAYER 0: Native GPUI EditorView entity (owns its own FocusHandle, KeyContext & ListState).
            .child(self.editor.clone());

        // LAYER 1 (z-10): Sidebars UNDER chrome so wordcount, Vim badge & corner icons stay bright above them.
        // Attach `drawer_focus` + `capture_any_mouse_down` directly onto the positioned sidebar element `el`
        // so clicks anywhere inside the drawer (not a 0x0 wrapper) focus the sidebar without leaking to EditorView.
        let drawer_el: Option<Div> = match &self.ui.drawer {
            ActiveDrawer::None => None,
            ActiveDrawer::Alternatives(alt) => {
                let slide_x = -self.prefs.sidebar_width * (1.0 - panel_t);
                let variant_count = doc_snapshot
                    .groups()
                    .get(&alt.vid)
                    .map_or(0, |g| g.variants.len());
                let draft_text = if alt.focused_row >= variant_count {
                    self.alt_field.read(cx).text().to_string()
                } else {
                    String::new()
                };
                Some(
                    panels::alternatives_view(
                        &palette,
                        &self.prefs,
                        &doc_snapshot,
                        &self.alts_state,
                        &draft_text,
                        on_action.clone(),
                    )
                    .left(px(slide_x))
                    .child(
                        div()
                            .absolute()
                            .left(px(16.0))
                            .bottom(px(52.0))
                            .w(px((self.prefs.sidebar_width - 32.0).max(120.0)))
                            .child(self.alt_field.clone()),
                    ),
                )
            }
            ActiveDrawer::Overflow => Some(
                panels::overflow_view(
                    &palette,
                    &self.prefs,
                    &doc_snapshot,
                    self.selected_overflow,
                    on_action.clone(),
                )
                .opacity(0.15 + 0.85 * overflow_t)
                .child(
                    div()
                        .absolute()
                        .left(px(16.0))
                        .right(px(16.0))
                        .top(px(72.0))
                        .bottom(px(48.0))
                        .child(self.overflow_field.clone()),
                ),
            ),
            ActiveDrawer::Review => Some(
                panels::review_view(
                    &palette,
                    &self.prefs,
                    &reviews,
                    active_review_id.as_deref(),
                    on_action.clone(),
                )
                .opacity(0.15 + 0.85 * review_t),
            ),
        };
        if let Some(el) = drawer_el {
            root = root.child(
                el.track_focus(&self.drawer_focus)
                    .key_context("Drawer")
                    .capture_any_mouse_down(cx.listener(|this, _, w, cx| {
                        if matches!(this.ui.drawer, ActiveDrawer::Overflow) {
                            this.overflow_field.update(cx, |f, cx| f.focus_end(w, cx));
                            cx.notify();
                        }
                    }))
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                        let key = e.keystroke.key.as_str();
                        if key == "escape"
                            && matches!(this.ui.drawer, ActiveDrawer::Alternatives(_))
                        {
                            let fx = this.ui.close_drawer();
                            this.apply_effects(fx, w, cx);
                            w.prevent_default();
                            cx.stop_propagation();
                            cx.notify();
                            return;
                        }
                        // Global shortcuts still work when focused in a sidebar field (never Vim).
                        if let Some(chord) = crate::keystroke_to_chord(&e.keystroke)
                            && let Some(command) = this
                                .prefs
                                .keybindings
                                .command_for(&chord)
                                .map(str::to_string)
                            && matches!(
                                command.as_str(),
                                "palette"
                                    | "alternatives"
                                    | "overflow"
                                    | "review"
                                    | "source"
                                    | "shortcuts"
                                    | "lab"
                                    | "save"
                                    | "open"
                            )
                        {
                            this.run_command(&command, w, cx);
                            w.prevent_default();
                            cx.stop_propagation();
                            cx.notify();
                        }
                    })),
            );
        }

        // LAYER 2 (z-20): Chrome & corner icons ABOVE sidebars.
        root = root
            .child(chrome::chrome_with_palette(&chrome_state, &palette))
            .child(
                div()
                    .absolute()
                    .left(px(chrome::WORDCOUNT_LEFT))
                    .top(px(chrome::WORDCOUNT_TOP))
                    .w(px(160.0))
                    .h(px(28.0))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, w, cx| {
                            cx.stop_propagation();
                            this.run_command("read", w, cx);
                            cx.notify();
                        }),
                    ),
            );

        if !self.ui.read {
            root = root
                .child(design::motion::with_tooltip(
                    div()
                        .id("chrome-shortcuts-btn")
                        .absolute()
                        .right(px(chrome::SHORTCUTS_RIGHT))
                        .top(px(chrome::SHORTCUTS_TOP))
                        .w(px(chrome::ICON_WIDE_WIDTH))
                        .h(px(chrome::ICON_WIDE_HEIGHT))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| {
                                cx.stop_propagation();
                                this.run_command("shortcuts", w, cx);
                                cx.notify();
                            }),
                        ),
                    "Shortcuts",
                ))
                .child(design::motion::with_tooltip(
                    div()
                        .id("chrome-save-btn")
                        .absolute()
                        .left(px(chrome::SAVE_LEFT))
                        .bottom(px(chrome::BOTTOM_LEFT_OFFSET))
                        .w(px(chrome::ICON_SQUARE_SIZE))
                        .h(px(chrome::ICON_SQUARE_SIZE))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| {
                                cx.stop_propagation();
                                this.run_command("save", w, cx);
                                cx.notify();
                            }),
                        ),
                    "Save",
                ))
                .child(design::motion::with_tooltip(
                    div()
                        .id("chrome-open-btn")
                        .absolute()
                        .left(px(chrome::OPEN_LEFT))
                        .bottom(px(chrome::BOTTOM_LEFT_OFFSET))
                        .w(px(chrome::ICON_SQUARE_SIZE))
                        .h(px(chrome::ICON_SQUARE_SIZE))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| {
                                cx.stop_propagation();
                                this.run_command("open", w, cx);
                                cx.notify();
                            }),
                        ),
                    "Open",
                ))
                .child(design::motion::with_tooltip(
                    div()
                        .id("chrome-share-btn")
                        .absolute()
                        .left(px(chrome::SHARE_LEFT))
                        .bottom(px(chrome::BOTTOM_LEFT_OFFSET))
                        .w(px(chrome::ICON_SQUARE_SIZE))
                        .h(px(chrome::ICON_SQUARE_SIZE))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| {
                                cx.stop_propagation();
                                this.run_command("share", w, cx);
                                cx.notify();
                            }),
                        ),
                    "Share",
                ))
                .child(
                    div()
                        .absolute()
                        .left(relative(0.5))
                        .ml(px(chrome::LAB_CENTER_OFFSET_X))
                        .bottom(px(chrome::LAB_BOTTOM))
                        .w(px(chrome::LAB_WIDTH))
                        .h(px(chrome::LAB_HEIGHT))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| {
                                cx.stop_propagation();
                                this.run_command("lab", w, cx);
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .left(relative(0.5))
                        .ml(px(chrome::ALTERNATES_CENTER_OFFSET_X))
                        .bottom(px(chrome::ALTERNATES_BOTTOM))
                        .w(px(chrome::ICON_WIDE_WIDTH))
                        .h(px(chrome::ICON_WIDE_HEIGHT))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| {
                                cx.stop_propagation();
                                this.run_command("alternates", w, cx);
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .right(px(chrome::REVIEW_RIGHT))
                        .bottom(px(chrome::BOTTOM_RIGHT_OFFSET))
                        .w(px(chrome::ICON_WIDE_WIDTH))
                        .h(px(chrome::ICON_WIDE_HEIGHT))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| {
                                cx.stop_propagation();
                                this.run_command("review", w, cx);
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .right(px(chrome::OVERFLOW_RIGHT))
                        .bottom(px(chrome::BOTTOM_RIGHT_OFFSET))
                        .w(px(chrome::ICON_WIDE_WIDTH))
                        .h(px(chrome::ICON_WIDE_HEIGHT))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| {
                                cx.stop_propagation();
                                this.run_command("overflow", w, cx);
                                cx.notify();
                            }),
                        ),
                );
        }

        // LAYER 3 (z-30): Lab floating bar / walk card.
        if self.ui.lab.is_open() {
            let lab_state = LabState {
                mode: self.ui.lab.mode().to_string(),
                trim_percent: self.ui.lab.trim_percent(),
                suggestions: self.ui.lab.suggestions().to_vec(),
                walk_index: self.ui.lab.walk_index(),
                scanning: self.ui.lab.is_scanning(),
                scan_y: 260.0,
                scope_words: match &self.ui.lab {
                    LabPhase::Active { scope_words, .. } => *scope_words,
                    _ => None,
                },
                total_words: words,
            };
            if lab_state.walk_index.is_some() {
                root = root.child(panels::lab_walk_card_view(
                    &palette,
                    &self.prefs,
                    &lab_state,
                    on_action.clone(),
                ));
            } else {
                root = root.child(panels::lab_bar_view(
                    &palette,
                    &self.prefs,
                    &lab_state,
                    on_action.clone(),
                ));
            }
        }

        // LAYER 4 (z-40): Focus-trapped, occluded modal overlay (strictly mutually exclusive!).
        if self.ui.overlay.is_open() {
            let overlay_el: Div = match &self.ui.overlay {
                ActiveOverlay::None => div(),
                ActiveOverlay::Palette(st) => {
                    // Register palette TextField as autofocus target inside DialogFocus trap.
                    self.palette_field.read(cx).autofocus();
                    let card = panels::command_palette_view_scrolled(
                        &palette,
                        &self.prefs,
                        st,
                        Some(&self.palette_scroll),
                        on_action.clone(),
                    );
                    div().absolute().inset_0().child(card).child(
                        div()
                            .absolute()
                            .left(relative(0.5))
                            .ml(px(-266.0))
                            .top(px(152.0))
                            .w(px(470.0))
                            .bg(palette.popover_hsla())
                            .child(self.palette_field.clone()),
                    )
                }
                ActiveOverlay::Shortcuts => {
                    panels::shortcuts_card_view(&palette, &self.prefs, on_action.clone())
                }
                ActiveOverlay::SettingsModal(st) => {
                    panels::settings_view(&palette, &self.prefs, st, on_action.clone())
                }
                ActiveOverlay::Source(st) => panels::source_overlay_view(
                    &palette,
                    &self.prefs,
                    &doc_snapshot,
                    st,
                    on_action.clone(),
                ),
                ActiveOverlay::Share { .. } => design::dialog::scrim()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, w, cx| {
                            cx.stop_propagation();
                            let fx = this.ui.close_overlay();
                            this.apply_effects(fx, w, cx);
                            cx.notify();
                        }),
                    )
                    .child(panels::share_popover_view(
                        &palette,
                        &self.prefs,
                        on_action.clone(),
                    )),
                ActiveOverlay::Link(st) => {
                    self.link_field.read(cx).autofocus();
                    let pop =
                        panels::link_popover_view(&palette, &self.prefs, st, on_action.clone());
                    design::dialog::scrim()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| {
                                cx.stop_propagation();
                                let fx = this.ui.close_overlay();
                                this.apply_effects(fx, w, cx);
                                cx.notify();
                            }),
                        )
                        .child(pop)
                        .child(
                            div()
                                .absolute()
                                .left(px(st.x.max(12.0) + 15.0))
                                .top(px(st.y.max(40.0) + 11.0))
                                .w(px(260.0))
                                .bg(palette.popover_hsla())
                                .child(self.link_field.clone()),
                        )
                }
                ActiveOverlay::ContextMenu { menu, .. } => {
                    panels::context_menu_view(&palette, &self.prefs, menu, on_action)
                }
            };

            root = root.child(
                design::focus::trap(
                    div()
                        .absolute()
                        .inset_0()
                        .key_context("Dialog")
                        .on_key_down(cx.listener(Self::handle_overlay_key)),
                    &self.overlay_focus.handle,
                )
                .child(overlay_el),
            );
        }

        if !self.message.is_empty() {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(52.0))
                    .left(px(21.0))
                    .font_family(chrome::MONO_FONT)
                    .text_size(px(11.0))
                    .text_color(palette.accent_hsla())
                    .child(self.message.clone()),
            );
        }

        root
    }
}
