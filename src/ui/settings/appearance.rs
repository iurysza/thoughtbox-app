//! Settings > Appearance. Mirrors `SettingsWindowController.swift:1181-1204`: Theme, Window,
//! Interface, Text and The Lab cards, the two-column theme grid (`ThemeGrid`, :1440) and the
//! searchable `Choose Font` sheet (`FontChooser`, :1574).

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, FontWeight, InteractiveElement,
    ParentElement, Pixels, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
    px,
};

use super::SettingsWindow;
use super::font_chooser::{self, Chooser, installed_fonts, open_chooser};
use super::widgets::{
    Look, RADIUS_POPOVER, SelectItem, card, check_icon, segmented_control, select, setting_row,
    slider as slider_widget, toggle_switch,
};
use crate::chrome::hsla_hex;
use crate::prefs::{
    Appearance, DEFAULT_FONT, DEFAULT_FONT_SIZE, FONTS, LARGEST_FONT_SIZE, Prefs, SIDEBAR_WIDTHS,
    SMALLEST_FONT_SIZE, ScanGlow, ScanSound, ScanSpeed, ScanStyle, THEMES, Theme, ThemeKind,
    UI_SCALE_LABELS, UI_SCALES, WIDTH_LABELS, WIDTHS, theme_by_id,
};

const GRID_COLUMNS: usize = 2;
const TILE_HEIGHT: f32 = 40.0;
const TILE_GAP: f32 = 8.0;

/// Which popup menu is open on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Closed,
    Font,
    TextSize,
    TextWidth,
    ScanSound,
}

/// Page state that outlives one render: open popup, the Light/Dark list on show, the font
/// sheet, the slider track bounds and the fonts installed on this Mac.
pub(super) struct AppearancePage {
    menu: Menu,
    /// The list the Colors segmented control shows; `None` follows the look on screen.
    listed: Option<ThemeKind>,
    chooser: Chooser,
    track: Rc<Cell<Bounds<Pixels>>>,
    /// Strength on screen, so a drag writes prefs only when the whole-number value moves.
    shown_strength: Rc<Cell<f32>>,
    installed: Rc<[SharedString]>,
}

impl AppearancePage {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            menu: Menu::Closed,
            listed: None,
            chooser: Chooser::Closed,
            track: Rc::new(Cell::new(Bounds::default())),
            shown_strength: Rc::new(Cell::new(0.0)),
            installed: installed_fonts(cx),
        }
    }

    pub(super) fn chooser(&self) -> &Chooser {
        &self.chooser
    }

    pub(super) fn chooser_mut(&mut self) -> &mut Chooser {
        &mut self.chooser
    }

    pub(super) fn set_installed(&mut self, installed: Rc<[SharedString]>) {
        self.installed = installed;
    }

    pub(super) fn sync_theme(
        &mut self,
        prefs: &Prefs,
        look: Look,
        cx: &mut Context<SettingsWindow>,
    ) {
        font_chooser::sync_theme(&mut self.chooser, prefs, look, cx);
    }

    pub(super) fn open_smoke_menu(&mut self, name: &str) {
        self.menu = match name {
            "font" => Menu::Font,
            "text-size" => Menu::TextSize,
            "text-width" => Menu::TextWidth,
            "scan-sound" => Menu::ScanSound,
            _ => Menu::Closed,
        };
    }

    /// Esc: closes the font sheet, else an open popup. Returns whether Esc was taken.
    pub(super) fn chooser_visible(&self) -> bool {
        matches!(self.chooser, Chooser::Open(_))
    }

    pub(super) fn dismiss_transient(&mut self) -> bool {
        if matches!(self.chooser, Chooser::Open(_)) {
            self.chooser = Chooser::Closed;
            true
        } else if self.menu != Menu::Closed {
            self.menu = Menu::Closed;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FontKind {
    Mono,
    Editorial,
}

fn font_meta(name: &str) -> (FontKind, bool) {
    match name {
        "Paper Mono" | "Geist Mono" | "JetBrains Mono" => (FontKind::Mono, true),
        "Newsreader" | "Geist" | "New York" | "Charter" => (FontKind::Editorial, true),
        _ => (FontKind::Editorial, false),
    }
}

fn is_here(name: &str, installed: &[SharedString]) -> bool {
    (FONTS.contains(&name) && font_meta(name).1)
        || installed.iter().any(|f| f.eq_ignore_ascii_case(name))
}

fn nearest(value: f32, choices: &[f32]) -> usize {
    choices
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - value).abs().total_cmp(&(b.1 - value).abs()))
        .map_or(0, |(i, _)| i)
}

fn text_sizes() -> impl Iterator<Item = f32> {
    let steps = ((LARGEST_FONT_SIZE - SMALLEST_FONT_SIZE) / 2.0) as usize;
    (0..=steps).map(|i| SMALLEST_FONT_SIZE + i as f32 * 2.0)
}

fn size_title(size: f32) -> String {
    if (size - DEFAULT_FONT_SIZE).abs() < 0.5 {
        format!("{} (Default)", size as i32)
    } else {
        format!("{}", size as i32)
    }
}

fn kind_title(kind: ThemeKind) -> &'static str {
    match kind {
        ThemeKind::Light => "Light",
        ThemeKind::Dark => "Dark",
    }
}

fn pick_for(prefs: &Prefs, kind: ThemeKind) -> &'static Theme {
    theme_by_id(match kind {
        ThemeKind::Light => &prefs.light_theme,
        ThemeKind::Dark => &prefs.dark_theme,
    })
}

pub(super) fn render(
    view: &SettingsWindow,
    prefs: &Prefs,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let page = &view.appearance;
    div()
        .flex()
        .flex_col()
        .gap(px(20.0))
        .child(theme_card(page, prefs, look, cx))
        .child(card(
            look,
            "Window",
            vec![
                setting_row(
                    look,
                    "Translucent background",
                    "Show blurred content behind the window.",
                    toggle_switch(
                        look,
                        "appearance-translucent",
                        prefs.translucent,
                        true,
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.change(cx, |p| p.translucent = !p.translucent);
                        }),
                    ),
                ),
                setting_row(
                    look,
                    "Strength",
                    "Controls transparency while keeping text readable.",
                    slider_widget(
                        look,
                        "appearance-strength",
                        prefs.translucent_strength,
                        prefs.translucent,
                        page.track.clone(),
                        page.shown_strength.clone(),
                        |this, value, cx| this.change(cx, |p| p.translucent_strength = value),
                        cx,
                    ),
                ),
            ],
        ))
        .child(card(
            look,
            "Interface",
            vec![
                setting_row(
                    look,
                    "UI font size",
                    "Scales cards, menus, sidebars, and tooltips. Leaves editor text unchanged.",
                    segmented(
                        look,
                        "appearance-ui-size",
                        UI_SCALE_LABELS,
                        nearest(prefs.ui_scale, UI_SCALES),
                        |p, i| p.ui_scale = UI_SCALES[i],
                        cx,
                    ),
                ),
                setting_row(
                    look,
                    "Sidebar width",
                    "Width of the Alternatives, Overflow, and Review sidebars.",
                    segmented(
                        look,
                        "appearance-sidebar-width",
                        &["Default", "Wide"],
                        nearest(prefs.sidebar_width, SIDEBAR_WIDTHS),
                        |p, i| p.sidebar_width = SIDEBAR_WIDTHS[i],
                        cx,
                    ),
                ),
            ],
        ))
        .child(text_card(page, prefs, look, cx))
        .child(lab_card(page, prefs, look, cx))
}

fn lab_card(
    page: &AppearancePage,
    prefs: &Prefs,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let style_labels = [
        ScanStyle::Beam.label(),
        ScanStyle::Liquid.label(),
        ScanStyle::Prism.label(),
        ScanStyle::Comet.label(),
    ];
    let style_idx = ScanStyle::ALL
        .iter()
        .position(|&s| s == prefs.scan_style)
        .unwrap_or(0);
    card(
        look,
        "Lens",
        vec![
            setting_row(
                look,
                "Scan style",
                "Visual effect for the Lens reading beam.",
                segmented(
                    look,
                    "appearance-scan-style",
                    &style_labels,
                    style_idx,
                    |p, i| p.scan_style = ScanStyle::ALL[i],
                    cx,
                ),
            ),
            setting_row(
                look,
                "Scan glow",
                "Brightness of the reading beam highlight.",
                segmented(
                    look,
                    "appearance-scan-glow",
                    &["Subtle", "Default", "Vivid"],
                    match prefs.scan_glow {
                        ScanGlow::Subtle => 0,
                        ScanGlow::Default => 1,
                        ScanGlow::Vivid => 2,
                    },
                    |p, i| p.scan_glow = [ScanGlow::Subtle, ScanGlow::Default, ScanGlow::Vivid][i],
                    cx,
                ),
            ),
            setting_row(
                look,
                "Scan speed",
                "How fast the reading beam sweeps across text.",
                segmented(
                    look,
                    "appearance-scan-speed",
                    &["Slow", "Default", "Fast"],
                    match prefs.scan_speed {
                        ScanSpeed::Slow => 0,
                        ScanSpeed::Default => 1,
                        ScanSpeed::Fast => 2,
                    },
                    |p, i| p.scan_speed = [ScanSpeed::Slow, ScanSpeed::Default, ScanSpeed::Fast][i],
                    cx,
                ),
            ),
            scan_sound_row(page, prefs, look, cx),
        ],
    )
}

fn scan_sound_row(
    page: &AppearancePage,
    prefs: &Prefs,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let mut scan_items = Vec::new();
    for scan in ScanSound::ALL {
        if scan == ScanSound::Off {
            scan_items.push(SelectItem::Separator);
        }
        scan_items.push(SelectItem::choice(
            scan.label(),
            prefs.scan_sound == scan,
            move |this: &mut SettingsWindow, _, cx| {
                this.change(cx, |p| p.scan_sound = scan);
                let next = this.prefs_snapshot();
                this.preview_scan_bed(&next);
            },
        ));
    }
    let scan_note: SharedString = match prefs.scan_sound {
        ScanSound::Auto => {
            let resolved = prefs
                .scan_sound
                .resolve(prefs.scan_style)
                .map_or("Off", |r| r.label());
            if prefs.sound {
                format!("Follows scan style ({resolved}).").into()
            } else {
                format!("Follows scan style ({resolved}). Sounds are off in General.").into()
            }
        }
        ScanSound::Off => "No audio while Lens scans.".into(),
        _ if prefs.sound => "Ambient loop and reveal chime while Lens scans.".into(),
        _ => "Sounds are turned off in General.".into(),
    };
    setting_row(
        look,
        "Scan beam sound",
        scan_note,
        select(
            look,
            "appearance-scan-sound",
            prefs.scan_sound.label().into(),
            page.menu == Menu::ScanSound,
            scan_items,
            |this, open, _| {
                this.appearance.menu = if open { Menu::ScanSound } else { Menu::Closed };
            },
            cx,
        ),
    )
}

fn theme_card(
    page: &AppearancePage,
    prefs: &Prefs,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let now = prefs.current_theme().kind;
    let list = page.listed.unwrap_or(now);
    let note = format!(
        "Light: {} · Dark: {}. {} is on screen now.",
        pick_for(prefs, ThemeKind::Light).name,
        pick_for(prefs, ThemeKind::Dark).name,
        kind_title(now),
    );
    let colors = div()
        .flex()
        .flex_col()
        .child(setting_row(
            look,
            "Colors",
            note,
            segmented_control(
                look,
                "appearance-theme-list",
                &["Light", "Dark"],
                match list {
                    ThemeKind::Light => 0,
                    ThemeKind::Dark => 1,
                },
                |this, i, cx| {
                    this.appearance.listed = Some(if i == 0 {
                        ThemeKind::Light
                    } else {
                        ThemeKind::Dark
                    });
                    cx.notify();
                },
                cx,
            ),
        ))
        .child(div().px(px(14.0)).pb(px(14.0)).child(theme_grid(
            list,
            pick_for(prefs, list).id,
            look,
            cx,
        )));
    card(
        look,
        "Theme",
        vec![
            setting_row(
                look,
                "Theme",
                crate::platform::copy(
                    "Choose Light, Dark, or follow macOS.",
                    "Choose Light, Dark, or follow the system.",
                ),
                segmented_control(
                    look,
                    "appearance-theme-mode",
                    &["Light", "Dark", "System"],
                    match prefs.appearance {
                        Appearance::Light => 0,
                        Appearance::Dark => 1,
                        Appearance::System => 2,
                    },
                    |this, i, cx| {
                        this.appearance.listed = None;
                        this.change(cx, |p| {
                            p.appearance =
                                [Appearance::Light, Appearance::Dark, Appearance::System][i];
                        });
                    },
                    cx,
                ),
            ),
            colors,
        ],
    )
}

fn theme_grid(kind: ThemeKind, chosen: &str, look: Look, cx: &mut Context<SettingsWindow>) -> Div {
    let themes: Vec<&'static Theme> = THEMES.iter().filter(|t| t.kind == kind).collect();
    let mut grid = div().flex().flex_col().gap(px(TILE_GAP));
    for pair in themes.chunks(GRID_COLUMNS) {
        let mut line = div().flex().gap(px(TILE_GAP));
        for theme in pair {
            line = line.child(theme_tile(theme, theme.id == chosen, look, cx));
        }
        if pair.len() < GRID_COLUMNS {
            line = line.child(div().flex_1());
        }
        grid = grid.child(line);
    }
    grid
}

fn theme_tile(
    theme: &'static Theme,
    chosen: bool,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) -> Stateful<Div> {
    let colors = theme.colors();
    let dots = [
        colors.bg,
        colors.accent,
        colors.sentence_dot,
        colors.paragraph_dot,
        colors.text,
    ];
    let mut swatch = div().relative().w(px(14.0 + 9.0 * 4.0)).h(px(14.0));
    for (place, color) in dots.into_iter().enumerate() {
        swatch = swatch.child(
            div()
                .absolute()
                .left(px(place as f32 * 9.0))
                .size(px(14.0))
                .rounded_full()
                .bg(hsla_hex(color))
                .border_1()
                .border_color(look.edge),
        );
    }
    let id = theme.id;
    div()
        .id(SharedString::from(format!("theme-{id}")))
        .flex_1()
        .min_w_0()
        .h(px(TILE_HEIGHT))
        .flex()
        .items_center()
        .gap(px(16.0))
        .px(px(12.0))
        .rounded(px(RADIUS_POPOVER))
        .border_1()
        .border_color(if chosen {
            look.accent
        } else {
            look.control_edge
        })
        .bg(if chosen { look.selected } else { look.card })
        .when(!chosen, |d| {
            d.hover(move |s| {
                s.bg(look.hover_surface)
                    .border_color(look.control_hover_edge)
            })
        })
        .cursor_pointer()
        .child(swatch)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .text_color(look.text)
                .font_weight(FontWeight::MEDIUM)
                .child(theme.name),
        )
        .when(chosen, |d| d.child(check_icon(look.text)))
        .on_click(cx.listener(move |this, ev: &ClickEvent, w, cx| {
            let origin =
                crate::theme_transition::normalize_origin(ev.position(), w.viewport_size());
            this.set_theme_transition_origin(origin);
            let theme = theme_by_id(id);
            this.change(cx, |p| match theme.kind {
                ThemeKind::Light => p.light_theme = id.to_string(),
                ThemeKind::Dark => p.dark_theme = id.to_string(),
            });
        }))
}

fn text_card(
    page: &AppearancePage,
    prefs: &Prefs,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let chosen = prefs.font.as_str();
    let here = is_here(chosen, &page.installed);
    let font_note = if here {
        "Applies to the document, Overflow, and Source view.".to_string()
    } else {
        format!(
            "{chosen} is not installed {}. Using {DEFAULT_FONT} until it returns.",
            crate::platform::copy("on this Mac", "on this computer")
        )
    };

    let mut font_items: Vec<SelectItem<SettingsWindow>> = Vec::new();
    let mut kind = None;
    for name in FONTS
        .iter()
        .copied()
        .filter(|n| is_here(n, &page.installed))
    {
        let this_kind = font_meta(name).0;
        if kind.is_some_and(|k| k != this_kind) {
            font_items.push(SelectItem::Separator);
        }
        kind = Some(this_kind);
        font_items.push(SelectItem::font_choice(
            name,
            name == chosen,
            Some(crate::prefs::resolve_font_family(name).into()),
            move |this: &mut SettingsWindow, _, cx| this.change(cx, |p| p.set_font(name)),
        ));
    }
    if !FONTS.contains(&chosen) || !here {
        let current = SharedString::from(chosen.to_string());
        let picked = current.clone();
        font_items.push(SelectItem::Separator);
        font_items.push(SelectItem::font_choice(
            if here {
                current.clone()
            } else {
                format!("{chosen} (missing)").into()
            },
            true,
            here.then_some(current),
            move |this: &mut SettingsWindow, _, cx| this.change(cx, |p| p.set_font(&picked)),
        ));
    }
    let other_current = SharedString::from(chosen.to_string());
    font_items.push(SelectItem::Separator);
    font_items.push(SelectItem::choice(
        "Other…",
        false,
        move |this: &mut SettingsWindow, window, cx| {
            open_chooser(this, other_current.clone(), window, cx)
        },
    ));
    let font_title: SharedString = if here {
        chosen.to_string().into()
    } else {
        format!("{chosen} (missing)").into()
    };

    let size_items: Vec<SelectItem<SettingsWindow>> = text_sizes()
        .map(|size| {
            SelectItem::choice(
                size_title(size),
                (size - prefs.font_size).abs() < 0.5,
                move |this: &mut SettingsWindow, _, cx| this.change(cx, |p| p.font_size = size),
            )
        })
        .collect();

    let width_at = nearest(prefs.width, WIDTHS);
    let width_items: Vec<SelectItem<SettingsWindow>> = WIDTHS
        .iter()
        .zip(WIDTH_LABELS)
        .enumerate()
        .map(|(i, (width, label))| {
            let width = *width;
            SelectItem::choice(
                *label,
                i == width_at,
                move |this: &mut SettingsWindow, _, cx| {
                    this.change(cx, |p| p.width = width);
                },
            )
        })
        .collect();

    card(
        look,
        "Text",
        vec![
            setting_row(
                look,
                "Font",
                font_note,
                select(
                    look,
                    "appearance-font",
                    font_title,
                    page.menu == Menu::Font,
                    font_items,
                    |this, open, cx| {
                        if open {
                            this.appearance.installed = installed_fonts(cx);
                            this.appearance.menu = Menu::Font;
                        } else {
                            this.appearance.menu = Menu::Closed;
                        }
                    },
                    cx,
                ),
            ),
            setting_row(
                look,
                "Text size",
                "Document font size in pixels. Also in View ▸ Larger/Smaller Text.",
                select(
                    look,
                    "appearance-text-size",
                    size_title(prefs.font_size).into(),
                    page.menu == Menu::TextSize,
                    size_items,
                    |this, open, _| {
                        this.appearance.menu = if open { Menu::TextSize } else { Menu::Closed };
                    },
                    cx,
                ),
            ),
            setting_row(
                look,
                "Text width",
                "Maximum writing column width. Adapts to narrower windows.",
                select(
                    look,
                    "appearance-text-width",
                    WIDTH_LABELS[width_at].into(),
                    page.menu == Menu::TextWidth,
                    width_items,
                    |this, open, _| {
                        this.appearance.menu = if open { Menu::TextWidth } else { Menu::Closed };
                    },
                    cx,
                ),
            ),
            setting_row(
                look,
                "Highlight current line",
                "Subtly shade the active line with a left margin indicator.",
                toggle_switch(
                    look,
                    "appearance-highlight-current-line",
                    prefs.highlight_current_line,
                    true,
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.change(cx, |p| {
                            p.highlight_current_line = !p.highlight_current_line;
                        });
                    }),
                )
                .debug_selector(|| "appearance-highlight-current-line".into()),
            ),
            setting_row(
                look,
                "Blinking cursor",
                "Pulse the text cursor while idle.",
                toggle_switch(
                    look,
                    "appearance-blink-caret",
                    prefs.blink_caret,
                    true,
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.change(cx, |p| {
                            p.blink_caret = !p.blink_caret;
                        });
                    }),
                )
                .debug_selector(|| "appearance-blink-caret".into()),
            ),
        ],
    )
}

fn segmented(
    look: Look,
    id: &'static str,
    labels: &[&str],
    selected: usize,
    set: fn(&mut Prefs, usize),
    cx: &mut Context<SettingsWindow>,
) -> Stateful<Div> {
    segmented_control(
        look,
        id,
        labels,
        selected,
        move |this, i, cx| this.change(cx, |p| set(p, i)),
        cx,
    )
}

pub(super) fn sheet(
    view: &SettingsWindow,
    look: Look,
    w: &Window,
    cx: &mut Context<SettingsWindow>,
) -> Option<AnyElement> {
    font_chooser::sheet(view, look, w, cx)
}
