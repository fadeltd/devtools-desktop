//! JSON formatter and validator.
//!
//! `serde_json` only validates. The output is written from the input's own
//! tokens, so formatting changes whitespace and nothing else. Going through
//! `serde_json::Value` would drop duplicate keys, and even its
//! `arbitrary_precision` feature rewrites `1e5` as `1e+5`.
//!
//! Nothing here recurses, so nesting depth cannot overflow the stack.

use std::borrow::Cow;
use std::cmp::Ordering;

use serde::de::IgnoredAny;

use crate::position::Cursor;
use crate::{ErrorKind, Position, ToolError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Two,
    Four,
    Tab,
    Minified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub style: Style,
    /// Sort object keys at every level. Arrays keep their order.
    pub sort_keys: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formatted {
    pub text: String,
    /// Integers a double cannot hold, in input order, at most [`MAX_LOSSY`].
    pub lossy: Vec<LossyNumber>,
    /// How many there are in total.
    pub lossy_total: usize,
}

/// An integer that JavaScript, and most JSON parsers, would silently change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LossyNumber {
    pub literal: String,
    /// What it turns into there.
    pub as_double: String,
    pub position: Position,
}

pub const MAX_LOSSY: usize = 100;

/// Indenting deeply nested input grows with the square of its depth.
pub(crate) const MAX_OUTPUT: usize = 512 * 1024 * 1024;

pub fn format(input: &str, options: &Options) -> Result<Formatted, ToolError> {
    format_within(input, options, MAX_OUTPUT)
}

pub(crate) fn format_within(
    input: &str,
    options: &Options,
    max: usize,
) -> Result<Formatted, ToolError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    if input.trim_ascii().is_empty() {
        return Err(ToolError::new(ErrorKind::Empty, "Nothing to format"));
    }
    serde_json::from_str::<IgnoredAny>(input).map_err(|e| explain(input, &e))?;

    let mut writer = Writer::new(options.style, input.len(), max);
    if options.sort_keys {
        write_sorted(input, &mut writer)?;
    } else {
        for token in Lexer::new(input) {
            writer.write(token)?;
        }
    }
    let (lossy, lossy_total) = find_lossy(input);
    Ok(Formatted { text: writer.out, lossy, lossy_total })
}

/// The members of an object that is already known to be valid JSON, in order and
/// with duplicates. Each value is the text as written. `None` for anything else.
pub(crate) fn members(json: &str) -> Option<Vec<(Cow<'_, str>, &str)>> {
    let mut lexer = Lexer::new(json);
    if lexer.next()? != Token::Open('{') {
        return None;
    }
    let mut members = Vec::new();
    // The key is missing only in an empty object.
    while let Some(Token::Scalar(key)) = lexer.next() {
        lexer.next(); // The colon.
        let mut depth = 0;
        let mut start = None;
        loop {
            let token = lexer.next()?;
            let length = if let Token::Scalar(value) = token { value.len() } else { 1 };
            start.get_or_insert(lexer.offset - length);
            match token {
                Token::Open(_) => depth += 1,
                Token::Close(_) => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                break;
            }
        }
        members.push((decode_key(key), &json[start?..lexer.offset]));
        lexer.next(); // A comma, or the end.
    }
    Some(members)
}

fn explain(input: &str, error: &serde_json::Error) -> ToolError {
    let (error, offset) = diagnose(input, error);
    error.at(Position::at(input, offset))
}

/// Turn a `serde_json` error into one that says what to do, and find its byte
/// offset.
pub(crate) fn diagnose(input: &str, error: &serde_json::Error) -> (ToolError, usize) {
    let full = error.to_string();
    let reason = full.split(" at line ").next().unwrap_or(&full);
    let mut offset = if error.is_eof() { input.len() } else { byte_offset(input, error) };

    // The validator only says it found no key or value at the closing bracket.
    // The comma before it is what to delete.
    let before = input[..offset].trim_ascii_end();
    let trailing_comma = input[offset..].starts_with(['}', ']']) && before.ends_with(',');
    if trailing_comma {
        offset = before.len() - 1;
    }

    let (message, hint) = match reason {
        _ if trailing_comma => {
            ("Trailing comma", Some("JSON does not allow a comma after the last item."))
        }
        // `ident` is for words that start like true, false or null.
        "expected value" | "expected ident" => (
            "Expected a value",
            Some("Text needs double quotes, and only true, false and null may go without."),
        ),
        "key must be a string" => {
            ("Expected a property name", Some("JSON needs double quotes around every key."))
        }
        "expected `:`" => ("Expected a colon after the property name", None),
        "expected `,` or `}`" => ("Expected a comma or a closing }", None),
        "expected `,` or `]`" => ("Expected a comma or a closing ]", None),
        "invalid number" => (
            "Invalid number",
            Some("JSON numbers cannot have a leading +, a leading zero or a trailing dot."),
        ),
        "invalid escape" => ("Invalid escape in a string", Some("Write a backslash as \\\\.")),
        "trailing characters" => (
            "Unexpected content after the end of the JSON value",
            Some("If this is a log with one value per line, it is NDJSON, not JSON."),
        ),
        "EOF while parsing a string" => {
            ("Unterminated string", Some("A closing double quote is missing."))
        }
        r if r.starts_with("EOF") => {
            ("Unexpected end of input", Some("A closing bracket or a value is missing."))
        }
        r if r.starts_with("control character") => (
            "Line break or control character inside a string",
            Some("Write it as an escape such as \\n, or add the missing closing quote."),
        ),
        other => (other, None),
    };
    let mut result = ToolError::new(ErrorKind::Invalid, message);
    result.hint = hint;
    (result, offset)
}

/// `serde_json` gives a line, ended only by `\n`, and a column in bytes.
fn byte_offset(input: &str, error: &serde_json::Error) -> usize {
    let line_start: usize =
        input.split_inclusive('\n').take(error.line().saturating_sub(1)).map(str::len).sum();
    let mut offset = (line_start + error.column().saturating_sub(1)).min(input.len());
    while !input.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Token<'a> {
    Open(char),
    Close(char),
    Colon,
    Comma,
    /// A string, number, `true`, `false` or `null`, exactly as written.
    Scalar(&'a str),
}

/// Splits text that is already known to be valid JSON.
pub(crate) struct Lexer<'a> {
    text: &'a str,
    /// Where the last token ended.
    pub(crate) offset: usize,
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self { text, offset: 0 }
    }
}

impl<'a> Iterator for Lexer<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        let bytes = self.text.as_bytes();
        while bytes.get(self.offset)?.is_ascii_whitespace() {
            self.offset += 1;
        }
        let start = self.offset;
        self.offset += 1;
        Some(match bytes[start] {
            c @ (b'{' | b'[') => Token::Open(c.into()),
            c @ (b'}' | b']') => Token::Close(c.into()),
            b':' => Token::Colon,
            b',' => Token::Comma,
            b'"' => {
                while bytes[self.offset] != b'"' {
                    self.offset += if bytes[self.offset] == b'\\' { 2 } else { 1 };
                }
                self.offset += 1;
                Token::Scalar(&self.text[start..self.offset])
            }
            _ => {
                while bytes.get(self.offset).is_some_and(|b| {
                    !b.is_ascii_whitespace() && !matches!(b, b',' | b':' | b']' | b'}')
                }) {
                    self.offset += 1;
                }
                Token::Scalar(&self.text[start..self.offset])
            }
        })
    }
}

pub(crate) struct Writer {
    pub(crate) out: String,
    /// One level of indentation, or `None` to minify.
    indent: Option<&'static str>,
    depth: usize,
    /// The last token opened a container, so a closing one stays on its line.
    opened: bool,
    max: usize,
}

impl Writer {
    pub(crate) fn new(style: Style, capacity: usize, max: usize) -> Self {
        let indent = match style {
            Style::Two => Some("  "),
            Style::Four => Some("    "),
            Style::Tab => Some("\t"),
            Style::Minified => None,
        };
        Self { out: String::with_capacity(capacity), indent, depth: 0, opened: false, max }
    }

    pub(crate) fn write(&mut self, token: Token) -> Result<(), ToolError> {
        let was_opened = std::mem::replace(&mut self.opened, matches!(token, Token::Open(_)));
        if let Token::Close(c) = token {
            self.depth -= 1;
            if !was_opened {
                self.newline()?;
            }
            self.out.push(c);
            return Ok(());
        }
        if was_opened {
            self.newline()?;
        }
        match token {
            Token::Open(c) => {
                self.out.push(c);
                self.depth += 1;
            }
            Token::Colon => self.out.push_str(if self.indent.is_some() { ": " } else { ":" }),
            Token::Comma => {
                self.out.push(',');
                self.newline()?;
            }
            Token::Scalar(s) => self.out.push_str(s),
            Token::Close(_) => unreachable!("handled above"),
        }
        Ok(())
    }

    fn newline(&mut self) -> Result<(), ToolError> {
        let Some(indent) = self.indent else { return Ok(()) };
        if self.out.len() + self.depth * indent.len() > self.max {
            return Err(ToolError::new(
                ErrorKind::TooLarge,
                format!("The formatted output would be over {} MB", self.max / (1024 * 1024)),
            )
            .hint("This input is nested very deeply. Minify it instead."));
        }
        self.out.push('\n');
        self.out.extend(std::iter::repeat_n(indent, self.depth));
        Ok(())
    }
}

/// A value and, inside an object, its key. Containers list their children by
/// index into one arena, which keeps building, walking and dropping flat.
struct Node<'a> {
    key: Option<&'a str>,
    value: Value<'a>,
}

enum Value<'a> {
    Scalar(&'a str),
    Container { open: char, children: Vec<usize> },
}

fn write_sorted(input: &str, writer: &mut Writer) -> Result<(), ToolError> {
    let nodes = build_sorted(input);

    enum Step {
        Value(usize),
        Token(Token<'static>),
    }
    let mut steps = vec![Step::Value(0)];
    while let Some(step) = steps.pop() {
        let index = match step {
            Step::Token(token) => {
                writer.write(token)?;
                continue;
            }
            Step::Value(index) => index,
        };
        if let Some(key) = nodes[index].key {
            writer.write(Token::Scalar(key))?;
            writer.write(Token::Colon)?;
        }
        match &nodes[index].value {
            Value::Scalar(s) => writer.write(Token::Scalar(s))?,
            Value::Container { open, children } => {
                writer.write(Token::Open(*open))?;
                steps.push(Step::Token(Token::Close(if *open == '{' { '}' } else { ']' })));
                for (i, child) in children.iter().enumerate().rev() {
                    steps.push(Step::Value(*child));
                    if i > 0 {
                        steps.push(Step::Token(Token::Comma));
                    }
                }
            }
        }
    }
    Ok(())
}

fn build_sorted(input: &str) -> Vec<Node<'_>> {
    let mut nodes: Vec<Node> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut key = None;
    let mut tokens = Lexer::new(input).peekable();
    while let Some(token) = tokens.next() {
        let value = match token {
            Token::Scalar(s) if tokens.peek() == Some(&Token::Colon) => {
                key = Some(s);
                continue;
            }
            Token::Scalar(s) => Value::Scalar(s),
            Token::Open(c) => Value::Container { open: c, children: Vec::new() },
            Token::Close(_) => {
                let index = open.pop().expect("validated: brackets balance");
                sort_children(&mut nodes, index);
                continue;
            }
            Token::Colon | Token::Comma => continue,
        };
        let index = nodes.len();
        if let Some(&parent) = open.last()
            && let Value::Container { children, .. } = &mut nodes[parent].value
        {
            children.push(index);
        }
        if matches!(value, Value::Container { .. }) {
            open.push(index);
        }
        nodes.push(Node { key: key.take(), value });
    }
    nodes
}

fn sort_children(nodes: &mut [Node], index: usize) {
    let Value::Container { open: '{', children } = &mut nodes[index].value else { return };
    let mut keyed: Vec<(Cow<str>, usize)> = std::mem::take(children)
        .into_iter()
        .map(|child| (decode_key(nodes[child].key.unwrap_or_default()), child))
        .collect();
    // Stable, so duplicate keys keep their order: the last one still wins.
    keyed.sort_by(|(a, _), (b, _)| natural(a, b));
    let sorted = keyed.into_iter().map(|(_, child)| child).collect();
    if let Value::Container { children, .. } = &mut nodes[index].value {
        *children = sorted;
    }
}

/// What a quoted key means. A lone surrogate has no meaning in UTF-8, so such a
/// key sorts by how it is written.
fn decode_key(quoted: &str) -> Cow<'_, str> {
    let raw = quoted.trim_matches('"');
    if quoted.contains('\\')
        && let Ok(decoded) = serde_json::from_str::<String>(quoted)
    {
        return Cow::Owned(decoded);
    }
    Cow::Borrowed(raw)
}

/// `a2` before `a10`, and `b` before `B` only when nothing else differs.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a, b);
    loop {
        let (Some(cx), Some(cy)) = (x.chars().next(), y.chars().next()) else {
            return x.len().cmp(&y.len()).then_with(|| b.cmp(a));
        };
        if cx.is_ascii_digit() && cy.is_ascii_digit() {
            let (dx, rest_x) = split_digits(x);
            let (dy, rest_y) = split_digits(y);
            let order = dx.len().cmp(&dy.len()).then_with(|| dx.cmp(dy));
            if order.is_ne() {
                return order;
            }
            (x, y) = (rest_x, rest_y);
        } else {
            let order = cx.to_lowercase().cmp(cy.to_lowercase());
            if order.is_ne() {
                return order;
            }
            (x, y) = (&x[cx.len_utf8()..], &y[cy.len_utf8()..]);
        }
    }
}

/// The leading digits without their leading zeros, and the rest.
fn split_digits(s: &str) -> (&str, &str) {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    (s[..end].trim_start_matches('0'), &s[end..])
}

/// The shortest digits that identify the double, as JavaScript prints it. When
/// those are the literal itself, the exact value shows what was lost.
fn shown_by_javascript(double: f64, literal: &str, exact: String) -> String {
    if double.is_infinite() {
        return if double > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let shortest = double.to_string();
    if shortest == literal { exact } else { shortest }
}

/// What JavaScript makes of an integer that a double cannot hold exactly.
/// `None` for one that it can, and for anything that is not an integer.
pub(crate) fn rounded_by_javascript(literal: &str) -> Option<String> {
    let digits = literal.strip_prefix('-').unwrap_or(literal);
    // Every integer of up to 15 digits fits in a double.
    if digits.len() < 16 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let double = literal.parse::<f64>().ok()?;
    let exact = format!("{double:.0}");
    (exact != literal).then(|| shown_by_javascript(double, literal, exact))
}

fn find_lossy(input: &str) -> (Vec<LossyNumber>, usize) {
    let mut lossy = Vec::new();
    let mut total = 0;
    let mut cursor = Cursor::new(input);
    let mut lexer = Lexer::new(input);
    while let Some(token) = lexer.next() {
        let Token::Scalar(literal) = token else { continue };
        if let Some(as_double) = rounded_by_javascript(literal) {
            total += 1;
            if lossy.len() < MAX_LOSSY {
                lossy.push(LossyNumber {
                    literal: literal.to_owned(),
                    as_double,
                    position: cursor.advance_to(lexer.offset - literal.len()),
                });
            }
        }
    }
    (lossy, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Options = Options { style: Style::Minified, sort_keys: false };
    const TWO: Options = Options { style: Style::Two, sort_keys: false };
    const SORTED: Options = Options { style: Style::Minified, sort_keys: true };

    fn text(input: &str, options: &Options) -> String {
        format(input, options).unwrap().text
    }

    fn error_at(input: &str) -> (usize, usize) {
        let p = format(input, &TWO).unwrap_err().position.unwrap();
        (p.line, p.column)
    }

    #[test]
    fn indents_with_each_style() {
        let input = r#"{"a":[1,{"b":null}],"c":true}"#;
        assert_eq!(
            text(input, &TWO),
            "{\n  \"a\": [\n    1,\n    {\n      \"b\": null\n    }\n  ],\n  \"c\": true\n}"
        );
        let four = Options { style: Style::Four, sort_keys: false };
        assert_eq!(text("[1]", &four), "[\n    1\n]");
        let tab = Options { style: Style::Tab, sort_keys: false };
        assert_eq!(text("[1]", &tab), "[\n\t1\n]");
    }

    #[test]
    fn lists_the_members_of_an_object() {
        let json = r#"{ "a" : [1, {"b": 2}], "a": "x}", "\u0063": -1.50 , "d":{}}"#;
        let found = members(json).unwrap();
        let found: Vec<_> = found.iter().map(|(key, value)| (&**key, *value)).collect();
        assert_eq!(
            found,
            [("a", r#"[1, {"b": 2}]"#), ("a", r#""x}""#), ("c", "-1.50"), ("d", "{}")]
        );
        assert_eq!(members(" {} "), Some(vec![]));
        for other in ["[1]", "1", "null", r#""{}""#] {
            assert_eq!(members(other), None);
        }
    }

    #[test]
    fn minifies() {
        assert_eq!(text("{ \"a\" : [ 1 ,\r\n 2 ] }\r\n", &MIN), r#"{"a":[1,2]}"#);
    }

    #[test]
    fn keeps_empty_containers_compact() {
        assert_eq!(text("[{ },[ \n ]]", &TWO), "[\n  {},\n  []\n]");
        assert_eq!(text("{}", &TWO), "{}");
    }

    #[test]
    fn formats_bare_scalars() {
        assert_eq!(text(" null ", &TWO), "null");
        assert_eq!(text("\"a, b: {}\"", &TWO), "\"a, b: {}\"");
    }

    #[test]
    fn changes_only_whitespace() {
        let input = r#"[1e5,1.0,-0,1E+2,12345678901234567890.10,"\u00e9\/","\"]\\"]"#;
        assert_eq!(text(input, &MIN), input);
    }

    #[test]
    fn keeps_duplicate_keys_and_key_order() {
        let input = r#"{"b":1,"a":2,"b":3}"#;
        assert_eq!(text(input, &MIN), input);
        assert_eq!(text(input, &SORTED), r#"{"a":2,"b":1,"b":3}"#);
    }

    #[test]
    fn sorts_keys_at_every_level_but_never_arrays() {
        assert_eq!(
            text(r#"{"z":[3,1,{"y":1,"x":2}],"a":{"d":1,"c":[]}}"#, &SORTED),
            r#"{"a":{"c":[],"d":1},"z":[3,1,{"x":2,"y":1}]}"#
        );
    }

    #[test]
    fn sorts_keys_in_natural_order() {
        assert_eq!(
            text(r#"{"a10":1,"b":1,"a2":1,"B":1,"a02x":1,"":1}"#, &SORTED),
            r#"{"":1,"a2":1,"a02x":1,"a10":1,"b":1,"B":1}"#
        );
    }

    #[test]
    fn sorts_escaped_keys_by_what_they_mean() {
        // \u0062 is b.
        assert_eq!(text(r#"{"c":1,"\u0062":2,"a":3}"#, &SORTED), r#"{"a":3,"\u0062":2,"c":1}"#);
    }

    #[test]
    fn accepts_lone_surrogate_escapes() {
        let input = r#"{"\ud800":"\udfff","a":1}"#;
        assert_eq!(text(input, &MIN), input);
        assert_eq!(text(input, &SORTED).len(), input.len());
    }

    #[test]
    fn empty_input_is_not_a_syntax_error() {
        for input in ["", "  \r\n\t", "\u{feff}"] {
            assert_eq!(format(input, &TWO).unwrap_err().kind, ErrorKind::Empty);
        }
    }

    #[test]
    fn points_at_the_trailing_comma() {
        assert_eq!(error_at(r#"{"a":1,}"#), (1, 7));
        assert_eq!(error_at("[1,\r\n  2,\r\n]"), (2, 4));
        assert_eq!(format("[1,]", &TWO).unwrap_err().message, "Trailing comma");
    }

    #[test]
    fn error_columns_count_characters() {
        assert_eq!(error_at(r#"{"é😀":x}"#), (1, 7));
        assert_eq!(error_at("{\r\n  \"é\": x\r\n}"), (2, 8));
    }

    #[test]
    fn unfinished_input_points_at_the_end() {
        assert_eq!(error_at(r#"{"a":1"#), (1, 7));
        assert_eq!(error_at("{\"a\":1\n"), (2, 1));
        assert_eq!(error_at(r#"["é"#), (1, 4));
    }

    #[test]
    fn rejects_what_json_does_not_allow() {
        for input in [
            "{a:1}",
            "{'a':1}",
            "[01]",
            "[+1]",
            "[1.]",
            "[NaN]",
            "// x\n1",
            "1 2",
            "[\"\\x\"]",
            "[\"a\nb\"]",
            "[1 2]",
            "}",
        ] {
            let error = format(input, &TWO).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Invalid, "{input}");
            assert!(error.position.is_some(), "{input}");
            assert!(!error.message.contains(" at line "), "{input}: {}", error.message);
        }
    }

    #[test]
    fn ignores_a_byte_order_mark() {
        assert_eq!(text("\u{feff}[1]", &MIN), "[1]");
        assert_eq!(error_at("\u{feff}[x]"), (1, 2));
    }

    #[test]
    fn survives_very_deep_nesting() {
        let depth = 100_000;
        let arrays = "[".repeat(depth) + &"]".repeat(depth);
        assert_eq!(text(&arrays, &MIN), arrays);
        let objects = "{\"a\":".repeat(depth) + "1" + &"}".repeat(depth);
        assert_eq!(text(&objects, &SORTED), objects);
    }

    #[test]
    fn refuses_output_that_explodes() {
        let input = "[".repeat(5_000) + &"]".repeat(5_000);
        let error = format_within(&input, &TWO, 1_000_000).unwrap_err();
        assert_eq!(error.kind, ErrorKind::TooLarge);
    }

    #[test]
    fn reports_integers_a_double_would_change() {
        let out = format("[1,\n 9007199254740993, -12345678901234567890]", &MIN).unwrap();
        assert_eq!(out.text, "[1,9007199254740993,-12345678901234567890]");
        assert_eq!(out.lossy_total, 2);
        assert_eq!(
            out.lossy[0],
            LossyNumber {
                literal: "9007199254740993".into(),
                as_double: "9007199254740992".into(),
                position: Position { line: 2, column: 2 },
            }
        );
        assert_eq!(out.lossy[1].as_double, "-12345678901234567000");
        assert_eq!(out.lossy[1].position, Position { line: 2, column: 20 });
    }

    #[test]
    fn does_not_report_exact_integers_or_digits_in_strings() {
        // 2^53 and the smallest int64 are exact; isSafeInteger would flag both.
        let input = r#"[9007199254740992,-9223372036854775808,"9007199254740993",1.0]"#;
        assert_eq!(format(input, &MIN).unwrap().lossy_total, 0);
    }

    #[test]
    fn caps_the_reported_integers_but_counts_them_all() {
        let input = format!("[{}]", vec!["9007199254740993"; 250].join(","));
        let out = format(&input, &MIN).unwrap();
        assert_eq!((out.lossy.len(), out.lossy_total), (MAX_LOSSY, 250));
    }

    #[test]
    fn a_lossy_number_is_never_said_to_be_read_as_itself() {
        let read_as = |number: &str| text_lossy(number).as_double;
        // Already rounded by JavaScript once, as IDs in API responses often are.
        assert_eq!(read_as("12345678901234567000"), "12345678901234567168");
        assert_eq!(read_as("-12345678901234567000"), "-12345678901234567168");
        assert_eq!(read_as("100000000000000000000000"), "99999999999999991611392");
        assert_eq!(read_as(&"9".repeat(400)), "Infinity");
        assert_eq!(read_as(&format!("-{}", "9".repeat(400))), "-Infinity");
    }

    fn text_lossy(number: &str) -> LossyNumber {
        format(number, &MIN).unwrap().lossy.remove(0)
    }
}
