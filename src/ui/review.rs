//! Right-hand Review sidebar entity (`web/src/features/review.ts`, `web/styles/review.css`).
//!
//! Opening Review stays non-modal (editor keeps focus); clicking inside Review focuses the
//! drawer for `↑/↓`/`j/k` card nav, `Return` apply, `e` resolve, and `Esc` close.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use gpui::{prelude::*, *};

use super::DrawerVisibility;
use crate::chrome::{HAND_FONT, MONO_FONT, ThemePalette, hsla_hex, hsla_hex_alpha};
use crate::control::review::{Kind, ReviewItem, Status};
use crate::design::{
    dialog,
    motion::{DRAWER_IN, DRAWER_OUT, DRAWER_WIDTH, Easing, REVIEW_CARD_ARRIVE, Tween},
    scroll::ScrollBar,
};
use crate::prefs::Prefs;
use crate::state::{ReviewFilter, ReviewSidebarState, RowKind, SidebarRow, SkillCopyState};

/// `--review-ins: rgb(116, 198, 138)` (`web/styles/base.css:106-108`).
const REVIEW_INS_HEX: u32 = 0x74c68a;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewEvent {
    Select(String),
    Hover(Option<String>),
    Apply(String),
    ApplyActive,
    Dismiss(String),
    Resolve(String),
    ResolveActive,
    ClearResolved,
    CopySkill,
    Close,
    GlobalCommand(String),
    PointerDown,
}

#[derive(Clone)]
pub struct ReviewProps {
    pub visibility: DrawerVisibility,
    pub is_smoke: bool,
    pub prefs: Prefs,
    pub palette: ThemePalette,
    pub reviews: Vec<ReviewItem>,
    pub active_id: Option<String>,
    pub hovered_id: Option<String>,
    /// Maps raw block index -> 1-based non-blank display paragraph number (`review.ts:344`).
    pub para_map: Vec<usize>,
    /// Review id -> reason string when `Apply` is blocked by the anchor/content guard (`review.ts:402-405`).
    pub apply_guards: HashMap<String, String>,
}

impl Default for ReviewProps {
    fn default() -> Self {
        let prefs = Prefs::default();
        let palette = crate::chrome::palette_from_theme(prefs.current_theme());
        Self {
            visibility: DrawerVisibility::Closed,
            is_smoke: false,
            prefs,
            palette,
            reviews: Vec::new(),
            active_id: None,
            hovered_id: None,
            para_map: Vec::new(),
            apply_guards: HashMap::new(),
        }
    }
}

pub struct ReviewPanel {
    focus: FocusHandle,
    scroll: ScrollHandle,
    scrollbar: Rc<ScrollBar>,
    state: ReviewSidebarState,
    props: ReviewProps,
    slide_anim: Tween,
    width_anim: Tween,
    card_arrive_anim: Tween,
    prev_visibility: DrawerVisibility,
    known_ids: HashSet<String>,
    arriving_ids: HashSet<String>,
}

impl EventEmitter<ReviewEvent> for ReviewPanel {}

impl ReviewPanel {
    pub fn new(prefs: &Prefs, palette: &ThemePalette, cx: &mut Context<Self>) -> Self {
        let now = cx.background_executor().now();
        let target_w = Self::target_width(prefs);
        Self {
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            scrollbar: Rc::new(ScrollBar::default()),
            state: ReviewSidebarState::default(),
            props: ReviewProps {
                prefs: prefs.clone(),
                palette: *palette,
                ..ReviewProps::default()
            },
            slide_anim: Tween::settled_at(0.0, now),
            width_anim: Tween::settled_at(target_w, now),
            card_arrive_anim: Tween::settled_at(1.0, now),
            prev_visibility: DrawerVisibility::Closed,
            known_ids: HashSet::new(),
            arriving_ids: HashSet::new(),
        }
    }

    fn ui_scale(prefs: &Prefs) -> f32 {
        if prefs.ui_scale.is_finite() && prefs.ui_scale > 0.0 {
            prefs.ui_scale
        } else {
            1.0
        }
    }

    fn target_width(prefs: &Prefs) -> f32 {
        prefs.review_width() * Self::ui_scale(prefs).max(1.0)
    }

    pub fn focus(&self, w: &mut Window, cx: &mut App) {
        self.focus.focus(w, cx);
    }

    pub fn is_focused(&self, w: &Window) -> bool {
        self.focus.is_focused(w)
    }

    pub fn active_index(&self) -> Option<usize> {
        let active = self.props.active_id.as_deref()?;
        self.props.reviews.iter().position(|r| r.id == active)
    }

    #[cfg(feature = "test-support")]
    pub fn hovered_id(&self) -> Option<&str> {
        self.props.hovered_id.as_deref()
    }

    pub(crate) fn set_scroll_y(&self, y: f32) {
        let max = f32::from(self.scroll.max_offset().y).max(0.0);
        let clamped = y.max(0.0).min(max);
        self.scroll.set_offset(point(px(0.0), px(-clamped)));
    }

    pub fn sync_props(&mut self, next: ReviewProps, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let instant = next.is_smoke;
        let open = next.visibility.is_visible();
        let was_already_open = self.prev_visibility.is_visible() && open;
        let target_w = Self::target_width(&next.prefs);
        let prev_w = Self::target_width(&self.props.prefs);
        if (target_w - prev_w).abs() > 0.5 {
            if was_already_open {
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

        // Detect newly arriving cards while Review is already open (including 0 -> N) to
        // play the 160 ms ease-out arrive animation (`review.css`).
        let mut newly_arrived = HashSet::new();
        for item in &next.reviews {
            if !self.known_ids.contains(&item.id) {
                newly_arrived.insert(item.id.clone());
            }
        }
        if was_already_open && !newly_arrived.is_empty() {
            self.arriving_ids = newly_arrived;
            if !instant {
                self.card_arrive_anim.set_settled_at(0.0, now);
            }
            self.card_arrive_anim.transition(
                1.0,
                REVIEW_CARD_ARRIVE,
                Easing::EaseOut,
                instant,
                now,
            );
        } else if !self.card_arrive_anim.is_active_at(now) {
            self.arriving_ids.clear();
        }
        self.known_ids = next.reviews.iter().map(|r| r.id.clone()).collect();
        self.props = next;
    }

    pub fn set_skill_copy_result(&mut self, copied: bool, cx: &mut Context<Self>) {
        if copied {
            self.state.mark_skill_copied();
        } else {
            self.state.mark_skill_failed();
        }
        cx.notify();
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.slide_anim.is_active_at(now)
            || self.width_anim.is_active_at(now)
            || self.card_arrive_anim.is_active_at(now)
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
    pub fn card_arriving(&self, now: Instant) -> bool {
        self.card_arrive_anim.is_active_at(now)
    }

    /// Visible control labels rendered in Review in visual order:
    /// header filters/clear, empty-state `Copy agent skill` (or card actions + footer `Copy skill`).
    pub fn visible_controls(&self) -> Vec<String> {
        let mut out = Vec::new();
        if ReviewSidebarState::has_resolved(&self.props.reviews) {
            out.push("Open".to_string());
            out.push("All".to_string());
        }
        if !self.props.reviews.is_empty() {
            out.push("Clear".to_string());
        }
        if self.props.reviews.is_empty() {
            out.push(self.state.skill_copy.empty_label().to_string());
            return out;
        }
        let (general, notes) = self.state.split_visible(&self.props.reviews);
        for item in general.into_iter().chain(notes) {
            if item.status == Status::Open {
                if item.kind == Kind::Suggestion && item.suggestion.is_some() {
                    out.push("Apply".to_string());
                    out.push("Dismiss".to_string());
                } else {
                    out.push("Resolve".to_string());
                }
            }
        }
        out.push(self.state.skill_copy.label().to_string());
        out
    }

    /// Visible review cards rendered in Review (general notes first, then inline notes).
    pub fn snapshot_rows(&self) -> Vec<SidebarRow> {
        let (general, notes) = self.state.split_visible(&self.props.reviews);
        let mut rows = Vec::with_capacity(general.len() + notes.len());
        for item in general {
            rows.push(SidebarRow {
                text: item.body.clone(),
                kind: RowKind::ReviewGeneral,
            });
        }
        for item in notes {
            rows.push(SidebarRow {
                text: item.body.clone(),
                kind: RowKind::ReviewNote,
            });
        }
        rows
    }

    pub fn current_width(&self, now: Instant) -> f32 {
        self.width_anim.value_at(now)
    }

    /// Horizontal pixels currently occupied on the right edge (`width * slide_t`).
    pub fn visible_width(&self, now: Instant) -> f32 {
        self.width_anim.value_at(now) * self.slide_anim.value_at(now).clamp(0.0, 1.0)
    }

    pub fn is_visible(&self, now: Instant) -> bool {
        self.props.visibility.is_visible() || self.slide_anim.value_at(now) > 0.005
    }

    fn copy_skill_icon(size_px: f32, color: Hsla) -> Div {
        div().w(px(size_px)).h(px(size_px)).flex_shrink_0().child(
            canvas(
                |_, _, _| {},
                move |bounds, _, w, _| {
                    let bx = f32::from(bounds.left());
                    let by = f32::from(bounds.top());
                    let bw = f32::from(bounds.size.width);
                    let bh = f32::from(bounds.size.height);
                    // Two overlapping copy-document rectangles.
                    w.paint_quad(
                        fill(
                            Bounds::new(
                                point(px(bx + bw * 0.30), px(by + bh * 0.10)),
                                size(px(bw * 0.60), px(bh * 0.65)),
                            ),
                            Hsla::transparent_black(),
                        )
                        .border_widths(px(1.0))
                        .border_color(color)
                        .corner_radii(px(1.5)),
                    );
                    w.paint_quad(
                        fill(
                            Bounds::new(
                                point(px(bx + bw * 0.10), px(by + bh * 0.30)),
                                size(px(bw * 0.60), px(bh * 0.65)),
                            ),
                            Hsla::transparent_black(),
                        )
                        .border_widths(px(1.0))
                        .border_color(color)
                        .corner_radii(px(1.5)),
                    );
                },
            )
            .size_full(),
        )
    }

    fn trigger_copy_skill(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        w.prevent_default();
        cx.stop_propagation();
        self.state.mark_skill_copied();
        cx.emit(ReviewEvent::CopySkill);
        cx.notify();
        cx.spawn(async move |entity, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1600))
                .await;
            if let Some(panel) = entity.upgrade() {
                panel.update(cx, |p, cx| {
                    p.state.reset_skill_copy();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn micro_keycap(glyph: &'static str, palette: &ThemePalette, scale: f32) -> Div {
        div()
            .px(px(4.0))
            .py(px(0.5))
            .rounded(px(3.0))
            .bg(palette.keycap_bg_hsla())
            .border_1()
            .border_color(palette.keycap_edge_hsla())
            .font(crate::chrome::font_with_symbol_fallbacks(
                crate::design::keycap::UI_FONT,
            ))
            .text_size(px(9.5 * scale))
            .line_height(px(13.0 * scale))
            .child(glyph)
    }

    fn render_card(
        &self,
        item: &ReviewItem,
        palette: &ThemePalette,
        scale: f32,
        arrive_t: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let is_active = self.props.active_id.as_deref() == Some(item.id.as_str());
        let is_hovered = self.props.hovered_id.as_deref() == Some(item.id.as_str());
        let is_resolved = item.status != Status::Open;
        let is_suggestion = item.kind == Kind::Suggestion;
        let is_detached = item.anchor.as_ref().is_some_and(|a| a.detached);
        let is_arriving = self.arriving_ids.contains(&item.id) && arrive_t < 0.999;

        let card_bg = if is_active {
            hsla_hex_alpha(palette.review, 0.10)
        } else if is_hovered {
            hsla_hex_alpha(palette.text, 0.06)
        } else {
            hsla_hex_alpha(palette.text, 0.03)
        };
        let card_hover = if is_active {
            hsla_hex_alpha(palette.review, 0.12)
        } else {
            hsla_hex_alpha(palette.text, 0.06)
        };
        let card_border = if is_active {
            hsla_hex_alpha(palette.review, 0.42)
        } else if is_hovered {
            hsla_hex_alpha(palette.review, 0.28)
        } else {
            hsla_hex_alpha(palette.text, 0.09)
        };

        let loc_el = match &item.anchor {
            Some(a) => {
                let display_para = self
                    .props
                    .para_map
                    .get(a.block)
                    .copied()
                    .unwrap_or(a.block + 1);
                let quote: String = a.quote.chars().take(28).collect();
                let mut row = div()
                    .min_w_0()
                    .flex_1()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .font_family(MONO_FONT)
                    .text_size(px(10.5 * scale))
                    .line_height(px(15.0 * scale))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(palette.review_hsla())
                            .child(format!("¶{display_para}")),
                    );
                if !quote.is_empty() {
                    row = row.child(
                        div()
                            .text_color(palette.dim_text_hsla())
                            .child(format!(" · “{quote}”")),
                    );
                }
                row
            }
            None => div()
                .min_w_0()
                .flex_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .font_family(MONO_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(10.5 * scale))
                .line_height(px(15.0 * scale))
                .text_color(palette.review_hsla())
                .child("Document"),
        };

        let mut badges = div().flex().items_center().gap(px(5.0)).flex_shrink_0();
        if let Some(author) = item.author.as_deref().filter(|s| !s.is_empty()) {
            badges = badges.child(
                div()
                    .font_family(MONO_FONT)
                    .text_size(px(10.0 * scale))
                    .line_height(px(14.0 * scale))
                    .text_color(palette.dim_text_hsla())
                    .child(author.to_string()),
            );
        }
        badges = badges.child(
            div()
                .px(px(5.0))
                .py(px(1.0))
                .rounded(px(4.0))
                .bg(if is_suggestion {
                    hsla_hex_alpha(palette.review, 0.16)
                } else {
                    hsla_hex_alpha(palette.text, 0.07)
                })
                .font_family(MONO_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(9.5 * scale))
                .line_height(px(14.0 * scale))
                .text_color(if is_suggestion {
                    palette.review_hsla()
                } else {
                    palette.dim_text_hsla()
                })
                .child(match item.kind {
                    Kind::Suggestion => "Suggestion",
                    Kind::Comment => "Comment",
                    Kind::General => "Document",
                }),
        );
        if is_detached {
            badges = badges.child(
                div()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .bg(hsla_hex_alpha(palette.lab, 0.14))
                    .font_family(MONO_FONT)
                    .text_size(px(9.5 * scale))
                    .line_height(px(14.0 * scale))
                    .text_color(palette.dim_text_hsla())
                    .child("Detached"),
            );
        }

        let meta = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .mb(px(6.0))
            .child(loc_el)
            .child(badges);

        let id_select = item.id.clone();
        let id_hover = item.id.clone();
        let card_selector = format!("review-card-{}", item.id);
        let mut card = div()
            .id(SharedString::from(card_selector.clone()))
            .debug_selector(move || card_selector.clone())
            .w_full()
            .px(px(11.0))
            .py(px(9.0))
            .rounded(px(7.0))
            .bg(card_bg)
            .border_1()
            .border_color(card_border)
            .cursor_pointer()
            .hover(move |s| s.bg(card_hover))
            .on_hover(cx.listener(move |this, &hovered: &bool, _, cx| {
                if hovered {
                    cx.emit(ReviewEvent::Hover(Some(id_hover.clone())));
                } else if this.props.hovered_id.as_deref() == Some(id_hover.as_str()) {
                    cx.emit(ReviewEvent::Hover(None));
                }
            }))
            .when(is_resolved, |d| d.opacity(0.65))
            .when(is_arriving, |d| {
                d.opacity(arrive_t).mt(px(-4.0 * (1.0 - arrive_t)))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, w, cx| {
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.emit(ReviewEvent::Select(id_select.clone()));
                }),
            )
            .child(meta)
            .child(
                div()
                    .font_family(MONO_FONT)
                    .text_size(px(12.5 * scale))
                    .line_height(px(18.5 * scale))
                    .text_color(if is_resolved {
                        palette.dim_text_hsla()
                    } else {
                        palette.text_hsla()
                    })
                    .child(item.body.clone()),
            );

        if is_suggestion && let Some(replacement) = &item.suggestion {
            let quote = item
                .anchor
                .as_ref()
                .map(|a| a.quote.as_str())
                .unwrap_or_default();
            card = card.child(
                div()
                    .mt(px(7.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(5.0))
                    .bg(palette.bg_hsla())
                    .border_1()
                    .border_color(palette.edge_hsla())
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(3.0))
                    .font(crate::chrome::font_with_symbol_fallbacks(
                        crate::prefs::resolve_font_family(&self.props.prefs.font).to_string(),
                    ))
                    .text_size(px(12.0 * scale))
                    .line_height(px(18.0 * scale))
                    .when(!quote.is_empty(), |d| {
                        d.child(
                            div()
                                .px(px(2.0))
                                .rounded(px(2.0))
                                .bg(hsla_hex_alpha(palette.lab, 0.16))
                                .text_color(hsla_hex_alpha(palette.text, 0.56))
                                .line_through()
                                .child(quote.to_string()),
                        )
                    })
                    .child(
                        div()
                            .px(px(2.0))
                            .rounded(px(2.0))
                            .bg(hsla_hex_alpha(REVIEW_INS_HEX, 0.16))
                            .text_color(hsla_hex(REVIEW_INS_HEX))
                            .child(replacement.clone()),
                    ),
            );
        }

        let mut actions = div().mt(px(8.0)).flex().items_center().gap(px(6.0));
        let text_col = palette.text_hsla();
        let show_keycap = is_active || is_hovered;
        if !is_resolved {
            if is_suggestion {
                let id_apply = item.id.clone();
                let id_dismiss = item.id.clone();
                let apply_hover = hsla_hex_alpha(palette.review, 0.28);
                let guard_err = self.props.apply_guards.get(&item.id).cloned();
                let apply_selector = format!("review-apply-{}", item.id);
                let apply_btn_base = div()
                    .id(SharedString::from(apply_selector.clone()))
                    .debug_selector(move || apply_selector.clone())
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .px(px(9.0))
                    .py(px(3.5))
                    .rounded(px(5.0))
                    .bg(hsla_hex_alpha(palette.review, 0.18))
                    .font_family(MONO_FONT)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(11.0 * scale))
                    .line_height(px(15.0 * scale))
                    .text_color(palette.review_hsla())
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, w, cx| {
                            w.prevent_default();
                            cx.stop_propagation();
                            cx.emit(ReviewEvent::Apply(id_apply.clone()));
                        }),
                    )
                    .child("Apply")
                    .when(show_keycap, |d| {
                        d.child(Self::micro_keycap("↩", palette, scale))
                    });
                let apply_btn = if let Some(reason) = guard_err {
                    crate::design::motion::with_tooltip(apply_btn_base.opacity(0.42), reason)
                        .into_any_element()
                } else {
                    apply_btn_base
                        .hover(move |s| s.bg(apply_hover))
                        .into_any_element()
                };
                let dismiss_selector = format!("review-dismiss-{}", item.id);
                actions = actions.child(apply_btn).child(
                    div()
                        .id(SharedString::from(dismiss_selector.clone()))
                        .debug_selector(move || dismiss_selector.clone())
                        .px(px(8.0))
                        .py(px(3.5))
                        .rounded(px(5.0))
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(11.0 * scale))
                        .line_height(px(15.0 * scale))
                        .text_color(palette.dim_text_hsla())
                        .cursor_pointer()
                        .hover(move |s| s.text_color(text_col))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, w, cx| {
                                w.prevent_default();
                                cx.stop_propagation();
                                cx.emit(ReviewEvent::Dismiss(id_dismiss.clone()));
                            }),
                        )
                        .child("Dismiss"),
                );
            } else {
                let id_resolve = item.id.clone();
                let resolve_selector = format!("review-resolve-{}", item.id);
                let btn_hover = hsla_hex_alpha(palette.text, 0.12);
                actions = actions.child(
                    div()
                        .id(SharedString::from(resolve_selector.clone()))
                        .debug_selector(move || resolve_selector.clone())
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .px(px(9.0))
                        .py(px(3.5))
                        .rounded(px(5.0))
                        .bg(hsla_hex_alpha(palette.text, 0.06))
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(11.0 * scale))
                        .line_height(px(15.0 * scale))
                        .text_color(palette.text_hsla())
                        .cursor_pointer()
                        .hover(move |s| s.bg(btn_hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, w, cx| {
                                w.prevent_default();
                                cx.stop_propagation();
                                cx.emit(ReviewEvent::Resolve(id_resolve.clone()));
                            }),
                        )
                        .child(
                            div()
                                .font_family(crate::design::keycap::UI_FONT)
                                .text_size(px(10.5 * scale))
                                .text_color(palette.dim_text_hsla())
                                .child("✓"),
                        )
                        .child("Resolve"),
                );
            }
        } else {
            let status_label = match item.status {
                Status::Applied => "Applied",
                Status::Resolved => "Resolved",
                Status::Open => "",
            };
            actions = actions.child(
                div()
                    .font_family(MONO_FONT)
                    .text_size(px(10.5 * scale))
                    .line_height(px(15.0 * scale))
                    .text_color(if item.status == Status::Applied {
                        palette.review_hsla()
                    } else {
                        palette.dim_text_hsla()
                    })
                    .child(status_label),
            );
        }

        card.child(actions)
    }
}

impl Render for ReviewPanel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        if !self.is_visible(now) {
            return div().into_any_element();
        }
        if self.is_animating(now) {
            w.request_animation_frame();
        }

        let palette = self.props.palette;
        let scale = Self::ui_scale(&self.props.prefs);
        let slide_t = self.slide_anim.value_at(now);
        let width = self.width_anim.value_at(now);
        let slide_right = -width * (1.0 - slide_t);
        let arrive_t = self.card_arrive_anim.value_at(now);

        let open_count = self
            .props
            .reviews
            .iter()
            .filter(|r| r.status == Status::Open)
            .count();
        let has_resolved = ReviewSidebarState::has_resolved(&self.props.reviews);

        let mut heading = div().flex().items_center().gap(px(8.0)).child(
            div()
                .font_family(HAND_FONT)
                .text_size(px(20.2 * scale))
                .line_height(px(28.0 * scale))
                .text_color(palette.review_hsla())
                .child("Review"),
        );
        if open_count > 0 {
            heading = heading.child(
                div()
                    .min_w(px(18.0 * scale))
                    .h(px(18.0 * scale))
                    .px(px(5.0))
                    .rounded(px(9.0))
                    .bg(hsla_hex_alpha(palette.review, 0.16))
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(MONO_FONT)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(10.0 * scale))
                    .text_color(palette.review_hsla())
                    .child(open_count.to_string()),
            );
        }

        let text_col = palette.text_hsla();
        let mut head_actions = div().flex().items_center().gap(px(6.0));
        if has_resolved {
            let filter_bg = hsla_hex_alpha(palette.text, 0.03);
            let active_bg = hsla_hex_alpha(palette.text, 0.10);
            let is_open_filter = self.state.filter == ReviewFilter::Open;
            head_actions = head_actions.child(
                div()
                    .flex()
                    .items_center()
                    .p(px(2.0))
                    .rounded(px(5.0))
                    .bg(filter_bg)
                    .border_1()
                    .border_color(hsla_hex_alpha(palette.text, 0.10))
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(3.0))
                            .when(is_open_filter, |d| d.bg(active_bg))
                            .font_family(MONO_FONT)
                            .text_size(px(10.0 * scale))
                            .line_height(px(14.0 * scale))
                            .text_color(if is_open_filter {
                                palette.text_hsla()
                            } else {
                                palette.dim_text_hsla()
                            })
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, w, cx| {
                                    w.prevent_default();
                                    cx.stop_propagation();
                                    this.state.set_filter(ReviewFilter::Open);
                                    cx.notify();
                                }),
                            )
                            .child("Open"),
                    )
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(3.0))
                            .when(!is_open_filter, |d| d.bg(active_bg))
                            .font_family(MONO_FONT)
                            .text_size(px(10.0 * scale))
                            .line_height(px(14.0 * scale))
                            .text_color(if !is_open_filter {
                                palette.text_hsla()
                            } else {
                                palette.dim_text_hsla()
                            })
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, w, cx| {
                                    w.prevent_default();
                                    cx.stop_propagation();
                                    this.state.set_filter(ReviewFilter::All);
                                    cx.notify();
                                }),
                            )
                            .child("All"),
                    ),
            );
        }
        if !self.props.reviews.is_empty() {
            head_actions = head_actions.child(
                div()
                    .px(px(7.0))
                    .py(px(3.0))
                    .rounded(px(4.0))
                    .font_family(MONO_FONT)
                    .text_size(px(10.0 * scale))
                    .line_height(px(14.0 * scale))
                    .text_color(palette.dim_text_hsla())
                    .cursor_pointer()
                    .hover(move |s| s.text_color(text_col))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, w, cx| {
                            w.prevent_default();
                            cx.stop_propagation();
                            cx.emit(ReviewEvent::ClearResolved);
                        }),
                    )
                    .child("Clear"),
            );
        }

        // Ultra-pure header (Option B): Review title + open badge (+ Open/All & Clear only when notes exist).
        // Zero boxed `[❐ Skill]` button in the top-right header.
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .pt(px(48.0))
            .pl(px(22.0))
            .pr(px(20.0))
            .pb(px(12.0))
            .border_b_1()
            .border_color(palette.edge_hsla())
            .child(heading)
            .child(head_actions);

        let skill_copied = self.state.skill_copy != SkillCopyState::Idle;
        let skill_col = if skill_copied {
            palette.review_hsla()
        } else {
            hsla_hex_alpha(palette.text, 0.62)
        };
        let skill_hover_border = hsla_hex_alpha(palette.review, 0.42);
        let skill_hover_bg = palette.card_surface_hsla();

        let (general_items, note_items) = self.state.split_visible(&self.props.reviews);
        let general_owned: Vec<ReviewItem> = general_items.into_iter().cloned().collect();
        let note_owned: Vec<ReviewItem> = note_items.into_iter().cloned().collect();

        let mut body = div()
            .id("review-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(px(19.0))
            .pl(px(18.0))
            .pr(px(16.0))
            .pb(px(28.0))
            .flex()
            .flex_col()
            .gap(px(18.0));

        if general_owned.is_empty() && note_owned.is_empty() {
            let no_notes_at_all = self.props.reviews.is_empty();
            let empty_msg = if no_notes_at_all {
                "No review notes"
            } else {
                "No open review notes"
            };
            let mut empty_col = div()
                .flex_1()
                .pt(px(36.0))
                .pb(px(36.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(12.0 * scale))
                        .line_height(px(18.0 * scale))
                        .text_color(palette.dim_text_hsla())
                        .child(empty_msg),
                );
            if no_notes_at_all {
                empty_col = empty_col.child(
                    div()
                        .id("review-copy-skill-empty")
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .bg(if skill_copied {
                            hsla_hex_alpha(palette.review, 0.14)
                        } else {
                            palette.card_surface_hsla()
                        })
                        .border_1()
                        .border_color(if skill_copied {
                            hsla_hex_alpha(palette.review, 0.45)
                        } else {
                            palette.edge_hsla()
                        })
                        .font_family(MONO_FONT)
                        .text_size(px(10.5 * scale))
                        .line_height(px(15.0 * scale))
                        .text_color(skill_col)
                        .cursor_pointer()
                        .hover(move |s| s.border_color(skill_hover_border).text_color(text_col))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| this.trigger_copy_skill(w, cx)),
                        )
                        .child(Self::copy_skill_icon(11.0 * scale, skill_col))
                        .child(self.state.skill_copy.empty_label()),
                );
            }
            body = body.child(empty_col);
        } else {
            if !general_owned.is_empty() {
                let mut list = div().flex().flex_col().gap(px(10.0));
                for item in &general_owned {
                    list = list.child(self.render_card(item, &palette, scale, arrive_t, cx));
                }
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .pl(px(4.0))
                                .mb(px(8.0))
                                .font_family(MONO_FONT)
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(px(10.0 * scale))
                                .line_height(px(14.0 * scale))
                                .text_color(palette.dim_text_hsla())
                                .child("GENERAL"),
                        )
                        .child(list),
                );
            }
            if !note_owned.is_empty() {
                let mut list = div().flex().flex_col().gap(px(10.0));
                for item in &note_owned {
                    list = list.child(self.render_card(item, &palette, scale, arrive_t, cx));
                }
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .pl(px(4.0))
                                .mb(px(8.0))
                                .font_family(MONO_FONT)
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(px(10.0 * scale))
                                .line_height(px(14.0 * scale))
                                .text_color(palette.dim_text_hsla())
                                .child("NOTES"),
                        )
                        .child(list),
                );
            }
        }

        let body_wrap = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(body)
            .child(super::sidebar_fade::sidebar_scroll_fade(
                &self.scroll,
                palette,
                self.props.prefs.translucent,
                self.props.prefs.translucent_strength,
                scale,
            ))
            .child(self.scrollbar.render(&self.scroll));

        // Option D + Option B footer: zero bottom keybinding legend; clean breathing clearance
        // above the bottom-right dock icons (`☑` and Overflow toggle), with a quiet bottom-left
        // `Copy skill` utility strictly clear of the dock icons when notes exist.
        let mut footer = div().h(px(56.0)).flex_shrink_0().relative();
        if !self.props.reviews.is_empty() {
            let footer_skill_col = if skill_copied {
                palette.review_hsla()
            } else {
                palette.dim_text_hsla()
            };
            footer = footer.child(
                div()
                    .id("review-copy-skill-footer")
                    .absolute()
                    .left(px(18.0))
                    .bottom(px(20.0))
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .when(skill_copied, |d| d.bg(hsla_hex_alpha(palette.review, 0.14)))
                    .font_family(MONO_FONT)
                    .text_size(px(10.5 * scale))
                    .line_height(px(14.0 * scale))
                    .text_color(footer_skill_col)
                    .cursor_pointer()
                    .hover(move |s| s.bg(skill_hover_bg).text_color(text_col))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, w, cx| this.trigger_copy_skill(w, cx)),
                    )
                    .child(Self::copy_skill_icon(11.0 * scale, footer_skill_col))
                    .child(self.state.skill_copy.label()),
            );
        }

        let panel_glass = palette.panel_glass_hsla(
            self.props.prefs.translucent,
            self.props.prefs.translucent_strength,
        );

        let inner = div()
            .absolute()
            .right(px(slide_right))
            .top_0()
            .bottom_0()
            .w(px(width))
            .child(super::frosted_panel_backdrop(panel_glass))
            .child(
                div()
                    .relative()
                    .size_full()
                    .border_l_1()
                    .border_color(palette.edge_hsla())
                    .flex()
                    .flex_col()
                    .child(head)
                    .child(body_wrap)
                    .child(footer),
            );

        dialog::surface(div().relative().size_full().child(inner))
            .id("review-panel")
            .debug_selector(|| "review-panel".into())
            .track_focus(&self.focus)
            .key_context("ReviewDrawer")
            .capture_any_mouse_down(cx.listener(|this, _, w, cx| {
                this.focus.focus(w, cx);
                cx.emit(ReviewEvent::PointerDown);
            }))
            .on_key_down(cx.listener(Self::handle_key_down))
            .into_any_element()
    }
}

impl ReviewPanel {
    fn handle_key_down(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        use crate::input_router::{InputDecision, InputRouter, ReviewKey};
        let chord = crate::keystroke_to_chord(&e.keystroke);
        let cmd = crate::window_input::command_for_scope(&self.props.prefs, &chord, "global");
        match InputRouter::review_panel((&e.keystroke).into(), cmd) {
            InputDecision::CloseRightDrawer => cx.emit(ReviewEvent::Close),
            InputDecision::Review(ReviewKey::Step(dir)) => {
                let (general, notes) = self.state.split_visible(&self.props.reviews);
                let ids: Vec<String> = general
                    .into_iter()
                    .chain(notes)
                    .map(|item| item.id.clone())
                    .collect();
                if !ids.is_empty() {
                    let cur = self
                        .props
                        .active_id
                        .as_deref()
                        .and_then(|id| ids.iter().position(|x| x == id));
                    let next = match cur {
                        Some(i) if dir.forward() => (i + 1) % ids.len(),
                        Some(0) => ids.len() - 1,
                        Some(i) => i - 1,
                        None if dir.forward() => 0,
                        None => ids.len() - 1,
                    };
                    cx.emit(ReviewEvent::Select(ids[next].clone()));
                }
            }
            InputDecision::Review(ReviewKey::Apply) => match self.props.active_id.clone() {
                Some(id) => cx.emit(ReviewEvent::Apply(id)),
                None => cx.emit(ReviewEvent::ApplyActive),
            },
            InputDecision::Review(ReviewKey::Resolve) => match self.props.active_id.clone() {
                Some(id) => cx.emit(ReviewEvent::Resolve(id)),
                None => cx.emit(ReviewEvent::ResolveActive),
            },
            InputDecision::Command(cmd) => cx.emit(ReviewEvent::GlobalCommand(cmd.to_string())),
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
    }
}
