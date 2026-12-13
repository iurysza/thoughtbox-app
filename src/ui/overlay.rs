//! Shared focus, transition, and control primitives for the overlay entities.

use crate::chrome::ThemePalette;
use crate::panels::{PanelAction, PanelCallback};
use crate::prefs::Prefs;
use gpui::{prelude::*, *};
use std::sync::Arc;

pub(crate) fn ui_scale(prefs: &Prefs) -> f32 {
    if prefs.ui_scale.is_finite() && prefs.ui_scale > 0.0 {
        prefs.ui_scale
    } else {
        1.0
    }
}

pub(crate) fn deep_shadow(palette: &ThemePalette) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: palette.shadow_deep_hsla(),
        offset: point(px(0.0), px(18.0)),
        blur_radius: px(48.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

pub(crate) fn on_click(el: Div, action: PanelAction, cb: &PanelCallback) -> Div {
    let cb = Arc::clone(cb);
    el.cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            cb(action.clone(), window, cx);
        })
}

pub(crate) fn stop_clicks(el: Div) -> Div {
    crate::design::dialog::surface(el)
}

pub(crate) fn backdrop_scrim(cb: &PanelCallback) -> Div {
    let cb_left = Arc::clone(cb);
    let cb_right = Arc::clone(cb);
    crate::design::dialog::scrim()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            cb_left(PanelAction::CloseOverlays, window, cx);
        })
        .on_mouse_down(MouseButton::Right, move |_, window, cx| {
            cx.stop_propagation();
            cb_right(PanelAction::CloseOverlays, window, cx);
        })
}

use std::time::{Duration, Instant};

use crate::anim::{Easing, Tween};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Palette,
    Shortcuts,
    Source,
    Share,
    Link,
    Context,
}

impl Kind {
    pub(crate) fn from_state(overlay: &crate::state::ActiveOverlay) -> Option<Self> {
        use crate::state::ActiveOverlay::*;
        Some(match overlay {
            None => return Option::None,
            Palette(_) => Self::Palette,
            Shortcuts => Self::Shortcuts,
            Source(_) => Self::Source,
            Share { .. } => Self::Share,
            Link(_) => Self::Link,
            ContextMenu { .. } => Self::Context,
        })
    }

    fn timing(self) -> (u64, u64) {
        match self {
            Self::Palette => (150, 0),
            Self::Shortcuts | Self::Source => (180, 0),
            Self::Share => (160, 140),
            Self::Link => (150, 130),
            Self::Context => (140, 0),
        }
    }
}

/// The exit stores only the presentation kind. `ActiveOverlay` becomes `None`
/// immediately, so no exiting dialog can regain keyboard focus or execute commands.
pub(crate) enum Motion {
    Hidden,
    Entering(Kind, Tween),
    Exiting(Kind, Tween),
}

impl Motion {
    pub(crate) fn change(
        &mut self,
        previous: Option<Kind>,
        next: Option<Kind>,
        now: Instant,
        instant: bool,
    ) {
        *self = Self::Hidden;
        if instant {
            return;
        }
        if let Some(kind) = next {
            let mut tween = Tween::settled_at(0.0, now);
            tween.animate_to_at(
                1.0,
                Duration::from_millis(kind.timing().0),
                Easing::EaseOut,
                now,
            );
            *self = Self::Entering(kind, tween);
        } else if let Some(kind) = previous
            && kind.timing().1 > 0
        {
            let mut tween = Tween::settled_at(1.0, now);
            tween.animate_to_at(
                0.0,
                Duration::from_millis(kind.timing().1),
                Easing::EaseOut,
                now,
            );
            *self = Self::Exiting(kind, tween);
        }
    }

    pub(crate) fn exiting(&self, now: Instant) -> Option<Kind> {
        match self {
            Self::Exiting(kind, tween) if tween.is_active_at(now) => Some(*kind),
            _ => None,
        }
    }

    pub(crate) fn animating(&self, now: Instant) -> bool {
        match self {
            Self::Hidden => false,
            Self::Entering(_, t) | Self::Exiting(_, t) => t.is_active_at(now),
        }
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn animating_kind(&self, query: Kind, now: Instant) -> bool {
        match self {
            Self::Hidden => false,
            Self::Entering(kind, t) | Self::Exiting(kind, t) => {
                *kind == query && t.is_active_at(now)
            }
        }
    }

    pub(crate) fn opacity(&self, kind: Kind, now: Instant) -> f32 {
        match self {
            Self::Entering(k, t) | Self::Exiting(k, t) if *k == kind => t.value_at(now),
            _ => 1.0,
        }
    }
}

pub(crate) type KeyHandler = Arc<dyn Fn(&KeyDownEvent, &mut Window, &mut App)>;

pub(crate) struct Frame {
    pub(crate) focus: FocusHandle,
    context: &'static str,
    pub(crate) keys: Option<KeyHandler>,
    pub(crate) alpha: f32,
    pub(crate) exiting: bool,
}

impl Frame {
    pub(crate) fn new(context: &'static str, cx: &mut App) -> Self {
        Self {
            focus: cx.focus_handle(),
            context,
            keys: None,
            alpha: 1.0,
            exiting: false,
        }
    }

    pub(crate) fn wrap(&self, el: Div, _: &mut Window, _: &mut App) -> Div {
        if self.exiting {
            return el.opacity(self.alpha);
        }
        let keys = self.keys.clone();
        crate::design::focus::trap(
            el.key_context(self.context)
                .opacity(self.alpha)
                .capture_key_down(move |event, w, cx| {
                    if let Some(keys) = &keys {
                        keys(event, w, cx);
                    }
                }),
            &self.focus,
        )
    }
}
