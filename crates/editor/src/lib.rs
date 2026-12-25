//! The Thoughtbox document model and editor, in pure Rust.
//!
//! It follows the original Swift and TypeScript app (`thoughtbox-app`): the same blocks and
//! runs, alternative groups, formatting, history, Vim bindings and the same saved file:
//! Markdown, an optional `<!-- overflow -->` section and a trailing
//! `<!-- thoughtbox {...} -->` record (and legacy `<!-- write_on {...} -->`). Offsets are UTF-8 bytes; convert at input boundaries.
//!
//! ```
//! let mut editor = editor::Editor::new("It is a test.".to_string());
//! editor.select(8..12);
//! let id = editor.create_group().unwrap();
//! editor.add_variant(&id, "trial");
//! assert_eq!(editor.text(), "It is a trial.");
//! assert!(editor.cycle(1));
//! assert_eq!(editor.text(), "It is a test.");
//! let file = editor.encode();
//! assert_eq!(editor::Editor::decode(&file).text(), "It is a test.");
//! ```

#![forbid(unsafe_code)]

pub mod autoformat;
pub mod blocks;
pub mod chars;
mod composition;
pub mod editor;
pub mod emphasis;
pub mod format;
pub mod history;
pub mod json;
pub mod links;
pub mod md_format;
pub mod model;
mod overflow_ops;
pub mod paste;
mod range_edit;
pub mod review;
mod review_texts;
pub mod table;
pub mod tasks;
pub mod text;
pub mod vim;
pub mod vim_ops;

pub use blocks::{Pos, Target};
pub use editor::{CycleEvent, Editor, GroupSpan, Line, LineKind, Span, VimMode, YankEvent};
pub use format::{DocState, ParsedFile, parse, serialize};
pub use model::{Block, BlockKind, Groups, Run, Scope, TableAlign, VariantGroup};
pub use paste::{ClipboardPayload, CopiedSelection, ParsedPaste};
pub use review::ReviewItem;
pub use vim::{VimLayout, VisualBox, VisualItem, VisualLine};
