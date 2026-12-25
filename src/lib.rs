//! Public library seam for Thoughtbox.
//!
//! Only `app`, `prefs`, `state`, and `workspace::{LineBox, UiSnapshot, Workspace}` are
//! exposed publicly; all internal shell modules remain crate-private.

pub mod app;
pub mod lab;
pub mod prefs;
pub mod state;

mod ai_client;
mod alt_ai;
mod anim;
mod app_paths;
pub mod autocomplete;
mod chrome;
mod chrome_fx;
mod chrome_icons;
mod clipboard;
#[path = "control/mod.rs"]
mod control;
mod design;
mod editor_view;
mod fx_explosion;
mod gpu_fx;
mod input_router;
mod lab_ai;
mod lab_scan;
mod macos_main_thread;
mod menubar;
mod panels;
mod platform;
mod platform_input;
mod share;
mod sound;
mod sound_audio;
mod startup_trace;
mod status_note;
mod storage;
mod studio;
mod text_field;
mod theme_transition;
mod ui;
mod updates;
mod window_commands;
mod window_frame;
mod window_init;
mod window_input;
mod window_io;
mod window_lab;
mod window_render;
mod window_review;
mod window_services;
mod workspace;

#[cfg(test)]
mod welcome_tests;

#[cfg(feature = "test-support")]
pub use alt_ai::AltGenerationToken;
pub use state::ChromeSnapshot;
#[cfg(feature = "test-support")]
pub use ui::link::LinkPopoverGeometry;
#[cfg(feature = "test-support")]
pub use workspace::FrameStats;
pub use workspace::{BlockSelection, LineBox, UiSnapshot, Workspace};

pub(crate) use app::{SharedApp, keystroke_to_chord, open_document_window};
pub(crate) use workspace::AppWindow;
