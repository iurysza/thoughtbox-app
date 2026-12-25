//! Window layout composition (`Render for AppWindow`) and window construction (`build_app_window`).

use std::sync::Arc;

use editor::VimMode;
use gpui::{prelude::*, *};

use crate::chrome::{ChromeControl, ChromeState, LinkedInEvent, VimModeLabel};
use crate::control::review::Status as ReviewStatus;
use crate::editor_view::{
    AlternateMarks, CaretVisibility, ClipboardMode, EditorMode, EditorViewOptions, OverflowLanding,
    PredictionPolicy, RenderMode,
};
use crate::panels::{PanelAction, PanelCallback};
use crate::state::{ActiveOverlay, RightDrawer};
use crate::{AppWindow, chrome, design, menubar, open_document_window};

fn chrome_hover_listener(
    ctl: ChromeControl,
    cx: &mut Context<AppWindow>,
) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    cx.listener(move |this, &hovered: &bool, _, cx| {
        let now = cx.background_executor().now();
        let changed = if hovered {
            this.tooltip.attend_enter(ctl, &this.prefs.keybindings, now)
        } else {
            this.tooltip.attend_leave(ctl, now)
        };
        if changed {
            this.schedule_tooltip_wake(cx);
            cx.notify();
        }
    })
}

fn chrome_click_listener(
    cmd: &'static str,
    cx: &mut Context<AppWindow>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, _, w, cx| {
        let now = cx.background_executor().now();
        this.tooltip.dismiss_for_click(now);
        this.schedule_tooltip_wake(cx);
        w.prevent_default();
        cx.stop_propagation();
        if cmd != "alternatives" {
            this.dismiss_alternatives_on_outside_click(false, w, cx);
        }
        this.run_command(cmd, w, cx);
        cx.notify();
    })
}

impl AppWindow {
    fn next_chrome_wake_at(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        [
            self.tooltip.next_wake_at(now),
            self.status_note.next_wake_at(now),
            self.next_lab_reading_wake_at(now),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub(crate) fn schedule_tooltip_wake(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        self.tooltip.tick(now);
        self.status_note.tick(now);
        let Some(wake_at) = self.next_chrome_wake_at(now) else {
            self._tooltip_timer = None;
            self.tooltip_wake_at = None;
            return;
        };
        if self.tooltip_wake_at == Some(wake_at) && self._tooltip_timer.is_some() {
            return;
        }
        let delay = wake_at.saturating_duration_since(now);
        self.tooltip_wake_at = Some(wake_at);
        self._tooltip_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            if let Err(err) = this.update(cx, |win, cx| {
                let now = cx.background_executor().now();
                win._tooltip_timer = None;
                win.tooltip_wake_at = None;
                win.tooltip.tick(now);
                win.status_note.tick(now);
                if matches!(win.ui.lab, crate::lab::LabPhase::Reading { .. }) {
                    win.sync_lab_views(cx);
                }
                // Re-arm immediately if the OS timer woke slightly early, if an expired
                // status note just transitioned an active hover into `Pending`, or if a
                // later chrome/status-note deadline is still pending.
                win.schedule_tooltip_wake(cx);
                cx.notify();
            }) {
                eprintln!("thoughtbox: tooltip wake skipped closed window: {err}");
            }
        }));
    }
}

impl Render for AppWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        self.tooltip.tick(now);
        self.status_note.tick(now);
        if self.next_chrome_wake_at(now) != self.tooltip_wake_at
            || (self.tooltip_wake_at.is_some() && self._tooltip_timer.is_none())
        {
            self.schedule_tooltip_wake(cx);
        }
        let fallback_origin = if self.ui.overlay.is_open() {
            crate::theme_transition::PALETTE_ORIGIN_UV
        } else {
            crate::theme_transition::DEFAULT_ORIGIN_UV
        };
        self.theme_transition.sync_prefs(
            &self.prefs,
            true,
            fallback_origin,
            cx.reduce_motion(),
            self.app.is_smoke,
            now,
        );
        // Capture any previous-frame theme snapshot BEFORE updating translucency appearance,
        // so opaque <-> translucent switches preserve the prior frame's exact alpha channel.
        let theme_iris_frame = self.theme_transition.prepare_frame(w, now);
        if self.applied_translucency != self.prefs.translucent {
            self.applied_translucency = self.prefs.translucent;
            w.set_background_appearance(if self.prefs.translucent {
                WindowBackgroundAppearance::Blurred
            } else {
                WindowBackgroundAppearance::Opaque
            });
        }
        self.explosions.prune(now);
        let (reviews, active_review_id) = self.pull_workspace_reviews(cx);
        let palette = chrome::palette_from_theme(self.prefs.current_theme());
        design::set_palette(palette);

        self.sync_overlay(w, cx);

        let left_inset = self.alternatives_panel.read(cx).current_inset(now);
        let panel_t = if self.prefs.sidebar_width > 1.0 {
            (left_inset / self.prefs.sidebar_width).clamp(0.0, 1.0)
        } else {
            0.0
        };

        if !self.app.is_smoke
            && (self.alternatives_panel.read(cx).is_animating(now)
                || self.alternatives_panel.read(cx).is_asking_animating()
                || self.overflow_panel.read(cx).is_animating(now)
                || self.review_panel.read(cx).is_animating(now)
                || self.overlay_motion.animating(now)
                || self.lab_menu_view.read(cx).is_animating(now)
                || self.lab_card_view.read(cx).is_animating(now)
                || self.tooltip.is_animating(now)
                || self.linkedin.is_animating(now)
                || self.explosions.is_active(now)
                || self.theme_transition.is_animating(now)
                || self.editor.read(cx).is_lab_scan_animating()
                || self.editor.read(cx).is_yank_flash_animating(now)
                || self.editor.read(cx).is_smooth_scroll_animating(now)
                || self.editor.read(cx).is_review_flash_animating(now)
                || self.editor.read(cx).is_hover_tint_animating(now))
        {
            w.request_animation_frame();
        }

        // Push current render options into the EditorView entity.
        let overflow_open = self.ui.right_drawer == RightDrawer::Overflow
            && !self.ui.read
            && !self.ui.overlay.is_open()
            && self.ui.left_drawer.is_none();
        let overflow_focused = overflow_open && self.overflow_panel.read(cx).is_focused(w, cx);
        let overflow_landing = if overflow_open {
            if overflow_focused && let Some(preview) = self.overflow_panel.read(cx).preview_text(cx)
            {
                OverflowLanding::Preview(preview)
            } else {
                OverflowLanding::CaretOnly
            }
        } else {
            OverflowLanding::Inactive
        };
        let lab_view = self.editor_lab_view();
        let opts = EditorViewOptions {
            prefs: self.prefs.clone(),
            mode: if self.ui.read {
                EditorMode::ReadMode
            } else {
                EditorMode::Edit
            },
            marks: if self.ui.alternates_on {
                AlternateMarks::Shown
            } else {
                AlternateMarks::Hidden
            },
            active_panel_vid: self.ui.active_alternatives().map(|a| a.vid.clone()),
            active_panel_rows: if self.ui.active_alternatives().is_some() {
                self.alternatives_panel.read(cx).listed_rows()
            } else {
                0
            },
            panel_dim_t: panel_t,
            reviews: reviews.clone(),
            active_review: active_review_id.clone(),
            hovered_review: self.hovered_review_id.clone(),
            lab: lab_view,
            caret: if self.caret_enabled && self.ui.active_alternatives().is_none() {
                CaretVisibility::Shown
            } else {
                CaretVisibility::Hidden
            },
            render_mode: if self.app.is_smoke {
                RenderMode::SmokeSnapshot
            } else {
                RenderMode::Interactive
            },
            clipboard: if self.app.is_live() {
                ClipboardMode::Live
            } else {
                ClipboardMode::Hermetic
            },
            predictions: if self.ui.overlay.is_open() || self.ui.lab_menu.is_some() {
                PredictionPolicy::Suppressed
            } else {
                PredictionPolicy::Enabled
            },
            overflow_drawer: self.overflow_drawer_visibility(),
            overflow_landing,
        };
        let is_smoke = self.app.is_smoke;
        let suppress_link_hover = self.ui.overlay.is_open() || self.ui.lab_menu.is_some();
        self.editor.update(cx, |ed, cx| {
            let landing_changed = ed.overflow_landing() != &opts.overflow_landing;
            ed.set_options_silent(opts);
            if suppress_link_hover {
                ed.clear_hovered_link_silent();
            }
            if landing_changed
                || (!is_smoke
                    && (ed.is_lab_scan_animating()
                        || ed.is_yank_flash_animating(now)
                        || ed.is_smooth_scroll_animating(now)
                        || ed.is_review_flash_animating(now)
                        || ed.is_hover_tint_animating(now)))
            {
                cx.notify();
            }
        });
        self.settle_lab_reveal(w, cx);

        let review_open_count = reviews
            .iter()
            .filter(|r| r.status == ReviewStatus::Open)
            .count();
        let (words, chars, selection_active, vim_mode, vim_pending, overflow_has_content) = {
            let ed = self.editor.read(cx);
            let doc = ed.doc();
            let (words, chars, selection_active) = self.word_count_cache.count(doc);
            let (active_vim_mode, active_vim_pending) = if overflow_focused && self.prefs.vim_mode {
                let ovf = self.overflow_panel.read(cx);
                (ovf.vim_mode(cx), ovf.vim_pending(cx))
            } else {
                (doc.vim_mode(), doc.vim_pending())
            };
            let vim_mode = match active_vim_mode {
                VimMode::Off => None,
                VimMode::Insert => Some(VimModeLabel::Insert),
                VimMode::Normal => Some(VimModeLabel::Normal),
                VimMode::Visual => Some(VimModeLabel::Visual),
                VimMode::VisualLine => Some(VimModeLabel::VisualLine),
            };
            (
                words,
                chars,
                selection_active,
                vim_mode,
                active_vim_pending,
                !doc.overflow().trim().is_empty(),
            )
        };
        let share_active = matches!(self.ui.overlay, ActiveOverlay::Share { .. });
        let chrome_state = ChromeState {
            dark: palette.dark,
            translucent: self.prefs.translucent,
            read: self.ui.read,
            words,
            chars: Some(chars),
            selection_active,
            alternates_on: self.ui.alternates_on,
            share_active,
            right_drawer: self.ui.right_drawer,
            overflow_has_content,
            lab: self.ui.lab.clone(),
            lab_menu_active: self.ui.lab_menu.is_some(),
            review_open_count,
            vim_mode,
            vim_pending: vim_pending.clone(),
            hovered: self.tooltip.hovered(),
            ui_scale: self.prefs.ui_scale,
        };

        let win_entity = cx.entity().downgrade();
        let on_action: PanelCallback = Arc::new(move |action, w, cx| {
            if let Some(window) = win_entity.upgrade() {
                window.update(cx, |this, cx| this.handle_panel_action(action, w, cx));
            }
        });

        let bg =
            palette.bg_hsla_translucent(self.prefs.translucent, self.prefs.translucent_strength);

        let mut root = design::focus::root(
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .bg(bg)
                .cursor_default(),
        )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| {
                this.update_lab_hover(e.position, e.dragging(), cx);
                let now = cx.background_executor().now();
                let viewport = w.viewport_size();
                let reduced_motion =
                    this.app.is_smoke || this.prefs.motion == crate::prefs::Motion::Reduced;
                let pre_pos = this.linkedin.position(viewport, now);
                match this.linkedin.on_mouse_move(
                    e.position,
                    viewport,
                    this.ui.read,
                    reduced_motion,
                    now,
                ) {
                    LinkedInEvent::None => {}
                    LinkedInEvent::Fled => cx.notify(),
                    LinkedInEvent::BlownUp => {
                        if let Some((left, bottom)) = pre_pos {
                            let vh = f32::from(viewport.height).max(64.0);
                            let rect_bottom = vh - bottom;
                            let rect_top = rect_bottom - chrome::ICON_SQUARE_SIZE;
                            this.explosions.burst(
                                &[crate::fx_explosion::BurstLine {
                                    left,
                                    top: rect_top,
                                    right: left + chrome::ICON_SQUARE_SIZE,
                                    bottom: rect_bottom,
                                }],
                                reduced_motion,
                                now,
                            );
                        }
                        this.app.effects.play_boom(&this.prefs, &this.sound);
                        cx.notify();
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, w, cx| {
                    this.dismiss_alternatives_on_outside_click(true, w, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, w, cx| {
                    this.dismiss_alternatives_on_outside_click(false, w, cx);
                }),
            )
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                this.bubble_input(&e.keystroke, w, cx);
            }))
            // Native macOS menu bar action dispatch.
            .on_action(cx.listener(|this, _: &menubar::AboutApp, _, cx| {
                this.set_brief_note(format!("Thoughtbox {}", env!("CARGO_PKG_VERSION")), cx);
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
            .on_action(cx.listener(|this, _: &menubar::QuitApp, w, cx| {
                this.run_command("quit", w, cx);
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
            .on_action(cx.listener(|this, _: &menubar::PastePlainAction, w, cx| {
                this.run_command("paste.plain", w, cx);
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
            .on_action(cx.listener(|this, _: &menubar::ToggleCodeBlock, w, cx| { this.run_command("codeblock", w, cx); cx.notify(); }))
            .on_action(cx.listener(|this, _: &menubar::ToggleQuote, w, cx| { this.run_command("quote", w, cx); cx.notify(); }))
            .on_action(cx.listener(|this, _: &menubar::ToggleBulletList, w, cx| { this.run_command("list.bullet", w, cx); cx.notify(); }))
            .on_action(cx.listener(|this, _: &menubar::ToggleNumberedList, w, cx| { this.run_command("list.number", w, cx); cx.notify(); }))
            .on_action(cx.listener(|this, _: &menubar::ToggleTaskList, w, cx| { this.run_command("list.task", w, cx); cx.notify(); }))
            .on_action(cx.listener(|this, _: &menubar::ToggleTaskChecked, w, cx| { this.run_command("task.toggle", w, cx); cx.notify(); }))
            .on_action(cx.listener(|this, _: &menubar::FormatMarkdown, w, cx| { this.run_command("format.markdown", w, cx); cx.notify(); }))
            .on_action(cx.listener(|this, _: &menubar::TogglePalette, w, cx| {
                this.run_command("palette", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::PickTheme, w, cx| {
                this.run_command("view.pickTheme", w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &menubar::PickFont, w, cx| {
                this.run_command("view.pickFont", w, cx);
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

        // LAYER 0.5: Non-interactive top/bottom editor fade cursor strips + top-right Shortcuts
        // icon (`⌨`) painted strictly BEHIND right sidebars (`Review` / `Overflow`) so opening a
        // right drawer covers `⌨` cleanly without shifting or reflowing editor prose.
        let chrome_band_h = crate::editor_view::metrics::SCROLL_FADE_SOLID_PX;
        let right_drawer_cover = self
            .overflow_panel
            .read(cx)
            .visible_width(now)
            .max(self.review_panel.read(cx).visible_width(now));
        let shortcuts_alpha = chrome::shortcuts_visibility_alpha(right_drawer_cover);
        if shortcuts_alpha <= 0.001
            && self
                .tooltip
                .clear_hover_control(ChromeControl::Shortcuts, now)
        {
            self.schedule_tooltip_wake(cx);
        }

        root = root
            .child(
                div()
                    .id("chrome-top-strip")
                    .absolute()
                    .left_0()
                    .right_0()
                    .top_0()
                    .h(px(chrome_band_h))
                    .cursor_default(),
            )
            .child(
                div()
                    .id("chrome-bottom-strip")
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(chrome_band_h))
                    .cursor_default(),
            );
        if !self.ui.read {
            if let Some(shortcuts_visual) =
                chrome::shortcuts_layer(&chrome_state, &palette, shortcuts_alpha)
            {
                root = root.child(shortcuts_visual);
            }
            // Mounted strictly BEHIND Layer 1 right sidebars so `Review` / `Overflow`
            // naturally occlude pointer & hover hits whenever open.
            root = root.child(
                div()
                    .id("chrome-shortcuts-btn")
                    .absolute()
                    .right(px(chrome::SHORTCUTS_RIGHT - 4.0))
                    .top(px(chrome::SHORTCUTS_TOP - 4.0))
                    .w(px(chrome::ICON_WIDE_WIDTH + 8.0))
                    .h(px(chrome::ICON_WIDE_HEIGHT + 8.0))
                    .cursor_pointer()
                    .on_hover(chrome_hover_listener(ChromeControl::Shortcuts, cx))
                    .on_mouse_down(MouseButton::Left, chrome_click_listener("shortcuts", cx)),
            );
        }

        // LAYER 1 (z-10): Dedicated sidebar overlays ABOVE `⌨` and UNDER bottom/left chrome so
        // wordcount & bottom-right drawer toggles (`☑` / Overflow) stay visible and clickable.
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
                    .cursor_default()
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
                    .cursor_default()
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
                    .cursor_default()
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

        let ui_scale = if self.prefs.ui_scale.is_finite() && self.prefs.ui_scale > 0.0 {
            self.prefs.ui_scale
        } else {
            1.0
        };
        let wordcount_text =
            chrome::format_wordcount_selection(words, Some(chars), selection_active);
        let wordcount_w =
            (wordcount_text.len() as f32 * chrome::WORDCOUNT_FONT_SIZE * 0.68 * ui_scale + 16.0)
                .max(120.0);
        let wordcount_h = (chrome::WORDCOUNT_LINE_HEIGHT * ui_scale + 8.0).max(28.0);

        root = root
            .child(chrome::chrome_with_palette(&chrome_state, &palette))
            .child(
                div()
                    .id("chrome-wordcount-btn")
                    .absolute()
                    .left(px(chrome::WORDCOUNT_LEFT))
                    .top(px(chrome::WORDCOUNT_TOP))
                    .w(px(wordcount_w))
                    .h(px(wordcount_h))
                    .cursor_pointer()
                    .on_hover(chrome_hover_listener(ChromeControl::WordCount, cx))
                    .on_mouse_down(MouseButton::Left, chrome_click_listener("read", cx)),
            );

        if !self.ui.read {
            if let Some(mode) = vim_mode {
                let badge_text = chrome::format_vim_badge(mode, &vim_pending);
                let badge_w =
                    (badge_text.len() as f32 * chrome::WORDCOUNT_FONT_SIZE * 0.72 * ui_scale
                        + 16.0)
                        .max(64.0);
                let badge_h = chrome::WORDCOUNT_LINE_HEIGHT * ui_scale + 4.0;
                root = root.child(
                    div()
                        .id("chrome-vim-badge")
                        .absolute()
                        .left(px(chrome::WORDCOUNT_LEFT))
                        .top(px(chrome::TITLEBAR_HEIGHT + 22.0 + 20.0 * ui_scale))
                        .w(px(badge_w))
                        .h(px(badge_h))
                        .cursor_default(),
                );
            }
            if let Some((li_left, li_bottom)) = linkedin_pos {
                root = root.child(
                    chrome::linkedin_button(li_left, li_bottom, palette.dim_icon_hsla())
                        .cursor_pointer(),
                );
            }
            root = root
                .child(
                    div()
                        .id("chrome-share-btn")
                        .absolute()
                        .left(px(chrome::SHARE_LEFT - 4.0))
                        .bottom(px(chrome::BOTTOM_LEFT_OFFSET - 4.0))
                        .w(px(chrome::ICON_SQUARE_SIZE + 8.0))
                        .h(px(chrome::ICON_SQUARE_SIZE + 8.0))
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
                        .ml(px(chrome::ALTERNATES_CENTER_OFFSET_X - 4.0))
                        .bottom(px(chrome::ALTERNATES_BOTTOM - 4.0))
                        .w(px(chrome::ICON_WIDE_WIDTH + 8.0))
                        .h(px(chrome::ICON_WIDE_HEIGHT + 8.0))
                        .cursor_pointer()
                        .on_hover(chrome_hover_listener(ChromeControl::Alternates, cx))
                        .on_mouse_down(MouseButton::Left, chrome_click_listener("alternates", cx)),
                )
                .child(
                    div()
                        .id("chrome-review-btn")
                        .absolute()
                        .right(px(chrome::REVIEW_RIGHT - 4.0))
                        .bottom(px(chrome::BOTTOM_RIGHT_OFFSET - 4.0))
                        .w(px(chrome::ICON_WIDE_WIDTH + 8.0))
                        // Extra +2px top reach covers the open-count amber badge cleanly.
                        .h(px(chrome::ICON_WIDE_HEIGHT + 10.0))
                        .cursor_pointer()
                        .on_hover(chrome_hover_listener(ChromeControl::Review, cx))
                        .on_mouse_down(MouseButton::Left, chrome_click_listener("review", cx)),
                )
                .child(
                    div()
                        .id("chrome-overflow-btn")
                        .absolute()
                        .right(px(chrome::OVERFLOW_RIGHT - 4.0))
                        .bottom(px(chrome::BOTTOM_RIGHT_OFFSET - 4.0))
                        .w(px(chrome::ICON_WIDE_WIDTH + 8.0))
                        .h(px(chrome::ICON_WIDE_HEIGHT + 8.0))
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

        // Floating inline link URL tooltip (visible in Edit Mode and Read Mode, suppressed
        // whenever an overlay/menu is open or the editor is dragging/scrolling).
        if let Some(link) = self.active_link_tip(cx)
            && let Some(tip) = chrome::link_tooltip_view(
                &link.href,
                link.bounds,
                viewport,
                &palette,
                self.prefs.ui_scale,
            )
        {
            root = root.child(tip);
        }

        // LAYER 3 (z-30): Lab reason tooltip, Lab pass card and passive Lab menu (`Cmd+K`).
        if let Some((reason, anchor)) = self.active_lab_tip(cx)
            && let Some(tip) = crate::ui::lab::lab_tip_view(
                &reason,
                anchor,
                viewport,
                self.lab_card_view.read(cx).painted_top(),
                &palette,
                self.prefs.ui_scale,
            )
        {
            root = root.child(tip);
        }
        root = root
            .child(self.lab_card_view.clone())
            .child(self.lab_menu_view.clone());

        if let Some(layer) = self.render_overlay(&palette, &on_action, cx) {
            root = root.child(layer);
        }

        // Status line: top centre under the title bar, clear of every bottom control, the
        // Lab card and its hints. Brief confirmations auto-clear quickly (3 s); error and
        // fallback notes stay for 10 s, pause while hovered, and dismiss on click.
        if let Some(note_text) = self.status_note.text() {
            let is_error = self.status_note.is_error();
            let pill = div()
                .id("status-message-pill")
                .debug_selector(|| "status-message-pill".into())
                .max_w(px(560.0))
                .px(px(10.0))
                .py(px(3.0))
                .rounded(px(6.0))
                .bg(palette.popover_hsla())
                .border_1()
                .border_color(palette.popover_edge_hsla())
                .font_family(chrome::MONO_FONT)
                .text_size(px(11.0))
                .text_color(palette.accent_hsla())
                .truncate()
                .when(is_error, |d| {
                    d.cursor_pointer()
                        .on_hover(cx.listener(|this, &hovered: &bool, _, cx| {
                            let now = cx.background_executor().now();
                            if this.status_note.set_hovered(hovered, now) {
                                this.schedule_tooltip_wake(cx);
                                cx.notify();
                            }
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| {
                                w.prevent_default();
                                cx.stop_propagation();
                                let now = cx.background_executor().now();
                                let dismissed_status = this.status_note.dismiss();
                                let dismissed_tip = this.tooltip.dismiss_note(now);
                                if dismissed_status || dismissed_tip {
                                    this.schedule_tooltip_wake(cx);
                                    cx.notify();
                                }
                            }),
                        )
                })
                .when(!is_error, |d| d.cursor_default())
                .child(note_text.to_string());
            root = root.child(
                div()
                    .id("status-message")
                    .debug_selector(|| "status-message".into())
                    .absolute()
                    .top(px(chrome::TITLEBAR_HEIGHT + 14.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(pill),
            );
        }

        // LAYER 4 (topmost): Non-interactive particle FX overlay (`web/src/fx/explosion.ts`).
        if self.explosions.is_active(now) {
            let frame = self.explosions.sample_frame(now);
            root = root.child(crate::fx_explosion::overlay_view(frame));
        }

        // LAYER 5 (post-process): Native Metal Radial Iris Bloom theme transition (0 cost when idle).
        root = root.children(crate::window_frame::client_frame(palette.text_hsla(), w));
        if let Some(frame) = theme_iris_frame {
            root = root.child(crate::theme_transition::overlay_view(frame));
        }

        root
    }
}

/// Space the Lab card is assumed to take at the window bottom before it has painted.
const LAB_CARD_FALLBACK_CLEARANCE: f32 = 190.0;
/// Gap kept between the active mark and the top of the Lab card.
const LAB_CARD_GAP: f32 = 24.0;

impl AppWindow {
    /// Active inline-link hover target when no overlay or menu suppresses it.
    pub(crate) fn active_link_tip(&self, cx: &App) -> Option<crate::editor_view::HoveredLink> {
        if self.ui.overlay.is_open() || self.ui.lab_menu.is_some() {
            return None;
        }
        let ed = self.editor.read(cx);
        if ed.is_scroll_stale() {
            return None;
        }
        ed.hovered_link().cloned()
    }

    /// Walkthrough: scrolls the active mark into the calm band above the Lab card, over a
    /// few frames while layout catches up, then stops.
    fn settle_lab_reveal(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        use crate::editor_view::view::BandScroll;
        let Some((range, tries)) = self.lab_reveal.clone() else {
            return;
        };
        let vh = w.viewport_size().height;
        let clearance = match self.lab_card_view.read(cx).painted_top() {
            Some(top) => (vh - top + px(LAB_CARD_GAP)).max(px(0.0)),
            None => px(LAB_CARD_FALLBACK_CLEARANCE),
        };
        let outcome = self.editor.update(cx, |ed, cx| {
            if range.end > ed.doc().text().len() {
                return BandScroll::Settled;
            }
            let out = ed.scroll_range_into_band(range.clone(), clearance, vh);
            if out != BandScroll::Settled {
                cx.notify();
            }
            out
        });
        // A painted card means the clearance is real; settle only once it is known.
        let card_known = self.lab_card_view.read(cx).painted_top().is_some();
        self.lab_reveal = match outcome {
            BandScroll::Settled if card_known || tries == 0 => None,
            _ if tries == 0 => None,
            _ => Some((range, tries - 1)),
        };
        if self.lab_reveal.is_some() {
            w.request_animation_frame();
        }
    }
}

impl AppWindow {
    fn render_overlay(
        &mut self,
        palette: &chrome::ThemePalette,
        on_action: &PanelCallback,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use crate::ui::{
            context_menu::ContextMenuProps,
            export::ExportProps,
            lab_guide::LabGuideProps,
            link::LinkProps,
            overlay::{KeyHandler, Kind},
            palette::PaletteProps,
            picker::QuickPickerProps,
            share::ShareProps,
            shortcuts::ShortcutsProps,
        };
        let now = cx.background_executor().now();
        let Some(kind) = self.overlay_kind else {
            let exiting = self.overlay_motion.exiting(now)?;
            let alpha = self.overlay_motion.opacity(exiting, now);
            let empty: PanelCallback = Arc::new(|_, _, _| {});
            return match exiting {
                Kind::Share => {
                    self.share_view.update(cx, |view, cx| {
                        view.frame.alpha = alpha;
                        view.frame.keys = None;
                        view.frame.exiting = true;
                        if let Some(props) = &mut view.props {
                            props.on_action = empty;
                        }
                        cx.notify();
                    });
                    Some(self.share_view.clone().into_any_element())
                }
                Kind::Link => {
                    self.link_view.update(cx, |view, cx| {
                        view.frame.alpha = alpha;
                        view.frame.keys = None;
                        view.frame.exiting = true;
                        if let Some(props) = &mut view.props {
                            props.on_action = empty;
                        }
                        cx.notify();
                    });
                    Some(self.link_view.clone().into_any_element())
                }
                _ => None,
            };
        };
        let alpha = self.overlay_motion.opacity(kind, now);
        let target = cx.entity().downgrade();
        let keys: KeyHandler = Arc::new(move |e, w, cx| {
            if let Some(window) = target.upgrade() {
                window.update(cx, |this, cx| this.handle_overlay_key(&e.keystroke, w, cx));
            }
        });
        let prefs = self.prefs.clone();
        let on_action = on_action.clone();
        let palette = *palette;
        let frame = |frame: &mut crate::ui::overlay::Frame| {
            frame.keys = Some(keys.clone());
            frame.alpha = alpha;
            frame.exiting = false;
        };
        Some(match &self.ui.overlay {
            ActiveOverlay::Palette(st) => {
                let rows = self.palette_rows(cx);
                self.palette_view.update(cx, |view, cx| {
                    frame(&mut view.frame);
                    view.props = Some(PaletteProps {
                        palette,
                        prefs,
                        query: st.query.clone(),
                        selected: st.selected_index,
                        rows,
                        field: self.palette_field.clone(),
                        on_action,
                    });
                    cx.notify();
                });
                self.palette_view.clone().into_any_element()
            }
            ActiveOverlay::QuickPicker(st) => {
                let rows = self.picker_rows();
                self.picker_view.update(cx, |view, cx| {
                    frame(&mut view.frame);
                    view.props = Some(QuickPickerProps {
                        palette,
                        prefs,
                        kind: st.kind,
                        query: st.query.clone(),
                        rows,
                        selected: st.selected_index,
                        field: self.picker_field.clone(),
                        on_action,
                    });
                    cx.notify();
                });
                self.picker_view.clone().into_any_element()
            }
            ActiveOverlay::Shortcuts => {
                self.shortcuts_view.update(cx, |view, cx| {
                    frame(&mut view.frame);
                    view.props = Some(ShortcutsProps {
                        palette,
                        prefs,
                        on_action,
                    });
                    cx.notify();
                });
                self.shortcuts_view.clone().into_any_element()
            }
            ActiveOverlay::LabGuide => {
                self.lab_guide_view.update(cx, |view, cx| {
                    frame(&mut view.frame);
                    view.props = Some(LabGuideProps {
                        palette,
                        prefs,
                        on_action,
                    });
                    cx.notify();
                });
                self.lab_guide_view.clone().into_any_element()
            }
            ActiveOverlay::Source(st) => {
                let doc = self
                    .export_view
                    .read(cx)
                    .doc_for(self.editor.read(cx).doc());
                self.export_view.update(cx, |view, cx| {
                    frame(&mut view.frame);
                    view.props = Some(ExportProps {
                        palette,
                        prefs,
                        doc,
                        state: st.clone(),
                        on_action,
                    });
                    cx.notify();
                });
                self.export_view.clone().into_any_element()
            }
            ActiveOverlay::Share { selected } => {
                let items = self.share_rows(cx);
                self.share_view.update(cx, |view, cx| {
                    frame(&mut view.frame);
                    view.props = Some(ShareProps {
                        palette,
                        prefs,
                        rows: items,
                        selected: *selected,
                        on_action,
                    });
                    cx.notify();
                });
                self.share_view.clone().into_any_element()
            }
            ActiveOverlay::Link(st) => {
                let anchor = {
                    let ed = self.editor.read(cx);
                    ed.doc()
                        .link_target()
                        .and_then(|(range, _)| ed.text_bounds(range))
                        .unwrap_or_else(|| {
                            Bounds::new(
                                ed.caret_window_position()
                                    .unwrap_or(point(px(st.x), px(st.y))),
                                size(px(1.0), px(prefs.line_height())),
                            )
                        })
                };
                self.link_view.update(cx, |view, cx| {
                    frame(&mut view.frame);
                    view.props = Some(LinkProps {
                        palette,
                        prefs,
                        state: st.clone(),
                        anchor,
                        field: self.link_field.clone(),
                        on_action,
                    });
                    cx.notify();
                });
                self.link_view.clone().into_any_element()
            }
            ActiveOverlay::ContextMenu { menu, selected } => {
                self.context_view.update(cx, |view, cx| {
                    frame(&mut view.frame);
                    view.frame.keys = None;
                    view.props = Some(ContextMenuProps {
                        palette,
                        prefs,
                        state: menu.clone(),
                        selected: *selected,
                        on_action,
                    });
                    cx.notify();
                });
                self.context_view.clone().into_any_element()
            }
            ActiveOverlay::None => return None,
        })
    }
}
