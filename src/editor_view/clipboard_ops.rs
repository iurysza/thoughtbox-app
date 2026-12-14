//! Copy, cut, rich paste, and plain-text paste actions for [`EditorView`].

use editor::VimMode;
use gpui::{ClipboardItem, Context};

use super::view::{CaretLead, EditorView, EditorViewEvent};
use crate::clipboard;

impl EditorView {
    /// Copies the active selection to the clipboard as both Markdown/plain text and semantic HTML.
    pub fn perform_copy(&mut self, cx: &mut Context<Self>) {
        let r = self.doc.selection();
        let linewise = matches!(self.doc.vim_mode(), VimMode::VisualLine);
        if let Some(copied) = self.doc.copy_rich() {
            clipboard::write_rich_clipboard(&copied, cx);
            if self.doc.vim_mode() != VimMode::Off {
                self.trigger_yank_flash(r, linewise, cx);
            }
        } else if linewise {
            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            if self.doc.vim_mode() != VimMode::Off {
                self.trigger_yank_flash(r, true, cx);
            }
        }
    }

    /// Cuts the active selection to the clipboard as both Markdown/plain text and semantic HTML.
    pub fn perform_cut(&mut self, cx: &mut Context<Self>) {
        if self.opts.mode.is_read_only() {
            return;
        }
        let Some(copied) = self.doc.cut_rich() else {
            return;
        };
        clipboard::write_rich_clipboard(&copied, cx);
        self.dismiss_prediction();
        self.anchor = None;
        self.at_row_end = false;
        self.caret_lead = CaretLead::PointerOrTyping;
        self.blink.reset_at(cx.background_executor().now());
        self.sync_list_len();
        self.reveal_caret();
        cx.emit(EditorViewEvent::Edited);
        cx.notify();
    }

    /// Pastes from the clipboard: rich HTML/Markdown when `plain_only` is `false`, or literal
    /// raw plain text when `plain_only` is `true`. Returns `true` if the document changed.
    pub fn perform_paste(&mut self, plain_only: bool, cx: &mut Context<Self>) -> bool {
        if self.opts.mode.is_read_only() {
            return false;
        }
        let live = self.opts.clipboard.is_live();
        let changed = if plain_only {
            clipboard::read_plain_clipboard(live, cx)
                .is_some_and(|text| self.doc.paste_plain(&text))
        } else {
            let payload = clipboard::read_rich_clipboard(live, cx);
            self.doc.paste_rich(&payload)
        };
        if !changed {
            return false;
        }
        self.dismiss_prediction();
        self.anchor = None;
        self.at_row_end = false;
        self.caret_lead = CaretLead::PointerOrTyping;
        self.blink.reset_at(cx.background_executor().now());
        self.sync_list_len();
        self.reveal_caret();
        cx.emit(EditorViewEvent::Edited);
        cx.notify();
        true
    }
}
