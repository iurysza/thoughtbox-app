//! Settings > General. Mirrors `SettingsWindowController.swift:1140-1179` (Sound, Sharing,
//! Updates) and the Obsidian vault logic around it (:496-652, `ObsidianCLI.swift`).
//!
//! Vault discovery runs `obsidian vaults verbose` off the main thread, and only in a live
//! session: hermetic windows treat the CLI as missing, so they show the folder fallback and
//! never start a process.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{prelude::*, *};

use super::SettingsWindow;
use super::widgets::{Look, button, card, row, toggle};
use crate::app::SharedApp;
use crate::prefs::{Prefs, ScanSound, SoundPack, TypingSound};
use crate::share::{self, ObsidianVault};
use crate::sound::{Sound, Tone};
use crate::text_field::{TextField, TextFieldEvent};

/// Width of fields and popups (`fieldWidth`, :1115).
pub(super) const FIELD_WIDTH: f32 = 230.0;
/// `AppSettings.defaultObsidianSubfolder`.
pub(super) const DEFAULT_SUBFOLDER: &str = "thoughtbox";
const CLI_TIMEOUT: Duration = Duration::from_secs(3);
/// `ObsidianCLI.standardCandidates`.
const CLI_CANDIDATES: [&str; 3] = [
    "/opt/homebrew/bin/obsidian",
    "/usr/local/bin/obsidian",
    "/Applications/Obsidian.app/Contents/MacOS/obsidian-cli",
];
/// `Updates.whyNot()` for a copy built from source, behind `showUpdates` (:923-929).
const SOURCE_BUILD: &str = "This copy cannot update itself. This copy was built from the source, \
not downloaded from a release. Update it the way it was built: git pull, then scripts/build-app.sh.";

// ---------------------------------------------------------------------------
// Vault discovery
// ---------------------------------------------------------------------------

/// `ObsidianDiscovery`, plus the time before the first answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Discovery {
    Looking,
    Unavailable,
    Available {
        vaults: Vec<ObsidianVault>,
        active: Option<PathBuf>,
    },
}

impl Discovery {
    fn vaults(&self) -> &[ObsidianVault] {
        match self {
            Self::Available { vaults, .. } => vaults,
            Self::Looking | Self::Unavailable => &[],
        }
    }

    /// The vault Obsidian has open, else the first.
    fn preferred(&self) -> Option<&ObsidianVault> {
        let Self::Available { vaults, active } = self else {
            return None;
        };
        active
            .as_ref()
            .and_then(|a| vaults.iter().find(|v| &v.path == a))
            .or_else(|| vaults.first())
    }
}

/// `ObsidianCLI.findExecutable`.
fn find_cli() -> Option<PathBuf> {
    let runs = |p: &Path| {
        use std::os::unix::fs::PermissionsExt;
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    CLI_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|p| runs(p))
        .or_else(|| {
            std::env::var_os("PATH").and_then(|path| {
                std::env::split_paths(&path)
                    .map(|dir| dir.join("obsidian"))
                    .find(|p| runs(p))
            })
        })
}

/// Why a helper process gave no answer.
#[derive(Debug)]
pub(super) enum RunError {
    Spawn(std::io::Error),
    Wait(std::io::Error),
    Read(std::io::Error),
    TimedOut,
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(e) => write!(f, "could not start: {e}"),
            Self::Wait(e) => write!(f, "could not wait: {e}"),
            Self::Read(e) => write!(f, "could not read its answer: {e}"),
            Self::TimedOut => f.write_str("did not answer in time"),
        }
    }
}

/// Waits for `child` until `deadline`, killing it after. Returns its status and stdout.
pub(super) fn finish(
    mut child: Child,
    deadline: Duration,
) -> Result<(ExitStatus, Vec<u8>), RunError> {
    let began = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = Vec::new();
                if let Some(mut stdout) = child.stdout.take() {
                    stdout.read_to_end(&mut out).map_err(RunError::Read)?;
                }
                return Ok((status, out));
            }
            Ok(None) if began.elapsed() <= deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                stop(&mut child);
                return Err(RunError::TimedOut);
            }
            Err(err) => {
                stop(&mut child);
                return Err(RunError::Wait(err));
            }
        }
    }
}

fn stop(child: &mut Child) {
    if let Err(err) = child.kill() {
        eprintln!("thoughtbox: could not stop helper process: {err}");
    }
    if let Err(err) = child.wait() {
        eprintln!("thoughtbox: could not reap helper process: {err}");
    }
}

/// Runs the Obsidian CLI. `None` when it fails or says nothing usable; the reason is logged.
fn run_cli(cli: &Path, args: &[&str]) -> Option<String> {
    let ran = Command::new(cli)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(RunError::Spawn)
        .and_then(|child| finish(child, CLI_TIMEOUT));
    match ran {
        Ok((status, out)) if status.success() => match String::from_utf8(out) {
            Ok(text) => Some(text),
            Err(err) => {
                eprintln!("thoughtbox: obsidian {args:?} answered in non-UTF-8: {err}");
                None
            }
        },
        Ok((status, _)) => {
            eprintln!("thoughtbox: obsidian {args:?} exited with {status}");
            None
        }
        Err(err) => {
            eprintln!("thoughtbox: obsidian {args:?} {err}");
            None
        }
    }
}

/// Logs a window that closed before an async answer came back.
pub(super) fn closed(what: &str, result: gpui::Result<()>) {
    if let Err(err) = result {
        eprintln!("thoughtbox: Settings closed before {what}: {err}");
    }
}

/// `ObsidianCLI.discoverVaults` with `activeVaultPath`. Blocks for up to a few seconds.
fn discover() -> Discovery {
    let Some(cli) = find_cli() else {
        return Discovery::Unavailable;
    };
    let vaults = run_cli(&cli, &["vaults", "verbose"])
        .map(|out| share::parse_vaults_output(&out))
        .unwrap_or_default();
    if vaults.is_empty() {
        return Discovery::Unavailable;
    }
    let active = run_cli(&cli, &["vault", "info=path"])
        .map(|out| out.trim().to_string())
        .filter(|p| p.starts_with('/'))
        .map(|p| share::export_path(Path::new(&p), ""))
        .filter(|p| p.is_dir());
    Discovery::Available { vaults, active }
}

/// `AppSettings.shortenedPath`.
fn shortened(path: &Path) -> String {
    let shown = path.to_string_lossy().into_owned();
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && shown == home => "~".into(),
        Ok(home) if !home.is_empty() && shown.starts_with(&format!("{home}/")) => {
            format!("~{}", &shown[home.len()..])
        }
        _ => shown,
    }
}

// ---------------------------------------------------------------------------
// Page state
// ---------------------------------------------------------------------------

/// Which popup menu is open on the General page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GeneralMenu {
    Closed,
    Vault,
    SoundPack,
    ScanSound,
    TypingSound,
}

/// State of the General page that outlives one render.
pub(super) struct GeneralPage {
    discovery: Discovery,
    /// Only the latest lookup's answer is shown (`obsidianLookups`).
    lookups: u64,
    menu: GeneralMenu,
    sound: Sound,
    subfolder: Entity<TextField>,
    _events: [Subscription; 2],
}

impl GeneralPage {
    /// Builds the page and starts looking for vaults.
    pub(super) fn new(
        shared: &SharedApp,
        prefs: &Prefs,
        w: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Self {
        let shown = active_subfolder(prefs, &Discovery::Looking);
        let subfolder = cx.new(|cx| {
            let mut f = TextField::new(&crate::design::palette(), cx);
            f.set_placeholder(DEFAULT_SUBFOLDER);
            f.set_wrap(false);
            f.set_text_to_end(shown, cx);
            f
        });
        let changed = cx.subscribe(
            &subfolder,
            |this: &mut SettingsWindow, _, ev: &TextFieldEvent, cx| {
                if let TextFieldEvent::Changed(typed) = ev {
                    save_subfolder(this, typed, cx);
                }
            },
        );
        let focus = subfolder.read(cx).focus_handle();
        let left = cx.on_blur(&focus, w, |this: &mut SettingsWindow, _, cx| {
            show_subfolder(this, cx);
        });
        let mut page = Self {
            discovery: Discovery::Looking,
            lookups: 0,
            menu: GeneralMenu::Closed,
            sound: shared.effects.sound_backend(prefs.sound),
            subfolder,
            _events: [changed, left],
        };
        page.lookups += 1;
        spawn_discovery(shared.is_live(), page.lookups, cx);
        page
    }

    /// Esc: closes any open popup. Returns whether Esc was taken.
    pub(super) fn dismiss_transient(&mut self) -> bool {
        let was_open = self.menu != GeneralMenu::Closed;
        self.menu = GeneralMenu::Closed;
        was_open
    }

    /// Stops any scan bed audition preview when leaving General or closing Settings.
    pub(super) fn stop_preview(&self, shared: &SharedApp) {
        shared.effects.stop_scan_bed(&self.sound);
    }
}

fn spawn_discovery(live: bool, mine: u64, cx: &mut Context<SettingsWindow>) {
    cx.spawn(async move |this, cx| {
        let found = if live {
            cx.background_executor().spawn(async { discover() }).await
        } else {
            Discovery::Unavailable
        };
        let updated = this.update(cx, |view, cx| {
            if view.general.lookups == mine {
                apply_discovery(view, found, cx);
            }
        });
        closed("Obsidian vaults were found", updated);
    })
    .detach();
}

/// `refreshObsidianVaults`.
pub(super) fn refresh_vaults(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    view.general.lookups += 1;
    spawn_discovery(view.shared.is_live(), view.general.lookups, cx);
}

/// `applyObsidianDiscovery`.
fn apply_discovery(view: &mut SettingsWindow, found: Discovery, cx: &mut Context<SettingsWindow>) {
    view.general.discovery = found;
    ensure_export_folder(view, cx);
    show_subfolder(view, cx);
    cx.notify();
}

fn snapshot(view: &SettingsWindow) -> Prefs {
    view.shared
        .prefs
        .lock()
        .map(|p| p.clone())
        .unwrap_or_default()
}

/// `ensureVaultExportFolder`: with Obsidian on and no folder yet, export to the preferred
/// vault's subfolder.
fn ensure_export_folder(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    let prefs = snapshot(view);
    if !prefs.share_obsidian || prefs.obsidian_folder.is_some() {
        return;
    }
    let Some(vault) = view.general.discovery.preferred().cloned() else {
        return;
    };
    view.change(cx, |p| {
        p.obsidian_folder = Some(share::export_path(&vault.path, &p.obsidian_subfolder));
        p.obsidian_vault = vault.name;
    });
}

/// The subfolder the field shows: where the folder sits in its vault, else the saved one.
fn active_subfolder(prefs: &Prefs, discovery: &Discovery) -> String {
    prefs
        .obsidian_folder
        .as_deref()
        .and_then(|folder| {
            share::matching_vault(folder, discovery.vaults())
                .map(|v| share::relative_subfolder(folder, v))
        })
        .unwrap_or_else(|| prefs.obsidian_subfolder.clone())
}

fn show_subfolder(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    let shown = active_subfolder(&snapshot(view), &view.general.discovery);
    view.general.subfolder.update(cx, |f, cx| {
        if f.text() != shown {
            f.set_text_to_end(shown, cx);
        }
    });
}

/// `saveObsidianSubfolder` / `controlTextDidChange`: saved as typed, the folder follows.
fn save_subfolder(view: &mut SettingsWindow, typed: &str, cx: &mut Context<SettingsWindow>) {
    let clean = share::sanitize_subfolder(typed);
    let prefs = snapshot(view);
    let vault = prefs
        .obsidian_folder
        .as_deref()
        .and_then(|f| share::matching_vault(f, view.general.discovery.vaults()))
        .or_else(|| view.general.discovery.preferred())
        .cloned();
    view.change(cx, |p| {
        if let Some(vault) = vault {
            p.obsidian_folder = Some(share::export_path(&vault.path, &clean));
            p.obsidian_vault = vault.name;
        }
        p.obsidian_subfolder = clean;
    });
}

/// `chooseObsidianFolder`: the native folder panel.
fn choose_folder(view: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
    if !view.shared.effects.allow_prompt_open() {
        return;
    }
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Choose".into()),
        extensions: None,
    });
    cx.spawn(async move |this, cx| {
        let path = match rx.await {
            Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                Some(path) => path,
                None => return,
            },
            Ok(Ok(None)) => return,
            Ok(Err(err)) => {
                eprintln!("thoughtbox: folder panel failed: {err}");
                return;
            }
            Err(err) => {
                eprintln!("thoughtbox: folder panel went away: {err}");
                return;
            }
        };
        let updated = this.update(cx, |view, cx| {
            let chosen = share::export_path(&path, "");
            let vault = share::matching_vault(&chosen, view.general.discovery.vaults()).cloned();
            view.change(cx, |p| {
                match vault {
                    Some(vault) => {
                        p.obsidian_subfolder = share::relative_subfolder(&chosen, &vault);
                        p.obsidian_vault = vault.name;
                    }
                    None => p.obsidian_vault.clear(),
                }
                p.obsidian_folder = Some(chosen);
            });
            show_subfolder(view, cx);
        });
        closed("a folder was chosen", updated);
    })
    .detach();
}

fn pick_vault(view: &mut SettingsWindow, vault: &ObsidianVault, cx: &mut Context<SettingsWindow>) {
    let vault = vault.clone();
    view.change(cx, |p| {
        p.obsidian_folder = Some(share::export_path(&vault.path, &p.obsidian_subfolder));
        p.obsidian_vault = vault.name;
    });
    show_subfolder(view, cx);
}

// ---------------------------------------------------------------------------
// Popup menu (shared with the AI page)
// ---------------------------------------------------------------------------

type Pick = Rc<dyn Fn(&mut SettingsWindow, &mut Window, &mut Context<SettingsWindow>)>;

pub(super) enum MenuItem {
    Choice {
        label: SharedString,
        selected: bool,
        pick: Pick,
    },
    Separator,
}

impl MenuItem {
    pub(super) fn choice(
        label: impl Into<SharedString>,
        selected: bool,
        pick: impl Fn(&mut SettingsWindow, &mut Window, &mut Context<SettingsWindow>) + 'static,
    ) -> Self {
        Self::Choice {
            label: label.into(),
            selected,
            pick: Rc::new(pick),
        }
    }
}

/// An `NSPopUpButton` look-alike. `set_open` flips the page's open flag.
pub(super) fn popup(
    look: Look,
    id: &'static str,
    title: SharedString,
    open: bool,
    items: Vec<MenuItem>,
    set_open: impl Fn(&mut SettingsWindow, bool) + Clone + 'static,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let opener = set_open.clone();
    let trigger = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .w(px(FIELD_WIDTH))
        .h(px(24.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        .rounded(px(6.0))
        .border_1()
        .border_color(look.pill_edge)
        .bg(if look.dark {
            look.selected
        } else {
            look.pill_bg
        })
        .hover(move |d| d.border_color(look.accent))
        .cursor_pointer()
        .text_size(px(13.0))
        .text_color(look.text)
        .child(div().flex_1().min_w_0().truncate().child(title))
        .child(div().text_color(look.note).child("⌄"))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            opener(this, true);
            cx.notify();
        }));
    let mut wrap = div().flex().flex_col().child(trigger);
    if open {
        let closer = set_open.clone();
        let mut list = div()
            .id(SharedString::from(format!("{id}-menu")))
            .w(px(FIELD_WIDTH))
            .max_h(px(320.0))
            .overflow_y_scroll()
            .py(px(4.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(look.edge)
            .bg(look.card)
            .shadow_lg()
            .on_mouse_down_out(cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                closer(this, false);
                cx.notify();
            }));
        for (i, item) in items.into_iter().enumerate() {
            list = list.child(match item {
                MenuItem::Separator => div().id(("sep", i)).my(px(4.0)).h(px(1.0)).bg(look.edge),
                MenuItem::Choice {
                    label,
                    selected,
                    pick,
                } => {
                    let closer = set_open.clone();
                    div()
                        .id(SharedString::from(format!("{id}-item-{i}")))
                        .debug_selector(move || format!("{id}-item-{i}"))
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
                        .child(div().truncate().child(label))
                        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                            closer(this, false);
                            pick(this, w, cx);
                            cx.notify();
                        }))
                }
            });
        }
        wrap = wrap.child(
            deferred(anchored().snap_to_window_with_margin(px(8.0)).child(list)).with_priority(1),
        );
    }
    wrap
}

/// A one-line text field in the settings style.
pub(super) fn field(look: Look, input: &Entity<TextField>) -> Div {
    div()
        .w(px(FIELD_WIDTH))
        .h(px(24.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .overflow_hidden()
        .rounded(px(6.0))
        .border_1()
        .border_color(look.edge)
        .bg(look.ground)
        .child(input.clone())
}

// ---------------------------------------------------------------------------
// Render
// ---------------------------------------------------------------------------

pub(super) fn render(
    view: &SettingsWindow,
    prefs: &Prefs,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(22.0))
        .child(sound_card(view, prefs, look, cx))
        .child(sharing_card(view, prefs, look, cx))
        .child(card(
            look,
            "Updates",
            vec![row(
                look,
                "Check for updates automatically",
                SOURCE_BUILD,
                // No updater runs in a source build, so the switch is off and inert.
                toggle(look, "general-updates", false, |_, _, _| {})
                    .bg(look.note.opacity(0.09))
                    .opacity(0.55)
                    .cursor_default(),
            )],
        ))
}

fn sound_card(
    view: &SettingsWindow,
    prefs: &Prefs,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let page = &view.general;
    let mut rows = vec![row(
        look,
        "Play sounds",
        "Sound effects for cycling alternatives, ghosting, and The Lab.",
        toggle(
            look,
            "general-sound",
            prefs.sound,
            cx.listener(|this, _: &ClickEvent, _, cx| {
                let mut enabled = false;
                this.change(cx, |p| {
                    p.sound = !p.sound;
                    enabled = p.sound;
                });
                this.shared
                    .effects
                    .sync_sound_enabled(&mut this.general.sound, enabled);
                if !enabled {
                    this.general.menu = GeneralMenu::Closed;
                }
            }),
        ),
    )];

    if prefs.sound {
        let pack_items: Vec<MenuItem> = SoundPack::ALL
            .into_iter()
            .map(|pack| {
                MenuItem::choice(
                    pack.label(),
                    prefs.sound_pack == pack,
                    move |this, _, cx| {
                        this.change(cx, |p| p.sound_pack = pack);
                        let next = snapshot(this);
                        this.shared
                            .effects
                            .sync_sound_enabled(&mut this.general.sound, next.sound);
                        this.shared
                            .effects
                            .play_cycle(&next, &this.general.sound, Tone::High);
                    },
                )
            })
            .collect();
        rows.push(row(
            look,
            "Sound pack",
            "Alternative cycling, ghosting, and revive sounds.",
            popup(
                look,
                "general-sound-pack",
                prefs.sound_pack.label().into(),
                page.menu == GeneralMenu::SoundPack,
                pack_items,
                |this, open| {
                    this.general.menu = if open {
                        GeneralMenu::SoundPack
                    } else {
                        GeneralMenu::Closed
                    };
                },
                cx,
            ),
        ));

        rows.push(scan_sound_row(
            look,
            prefs,
            "general-scan-sound",
            page.menu == GeneralMenu::ScanSound,
            |this, open| {
                this.general.menu = if open {
                    GeneralMenu::ScanSound
                } else {
                    GeneralMenu::Closed
                };
            },
            cx,
        ));

        let mut typing_items = Vec::new();
        for (i, typing) in TypingSound::ALL.into_iter().enumerate() {
            if i == 1 {
                typing_items.push(MenuItem::Separator);
            }
            typing_items.push(MenuItem::choice(
                typing.label(),
                prefs.typing_sound == typing,
                move |this, _, cx| {
                    this.change(cx, |p| p.typing_sound = typing);
                    let next = snapshot(this);
                    this.shared
                        .effects
                        .sync_sound_enabled(&mut this.general.sound, next.sound);
                    this.shared.effects.play_typing(&next, &this.general.sound);
                },
            ));
        }
        rows.push(row(
            look,
            "Typing sound",
            "Keystroke feedback while writing in the editor.",
            popup(
                look,
                "general-typing-sound",
                prefs.typing_sound.label().into(),
                page.menu == GeneralMenu::TypingSound,
                typing_items,
                |this, open| {
                    this.general.menu = if open {
                        GeneralMenu::TypingSound
                    } else {
                        GeneralMenu::Closed
                    };
                },
                cx,
            ),
        ));
    }

    card(look, "Sound", rows)
}

/// Shared `Scan beam sound` dropdown used in both General > Sound and Appearance > The Lab.
pub(super) fn scan_sound_row(
    look: Look,
    prefs: &Prefs,
    id: &'static str,
    open: bool,
    set_open: impl Fn(&mut SettingsWindow, bool) + Clone + 'static,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let mut scan_items = Vec::new();
    for scan in ScanSound::ALL {
        if scan == ScanSound::Off {
            scan_items.push(MenuItem::Separator);
        }
        scan_items.push(MenuItem::choice(
            scan.label(),
            prefs.scan_sound == scan,
            move |this, _, cx| {
                this.change(cx, |p| p.scan_sound = scan);
                let next = snapshot(this);
                this.shared
                    .effects
                    .sync_sound_enabled(&mut this.general.sound, next.sound);
                this.shared
                    .effects
                    .preview_scan_bed(&next, &this.general.sound);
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
        ScanSound::Off => "No audio while The Lab scans.".into(),
        _ if prefs.sound => "Ambient loop and reveal chime while The Lab scans.".into(),
        _ => "Sounds are turned off in General.".into(),
    };
    row(
        look,
        "Scan beam sound",
        scan_note,
        popup(
            look,
            id,
            prefs.scan_sound.label().into(),
            open,
            scan_items,
            set_open,
            cx,
        ),
    )
}

fn sharing_card(
    view: &SettingsWindow,
    prefs: &Prefs,
    look: Look,
    cx: &mut Context<SettingsWindow>,
) -> Div {
    let page = &view.general;
    let vaults = page.discovery.vaults();
    let looking = page.discovery == Discovery::Looking;
    let folder = prefs.obsidian_folder.as_deref();
    let matched = folder.and_then(|f| share::matching_vault(f, vaults));
    let show_vault = prefs.share_obsidian && !vaults.is_empty();
    let has_subfolder = show_vault && matched.is_some();
    let show_fallback = prefs.share_obsidian && vaults.is_empty() && !looking;

    let mut rows = vec![
        row(
            look,
            "Threads",
            "Show Threads in the Share menu.",
            toggle(
                look,
                "general-threads",
                prefs.share_threads,
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.change(cx, |p| p.share_threads = !p.share_threads)
                }),
            ),
        ),
        row(
            look,
            "LinkedIn",
            "Show LinkedIn in the Share menu.",
            toggle(
                look,
                "general-linkedin",
                prefs.share_linkedin,
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.change(cx, |p| p.share_linkedin = !p.share_linkedin)
                }),
            ),
        ),
        row(
            look,
            "Runaway LinkedIn button",
            "Show the gag LinkedIn toolbar button that dodges the pointer.",
            toggle(
                look,
                "general-linkedin-joke",
                prefs.linkedin_joke,
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.change(cx, |p| p.linkedin_joke = !p.linkedin_joke)
                }),
            ),
        ),
        row(
            look,
            "Obsidian",
            "Show Obsidian in the Share menu.",
            toggle(
                look,
                "general-obsidian",
                prefs.share_obsidian,
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    let mut on = false;
                    this.change(cx, |p| {
                        p.share_obsidian = !p.share_obsidian;
                        on = p.share_obsidian;
                    });
                    if on {
                        ensure_export_folder(this, cx);
                        refresh_vaults(this, cx);
                    }
                }),
            ),
        ),
    ];

    if show_vault {
        let mut items: Vec<MenuItem> = vaults
            .iter()
            .map(|vault| {
                let picked = vault.clone();
                MenuItem::choice(
                    vault.name.clone(),
                    matched == Some(vault),
                    move |this, _, cx| pick_vault(this, &picked, cx),
                )
            })
            .collect();
        let custom_label = folder.filter(|_| matched.is_none()).map(|f| {
            f.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| shortened(f))
        });
        if let Some(label) = &custom_label {
            items.push(MenuItem::Separator);
            items.push(MenuItem::choice(label.clone(), true, |_, _, _| {}));
        }
        items.push(MenuItem::Separator);
        items.push(MenuItem::choice(
            "Custom Folder…",
            false,
            |this, _, cx| choose_folder(this, cx),
        ));
        let title: SharedString = matched
            .map(|v| v.name.clone())
            .or(custom_label)
            .or_else(|| vaults.first().map(|v| v.name.clone()))
            .unwrap_or_default()
            .into();
        let note = folder.map_or_else(
            || "Detected automatically via the Obsidian CLI.".to_string(),
            shortened,
        );
        rows.push(row(
            look,
            "Obsidian vault",
            note,
            popup(
                look,
                "general-vault",
                title,
                page.menu == GeneralMenu::Vault,
                items,
                |this, open| {
                    this.general.menu = if open {
                        GeneralMenu::Vault
                    } else {
                        GeneralMenu::Closed
                    };
                },
                cx,
            ),
        ));
    }
    if has_subfolder {
        rows.push(row(
            look,
            "Subfolder",
            "Folder inside the vault. Leave blank for vault root.",
            field(look, &page.subfolder),
        ));
    }
    if show_fallback {
        let note = folder.map_or_else(
            || {
                "Obsidian CLI not found. Enable it in Obsidian Settings ▸ General to detect \
                 vaults, or choose a folder."
                    .to_string()
            },
            |f| {
                format!(
                    "{} · Enable Obsidian CLI in Obsidian Settings ▸ General to detect vaults.",
                    shortened(f)
                )
            },
        );
        let controls = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .when(folder.is_some(), |d| {
                d.child(button(
                    look,
                    "general-obsidian-clear",
                    "Clear",
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.change(cx, |p| p.obsidian_folder = None);
                        show_subfolder(this, cx);
                    }),
                ))
            })
            .child(button(
                look,
                "general-obsidian-choose",
                "Choose…",
                cx.listener(|this, _: &ClickEvent, _, cx| choose_folder(this, cx)),
            ));
        rows.push(row(look, "Obsidian folder", note, controls));
    }
    card(look, "Sharing", rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn vault(name: &str, path: &str) -> ObsidianVault {
        ObsidianVault {
            name: name.into(),
            path: PathBuf::from(path),
        }
    }

    #[test]
    fn preferred_vault_is_the_active_one_else_the_first() {
        let vaults = vec![vault("A", "/v/a"), vault("B", "/v/b")];
        let found = Discovery::Available {
            vaults: vaults.clone(),
            active: Some(PathBuf::from("/v/b")),
        };
        assert_eq!(found.preferred().map(|v| v.name.as_str()), Some("B"));
        let found = Discovery::Available {
            vaults,
            active: None,
        };
        assert_eq!(found.preferred().map(|v| v.name.as_str()), Some("A"));
        assert_eq!(Discovery::Unavailable.preferred(), None);
    }

    #[test]
    fn field_shows_the_folder_place_in_its_vault() {
        let found = Discovery::Available {
            vaults: vec![vault("A", "/v/a")],
            active: None,
        };
        let mut prefs = Prefs {
            obsidian_subfolder: "saved".into(),
            obsidian_folder: Some(PathBuf::from("/v/a/notes/day")),
            ..Prefs::default()
        };
        assert_eq!(active_subfolder(&prefs, &found), "notes/day");
        prefs.obsidian_folder = Some(PathBuf::from("/elsewhere"));
        assert_eq!(active_subfolder(&prefs, &found), "saved");
    }
}
