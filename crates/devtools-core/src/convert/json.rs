//! JSON in and out. Comments and trailing commas are accepted, because
//! configuration files are full of them.

use std::borrow::Cow;
use std::iter::Peekable;
use std::rc::Rc;

use serde::de::IgnoredAny;

use super::value::{Float, MAX_DEPTH, Members, Node, Problems, Value, invalid, too_deep};
use super::{Format, Reading};
use crate::json::{Lexer, MAX_OUTPUT, Style, Token, Writer, diagnose};
use crate::text::short;
use crate::{Position, ToolError};

pub(super) fn read(text: &str) -> Result<Reading, ToolError> {
    let mut reading = Reading::new(Format::Json);
    let validate = |text: &str| serde_json::from_str::<IgnoredAny>(text);
    let mut strict = Cow::Borrowed(text);
    if let Err(error) = validate(text) {
        let stripped = strip_comments(text).unwrap_or_else(|| text.to_owned());
        let error = if stripped == text { Some(error) } else { validate(&stripped).err() };
        if let Some(error) = error {
            // Both texts have the same length, but not the same characters.
            let (error, offset) = diagnose(&stripped, &error);
            return Err(error.at(Position::at(text, offset)));
        }
        strict = Cow::Owned(stripped);
        reading.notes.push(
            "Read as JSON with comments. Comments and trailing commas are not carried over.".into(),
        );
    }

    let mut reader = Reader { text, tokens: Tokens::new(&strict), duplicate: None, duplicates: 0 };
    let value = reader.value(0)?;
    if let Some((key, at)) = &reader.duplicate {
        let place = format!("{:?} (line {})", short(key), Position::at(text, *at).line);
        reading.warnings.push(match reader.duplicates {
            1 => format!("The key {place} is a duplicate. Only its last value is kept."),
            count => format!(
                "{count} keys are duplicates, such as {place}. Only the last value of each is kept."
            ),
        });
    }
    reading.documents.push(value);
    Ok(reading)
}

/// Tokens with the byte offset each one starts at.
struct Tokens<'a>(Lexer<'a>);

impl<'a> Tokens<'a> {
    fn new(text: &'a str) -> Peekable<Self> {
        Self(Lexer::new(text)).peekable()
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = (usize, Token<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let token = self.0.next()?;
        let length = if let Token::Scalar(text) = token { text.len() } else { 1 };
        Some((self.0.offset - length, token))
    }
}

struct Reader<'a> {
    /// As the user wrote it, for positions.
    text: &'a str,
    tokens: Peekable<Tokens<'a>>,
    /// The first key that was repeated.
    duplicate: Option<(Rc<str>, usize)>,
    duplicates: usize,
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> (usize, Token<'a>) {
        self.tokens.next().expect("validated: the value is complete")
    }

    /// Step over a token if it is next.
    fn skip(&mut self, token: Token) -> bool {
        self.tokens.next_if(|(_, next)| *next == token).is_some()
    }

    fn value(&mut self, depth: usize) -> Result<Node, ToolError> {
        let (at, token) = self.next();
        if depth > MAX_DEPTH {
            return Err(too_deep(self.text, at));
        }
        let value = match token {
            Token::Open('[') => {
                let mut list = Vec::new();
                while !self.skip(Token::Close(']')) {
                    list.push(self.value(depth + 1)?);
                    self.skip(Token::Comma);
                }
                Value::List(list.into())
            }
            Token::Open(_) => {
                let mut members = Members::default();
                while !self.skip(Token::Close('}')) {
                    let (at, Token::Scalar(key)) = self.next() else { unreachable!("validated") };
                    let key = self.string(key, at)?;
                    self.next(); // The colon.
                    let node = Node { at, ..self.value(depth + 1)? };
                    match members.find(&key) {
                        None => members.push(key, node),
                        Some(index) => {
                            self.duplicate.get_or_insert((key, at));
                            self.duplicates += 1;
                            members.replace(index, node);
                        }
                    }
                    self.skip(Token::Comma);
                }
                members.finish()
            }
            Token::Scalar("null") => Value::Null,
            Token::Scalar("true") => Value::Bool(true),
            Token::Scalar("false") => Value::Bool(false),
            Token::Scalar(text) if text.starts_with('"') => Value::String(self.string(text, at)?),
            Token::Scalar(number) if number.contains(['.', 'e', 'E']) => {
                Value::Float(Float::Finite(number.into()))
            }
            Token::Scalar(number) => Value::Int(number.into()),
            Token::Close(_) | Token::Colon | Token::Comma => unreachable!("validated"),
        };
        Ok(Node { at, value })
    }

    fn string(&self, quoted: &str, at: usize) -> Result<Rc<str>, ToolError> {
        if !quoted.contains('\\') {
            return Ok(quoted[1..quoted.len() - 1].into());
        }
        serde_json::from_str::<String>(quoted).map(Into::into).map_err(|_| {
            invalid("This text has half of a \\u escape pair, which is not a character")
                .hint("Characters beyond \\uffff, such as emoji, need two \\u escapes in a row.")
                .at(Position::at(self.text, at))
        })
    }
}

/// The text with comments and trailing commas turned into spaces, so that
/// everything else keeps its place. `None` if there are none.
fn strip_comments(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut changed = false;
    // The last two bytes that are not spaces, and where the last one is.
    let (mut before, mut last, mut last_at) = (0, 0, 0);
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        match (bytes[i], bytes.get(i + 1)) {
            (b'"', _) => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            (b'/', Some(b'/' | b'*')) => {
                let rest = &text[i + 2..];
                let end = if bytes[i + 1] == b'/' {
                    rest.find(['\n', '\r']).unwrap_or(rest.len())
                } else {
                    rest.find("*/")? + 2
                };
                i += 2 + end;
                for byte in &mut out[start..i] {
                    if !matches!(*byte, b'\n' | b'\r') {
                        *byte = b' ';
                    }
                }
                changed = true;
                continue;
            }
            (b'}' | b']', _)
                if last == b',' && !matches!(before, 0 | b'{' | b'[' | b',' | b':') =>
            {
                out[last_at] = b' ';
                changed = true;
            }
            _ => {}
        }
        if !bytes[start].is_ascii_whitespace() {
            (before, last, last_at) = (last, bytes[start], start);
        }
        i += 1;
    }
    changed.then(|| String::from_utf8(out).expect("only whole characters became spaces"))
}

pub(super) fn write(node: &Node, style: Style) -> Result<String, Problems> {
    let mut writer = Writer::new(style, 0, MAX_OUTPUT);
    write_value(&node.value, &mut writer)?;
    Ok(writer.out)
}

fn write_value(value: &Value, writer: &mut Writer) -> Result<(), ToolError> {
    match value {
        Value::Null => writer.write(Token::Scalar("null")),
        Value::Bool(value) => writer.write(Token::Scalar(if *value { "true" } else { "false" })),
        Value::Int(digits) | Value::Float(Float::Finite(digits)) => {
            writer.write(Token::Scalar(digits))
        }
        Value::Float(_) => writer.write(Token::Scalar("null")),
        Value::String(text) => writer.write(Token::Scalar(&quoted(text))),
        Value::List(list) => {
            writer.write(Token::Open('['))?;
            for (index, item) in list.iter().enumerate() {
                if index > 0 {
                    writer.write(Token::Comma)?;
                }
                write_value(&item.value, writer)?;
            }
            writer.write(Token::Close(']'))
        }
        Value::Map(members) => {
            writer.write(Token::Open('{'))?;
            for (index, (key, item)) in members.iter().enumerate() {
                if index > 0 {
                    writer.write(Token::Comma)?;
                }
                writer.write(Token::Scalar(&quoted(key)))?;
                writer.write(Token::Colon)?;
                write_value(&item.value, writer)?;
            }
            writer.write(Token::Close('}'))
        }
    }
}

/// Text as a JSON string. TOML and YAML read these too.
pub(super) fn quoted(text: &str) -> String {
    serde_json::to_string(text).expect("text always has a JSON form")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_become_spaces_and_everything_else_stays_in_place() {
        let strip = |text| strip_comments(text).unwrap();
        assert_eq!(strip("[1, // é\n2,]"), "[1,      \n2 ]");
        assert_eq!(strip("{\"a\":/* x\n */1}"), "{\"a\":    \n   1}");
        assert_eq!(strip(r#"["//", "\"/*", 1 , ]"#), r#"["//", "\"/*", 1   ]"#);
        assert_eq!(strip("[1,/**/]"), "[1     ]");
        assert_eq!(strip_comments("[1,,]").unwrap_or("same".into()), "same");
        for same in ["[,]", "{,}", "[1]", "\"// no", "/* open", "", "[1/2]"] {
            assert_eq!(strip_comments(same), None, "{same}");
        }
    }
}
