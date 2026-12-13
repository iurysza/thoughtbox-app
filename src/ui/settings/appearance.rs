//! Settings > Appearance. Mirrors `SettingsWindowController.swift:1181-1204`: Theme, Window,
//! Interface, Text and The Lab cards, the two-column theme grid (`ThemeGrid`, :1440) and the
//! searchable `Choose Font` sheet (`FontChooser`, :1574).

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Bounds, ClickEvent, Context, Div, DragMoveEvent, ElementId, Empty,
    Entity, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Render, ScrollStrategy, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Subscription, UniformListScrollHandle, Window, anchored,
    canvas, deferred, div, px, relative, uniform_list,
};

use super::SettingsWindow;
use super::widgets::{Look, card, row};
use crate::chrome::hsla_hex;
use crate::prefs::{
    Appearance, DEFAULT_FONT, DEFAULT_FONT_SIZE, FONTS, LARGEST_FONT_SIZE, Prefs, SIDEBAR_WIDTHS,
    SMALLEST_FONT_SIZE, ScanGlow, ScanSpeed, ScanStyle, THEMES, Theme, ThemeKind, UI_SCALE_LABELS,
    UI_SCALES, WIDTH_LABELS, WIDTHS, theme_by_id,
};
use crate::text_field::{TextField, TextFieldEvent};

/// Width of popups and the slider (`fieldWidth`, :1115).
const FIELD_WIDTH: f32 = 230.0;
const GRID_COLUMNS: usize = 2;
const TILE_HEIGHT: f32 = 40.0;
const TILE_GAP: f32 = 8.0;
const CHOOSER_WIDTH: f32 = 440.0;
const CHOOSER_LIST_HEIGHT: f32 = 300.0;
const CHOOSER_ROW: f32 = 28.0;

/// Which popup menu is open on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Closed,
    Font,
    TextSize,
    TextWidth,
}

/// The `Choose Font` sheet.
enum Chooser {
    Closed,
    Open(FontSearch),
}

struct FontSearch {
    field: Entity<TextField>,
    all: Rc<[SharedString]>,
    listed: Rc<[SharedString]>,
    picked: Option<usize>,
    scroll: UniformListScrollHandle,
    _events: Subscription,
}

impl FontSearch {
    fn filter(&mut self, typed: &str) {
        let typed = typed.trim().to_lowercase();
        self.listed = if typed.is_empty() {
            self.all.clone()
        } else {
            self.all
                .iter()
                .filter(|name| name.to_lowercase().contains(&typed))
                .cloned()
                .collect()
        };
        self.picked = if !typed.is_empty() && !self.listed.is_empty() {
            Some(0)
        } else {
            None
        };
        if let Some(at) = self.picked {
            self.scroll.scroll_to_item(at, ScrollStrategy::Top);
        }
    }

    fn step(&mut self, by: isize) {
        if self.listed.is_empty() {
            return;
        }
        let last = self.listed.len() as isize - 1;
        let at = self.picked.map_or(if by > 0 { 0 } else { last }, |at| {
            (at as isize + by).clamp(0, last)
        });
        self.picked = Some(at as usize);
        self.scroll
            .scroll_to_item(at as usize, ScrollStrategy::Center);
    }

    fn chosen(&self) -> Option<SharedString> {
        self.picked.and_then(|at| self.listed.get(at).cloned())
    }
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

fn installed_fonts(cx: &App) -> Rc<[SharedString]> {
    let mut names: Vec<String> = cx
        .text_system()
        .all_font_names()
        .into_iter()
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    names.into_iter().map(SharedString::from).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FontKind {
    Mono,
    Serif,
    Sans,
}

fn font_meta(name: &str) -> (FontKind, bool) {
    match name {
        "IBM Plex Mono" | "SF Mono" => (FontKind::Mono, true),
        "New York" => (FontKind::Serif, true),
        "Charter" | "Iowan Old Style" => (FontKind::Serif, false),
        "SF Pro" => (FontKind::Sans, true),
        _ => (FontKind::Sans, false),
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
        .gap(px(18.0))
        .child(theme_card(page, prefs, look, cx))
        .child(card(
            look,
            "Window",
            vec![
                row(
                    look,
                    "Translucent background",
                    "Show blurred content behind the window.",
                    super::widgets::toggle(
                        look,
                        "appearance-translucent",
                        prefs.translucent,
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.change(cx, |p| p.translucent = !p.translucent);
                        }),
                    ),
                ),
                row(
                    look,
                    "Strength",
                    "Controls transparency while keeping text readable.",
                    slider(page, prefs, look, cx),
                ),
            ],
        ))
        .child(card(
            look,
            "Interface",
            vec![
                row(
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
                row(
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
        .child(card(
            look,
            "The Lab",
            vec![
                row(
                    look,
                    "Scan style",
                    "Visual effect for the Lab reading beam.",
                    segmented(
                        look,
                        "appearance-scan-style",
                        &["Beam", "Liquid", "Prism"],
                        match prefs.scan_style {
                            ScanStyle::Beam => 0,
                            ScanStyle::Liquid => 1,
                            ScanStyle::Prism => 2,
                        },
                        |p, i| {
                            p.scan_style = [ScanStyle::Beam, ScanStyle::Liquid, ScanStyle::Prism][i]
                        },
                        cx,
                    ),
                ),
                row(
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
                        |p, i| {
                            p.scan_glow = [ScanGlow::Subtle, ScanGlow::Default, ScanGlow::Vivid][i]
                        },
                        cx,
                    ),
                ),
                row(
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
                        |p, i| {
                            p.scan_speed = [ScanSpeed::Slow, ScanSpeed::Default, ScanSpeed::Fast][i]
                        },
                        cx,
                    ),
                ),
            ],
        ))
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
        .child(row(
            look,
            "Colors",
            note,
            segmented_with(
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
            row(
                look,
                "Theme",
                "Choose Light, Dark, or follow macOS.",
                segmented_with(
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
        .rounded(px(8.0))
        .border_1()
        .border_color(if chosen { look.accent } else { look.edge })
        .bg(if chosen { look.selected } else { look.card })
        .cursor_pointer()
        .child(swatch)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .text_color(look.text)
                .when(chosen, |d| d.font_weight(FontWeight::MEDIUM))
                .child(theme.name),
        )
        .when(chosen, |d| {
            d.child(
                div()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(look.text)
                    .child("✓"),
            )
        })
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            let theme = theme_by_id(id);
            this.change(cx, |p| match theme.kind {
                ThemeKind::Light => p.light_theme = id.to_string(),
                ThemeKind::Dark => p.dark_theme = id.to_string(),
            });
        }))
}

enum MenuItem {
    Choice {
        label: SharedString,
        selected: bool,
        /// Draws the label in this family (the font popup shows each font in itself).
        sample: Option<SharedString>,
        pick: Pick,
    },
    Separator,
}

#[derive(Clone)]
enum Pick {
    Font(SharedString),
    /// Carries the current font so the sheet opens on it.
    OtherFont(SharedString),
    TextSize(f32),
    TextWidth(f32),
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
        format!("{chosen} is not installed on this Mac. Using {DEFAULT_FONT} until it returns.")
    };

    let mut font_items = Vec::new();
    let mut kind = None;
    for name in FONTS
        .iter()
        .copied()
        .filter(|n| is_here(n, &page.installed))
    {
        let this_kind = font_meta(name).0;
        if kind.is_some_and(|k| k != this_kind) {
            font_items.push(MenuItem::Separator);
        }
        kind = Some(this_kind);
        font_items.push(MenuItem::Choice {
            label: name.into(),
            selected: name == chosen,
            sample: Some(name.into()),
            pick: Pick::Font(name.into()),
        });
    }
    if !FONTS.contains(&chosen) || !here {
        font_items.push(MenuItem::Separator);
        font_items.push(MenuItem::Choice {
            label: if here {
                chosen.to_string().into()
            } else {
                format!("{chosen} (missing)").into()
            },
            selected: true,
            sample: here.then(|| chosen.to_string().into()),
            pick: Pick::Font(chosen.to_string().into()),
        });
    }
    font_items.push(MenuItem::Separator);
    font_items.push(MenuItem::Choice {
        label: "Other…".into(),
        selected: false,
        sample: None,
        pick: Pick::OtherFont(chosen.to_string().into()),
    });
    let font_title: SharedString = if here {
        chosen.to_string().into()
    } else {
        format!("{chosen} (missing)").into()
    };

    let size_items = text_sizes()
        .map(|size| MenuItem::Choice {
            label: size_title(size).into(),
            selected: (size - prefs.font_size).abs() < 0.5,
            sample: None,
            pick: Pick::TextSize(size),
        })
        .collect();

    let width_at = nearest(prefs.width, WIDTHS);
    let width_items = WIDTHS
        .iter()
        .zip(WIDTH_LABELS)
        .enumerate()
        .map(|(i, (width, label))| MenuItem::Choice {
            label: (*label).into(),
            selected: i == width_at,
            sample: None,
            pick: Pick::TextWidth(*width),
        })
        .collect();

    card(
        look,
        "Text",
        vec![
            row(
                look,
                "Font",
                font_note,
                popup(page, Menu::Font, font_title, font_items, look, cx),
            ),
            row(
                look,
                "Text size",
                "Document font size in pixels. Also in View ▸ Larger/Smaller Text.",
                popup(
                    page,
                    Menu::TextSize,
                    size_title(prefs.font_size).into(),
                    size_items,
                    look,
                    cx,
                ),
            ),
            row(
                look,
                "Text width",
                "Maximum writing column width. Adapts to narrower windows.",
                popup(
                    page,
                    Menu::TextWidth,
                    WIDTH_LABELS[width_at].into(),
                    width_items,
                    look,
                    cx,
                ),
            ),
        ],
    )
}

fn apply_pick(
    this: &mut SettingsWindow,
    pick: Pick,
    window: &mut Window,
    cx: &mut Context<SettingsWindow>,
) {
    this.appearance.menu = Menu::Closed;
    match pick {
        Pick::Font(name) => this.change(cx, |p| p.set_font(&name)),
        Pick::OtherFont(current) => open_chooser(this, current, window, cx),
        Pick::TextSize(size) => this.change(cx, |p| p.font_size = size),
        Pick::TextWidth(width) => this.change(cx, |p| p.width = width),
    }
    cx.notify();
}

fn popup(
    page: &AppearancePage,
    which: Menu,
    title: SharedString,
    items: Vec<MenuItem>,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let open = page.menu == which;
    let key = match which {
        Menu::Font => "font",
        Menu::TextSize => "text-size",
        Menu::TextWidth => "text-width",
        Menu::Closed => "closed",
    };
    let trigger = div()
        .id(SharedString::from(format!("appearance-{key}")))
        .w(px(FIELD_WIDTH))
        .h(px(24.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        .rounded(px(6.0))
        .border_1()
        .border_color(look.edge)
        .bg(look.card)
        .cursor_pointer()
        .text_size(px(13.0))
        .text_color(look.text)
        .child(div().flex_1().min_w_0().truncate().child(title))
        .child(div().text_color(look.note).child("⌄"))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if which == Menu::Font {
                this.appearance.installed = installed_fonts(cx);
            }
            this.appearance.menu = which;
            cx.notify();
        }));

    let mut wrap = div().flex().flex_col().child(trigger);
    if open {
        let mut list = div()
            .id(SharedString::from(format!("appearance-{key}-menu")))
            .w(px(FIELD_WIDTH))
            .max_h(px(320.0))
            .overflow_y_scroll()
            .py(px(4.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(look.edge)
            .bg(look.card)
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.appearance.menu = Menu::Closed;
                cx.notify();
            }));
        for (i, item) in items.into_iter().enumerate() {
            list = list.child(match item {
                MenuItem::Separator => div().id(("sep", i)).my(px(4.0)).h(px(1.0)).bg(look.edge),
                MenuItem::Choice {
                    label,
                    selected,
                    sample,
                    pick,
                } => div()
                    .id(("item", i))
                    .mx(px(4.0))
                    .px(px(8.0))
                    .h(px(24.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .rounded(px(4.0))
                    .text_size(px(13.0))
                    .text_color(look.text)
                    .cursor_pointer()
                    .hover(|s| s.bg(look.selected))
                    .child(div().w(px(12.0)).when(selected, |d| d.child("✓")))
                    .child(
                        div()
                            .truncate()
                            .when_some(sample, |d, family| d.font_family(family))
                            .child(label),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        apply_pick(this, pick.clone(), window, cx);
                    })),
            });
        }
        wrap = wrap.child(
            deferred(anchored().snap_to_window_with_margin(px(8.0)).child(list)).with_priority(1),
        );
    }
    wrap
}

struct StrengthDrag;

struct DragGhost;

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

fn strength_at(x: Pixels, track: Bounds<Pixels>) -> f32 {
    let width = f32::from(track.size.width);
    if width <= 0.0 {
        return 0.0;
    }
    ((f32::from(x - track.origin.x) / width).clamp(0.0, 1.0) * 100.0).round()
}

fn slider(
    page: &AppearancePage,
    prefs: &Prefs,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) -> Stateful<Div> {
    let enabled = prefs.translucent;
    let fraction = prefs.translucent_strength.clamp(0.0, 100.0) / 100.0;
    let track = page.track.clone();
    page.shown_strength.set(prefs.translucent_strength);
    let shown = page.shown_strength.clone();
    let knob = 16.0;
    let base = div()
        .id("appearance-strength")
        .relative()
        .w(px(FIELD_WIDTH))
        .h(px(knob))
        .flex()
        .items_center()
        .when(!enabled, |d| d.opacity(0.45))
        .child(
            canvas(move |bounds, _, _| track.set(bounds), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
        .child(
            div()
                .w_full()
                .h(px(4.0))
                .rounded_full()
                .bg(look.edge)
                .child(
                    div()
                        .h_full()
                        .w(relative(fraction))
                        .rounded_full()
                        .bg(look.accent),
                ),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .left(px((FIELD_WIDTH - knob) * fraction))
                .size(px(knob))
                .rounded_full()
                .bg(look.card)
                .border_1()
                .border_color(look.edge)
                .shadow_sm(),
        );
    if !enabled {
        return base;
    }
    let bounds = page.track.clone();
    base.cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                let value = strength_at(e.position.x, bounds.get());
                this.change(cx, |p| p.translucent_strength = value);
            }),
        )
        .on_drag(StrengthDrag, |_, _, _, cx| cx.new(|_| DragGhost))
        .on_drag_move(
            cx.listener(move |this, e: &DragMoveEvent<StrengthDrag>, _, cx| {
                let value = strength_at(e.event.position.x, e.bounds);
                if (value - shown.get()).abs() >= 1.0 {
                    shown.set(value);
                    this.change(cx, |p| p.translucent_strength = value);
                }
            }),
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
    segmented_with(
        look,
        id,
        labels,
        selected,
        move |this, i, cx| this.change(cx, |p| set(p, i)),
        cx,
    )
}

fn segmented_with(
    look: Look,
    id: &'static str,
    labels: &[&str],
    selected: usize,
    on: impl Fn(&mut SettingsWindow, usize, &mut Context<SettingsWindow>) + Clone + 'static,
    cx: &mut Context<SettingsWindow>,
) -> Stateful<Div> {
    let mut control = div()
        .id(id)
        .flex()
        .p(px(2.0))
        .gap(px(2.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(look.edge)
        .bg(look.sidebar);
    for (i, label) in labels.iter().enumerate() {
        let on = on.clone();
        let chosen = i == selected;
        control = control.child(
            div()
                .id((id, i))
                .px(px(10.0))
                .h(px(20.0))
                .flex()
                .items_center()
                .rounded(px(5.0))
                .text_size(px(12.0))
                .text_color(look.text)
                .cursor_pointer()
                .when(chosen, |d| {
                    d.bg(look.card).font_weight(FontWeight::MEDIUM).shadow_sm()
                })
                .child(SharedString::from(label.to_string()))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if !chosen {
                        on(this, i, cx);
                    }
                })),
        );
    }
    control
}

fn open_chooser(
    this: &mut SettingsWindow,
    chosen: SharedString,
    window: &mut Window,
    cx: &mut Context<SettingsWindow>,
) {
    let installed = installed_fonts(cx);
    this.appearance.installed = installed.clone();
    let field = cx.new(|cx| {
        let mut f = TextField::new(&crate::design::palette(), cx);
        f.set_placeholder("Search installed fonts");
        f.set_wrap(false);
        f
    });
    let events = cx.subscribe_in(
        &field,
        window,
        |this: &mut SettingsWindow, _, ev: &TextFieldEvent, window, cx| {
            let Chooser::Open(search) = &mut this.appearance.chooser else {
                return;
            };
            match ev {
                TextFieldEvent::Changed(typed) => search.filter(typed),
                TextFieldEvent::Down => search.step(1),
                TextFieldEvent::Up => search.step(-1),
                TextFieldEvent::Submit => {
                    if let Some(name) = search.chosen() {
                        choose_font(this, name, window, cx);
                        return;
                    }
                }
                TextFieldEvent::Cancel => {
                    this.appearance.chooser = Chooser::Closed;
                    this.sidebar.read(cx).focus.clone().focus(window, cx);
                }
                _ => return,
            }
            cx.notify();
        },
    );
    let scroll = UniformListScrollHandle::new();
    let picked = installed
        .iter()
        .position(|name| name.eq_ignore_ascii_case(&chosen));
    if let Some(at) = picked {
        scroll.scroll_to_item(at, ScrollStrategy::Center);
    }
    field.update(cx, |f, cx| f.focus_end(window, cx));
    this.appearance.chooser = Chooser::Open(FontSearch {
        field,
        listed: installed.clone(),
        all: installed,
        picked,
        scroll,
        _events: events,
    });
    cx.notify();
}

fn choose_font(
    this: &mut SettingsWindow,
    name: SharedString,
    window: &mut Window,
    cx: &mut Context<SettingsWindow>,
) {
    this.appearance.chooser = Chooser::Closed;
    this.change(cx, |p| p.set_font(&name));
    this.sidebar.read(cx).focus.clone().focus(window, cx);
    cx.notify();
}

pub(super) fn sheet(
    view: &SettingsWindow,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) -> Option<AnyElement> {
    let Chooser::Open(search) = &view.appearance.chooser else {
        return None;
    };
    let entity = cx.entity();
    let listed = search.listed.clone();
    let picked = search.picked;
    let count = listed.len();
    let list = uniform_list("font-chooser-list", count, move |range, _, _| {
        range
            .map(|at| {
                let name = listed[at].clone();
                let entity = entity.clone();
                let here = Some(at) == picked;
                div()
                    .id(("font", at))
                    .h(px(CHOOSER_ROW))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .rounded(px(5.0))
                    .when(here, |d| d.bg(look.selected))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.0))
                            .text_color(look.text)
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .max_w(px(150.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_family(name.clone())
                            .text_size(px(14.0))
                            .text_color(look.note)
                            .child("Write on"),
                    )
                    .on_click(move |e: &ClickEvent, window, cx: &mut App| {
                        let name = name.clone();
                        entity.update(cx, |this, cx| {
                            if e.click_count() >= 2 {
                                choose_font(this, name, window, cx);
                            } else if let Chooser::Open(search) = &mut this.appearance.chooser {
                                search.picked = Some(at);
                                cx.notify();
                            }
                        });
                    })
            })
            .collect()
    })
    .track_scroll(&search.scroll)
    .size_full();

    let can_choose = search.picked.is_some();
    let field = search.field.clone();
    let panel = div()
        .id("font-chooser")
        .occlude()
        .w(px(CHOOSER_WIDTH))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .px(px(20.0))
        .pt(px(18.0))
        .pb(px(18.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(look.edge)
        .bg(look.ground)
        .shadow_lg()
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(look.text)
                .child("Choose Font"),
        )
        .child(
            div()
                .h(px(28.0))
                .px(px(8.0))
                .flex()
                .items_center()
                .rounded(px(6.0))
                .border_1()
                .border_color(look.edge)
                .bg(look.card)
                .child(field),
        )
        .child(
            div()
                .relative()
                .h(px(CHOOSER_LIST_HEIGHT))
                .p(px(4.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(look.edge)
                .bg(look.card)
                .child(list)
                .when(count == 0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.0))
                            .text_color(look.note)
                            .child("No matching fonts."),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(10.0))
                .child(sheet_button(
                    look,
                    "font-chooser-cancel",
                    "Cancel",
                    true,
                    false,
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.appearance.chooser = Chooser::Closed;
                        this.sidebar.read(cx).focus.clone().focus(window, cx);
                        cx.notify();
                    }),
                ))
                .child(sheet_button(
                    look,
                    "font-chooser-choose",
                    "Choose",
                    can_choose,
                    true,
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        let Chooser::Open(search) = &this.appearance.chooser else {
                            return;
                        };
                        if let Some(name) = search.chosen() {
                            choose_font(this, name, window, cx);
                        }
                    }),
                )),
        );

    Some(
        div()
            .id("font-chooser-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(28.0))
            .child(panel)
            .into_any_element(),
    )
}

fn sheet_button(
    look: Look,
    id: impl Into<ElementId>,
    text: &'static str,
    enabled: bool,
    primary: bool,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let fill: Hsla = if primary { look.accent } else { look.card };
    let base = div()
        .id(id.into())
        .h(px(24.0))
        .px(px(14.0))
        .flex()
        .items_center()
        .rounded(px(6.0))
        .border_1()
        .border_color(look.edge)
        .bg(fill)
        .text_size(px(13.0))
        .text_color(if primary { look.ground } else { look.text })
        .child(text);
    if enabled {
        base.cursor_pointer().on_click(action)
    } else {
        base.opacity(0.45)
    }
}
