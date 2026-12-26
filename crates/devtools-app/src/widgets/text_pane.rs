//! A pane of text: an editor while the text is small, a viewer once it is not.

use std::ops::Range;
use std::sync::Arc;

use eframe::egui::{
    Context, Event, Frame, Id, Margin, ScrollArea, TextBuffer, TextEdit, TextStyle, Ui,
};

use super::controls::focus_ring;
use super::document::Document;
use super::viewer::viewer;

/// Editors lay out all of their text on every frame, so past this it is
/// opens read-only. 1 MB took 50 ms a frame, and up to 200 ms per typed character.
pub const MAX_EDITABLE_BYTES: usize = 256 * 1024;

/// Text that is already being edited may grow to this. Locking it at the first
/// limit would take the keyboard and undo away in the middle of a word.
const MAX_GROWN_BYTES: usize = 2 * MAX_EDITABLE_BYTES;

pub struct TextPane {
    content: Content,
}

enum Content {
    Small(String),
    Large(Document),
}

impl Default for TextPane {
    fn default() -> Self {
        String::new().into()
    }
}

impl From<String> for TextPane {
    fn from(text: String) -> Self {
        let content = if text.len() > MAX_EDITABLE_BYTES {
            Content::Large(Document::new(text))
        } else {
            Content::Small(text)
        };
        Self { content }
    }
}

impl TextPane {
    pub fn text(&self) -> &str {
        match &self.content {
            Content::Small(text) => text,
            Content::Large(document) => document.text(),
        }
    }

    /// The text for another thread, without copying it when it is large.
    pub fn shared(&self) -> Arc<str> {
        match &self.content {
            Content::Small(text) => text.as_str().into(),
            Content::Large(document) => Arc::clone(document.text()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text().is_empty()
    }

    pub fn is_read_only(&self) -> bool {
        matches!(self.content, Content::Large(_))
    }

    /// Show an editor. Returns whether the text changed.
    pub fn edit(&mut self, ui: &mut Ui, id: &str, hint: &str) -> bool {
        let Content::Small(text) = &mut self.content else {
            self.show(ui, id);
            return false;
        };
        if let Some(replaced) = take_large_paste(ui, Id::unique(id), text) {
            *self = replaced.into();
            return true;
        }
        editor(ui, id, text, hint)
    }

    /// Show the text for selecting and copying only.
    pub fn show(&self, ui: &mut Ui, id: &str) {
        match &self.content {
            Content::Small(text) => {
                editor(ui, id, &mut text.as_str(), "");
            }
            Content::Large(document) => viewer(ui, id, document),
        }
    }
}

/// Drop the undo history of a field, so that undo cannot bring a cleared secret
/// back.
pub fn forget_undo(ctx: &Context, id: &str) {
    let id = Id::unique(id);
    if let Some(mut state) = TextEdit::load_state(ctx, id) {
        state.clear_undoer();
        state.store(ctx, id);
    }
}

fn editor(ui: &mut Ui, id: &str, text: &mut dyn TextBuffer, hint: &str) -> bool {
    let area = ui.available_rect_before_wrap();
    let id = Id::unique(id);
    let changed = ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink(false)
        .show(ui, |ui| {
            TextEdit::multiline(text)
                .id(id)
                .font(TextStyle::Monospace)
                .hint_text(hint)
                .frame(Frame::new().inner_margin(Margin::symmetric(12, 8)))
                .desired_width(f32::INFINITY)
                .min_size(ui.available_size())
                .show(ui)
                .response
                .changed()
        })
        .inner;
    if ui.memory(|memory| memory.has_focus(id)) {
        focus_ring(ui, area);
    }
    changed
}

/// Catch a paste that is too large to edit before the editor lays it out,
/// which would freeze the window. Returns the resulting text.
fn take_large_paste(ui: &Ui, id: Id, text: &str) -> Option<String> {
    if !ui.memory(|memory| memory.has_focus(id)) {
        return None;
    }
    let pasted = ui.input_mut(|input| {
        let index = input.events.iter().position(|event| {
            matches!(event, Event::Paste(pasted) if pasted.len() > MAX_EDITABLE_BYTES
                || pasted.len() + text.len() > MAX_GROWN_BYTES)
        })?;
        match input.events.remove(index) {
            Event::Paste(pasted) => Some(pasted),
            _ => None,
        }
    })?;
    let end = text.chars().count();
    let selected = TextEdit::load_state(ui.ctx(), id)
        .and_then(|state| state.cursor.char_range())
        .map_or(end..end, |cursor| {
            let (a, b): (usize, usize) =
                (cursor.primary.index.into(), cursor.secondary.index.into());
            a.min(b)..a.max(b)
        });
    Some(splice(text, selected, &pasted))
}

/// Replace the characters in `range` with `insert`.
fn splice(text: &str, range: Range<usize>, insert: &str) -> String {
    let byte = |index| text.char_indices().nth(index).map_or(text.len(), |(at, _)| at);
    [&text[..byte(range.start)], insert, &text[byte(range.end)..]].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splices_by_character_not_byte() {
        assert_eq!(splice("é日x", 1..2, "--"), "é--x");
        assert_eq!(splice("ab", 2..2, "c"), "abc");
        assert_eq!(splice("", 0..0, "c"), "c");
        assert_eq!(splice("abc", 0..3, ""), "");
    }
}
