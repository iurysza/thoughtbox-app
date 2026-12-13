//! Window layout composition (`Render for AppWindow`) and window construction (`build_app_window`).

use std::sync::Arc;

use editor::VimMode;
use gpui::{prelude::*, *};

use crate::chrome::{ChromeControl, ChromeState, LinkedInEvent, VimModeLabel};
use crate::control::review::Status as ReviewStatus;
use crate::editor_view::{
    AlternateMarks, CaretVisibility, EditorLabView, EditorMode, EditorViewOptions, RenderMode,
};
use crate::panels::{LabState, PanelAction, PanelCallback};
use crate::state::{ActiveOverlay, LabPhase};
use crate::{AppWindow, chrome, design, menubar, open_document_window, panels};

fn chrome_hover_listener(
    ctl: ChromeControl,
    cx: &mut Context<AppWindow>,
) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    cx.listener(move |this, &hovered: &bool, _, cx| {
        let now = cx.background_executor().now();
        if hovered {
            this.tooltip.attend_enter(ctl, &this.prefs.keybindings, now);
        } else {
            this.tooltip.attend_leave(ctl, now);
        }
        cx.notify();
    })
}

fn chrome_click_listener(
    cmd: &'static str,
    cx: &mut Context<AppWindow>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, _, w, cx| {
        let now = cx.background_executor().now();
        this.tooltip.clear_note(now);
        w.prevent_default();
        cx.stop_propagation();
        this.run_command(cmd, w, cx);
        cx.notify();
    })
}

impl Render for AppWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.applied_translucency != self.prefs.translucent {
            self.applied_translucency = self.prefs.translucent;
            w.set_background_appearance(if self.prefs.translucent {
                WindowBackgroundAppearance::Blurred
            } else {
                WindowBackgroundAppearance::Opaque
            });
        }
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

        let left_inset = self.alternatives_panel.read(cx).current_inset(now);
        let panel_t = if self.prefs.sidebar_width > 1.0 {
            (left_inset / self.prefs.sidebar_width).clamp(0.0, 1.0)
        } else {
            0.0
        };

        if !self.app.is_smoke
            && (self.alternatives_panel.read(cx).is_animating(now)
                || self.overflow_panel.read(cx).is_animating(now)
                || self.review_panel.read(cx).is_animating(now)
                || self.overlay_anim.is_active_at(now)
                || self.tooltip.is_animating(now)
                || self.linkedin.is_animating(now))
        {
            w.request_animation_frame();
        }

        // Push current render options into the EditorView entity.
        let lab_view = match &self.ui.lab {
            LabPhase::Closed => EditorLabView::Closed,
            LabPhase::Scanning { .. } => EditorLabView::Scanning {
                started: self.lab_scan_started,
            },
            LabPhase::Active {
                suggestions,
                walk_index,
                ..
            } => EditorLabView::Active {
                suggestions: suggestions.clone(),
                walk_index: *walk_index,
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
        let (words, chars, selection_active) = chrome::count_document_and_selection(&doc_snapshot);
        let vim_mode = match doc_snapshot.vim_mode() {
            VimMode::Off => None,
            VimMode::Insert => Some(VimModeLabel::Insert),
            VimMode::Normal => Some(VimModeLabel::Normal),
            VimMode::Visual => Some(VimModeLabel::Visual),
            VimMode::VisualLine => Some(VimModeLabel::VisualLine),
        };
        let share_active = matches!(self.ui.overlay, ActiveOverlay::Share { .. });
        let chrome_state = ChromeState {
            dark: palette.dark,
            read: self.ui.read,
            words,
            chars: Some(chars),
            selection_active,
            alternates_on: self.ui.alternates_on,
            share_active,
            right_drawer: self.ui.right_drawer,
            lab: self.ui.lab.clone(),
            review_open_count,
            vim_mode,
            hovered: self.tooltip.hovered(),
            ui_scale: self.prefs.ui_scale,
        };

        let win_entity = cx.entity();
        let on_action: PanelCallback = Arc::new(move |action, w, cx| {
            win_entity.update(cx, |this, cx| this.handle_panel_action(action, w, cx));
        });

        let bg =
            palette.bg_hsla_translucent(self.prefs.translucent, self.prefs.translucent_strength);

        let mut root = design::focus::root(div().relative().size_full().overflow_hidden().bg(bg))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| {
                let now = cx.background_executor().now();
                match this.linkedin.on_mouse_move(
                    e.position,
                    w.viewport_size(),
                    this.ui.read,
                    this.app.is_smoke,
                    now,
                ) {
                    LinkedInEvent::None => {}
                    LinkedInEvent::Fled => cx.notify(),
                    LinkedInEvent::BlownUp => {
                        this.app.effects.play_thump(this.prefs.sound, &this.sound);
                        cx.notify();
                    }
                }
            }))
            // Window bubble phase: Esc closes open Alternatives even when focus is back in the
            // editor (`web/src/features/panel.ts:480-484`), while NEVER closing Overflow/Review.
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" && !this.ui.overlay.is_open() {
                    if this.ui.lab.is_open() {
                        this.ui.lab = LabPhase::Closed;
                        w.prevent_default();
                        cx.stop_propagation();
                        cx.notify();
                    } else if this.ui.left_drawer.is_some() {
                        let fx = this.ui.close_alternatives();
                        this.apply_effects(fx, w, cx);
                        w.prevent_default();
                        cx.stop_propagation();
                        cx.notify();
                    }
                }
            }))
            // Native macOS menu bar action dispatch.
            .on_action(cx.listener(|this, _: &menubar::AboutApp, _, cx| {
                this.message = "Thought Box RS 0.1.0 (Rust + GPUI)".into();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::CheckForUpdates, w, cx| {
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
                this.prefs.translucent = !this.prefs.translucent;
                this.commit_prefs(w, cx);
                cx.notify();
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

        // LAYER 1 (z-10): Dedicated sidebar entities UNDER chrome so wordcount & corner icons stay above.
        // Only mount each sidebar's positioned container while visible/animating so closed drawers
        // never occlude editor clicks or take flex space from `EditorView`.
        if self.alternatives_panel.read(cx).is_visible(now) {
            let w = self.alternatives_panel.read(cx).current_width(now);
            root = root.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(w))
                    .overflow_hidden()
                    .child(self.alternatives_panel.clone()),
            );
        }
        if self.overflow_panel.read(cx).is_visible(now) {
            let w = self.overflow_panel.read(cx).current_width(now);
            root = root.child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(w))
                    .overflow_hidden()
                    .child(self.overflow_panel.clone()),
            );
        }
        if self.review_panel.read(cx).is_visible(now) {
            let w = self.review_panel.read(cx).current_width(now);
            root = root.child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(w))
                    .overflow_hidden()
                    .child(self.review_panel.clone()),
            );
        }

        // LAYER 2 (z-20): Chrome & corner icons ABOVE sidebars.
        let viewport = w.viewport_size();
        let linkedin_pos = if self.linkedin.is_visible(self.ui.read) {
            self.linkedin.position(viewport, now)
        } else {
            None
        };

        root = root
            .child(chrome::chrome_with_palette(&chrome_state, &palette))
            .child(
                div()
                    .id("chrome-wordcount-btn")
                    .absolute()
                    .left(px(chrome::WORDCOUNT_LEFT))
                    .top(px(chrome::WORDCOUNT_TOP))
                    .w(px(160.0))
                    .h(px(28.0))
                    .cursor_pointer()
                    .on_hover(chrome_hover_listener(ChromeControl::WordCount, cx))
                    .on_mouse_down(MouseButton::Left, chrome_click_listener("read", cx)),
            );

        if !self.ui.read {
            if let Some((li_left, li_bottom)) = linkedin_pos {
                root = root.child(chrome::linkedin_button(
                    li_left,
                    li_bottom,
                    palette.dim_icon_hsla(),
                ));
            }
            if self.ui.right_drawer == crate::state::RightDrawer::None {
                root = root.child(
                    div()
                        .id("chrome-shortcuts-btn")
                        .absolute()
                        .right(px(chrome::SHORTCUTS_RIGHT))
                        .top(px(chrome::SHORTCUTS_TOP))
                        .w(px(chrome::ICON_WIDE_WIDTH))
                        .h(px(chrome::ICON_WIDE_HEIGHT))
                        .cursor_pointer()
                        .on_hover(chrome_hover_listener(ChromeControl::Shortcuts, cx))
                        .on_mouse_down(MouseButton::Left, chrome_click_listener("shortcuts", cx)),
                );
            }
            root = root
                .child(
                    div()
                        .id("chrome-save-btn")
                        .absolute()
                        .left(px(chrome::SAVE_LEFT))
                        .bottom(px(chrome::BOTTOM_LEFT_OFFSET))
                        .w(px(chrome::ICON_SQUARE_SIZE))
                        .h(px(chrome::ICON_SQUARE_SIZE))
                        .cursor_pointer()
                        .on_hover(chrome_hover_listener(ChromeControl::Save, cx))
                        .on_mouse_down(MouseButton::Left, chrome_click_listener("save", cx)),
                )
                .child(
                    div()
                        .id("chrome-open-btn")
                        .absolute()
                        .left(px(chrome::OPEN_LEFT))
                        .bottom(px(chrome::BOTTOM_LEFT_OFFSET))
                        .w(px(chrome::ICON_SQUARE_SIZE))
                        .h(px(chrome::ICON_SQUARE_SIZE))
                        .cursor_pointer()
                        .on_hover(chrome_hover_listener(ChromeControl::Open, cx))
                        .on_mouse_down(MouseButton::Left, chrome_click_listener("open", cx)),
                )
                .child(
                    div()
                        .id("chrome-share-btn")
                        .absolute()
                        .left(px(chrome::SHARE_LEFT))
                        .bottom(px(chrome::BOTTOM_LEFT_OFFSET))
                        .w(px(chrome::ICON_SQUARE_SIZE))
                        .h(px(chrome::ICON_SQUARE_SIZE))
                        .cursor_pointer()
                        .on_hover(chrome_hover_listener(ChromeControl::Share, cx))
                        .on_mouse_down(MouseButton::Left, chrome_click_listener("share", cx)),
                )
                .child(
                    div()
                        .id("chrome-lab-btn")
                        .absolute()
                        .left(relative(0.5))
                        .ml(px(chrome::LAB_CENTER_OFFSET_X))
                        .bottom(px(chrome::LAB_BOTTOM))
                        .w(px(chrome::LAB_WIDTH))
                        .h(px(chrome::LAB_HEIGHT))
                        .cursor_pointer()
                        .on_hover(chrome_hover_listener(ChromeControl::Lab, cx))
                        .on_mouse_down(MouseButton::Left, chrome_click_listener("lab", cx)),
                )
                .child(
                    div()
                        .id("chrome-alternates-btn")
                        .absolute()
                        .left(relative(0.5))
                        .ml(px(chrome::ALTERNATES_CENTER_OFFSET_X))
                        .bottom(px(chrome::ALTERNATES_BOTTOM))
                        .w(px(chrome::ICON_WIDE_WIDTH))
                        .h(px(chrome::ICON_WIDE_HEIGHT))
                        .cursor_pointer()
                        .on_hover(chrome_hover_listener(ChromeControl::Alternates, cx))
                        .on_mouse_down(MouseButton::Left, chrome_click_listener("alternates", cx)),
                )
                .child(
                    div()
                        .id("chrome-review-btn")
                        .absolute()
                        .right(px(chrome::REVIEW_RIGHT))
                        .bottom(px(chrome::BOTTOM_RIGHT_OFFSET))
                        .w(px(chrome::ICON_WIDE_WIDTH))
                        .h(px(chrome::ICON_WIDE_HEIGHT))
                        .cursor_pointer()
                        .on_hover(chrome_hover_listener(ChromeControl::Review, cx))
                        .on_mouse_down(MouseButton::Left, chrome_click_listener("review", cx)),
                )
                .child(
                    div()
                        .id("chrome-overflow-btn")
                        .absolute()
                        .right(px(chrome::OVERFLOW_RIGHT))
                        .bottom(px(chrome::BOTTOM_RIGHT_OFFSET))
                        .w(px(chrome::ICON_WIDE_WIDTH))
                        .h(px(chrome::ICON_WIDE_HEIGHT))
                        .cursor_pointer()
                        .on_hover(chrome_hover_listener(ChromeControl::Overflow, cx))
                        .on_mouse_down(MouseButton::Left, chrome_click_listener("overflow", cx)),
                );
        }

        if let Some(tip) =
            self.tooltip
                .visible_tooltip(self.ui.read, share_active, &self.prefs.keybindings, now)
        {
            root = root.child(chrome::tooltip_view(
                &tip,
                viewport,
                &palette,
                self.prefs.ui_scale,
            ));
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
                    let palette_rows = panels::build_palette_rows(
                        &st.query,
                        &self.prefs,
                        &doc_snapshot,
                        reviews.len(),
                        &self.ui.lab,
                        false,
                    );
                    let card = panels::command_palette_view_scrolled(
                        &palette,
                        &self.prefs,
                        st,
                        &palette_rows,
                        Some(&self.palette_scroll),
                        on_action.clone(),
                    );
                    let mut layer = div().absolute().inset_0().child(card);
                    if !self.app.is_smoke {
                        layer = layer.child(
                            div()
                                .absolute()
                                .left(relative(0.5))
                                .ml(px(-266.0))
                                .top(px(152.0))
                                .w(px(470.0))
                                .bg(palette.popover_hsla())
                                .child(self.palette_field.clone()),
                        );
                    }
                    layer
                }
                ActiveOverlay::Shortcuts => {
                    panels::shortcuts_card_view(&palette, &self.prefs, on_action.clone())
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
                ActiveOverlay::ContextMenu { menu, selected } => {
                    panels::context_menu_view(&palette, &self.prefs, menu, *selected, on_action)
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
