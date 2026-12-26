//! Text too large for an editor, indexed so any line can be found at once.

use std::sync::Arc;

/// Longer lines are cut for display. Laying out a minified 5 MB line would
/// freeze the window, and nobody reads that far sideways.
pub const MAX_LINE_CHARS: usize = 2_000;

pub struct Document {
    text: Arc<str>,
    /// Byte offset of each line.
    starts: Vec<usize>,
}

impl Document {
    pub fn new(text: impl Into<Arc<str>>) -> Self {
        let text = text.into();
        let mut starts: Vec<usize> = text.match_indices('\n').map(|(at, _)| at + 1).collect();
        starts.insert(0, 0);
        // Nothing follows a final line break, and empty text has no lines.
        starts.pop_if(|start| *start == text.len());
        Self { text, starts }
    }

    pub fn text(&self) -> &Arc<str> {
        &self.text
    }

    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    /// A line without its terminator, cut to [`MAX_LINE_CHARS`], and how many
    /// characters were left out.
    pub fn line(&self, index: usize) -> (&str, usize) {
        let start = self.starts[index];
        let end = self.starts.get(index + 1).map_or(self.text.len(), |next| *next);
        let line = &self.text[start..end];
        let line = line.strip_suffix('\n').unwrap_or(line);
        clip(line.strip_suffix('\r').unwrap_or(line), MAX_LINE_CHARS)
    }
}

/// The first `max` characters, and how many follow.
pub fn clip(text: &str, max: usize) -> (&str, usize) {
    match text.char_indices().nth(max) {
        Some((end, _)) => (&text[..end], text[end..].chars().count()),
        None => (text, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        let document = Document::new(text);
        (0..document.line_count()).map(|i| document.line(i).0.to_owned()).collect()
    }

    #[test]
    fn splits_lines_without_a_phantom_last_one() {
        assert!(lines("").is_empty());
        assert_eq!(lines("a"), ["a"]);
        assert_eq!(lines("a\n"), ["a"]);
        assert_eq!(lines("a\n\nb"), ["a", "", "b"]);
        assert_eq!(lines("\n"), [""]);
    }

    #[test]
    fn drops_carriage_returns_from_display_only() {
        let document = Document::new("a\r\nb\r\n");
        assert_eq!(lines("a\r\nb\r\n"), ["a", "b"]);
        assert_eq!(&**document.text(), "a\r\nb\r\n");
    }

    #[test]
    fn cuts_long_lines_between_characters_but_keeps_the_text() {
        let long = "é".repeat(MAX_LINE_CHARS + 5);
        let document = Document::new(long.as_str());
        let (shown, omitted) = document.line(0);
        assert_eq!((shown.chars().count(), omitted), (MAX_LINE_CHARS, 5));
        assert_eq!(document.text().len(), long.len());
    }

    #[test]
    fn clip_leaves_short_text_alone() {
        assert_eq!(clip("né", 2), ("né", 0));
        assert_eq!(clip("née", 2), ("né", 1));
    }
}
