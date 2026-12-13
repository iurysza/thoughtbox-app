//! Left-hand Alternatives sidebar entity (`web/src/features/panel.ts`, `web/styles/panels.css`).
//!
//! Owns its `FocusHandle`, inline `TextField`, `ScrollHandle`, and §5 motion tweens
//! (220/160 ms drawer slide, 180 ms width change, 130 ms retarget fade, 160 ms AI row arrival,
//! 280 ms duplicate/rejected shake, and bobbing `??` asking glyphs).
//! Contains zero invented controls: no `×`, no `+ Add`, no `?? AI` label.

use std::rc::Rc;
use std::time::{Duration, Instant};

use editor::Scope;
use gpui::{prelude::*, *};

use super::DrawerVisibility;
use crate::chrome::{HAND_FONT, MONO_FONT, ThemePalette};
use crate::design::{
    dialog,
    motion::{
        AI_ROW_ARRIVE, AI_ROW_STAGGER, ASKING_Q1_CYCLE_SECS, ASKING_Q2_CYCLE_SECS, DRAWER_IN,
        DRAWER_OUT, DRAWER_WIDTH, Easing, PANEL_RETARGET_FADE, ROW_SHAKE, Tween,
    },
    scroll::ScrollBar,
};
use crate::prefs::{Motion as PrefsMotion, Prefs};
use crate::state::{AltScope, RowKind, SidebarRow};
use crate::text_field::{TextField, TextFieldEvent, UndoPolicy};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AlternativesEvent {
    EditVariant {
        vid: String,
        row: usize,
        text: String,
    },
    RemoveVariant {
        vid: String,
        row: usize,
        step_after: isize,
    },
    /// Clearing a variant row (or editing it to match an existing variant) removes it live
    /// and turns the focused row into the draft row holding `kept_text` (`panel.ts:311-323`).
    RemoveVariantToDraft {
        vid: String,
        row: usize,
        kept_text: String,
    },
    AddVariant {
        vid: String,
        text: String,
    },
    /// First real character typed into the draft row: the draft becomes a live variant in
    /// place (shown in the page immediately, no Enter needed) and keeps keyboard focus.
    PromoteDraft {
        vid: String,
        text: String,
    },
    ActivateRow {
        vid: String,
        row: usize,
    },
    FocusDraftRow,
    StepRow(isize),
    AskAi,
    Rescope(Scope),
    StepScope(isize),
    Close,
    GlobalCommand(String),
}

/// Snapshot of document/UI props pushed from `AppWindow` before rendering [`AlternativesPanel`].
#[derive(Clone)]
pub struct AlternativesProps {
    pub visibility: DrawerVisibility,
    pub is_smoke: bool,
    pub prefs: Prefs,
    pub palette: ThemePalette,
    pub vid: Option<String>,
    pub scope: Option<Scope>,
    pub variants: Vec<String>,
    pub ai_flags: Vec<bool>,
    pub active_variant: usize,
    pub focused_row: usize,
    pub has_draft: bool,
    pub asking: bool,
    pub status_message: Option<String>,
}

impl Default for AlternativesProps {
    fn default() -> Self {
        let prefs = Prefs::default();
        let palette = crate::chrome::palette_from_theme(prefs.current_theme());
        Self {
            visibility: DrawerVisibility::Closed,
            is_smoke: false,
            prefs,
            palette,
            vid: None,
            scope: None,
            variants: Vec::new(),
            ai_flags: Vec::new(),
            active_variant: 0,
            focused_row: 0,
            has_draft: false,
            asking: false,
            status_message: None,
        }
    }
}

/// Tracks a newly arrived batch of AI alternatives animating in as a staggered cascade.
#[derive(Clone, Copy, Debug)]
struct EntranceAnim {
    started_at: Instant,
    first_idx: usize,
    count: usize,
}

impl EntranceAnim {
    fn total_duration(&self) -> Duration {
        if self.count == 0 {
            return Duration::ZERO;
        }
        AI_ROW_STAGGER
            .saturating_mul((self.count - 1) as u32)
            .saturating_add(AI_ROW_ARRIVE)
    }

    fn is_active_at(&self, now: Instant) -> bool {
        self.count > 0 && now.saturating_duration_since(self.started_at) < self.total_duration()
    }

    /// Eased entrance progress in `0.0..=1.0` for row `idx`, or `None` if outside this batch.
    fn row_progress(&self, idx: usize, now: Instant) -> Option<f32> {
        if idx < self.first_idx || idx >= self.first_idx + self.count {
            return None;
        }
        let order = (idx - self.first_idx) as u32;
        let delay = AI_ROW_STAGGER.saturating_mul(order);
        let elapsed = now.saturating_duration_since(self.started_at);
        if elapsed <= delay {
            return Some(0.0);
        }
        let item_elapsed = (elapsed - delay).as_secs_f32();
        let dur = AI_ROW_ARRIVE.as_secs_f32().max(1e-5);
        Some(Easing::EaseOut.apply((item_elapsed / dur).clamp(0.0, 1.0)))
    }
}

pub struct AlternativesPanel {
    focus: FocusHandle,
    field: Entity<TextField>,
    _field_sub: Subscription,
    scroll: ScrollHandle,
    scrollbar: Rc<ScrollBar>,
    props: AlternativesProps,
    slide_anim: Tween,
    width_anim: Tween,
    retarget_fade: Tween,
    entrance: Option<EntranceAnim>,
    shake_anim: Tween,
    asking_started: Instant,
    prev_visibility: DrawerVisibility,
    last_vid: Option<String>,
    last_ai_count: usize,
    draft_buffer: String,
}

impl EventEmitter<AlternativesEvent> for AlternativesPanel {}

impl AlternativesPanel {
    pub fn new(prefs: &Prefs, palette: &ThemePalette, cx: &mut Context<Self>) -> Self {
        let now = cx.background_executor().now();
        let focus = cx.focus_handle();
        let scale = ui_scale(prefs);
        let field = cx.new(|cx| {
            let mut tf = TextField::new(palette, cx);
            tf.set_wrap(true);
            tf.set_undo_policy(UndoPolicy::DelegateToOwner);
            tf.apply_palette(
                palette,
                prefs.font.clone(),
                15.0 * scale,
                22.0 * scale,
                palette.text_hsla(),
                palette.dim_text_hsla(),
            );
            tf
        });
        let field_sub = cx.subscribe(&field, Self::on_field_event);
        Self {
            focus,
            field,
            _field_sub: field_sub,
            scroll: ScrollHandle::new(),
            scrollbar: Rc::new(ScrollBar::default()),
            props: AlternativesProps {
                prefs: prefs.clone(),
                palette: *palette,
                ..AlternativesProps::default()
            },
            slide_anim: Tween::settled_at(0.0, now),
            width_anim: Tween::settled_at(prefs.sidebar_width, now),
            retarget_fade: Tween::settled_at(1.0, now),
            entrance: None,
            shake_anim: Tween::settled_at(1.0, now),
            asking_started: now,
            prev_visibility: DrawerVisibility::Closed,
            last_vid: None,
            last_ai_count: 0,
            draft_buffer: String::new(),
        }
    }

    #[cfg(feature = "test-support")]
    pub fn field(&self) -> Entity<TextField> {
        self.field.clone()
    }

    pub fn is_focused(&self, w: &Window, cx: &App) -> bool {
        self.field.read(cx).focus_handle().is_focused(w) || self.focus.contains_focused(w, cx)
    }

    pub fn input_text(&self, cx: &App) -> String {
        self.field.read(cx).text().to_string()
    }

    pub fn draft_buffer(&self) -> &str {
        &self.draft_buffer
    }

    pub fn set_draft_buffer(&mut self, text: impl Into<String>) {
        self.draft_buffer = text.into();
    }

    pub fn clear_draft_buffer(&mut self) {
        self.draft_buffer.clear();
    }

    pub fn scope(&self) -> Option<AltScope> {
        self.props.scope.map(AltScope::from)
    }

    /// Number of visible rows listed in the open Alternatives panel (`decor.ts:278`, `panel.ts:154`).
    pub fn listed_rows(&self) -> usize {
        if !self.props.visibility.is_visible() {
            return 0;
        }
        let base = self.props.variants.len();
        if self.props.has_draft || self.props.focused_row >= base || self.props.asking {
            base + 1
        } else {
            base
        }
    }

    /// Visible control labels rendered in Alternatives (`Word`, `Sentence`, `Paragraph` tabs; §6).
    pub fn visible_controls(&self) -> Vec<String> {
        vec![
            "Word".to_string(),
            "Sentence".to_string(),
            "Paragraph".to_string(),
        ]
    }

    /// Visible rows rendered in Alternatives: variants (User / AI) followed by the draft row.
    pub fn snapshot_rows(&self, cx: &App) -> Vec<SidebarRow> {
        let mut rows: Vec<SidebarRow> = self
            .props
            .variants
            .iter()
            .enumerate()
            .map(|(idx, text)| SidebarRow {
                text: text.clone(),
                kind: if self.props.ai_flags.get(idx).copied().unwrap_or(false) {
                    RowKind::AiVariant
                } else {
                    RowKind::Variant
                },
            })
            .collect();
        // The draft bullet exists while `has_draft` is true (singleton open, Return, emptied
        // row) or while asking AI: N saved alternatives = N bullets, no dangling trailing dot.
        let is_draft_focused = self.props.focused_row >= self.props.variants.len();
        if self.props.has_draft || is_draft_focused || self.props.asking {
            let text = if is_draft_focused {
                self.field.read(cx).text().to_string()
            } else {
                self.draft_buffer.clone()
            };
            rows.push(SidebarRow {
                text,
                kind: RowKind::Draft,
            });
        }
        rows
    }

    pub fn set_field_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let text = text.into();
        self.field.update(cx, |f, cx| f.set_text_to_end(text, cx));
    }

    pub fn focus_field(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |f, cx| f.focus_end(w, cx));
    }

    pub(crate) fn set_scroll_y(&self, y: f32) {
        let max = f32::from(self.scroll.max_offset().y).max(0.0);
        let clamped = y.max(0.0).min(max);
        self.scroll.set_offset(point(px(0.0), px(-clamped)));
    }

    pub fn sync_props(&mut self, next: AlternativesProps, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let instant = next.is_smoke;
        let open = next.visibility.is_visible();
        let was_open = self.prev_visibility.is_visible();
        let target_w = next.prefs.sidebar_width;
        if (target_w - self.props.prefs.sidebar_width).abs() > 0.5 {
            if was_open && open {
                self.width_anim
                    .transition(target_w, DRAWER_WIDTH, Easing::Drawer, instant, now);
            } else {
                self.width_anim.set_settled_at(target_w, now);
            }
        }
        if next.visibility != self.prev_visibility {
            self.prev_visibility = next.visibility;
            let dur = if open { DRAWER_IN } else { DRAWER_OUT };
            self.slide_anim.transition(
                if open { 1.0 } else { 0.0 },
                dur,
                Easing::Drawer,
                instant,
                now,
            );
        }
        if open && self.last_vid.is_some() && next.vid != self.last_vid {
            self.draft_buffer.clear();
            if !instant {
                self.retarget_fade.set_settled_at(0.0, now);
            }
            self.retarget_fade
                .transition(1.0, PANEL_RETARGET_FADE, Easing::EaseOut, instant, now);
        } else if !open {
            self.draft_buffer.clear();
        }
        let reduced_motion =
            instant || next.prefs.motion == PrefsMotion::Reduced || cx.reduce_motion();
        let prev_len = self.props.variants.len();
        let ai_count = next.ai_flags.iter().filter(|&&b| b).count();
        if open && next.vid == self.last_vid && ai_count > self.last_ai_count {
            let added = next
                .variants
                .len()
                .saturating_sub(prev_len)
                .max(ai_count - self.last_ai_count);
            if !reduced_motion && added > 0 {
                let first_idx = next.variants.len().saturating_sub(added);
                self.entrance = Some(EntranceAnim {
                    started_at: now,
                    first_idx,
                    count: added,
                });
            } else {
                self.entrance = None;
            }
        } else if next.vid != self.last_vid || !open {
            self.entrance = None;
        }
        if next.asking && !self.props.asking {
            self.asking_started = now;
            self.scroll.scroll_to_item(next.variants.len());
        }
        // `web/src/features/panel.ts:585` — rejected AI request shakes the draft row.
        if next.status_message.is_some()
            && next.status_message != self.props.status_message
            && !instant
        {
            self.shake_anim.set_settled_at(0.0, now);
            self.shake_anim
                .animate_to_at(1.0, ROW_SHAKE, Easing::EaseInOut, now);
        }
        self.last_vid = next.vid.clone();
        self.last_ai_count = ai_count;

        let scale = ui_scale(&next.prefs);
        self.field.update(cx, |f, _| {
            f.apply_palette(
                &next.palette,
                next.prefs.font.clone(),
                15.0 * scale,
                22.0 * scale,
                next.palette.text_hsla(),
                next.palette.dim_text_hsla(),
            );
        });
        self.props = next;
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.slide_anim.is_active_at(now)
            || self.width_anim.is_active_at(now)
            || self.retarget_fade.is_active_at(now)
            || self.entrance.is_some_and(|e| e.is_active_at(now))
            || self.shake_anim.is_active_at(now)
    }

    pub fn is_asking_animating(&self) -> bool {
        self.props.visibility.is_visible() && self.props.asking && !self.props.is_smoke
    }

    #[cfg(feature = "test-support")]
    pub fn slide_animating(&self, now: Instant) -> bool {
        self.slide_anim.is_active_at(now)
    }

    #[cfg(feature = "test-support")]
    pub fn width_animating(&self, now: Instant) -> bool {
        self.width_anim.is_active_at(now)
    }

    #[cfg(feature = "test-support")]
    pub fn rows_fading(&self, now: Instant) -> bool {
        self.retarget_fade.is_active_at(now)
    }

    #[cfg(feature = "test-support")]
    pub fn ai_row_arriving(&self, now: Instant) -> bool {
        self.entrance.is_some_and(|e| e.is_active_at(now))
    }

    #[cfg(feature = "test-support")]
    pub fn row_shaking(&self, now: Instant) -> bool {
        self.shake_anim.is_active_at(now)
    }

    pub fn current_width(&self, now: Instant) -> f32 {
        self.width_anim.value_at(now)
    }

    pub fn current_inset(&self, now: Instant) -> f32 {
        self.slide_anim.value_at(now) * self.current_width(now)
    }

    pub fn is_visible(&self, now: Instant) -> bool {
        self.props.visibility.is_visible() || self.slide_anim.value_at(now) > 0.005
    }

    fn trigger_shake(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        self.shake_anim.set_settled_at(0.0, now);
        self.shake_anim
            .animate_to_at(1.0, ROW_SHAKE, Easing::EaseInOut, now);
        cx.notify();
    }

    fn on_field_event(
        &mut self,
        _field: Entity<TextField>,
        ev: &TextFieldEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(vid) = self.props.vid.clone() else {
            return;
        };
        let variant_count = self.props.variants.len();
        let row = self.props.focused_row;
        match ev {
            TextFieldEvent::Changed(text) => {
                let trimmed = text.trim();
                if row >= variant_count {
                    if trimmed == "??" {
                        self.draft_buffer.clear();
                        self.field.update(cx, |f, cx| f.set_text_to_end("", cx));
                        cx.emit(AlternativesEvent::AskAi);
                    } else if trimmed.is_empty()
                        || trimmed == "?"
                        || self.props.variants.iter().any(|v| v == trimmed)
                    {
                        // `?` may still become the `??` AI trigger; duplicates stay drafts.
                        self.draft_buffer = text.clone();
                    } else {
                        self.draft_buffer.clear();
                        cx.emit(AlternativesEvent::PromoteDraft {
                            vid,
                            text: trimmed.to_string(),
                        });
                    }
                } else if trimmed == "??" && variant_count > 1 {
                    self.draft_buffer.clear();
                    self.field.update(cx, |f, cx| f.set_text_to_end("", cx));
                    cx.emit(AlternativesEvent::RemoveVariantToDraft {
                        vid,
                        row,
                        kept_text: String::new(),
                    });
                    cx.emit(AlternativesEvent::AskAi);
                } else if trimmed.is_empty() {
                    if variant_count > 1 {
                        self.draft_buffer.clear();
                        cx.emit(AlternativesEvent::RemoveVariantToDraft {
                            vid,
                            row,
                            kept_text: String::new(),
                        });
                    }
                } else if self
                    .props
                    .variants
                    .iter()
                    .enumerate()
                    .any(|(i, v)| i != row && v == trimmed)
                {
                    if variant_count > 1 {
                        self.draft_buffer = text.clone();
                        cx.emit(AlternativesEvent::RemoveVariantToDraft {
                            vid,
                            row,
                            kept_text: text.clone(),
                        });
                    }
                } else {
                    cx.emit(AlternativesEvent::EditVariant {
                        vid,
                        row,
                        text: text.clone(),
                    });
                }
            }
            TextFieldEvent::Up => {
                if row < variant_count
                    && variant_count > 1
                    && self.field.read(cx).text().trim().is_empty()
                {
                    cx.emit(AlternativesEvent::RemoveVariant {
                        vid,
                        row,
                        step_after: -1,
                    });
                } else {
                    cx.emit(AlternativesEvent::StepRow(-1));
                }
            }
            TextFieldEvent::Down => {
                if row < variant_count
                    && variant_count > 1
                    && self.field.read(cx).text().trim().is_empty()
                {
                    cx.emit(AlternativesEvent::RemoveVariant {
                        vid,
                        row,
                        step_after: 0,
                    });
                } else {
                    cx.emit(AlternativesEvent::StepRow(1));
                }
            }
            TextFieldEvent::Tab => {
                cx.emit(AlternativesEvent::StepScope(1));
            }
            TextFieldEvent::ShiftTab => {
                cx.emit(AlternativesEvent::StepScope(-1));
            }
            TextFieldEvent::BackspaceEmpty => {
                if row >= variant_count && variant_count > 0 {
                    cx.emit(AlternativesEvent::StepRow(-1));
                } else if row < variant_count && variant_count > 1 {
                    cx.emit(AlternativesEvent::RemoveVariant {
                        vid,
                        row,
                        step_after: -1,
                    });
                }
            }
            TextFieldEvent::Submit => {
                if row < variant_count {
                    let txt = self.field.read(cx).text().trim().to_string();
                    let duplicate = self
                        .props
                        .variants
                        .iter()
                        .enumerate()
                        .any(|(i, v)| i != row && v == &txt);
                    if duplicate {
                        self.trigger_shake(cx);
                    } else if txt.is_empty() {
                        if variant_count > 1 {
                            cx.emit(AlternativesEvent::RemoveVariant {
                                vid,
                                row,
                                step_after: 0,
                            });
                        } else {
                            self.trigger_shake(cx);
                        }
                    } else {
                        cx.emit(AlternativesEvent::FocusDraftRow);
                    }
                } else {
                    let txt = self.field.read(cx).text().trim().to_string();
                    if txt == "??" {
                        self.draft_buffer.clear();
                        self.field.update(cx, |f, cx| f.set_text_to_end("", cx));
                        cx.emit(AlternativesEvent::AskAi);
                    } else if !txt.is_empty() {
                        if self.props.variants.iter().any(|v| v == &txt) {
                            self.trigger_shake(cx);
                        } else {
                            self.draft_buffer.clear();
                            cx.emit(AlternativesEvent::AddVariant { vid, text: txt });
                        }
                    }
                }
            }
            TextFieldEvent::Cancel => {
                cx.emit(AlternativesEvent::Close);
            }
            TextFieldEvent::Undo => {
                cx.emit(AlternativesEvent::GlobalCommand("undo".into()));
            }
            TextFieldEvent::Redo => {
                cx.emit(AlternativesEvent::GlobalCommand("redo".into()));
            }
            TextFieldEvent::ShiftSubmit | TextFieldEvent::FocusIn => {}
        }
    }
}

fn ui_scale(prefs: &Prefs) -> f32 {
    if prefs.ui_scale.is_finite() && prefs.ui_scale > 0.0 {
        prefs.ui_scale
    } else {
        1.0
    }
}

struct RobotViewBox {
    x: f32,
    y: f32,
    sx: f32,
    sy: f32,
}

impl RobotViewBox {
    fn new(bounds: Bounds<Pixels>, vb_w: f32, vb_h: f32) -> Self {
        Self {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            sx: f32::from(bounds.size.width) / vb_w,
            sy: f32::from(bounds.size.height) / vb_h,
        }
    }

    fn pt(&self, vx: f32, vy: f32) -> Point<Pixels> {
        point(px(self.x + vx * self.sx), px(self.y + vy * self.sy))
    }

    fn add_circle(&self, pb: &mut PathBuilder, cx: f32, cy: f32, r: f32) {
        let steps = 16usize;
        for i in 0..=steps {
            let a = (i as f32 / steps as f32) * std::f32::consts::TAU;
            let p = self.pt(cx + r * a.cos(), cy + r * a.sin());
            if i == 0 {
                pb.move_to(p);
            } else {
                pb.line_to(p);
            }
        }
        pb.close();
    }
}

fn paint_robot_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = RobotViewBox::new(bounds, 52.8, 48.0);
    let mut stroke = PathBuilder::stroke(px(1.25));
    stroke.move_to(vb.pt(26.4, 2.0));
    stroke.line_to(vb.pt(26.4, 10.0));
    stroke.move_to(vb.pt(8.0, 12.0));
    stroke.line_to(vb.pt(44.8, 12.0));
    stroke.line_to(vb.pt(44.8, 42.0));
    stroke.line_to(vb.pt(8.0, 42.0));
    stroke.close();
    stroke.move_to(vb.pt(18.0, 32.0));
    stroke.line_to(vb.pt(34.8, 32.0));
    match stroke.build() {
        Ok(path) => window.paint_path(path, color),
        Err(err) => eprintln!("thoughtbox: failed to build robot stroke path: {err}"),
    }

    let mut fill = PathBuilder::fill();
    vb.add_circle(&mut fill, 26.4, 2.0, 2.2);
    vb.add_circle(&mut fill, 19.0, 23.0, 2.6);
    vb.add_circle(&mut fill, 33.8, 23.0, 2.6);
    match fill.build() {
        Ok(path) => window.paint_path(path, color),
        Err(err) => eprintln!("thoughtbox: failed to build robot fill path: {err}"),
    }
}

fn robot_icon_el(color: Hsla) -> Div {
    div().w(px(13.0)).h(px(12.0)).flex_shrink_0().child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| paint_robot_icon(bounds, color, window),
        )
        .size_full(),
    )
}

impl Render for AlternativesPanel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        if !self.is_visible(now) {
            return div().into_any_element();
        }
        if self.entrance.is_some_and(|e| !e.is_active_at(now)) {
            self.entrance = None;
        }
        if self.is_animating(now) || self.is_asking_animating() {
            w.request_animation_frame();
        }

        let palette = self.props.palette;
        let scale = ui_scale(&self.props.prefs);
        let slide_t = self.slide_anim.value_at(now);
        let width = self.width_anim.value_at(now);
        let slide_x = -width * (1.0 - slide_t);
        let retarget_alpha = self.retarget_fade.value_at(now);
        let shake_x = if self.shake_anim.is_active_at(now) {
            let p = self.shake_anim.value_at(now);
            (p * 3.0 * std::f32::consts::TAU).sin() * 4.0 * (1.0 - p)
        } else {
            0.0
        };

        let vh = f32::from(w.viewport_size().height);
        let top_offset = (vh * 0.18 + 0.4).max(72.0);
        let active_scope = self.props.scope;
        let accent = palette.accent_hsla();

        // Tabs: Word | Sentence | Paragraph (`panels.css #panel .tabs`)
        let mut tabs = div()
            .pt(px(top_offset))
            .pl(px(22.0))
            .pr(px(14.0))
            .flex()
            .items_baseline()
            .gap(px(13.7));
        for (label, scope) in [
            ("Word", Scope::Word),
            ("Sentence", Scope::Sentence),
            ("Paragraph", Scope::Paragraph),
        ] {
            let is_active = active_scope == Some(scope);
            tabs = tabs.child(
                div()
                    .cursor_pointer()
                    .font_family(HAND_FONT)
                    .text_size(px(20.2 * scale))
                    .line_height(px(28.0 * scale))
                    .text_color(if is_active {
                        accent
                    } else {
                        palette.dim_text_hsla()
                    })
                    .hover(move |s| s.text_color(accent))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, w, cx| {
                            w.prevent_default();
                            cx.stop_propagation();
                            cx.emit(AlternativesEvent::Rescope(scope));
                        }),
                    )
                    .child(label),
            );
        }

        // Scrollable rows list (`panels.css #panel .rows`)
        let mut rows = div()
            .id("alternatives-rows")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(px(16.0))
            .pb(px(24.0))
            .opacity(retarget_alpha)
            .flex()
            .flex_col();

        let vid_for_rows = self.props.vid.clone();
        let variant_count = self.props.variants.len();

        for (idx, variant) in self.props.variants.iter().enumerate() {
            let is_active = idx == self.props.active_variant;
            let is_focused_row = idx == self.props.focused_row;
            let is_ai = self.props.ai_flags.get(idx).copied().unwrap_or(false);
            let entrance_p = self.entrance.and_then(|e| e.row_progress(idx, now));

            let marker = if is_ai {
                div()
                    .absolute()
                    .left(px(20.0))
                    .top(px(8.95))
                    .child(robot_icon_el(if is_active {
                        accent
                    } else {
                        palette.dim_icon_hsla()
                    }))
            } else if is_active {
                div()
                    .absolute()
                    .left(px(23.0))
                    .top(px(12.85))
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded(px(3.0))
                    .bg(accent)
            } else {
                div()
                    .absolute()
                    .left(px(24.5))
                    .top(px(15.2))
                    .w(px(3.0))
                    .h(px(3.0))
                    .bg(palette.dim_icon_hsla())
            };

            let row_content: AnyElement = if is_focused_row {
                div()
                    .w_full()
                    .ml(px(shake_x))
                    .child(self.field.clone())
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .min_h(px(22.0 * scale))
                    .cursor_text()
                    .font_family(self.props.prefs.font.clone())
                    .text_size(px(15.0 * scale))
                    .line_height(px(22.0 * scale))
                    .text_color(if is_active {
                        palette.text_hsla()
                    } else {
                        palette.dim_text_hsla()
                    })
                    .child(variant.clone())
                    .into_any_element()
            };

            let vid_click = vid_for_rows.clone();
            let mut row_el = div()
                .relative()
                .w_full()
                .pl(px(40.4))
                .pr(px(20.0))
                .py(px(4.9))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(vid) = vid_click.clone() {
                            cx.emit(AlternativesEvent::ActivateRow { vid, row: idx });
                        }
                    }),
                )
                .child(marker)
                .child(row_content);

            if let Some(p) = entrance_p
                && p < 0.999
            {
                row_el = row_el.opacity(p).top(px(8.0 * (1.0 - p)));
            }
            rows = rows.child(row_el);
        }

        // Empty draft row (always at index == variant_count; user types text or `??` directly here).
        let is_draft_focused = self.props.focused_row >= variant_count;
        let reduce_motion = self.props.prefs.motion == PrefsMotion::Reduced || cx.reduce_motion();
        let ask_secs = if self.props.is_smoke {
            0.22
        } else {
            now.saturating_duration_since(self.asking_started)
                .as_secs_f32()
        };
        let with_alpha = |mut color: Hsla, factor: f32| -> Hsla {
            color.a = (color.a * factor).clamp(0.0, 1.0);
            color
        };

        let draft_marker = if self.props.asking {
            let pulse = if reduce_motion && !self.props.is_smoke {
                0.45 + 0.55 * (0.5 + 0.5 * (ask_secs / 1.2 * std::f32::consts::TAU).cos())
            } else {
                0.70 + 0.30 * (0.5 + 0.5 * (ask_secs / 1.05 * std::f32::consts::TAU).sin())
            };
            div()
                .absolute()
                .left(px(20.0))
                .top(px(8.95))
                .child(robot_icon_el(with_alpha(accent, pulse)))
        } else {
            div()
                .absolute()
                .left(px(24.5))
                .top(px(15.2))
                .w(px(3.0))
                .h(px(3.0))
                .bg(palette.dim_icon_hsla())
        };

        let draft_content: AnyElement = if self.props.asking {
            let tau = std::f32::consts::TAU;
            let (dy1, dy2, a1, a2) = if reduce_motion && !self.props.is_smoke {
                let pulse = 0.40 + 0.60 * (0.5 + 0.5 * (ask_secs / 1.2 * tau).cos());
                (0.0, 0.0, pulse, pulse)
            } else {
                let s1 = (ask_secs / ASKING_Q1_CYCLE_SECS * tau).sin();
                let s2 = ((ask_secs / ASKING_Q2_CYCLE_SECS + 0.28) * tau).sin();
                (
                    -s1 * 2.8,
                    -s2 * 2.4,
                    0.72 + 0.28 * (0.5 + 0.5 * s1),
                    0.72 + 0.28 * (0.5 + 0.5 * s2),
                )
            };
            let mut dots = div().flex().items_center().gap(px(4.0)).ml(px(6.0));
            for i in 0..3u8 {
                let (dot_dy, dot_alpha) = if reduce_motion && !self.props.is_smoke {
                    let pulse = 0.35 + 0.55 * (0.5 + 0.5 * (ask_secs / 1.2 * tau).cos());
                    (0.0, pulse)
                } else {
                    let phase = ask_secs * 4.4 - f32::from(i) * 0.95;
                    let wave = 0.5 + 0.5 * phase.sin();
                    (-(phase.sin()) * 1.6, 0.25 + 0.65 * wave)
                };
                dots = dots.child(
                    div()
                        .relative()
                        .top(px(dot_dy))
                        .w(px(3.5 * scale))
                        .h(px(3.5 * scale))
                        .rounded_full()
                        .bg(with_alpha(accent, dot_alpha)),
                );
            }
            div()
                .flex()
                .items_center()
                .gap(px(1.5))
                .min_h(px(22.0 * scale))
                .child(
                    div()
                        .relative()
                        .top(px(dy1))
                        .font_family(self.props.prefs.font.clone())
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(15.0 * scale))
                        .line_height(px(22.0 * scale))
                        .text_color(with_alpha(accent, a1))
                        .child("?"),
                )
                .child(
                    div()
                        .relative()
                        .top(px(dy2))
                        .font_family(self.props.prefs.font.clone())
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(15.0 * scale))
                        .line_height(px(22.0 * scale))
                        .text_color(with_alpha(accent, a2))
                        .child("?"),
                )
                .child(dots)
                .into_any_element()
        } else if is_draft_focused {
            div()
                .w_full()
                .ml(px(shake_x))
                .child(self.field.clone())
                .into_any_element()
        } else {
            div()
                .w_full()
                .min_h(px(22.0 * scale))
                .cursor_text()
                .font_family(self.props.prefs.font.clone())
                .text_size(px(15.0 * scale))
                .line_height(px(22.0 * scale))
                .text_color(palette.dim_text_hsla())
                .child(self.draft_buffer.clone())
                .into_any_element()
        };

        if self.props.has_draft || is_draft_focused || self.props.asking {
            rows = rows.child(
                div()
                    .relative()
                    .w_full()
                    .pl(px(40.4))
                    .pr(px(20.0))
                    .py(px(4.9))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            if !is_draft_focused {
                                cx.emit(AlternativesEvent::FocusDraftRow);
                            }
                        }),
                    )
                    .child(draft_marker)
                    .child(draft_content),
            );
        }
        // Clicking the empty space below the bullets starts a new one.
        rows = rows.on_mouse_down(
            MouseButton::Left,
            cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(AlternativesEvent::FocusDraftRow);
            }),
        );

        let rows_wrap = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(rows)
            .child(super::sidebar_fade::sidebar_scroll_fade(
                &self.scroll,
                palette,
                self.props.prefs.translucent,
                self.props.prefs.translucent_strength,
                scale,
            ))
            .child(self.scrollbar.render(&self.scroll));

        // Footer hint (`panels.css #panel .hint`, bottom 70.5px, left 20px)
        // Edits are live, so there is no "return adds" instruction; only failure reasons show.
        let (hint_text, is_reason) = match &self.props.status_message {
            Some(reason) if !reason.is_empty() => (reason.clone(), true),
            _ => (String::new(), false),
        };
        let hint = div().h(px(92.0)).flex_shrink_0().relative().child(
            div()
                .absolute()
                .left(px(20.0))
                .right(px(20.0))
                .bottom(px(70.5))
                .font_family(MONO_FONT)
                .text_size(px(10.0 * scale))
                .line_height(px(14.0 * scale))
                .text_color(if is_reason {
                    palette.text_hsla()
                } else {
                    palette.dim_text_hsla()
                })
                .child(hint_text),
        );

        let panel_glass = palette.panel_glass_hsla(
            self.props.prefs.translucent,
            self.props.prefs.translucent_strength,
        );

        let drawer = dialog::surface(
            div()
                .absolute()
                .left(px(slide_x))
                .top_0()
                .bottom_0()
                .w(px(width))
                .child(super::frosted_panel_backdrop(panel_glass))
                .child(
                    div()
                        .relative()
                        .size_full()
                        .border_r_1()
                        .border_color(palette.edge_hsla())
                        .flex()
                        .flex_col()
                        .child(tabs)
                        .child(rows_wrap)
                        .child(hint),
                ),
        )
        .track_focus(&self.focus)
        .key_context("AlternativesDrawer")
        .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
            let key = e.keystroke.key.as_str();
            if key == "escape" {
                cx.emit(AlternativesEvent::Close);
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
            if let Some(cmd) = super::sidebar_global_command(e, &this.props.prefs) {
                cx.emit(AlternativesEvent::GlobalCommand(cmd));
                w.prevent_default();
                cx.stop_propagation();
            }
        }));

        div()
            .relative()
            .size_full()
            .child(drawer)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn entrance_anim_staggers_items_and_settles_cleanly() {
        let t0 = Instant::now();
        let anim = EntranceAnim {
            started_at: t0,
            first_idx: 1,
            count: 3,
        };
        assert_eq!(anim.total_duration(), AI_ROW_STAGGER * 2 + AI_ROW_ARRIVE);
        assert!(anim.is_active_at(t0));
        // Row 0 is outside the arriving batch.
        assert_eq!(anim.row_progress(0, t0), None);
        // At 40 ms: item 0 (row 1) has started, items 1 and 2 are still waiting at 0.0.
        let t40 = t0 + Duration::from_millis(40);
        let p1 = anim.row_progress(1, t40).expect("row 1 progress");
        let p2 = anim.row_progress(2, t40).expect("row 2 progress");
        let p3 = anim.row_progress(3, t40).expect("row 3 progress");
        assert!(p1 > 0.0 && p1 < 1.0);
        assert_eq!(p2, 0.0);
        assert_eq!(p3, 0.0);
        // At 150 ms: item 0 is near done, item 1 is mid-flight, item 2 just started.
        let t150 = t0 + Duration::from_millis(150);
        assert!(anim.is_active_at(t150));
        let p1_150 = anim.row_progress(1, t150).expect("row 1");
        let p2_150 = anim.row_progress(2, t150).expect("row 2");
        let p3_150 = anim.row_progress(3, t150).expect("row 3");
        assert!(p1_150 > p2_150 && p2_150 > p3_150 && p3_150 > 0.0);
        // Past total duration: settled cleanly.
        let tend = t0 + anim.total_duration() + Duration::from_millis(5);
        assert!(!anim.is_active_at(tend));
        assert_eq!(anim.row_progress(3, tend), Some(1.0));
    }
}
