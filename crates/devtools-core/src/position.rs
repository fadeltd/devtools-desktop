use std::fmt;

/// A 1-based line and column. Columns count characters, not bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

impl Position {
    /// The position of a byte offset. An offset inside a character counts as
    /// that character, and one past the end as the end.
    pub fn at(text: &str, byte_offset: usize) -> Self {
        let mut cursor = Cursor::new(text);
        cursor.advance_to(byte_offset)
    }
}

/// Turns ascending byte offsets into positions in one pass over the text.
pub(crate) struct Cursor<'a> {
    text: &'a str,
    offset: usize,
    position: Position,
}

impl<'a> Cursor<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self { text, offset: 0, position: Position { line: 1, column: 1 } }
    }

    pub(crate) fn advance_to(&mut self, byte_offset: usize) -> Position {
        let mut chars = self.text[self.offset..].chars().peekable();
        while let Some(c) = chars.next() {
            if self.offset + c.len_utf8() > byte_offset {
                break;
            }
            self.offset += c.len_utf8();
            // A \r\n pair is one line ending, counted at its \n.
            if c == '\n' || (c == '\r' && chars.peek() != Some(&'\n')) {
                self.position.line += 1;
                self.position.column = 1;
            } else {
                self.position.column += 1;
            }
        }
        self.position
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, column {}", self.line, self.column)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, needle: &str) -> (usize, usize) {
        let p = Position::at(text, text.find(needle).unwrap());
        (p.line, p.column)
    }

    #[test]
    fn counts_characters_not_bytes() {
        assert_eq!(at("é😀x", "x"), (1, 3));
    }

    #[test]
    fn ends_a_line_at_lf_crlf_and_lone_cr() {
        assert_eq!(at("a\nbx", "x"), (2, 2));
        assert_eq!(at("a\r\nbx", "x"), (2, 2));
        assert_eq!(at("a\rbx", "x"), (2, 2));
        assert_eq!(at("a\r\n\r\nx", "x"), (3, 1));
    }

    #[test]
    fn clamps_offsets_past_the_end_or_inside_a_character() {
        assert_eq!(Position::at("ab", 99), Position { line: 1, column: 3 });
        assert_eq!(Position::at("aé", 2), Position { line: 1, column: 2 });
        assert_eq!(Position::at("", 0), Position { line: 1, column: 1 });
    }
}
