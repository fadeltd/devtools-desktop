//! YAML in and out. Reading follows YAML 1.2, or 1.1 in a document that says
//! `%YAML 1.1`. Writing keeps to what readers of both versions agree on.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use granit_parser::{
    ErrorKind as Scan, Event, Parser, ScalarStyle, ScanError, Span, StrInput, Tag,
};

use super::json::quoted;
use super::value::{
    Float, MAX_DEPTH, Members, Node, Problems, Value, decimal, float, invalid, sentence, too_deep,
};
use super::{Format, Reading, count, too_large};
use crate::json::{MAX_OUTPUT, Style};
use crate::text::{is_space, short};
use crate::{Position, ToolError};

/// How much aliases may add when written out in full, in bytes and values.
/// A few lines of nested aliases can otherwise stand for terabytes.
const MAX_EXPANDED: usize = 64 * 1024 * 1024;

pub(super) fn read(text: &str) -> Reading {
    let options = granit_parser::options! {
        emit_unresolved_aliases: true,
        max_buffered_comment_events: usize::MAX,
    };
    let mut reader = Reader {
        text,
        events: Parser::new_from_str_with_options(text, options),
        reading: Reading::new(Format::Yaml),
        yaml_1_1: false,
        declared_1_1: false,
        anchors: HashMap::new(),
        expanded: 0,
        aliases: 0,
        merges: 0,
        booleans: Examples::default(),
        octals: Examples::default(),
        padded: Examples::default(),
        sexagesimals: Examples::default(),
    };
    // What stopped it is already among the problems.
    let _ = reader.documents();
    reader.add_notes();
    reader.reading
}

/// Reading cannot go on. The reason has been recorded.
struct Stopped;

/// A value with what it takes to write it out.
#[derive(Clone)]
struct Measured {
    node: Node,
    size: usize,
    depth: usize,
}

struct Reader<'a> {
    text: &'a str,
    events: Parser<'a, StrInput<'a>>,
    reading: Reading,
    yaml_1_1: bool,
    declared_1_1: bool,
    anchors: HashMap<usize, Measured>,
    expanded: usize,
    aliases: usize,
    merges: usize,
    booleans: Examples,
    octals: Examples,
    /// Numbers with a zero in front that are not octal either.
    padded: Examples,
    sexagesimals: Examples,
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> Result<(Event<'a>, Span), Stopped> {
        loop {
            match self.events.next() {
                Some(Ok((Event::Comment { .. }, _))) => self.reading.comments = true,
                Some(Ok(next)) => return Ok(next),
                Some(Err(error)) => {
                    self.reading.errors.add(|| explain(self.text, &error));
                    return Err(Stopped);
                }
                None => return Err(Stopped),
            }
        }
    }

    fn documents(&mut self) -> Result<(), Stopped> {
        loop {
            match self.next()? {
                (Event::StreamEnd { .. }, _) => return Ok(()),
                (Event::DocumentStart { version, .. }, _) => {
                    self.yaml_1_1 = version.is_some_and(|v| (v.major, v.minor) == (1, 1));
                    self.declared_1_1 |= self.yaml_1_1;
                    self.anchors.clear();
                    let first = self.next()?;
                    let root = self.node(first, 0)?;
                    self.reading.documents.push(root.node);
                }
                _ => {}
            }
        }
    }

    fn node(
        &mut self,
        (event, span): (Event<'a>, Span),
        depth: usize,
    ) -> Result<Measured, Stopped> {
        let at = offset(&span);
        if depth > MAX_DEPTH {
            self.reading.errors.add(|| too_deep(self.text, at));
            return Err(Stopped);
        }
        let anchor = event.anchor_id().filter(|id| *id != 0);
        let measured = match event {
            Event::Alias { anchor_id, .. } => return self.alias(anchor_id, at, depth),
            Event::UnresolvedAlias { name, .. } => {
                self.reading.errors.add_at(self.text, at, || {
                    let name = short(&name);
                    invalid(format!("The alias *{name} has no anchor &{name} before it"))
                        .hint("Define the anchor (&name) before any alias (*name) that uses it.")
                });
                Measured { node: Node { at, value: Value::Null }, size: 1, depth: 0 }
            }
            Event::Scalar { value, style, tag, .. } => {
                let size = value.len() + 1;
                let value = self.scalar(&value, style, tag.as_deref(), &span);
                Measured { node: Node { at, value }, size, depth: 0 }
            }
            Event::SequenceStart { tag, .. } => {
                self.collection_tag(tag.as_deref(), "seq", &span);
                self.list(at, depth)?
            }
            Event::MappingStart { tag, .. } => {
                self.collection_tag(tag.as_deref(), "map", &span);
                self.map(at, depth)?
            }
            _ => return Err(Stopped),
        };
        if let Some(id) = anchor {
            self.anchors.insert(id, measured.clone());
        }
        Ok(measured)
    }

    fn alias(&mut self, id: usize, at: usize, depth: usize) -> Result<Measured, Stopped> {
        self.aliases += 1;
        let problem = match self.anchors.get(&id) {
            None => invalid("This alias is inside the value it stands for, which never ends"),
            Some(anchor) => {
                self.expanded = self.expanded.saturating_add(anchor.size);
                if self.expanded > MAX_EXPANDED {
                    invalid("Written out in full, the aliases would make this document enormous")
                        .hint("It may be an “alias bomb”, made to exhaust a program's memory.")
                } else if depth + anchor.depth > MAX_DEPTH {
                    too_deep(self.text, at)
                } else {
                    let node = Node { at, value: anchor.node.value.clone() };
                    return Ok(Measured { node, ..*anchor });
                }
            }
        };
        self.reading.unconvertible.add(|| problem.at(Position::at(self.text, at)));
        Err(Stopped)
    }

    fn list(&mut self, at: usize, depth: usize) -> Result<Measured, Stopped> {
        let (mut items, mut size, mut deepest) = (Vec::new(), 1_usize, 0);
        loop {
            let next = self.next()?;
            if matches!(next.0, Event::SequenceEnd { .. }) {
                break;
            }
            let item = self.node(next, depth + 1)?;
            size = item.size.saturating_add(size);
            deepest = deepest.max(item.depth + 1);
            items.push(item.node);
        }
        Ok(Measured { node: Node { at, value: Value::List(items.into()) }, size, depth: deepest })
    }

    fn map(&mut self, at: usize, depth: usize) -> Result<Measured, Stopped> {
        let mut members = Members::default();
        // Keys that came from a merge. One written here replaces them.
        let mut merged: HashSet<usize> = HashSet::new();
        let (mut size, mut deepest) = (1_usize, 0);
        loop {
            let next = self.next()?;
            if matches!(next.0, Event::MappingEnd { .. }) {
                break;
            }
            let merges = matches!(
                &next.0,
                Event::Scalar { value, style: ScalarStyle::Plain { .. }, tag: None, .. }
                    if value == "<<"
            );
            let key = self.node(next, depth + 1)?;
            let key_at = key.node.at;
            let next = self.next()?;
            let value = self.node(next, depth + 1)?;
            size = size.saturating_add(key.size).saturating_add(value.size);
            deepest = deepest.max(value.depth + 1);

            if merges {
                self.merges += 1;
                self.merge(&value.node, &mut members, &mut merged);
                continue;
            }
            let Some(key) = self.key(key.node) else { continue };
            let node = Node { at: key_at, ..value.node };
            match members.find(&key) {
                None => members.push(key, node),
                Some(index) if merged.remove(&index) => members.replace(index, node),
                Some(_) => {
                    self.reading.errors.add_at(self.text, key_at, || {
                        invalid(format!("The key {:?} is already in this map", short(&key))).hint(
                            "Keys must be unique in YAML. Many parsers silently keep the last \
                                 one, so the earlier value would be lost.",
                        )
                    });
                }
            }
        }
        Ok(Measured { node: Node { at, value: members.finish() }, size, depth: deepest })
    }

    /// `<<: *base`. Not part of YAML 1.2, but every CI and Compose file uses
    /// it. Keys that are already there win, also over later maps in a list.
    fn merge(&mut self, source: &Node, members: &mut Members, merged: &mut HashSet<usize>) {
        let mut add = |source: &Node| {
            let Value::Map(source) = &source.value else { return false };
            for (key, node) in source.iter() {
                if members.find(key).is_none() {
                    merged.insert(members.len());
                    members.push(key.clone(), node.clone());
                }
            }
            true
        };
        let all_maps = match &source.value {
            Value::List(list) => list.iter().all(add),
            _ => add(source),
        };
        if !all_maps {
            self.reading.unconvertible.add_at(self.text, source.at, || {
                invalid("A merge key (<<) needs a map, or a list of maps")
            });
        }
    }

    /// Keys are text everywhere else, so `1: x` gets the key `"1"`.
    fn key(&mut self, key: Node) -> Option<Rc<str>> {
        Some(match key.value {
            Value::String(text) | Value::Int(text) | Value::Float(Float::Finite(text)) => text,
            Value::Null => "".into(),
            Value::Bool(true) => "true".into(),
            Value::Bool(false) => "false".into(),
            Value::Float(other) => special_float(&other).into(),
            Value::List(_) | Value::Map(_) => {
                self.reading.unconvertible.add_at(self.text, key.at, || {
                    invalid("Only YAML can have a list or a map as a key")
                });
                return None;
            }
        })
    }

    fn scalar(&mut self, text: &str, style: ScalarStyle, tag: Option<&Tag>, span: &Span) -> Value {
        let resolve = if self.yaml_1_1 { resolve_1_1 } else { resolve_1_2 };
        let Some(tag) = tag else {
            if !matches!(style, ScalarStyle::Plain { .. }) {
                return Value::String(text.into());
            }
            let value = resolve(text);
            if !self.yaml_1_1 {
                self.compare_with_1_1(text, &value, offset(span));
            }
            return value;
        };
        let value = match core_tag(tag) {
            Some("str") => Some(Value::String(text.into())),
            Some("null") => Some(resolve(text)).filter(|value| *value == Value::Null),
            Some("bool") => Some(resolve(text)).filter(|value| matches!(value, Value::Bool(_))),
            Some("int") => Some(resolve(text)).filter(|value| matches!(value, Value::Int(_))),
            Some("float") => match resolve(text) {
                Value::Int(digits) => Some(Value::Float(float(&digits))),
                value => Some(value).filter(|value| matches!(value, Value::Float(_))),
            },
            Some(_) => None,
            None => {
                self.unknown_tag(tag, span);
                return Value::Null;
            }
        };
        value.unwrap_or_else(|| {
            self.reading.errors.add_at(self.text, offset(span), || {
                let (tag, text) = (written_tag(tag), short(text));
                invalid(format!("{text:?} does not fit its tag {tag}"))
            });
            Value::Null
        })
    }

    fn collection_tag(&mut self, tag: Option<&Tag>, expected: &str, span: &Span) {
        match tag {
            Some(tag) if !is_lone(tag) && core_tag(tag) != Some(expected) => {
                self.unknown_tag(tag, span);
            }
            _ => {}
        }
    }

    fn unknown_tag(&mut self, tag: &Tag, span: &Span) {
        let at = span.tag_start().and_then(|mark| mark.byte_offset()).unwrap_or(offset(span));
        self.reading.unconvertible.add_at(self.text, at, || {
            invalid(format!("The tag {} has no equivalent outside YAML", written_tag(tag)))
                .hint("Tags are never evaluated here. Remove the tag to convert the plain value.")
        });
    }

    /// Remember values that mean something else to a YAML 1.1 parser.
    fn compare_with_1_1(&mut self, text: &str, value: &Value, at: usize) {
        let examples = match value {
            Value::String(_) if boolean_1_1(text).is_some() => &mut self.booleans,
            Value::String(_) if is_sexagesimal(text) => &mut self.sexagesimals,
            Value::Int(_) if is_octal_1_1(text) => &mut self.octals,
            Value::Int(_) if is_padded(text) => &mut self.padded,
            _ => return,
        };
        examples.add(self.text, text, at);
    }

    fn add_notes(&mut self) {
        let notes = &mut self.reading.notes;
        if self.declared_1_1 {
            notes.push(
                "A document says %YAML 1.1, so it is read by those rules: yes, no, on and off are \
                 booleans there."
                    .into(),
            );
        }
        if self.aliases > 0 {
            notes.push(format!(
                "{} written out in full, because only YAML has them.",
                count(self.aliases, "alias is", "aliases are")
            ));
        }
        if self.merges > 0 {
            notes.push(format!(
                "{} applied: the merged keys are written out in place.",
                count(self.merges, "merge key (<<) was", "merge keys (<<) were")
            ));
        }
        if let Some(places) = self.booleans.places() {
            notes.push(format!(
                "Kept as text: {places}. YAML 1.1 parsers can read this as true or false."
            ));
        }
        if let Some(places) = self.octals.places() {
            notes.push(format!(
                "Read as decimal: {places}. A leading zero means nothing in YAML 1.2, but YAML \
                 1.1 parsers read an octal number. Write 0o755 for octal, or add quotes for text."
            ));
        }
        if let Some(places) = self.padded.places() {
            notes.push(format!(
                "Read as a number: {places}. The zero in front is lost, and YAML 1.1 parsers \
                 read text. Add quotes to keep it."
            ));
        }
        if let Some(places) = self.sexagesimals.places() {
            notes.push(format!(
                "Kept as text: {places}. YAML 1.1 parsers read a base-60 number, so 22:22 becomes \
                 1342. Add quotes to be safe."
            ));
        }
    }
}

/// The first few places where something was found.
#[derive(Default)]
struct Examples {
    shown: Vec<String>,
    total: usize,
}

impl Examples {
    fn add(&mut self, source: &str, text: &str, at: usize) {
        self.total += 1;
        if self.shown.len() < 3 {
            let line = Position::at(source, at).line;
            self.shown.push(format!("{} (line {line})", short(text)));
        }
    }

    fn places(&self) -> Option<String> {
        let shown = self.shown.join(", ");
        match self.total - self.shown.len() {
            _ if self.total == 0 => None,
            0 => Some(shown),
            more => Some(format!("{shown} and {more} more")),
        }
    }
}

fn offset(span: &Span) -> usize {
    span.start.byte_offset().unwrap_or(0)
}

/// The name of a tag that every YAML parser knows. `!` alone means text.
fn core_tag(tag: &Tag) -> Option<&str> {
    let known = |name: &&str| ["str", "int", "float", "bool", "null", "map", "seq"].contains(name);
    if is_lone(tag) { Some("str") } else { tag.core_suffix().filter(known) }
}

/// `!` alone. On a list or a map it changes nothing.
fn is_lone(tag: &Tag) -> bool {
    matches!(tag.parts(), ("", "!") | ("!", ""))
}

fn written_tag(tag: &Tag) -> String {
    short(&match tag.core_suffix() {
        Some(name) => format!("!!{name}"),
        None => tag.original(),
    })
}

fn explain(text: &str, error: &ScanError) -> ToolError {
    const INDENTATION: &str = "Check the indentation of this line and the ones above it.";
    let message = match error.kind() {
        Scan::ExpectedDocumentStart => "This does not belong to the value above it".into(),
        Scan::ExpectedBlockSequenceEntry => "Expected another list item, after a dash".into(),
        Scan::ExpectedBlockMappingKey => "Expected another key of this map".into(),
        Scan::ExpectedFlowMappingSeparator => "Expected a comma or a closing }".into(),
        Scan::ExpectedFlowSequenceSeparator => "Expected a comma or a closing ]".into(),
        Scan::UnexpectedCharacter { character: character @ ('@' | '`' | '%') } => {
            format!("Text that starts with {character} needs quotes")
        }
        _ => sentence(&error.info()),
    };
    let mut result = invalid(message);
    result.hint = match error.kind() {
        Scan::TabNotAllowed | Scan::TabInBlockIndentation | Scan::TabInIndentation => {
            Some("YAML indentation must use spaces, never tabs.")
        }
        Scan::ExpectedDocumentStart
        | Scan::ExpectedBlockSequenceEntry
        | Scan::ExpectedBlockMappingKey
        | Scan::InvalidIndentation
        | Scan::SimpleKeyExpected
        | Scan::InvalidSimpleKey => Some(INDENTATION),
        Scan::MappingValueNotAllowed => {
            Some("A value that contains a colon and a space needs quotes: key: \"a: b\".")
        }
        Scan::UnclosedQuotedScalar | Scan::UnclosedFlowCollection { .. } => {
            Some("A closing quote or bracket is missing.")
        }
        _ => None,
    };
    result.at(Position::at(text, error.marker().byte_offset().unwrap_or(text.len())))
}

// ------------------------------------------------- What unquoted text means

fn resolve_1_2(text: &str) -> Value {
    if let Some(value) = resolve_common(text) {
        return value;
    }
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    let integer = if is_all(unsigned, |b| b.is_ascii_digit()) {
        decimal(text, 10)
    } else if let Some(digits) = text.strip_prefix("0o")
        && is_all(digits, |b| matches!(b, b'0'..=b'7'))
    {
        decimal(digits, 8)
    } else if let Some(digits) = text.strip_prefix("0x")
        && is_all(digits, |b| b.is_ascii_hexdigit())
    {
        decimal(digits, 16)
    } else {
        None
    };
    match integer {
        Some(digits) => Value::Int(digits),
        None if is_fraction(unsigned, false) => Value::Float(float(text)),
        None => Value::String(text.into()),
    }
}

fn resolve_1_1(text: &str) -> Value {
    if let Some(value) = resolve_common(text) {
        return value;
    }
    if let Some(value) = boolean_1_1(text) {
        return Value::Bool(value);
    }
    if let Some(value) = sexagesimal(text) {
        return value;
    }
    let (sign, unsigned) = match text.strip_prefix(['-', '+']) {
        Some(rest) => (&text[..1], rest),
        None => ("", text),
    };
    let signed = |digits: &str, radix| decimal(&format!("{sign}{digits}"), radix);
    let digit = |b: u8| b.is_ascii_digit() || b == b'_';
    let integer = if let Some(digits) = unsigned.strip_prefix("0b")
        && is_all(digits, |b| matches!(b, b'0' | b'1' | b'_'))
    {
        signed(digits, 2)
    } else if let Some(digits) = unsigned.strip_prefix("0x")
        && is_all(digits, |b| b.is_ascii_hexdigit() || b == b'_')
    {
        signed(digits, 16)
    } else if is_octal_1_1(text) {
        signed(unsigned, 8)
    } else if unsigned.starts_with(|c: char| c.is_ascii_digit()) && is_all(unsigned, digit) {
        signed(unsigned, 10)
    } else {
        None
    };
    match integer {
        Some(digits) => Value::Int(digits),
        None if is_fraction(unsigned, true) => Value::Float(float(text)),
        None => Value::String(text.into()),
    }
}

/// What both versions agree on.
fn resolve_common(text: &str) -> Option<Value> {
    Some(match text {
        "" | "~" | "null" | "Null" | "NULL" => Value::Null,
        "true" | "True" | "TRUE" => Value::Bool(true),
        "false" | "False" | "FALSE" => Value::Bool(false),
        ".nan" | ".NaN" | ".NAN" => Value::Float(Float::NotANumber),
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" => Value::Float(Float::Infinite),
        "-.inf" | "-.Inf" | "-.INF" => Value::Float(Float::MinusInfinite),
        _ => return None,
    })
}

fn is_all(text: &str, test: impl Fn(u8) -> bool) -> bool {
    !text.is_empty() && text.bytes().all(test)
}

/// Digits with a point, an exponent or both.
fn is_fraction(unsigned: &str, underscores: bool) -> bool {
    let (mantissa, exponent) = match unsigned.find(['e', 'E']) {
        Some(at) => (&unsigned[..at], Some(&unsigned[at + 1..])),
        None => (unsigned, None),
    };
    let exponent_fits = exponent.is_none_or(|exponent| {
        is_all(exponent.strip_prefix(['-', '+']).unwrap_or(exponent), |b| b.is_ascii_digit())
    });
    exponent_fits
        && (exponent.is_some() || mantissa.contains('.'))
        && mantissa.bytes().filter(|b| *b == b'.').count() <= 1
        && mantissa.bytes().any(|b| b.is_ascii_digit())
        && mantissa.bytes().all(|b| b.is_ascii_digit() || b == b'.' || (underscores && b == b'_'))
        && !mantissa.starts_with('_')
}

fn boolean_1_1(text: &str) -> Option<bool> {
    match text {
        "y" | "Y" | "yes" | "Yes" | "YES" | "on" | "On" | "ON" => Some(true),
        "n" | "N" | "no" | "No" | "NO" | "off" | "Off" | "OFF" => Some(false),
        _ => None,
    }
}

fn is_octal_1_1(text: &str) -> bool {
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    unsigned.strip_prefix('0').is_some_and(|rest| is_all(rest, |b| matches!(b, b'0'..=b'7' | b'_')))
}

/// A whole number with a zero in front, such as `08901`.
fn is_padded(text: &str) -> bool {
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    unsigned.strip_prefix('0').is_some_and(|rest| is_all(rest, |b| b.is_ascii_digit()))
}

/// Whether a text looks like base 60, even when it is too long to work out.
fn is_sexagesimal(text: &str) -> bool {
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let digit = |b: u8| b.is_ascii_digit() || b == b'_';
    let Some((first, rest)) = whole.split_once(':') else { return false };
    first.starts_with(|c: char| c.is_ascii_digit())
        && is_all(first, digit)
        && fraction.bytes().all(digit)
        && rest.split(':').all(|part| {
            is_all(part, |b| b.is_ascii_digit())
                && (part.len() == 1 || part.len() == 2 && part.as_bytes()[0] < b'6')
        })
}

/// Base 60, as in `22:22` or `1:30:00.5`.
fn sexagesimal(text: &str) -> Option<Value> {
    if !is_sexagesimal(text) {
        return None;
    }
    let (sign, unsigned) = match text.strip_prefix(['-', '+']) {
        Some(rest) => (text[..1].trim_start_matches('+'), rest),
        None => ("", text),
    };
    let (whole, fraction) = match unsigned.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (unsigned, None),
    };
    let (first, rest) = whole.split_once(':')?;
    let mut total: u128 = first.replace('_', "").parse().ok()?;
    for part in rest.split(':') {
        total = total.checked_mul(60)?.checked_add(part.parse().ok()?)?;
    }
    Some(match fraction {
        None => Value::Int(decimal(&format!("{sign}{total}"), 10)?),
        Some(fraction) => Value::Float(float(&format!("{sign}{total}.{fraction}"))),
    })
}

fn special_float(value: &Float) -> &str {
    match value {
        Float::Finite(text) => text,
        Float::Infinite => ".inf",
        Float::MinusInfinite => "-.inf",
        Float::NotANumber => ".nan",
    }
}

// ------------------------------------------------------------------ Writing

pub(super) fn write(node: &Node, style: Style) -> Result<String, Problems> {
    let mut writer =
        Writer { out: String::new(), indent: if style == Style::Four { 4 } else { 2 } };
    writer.value(&node.value, 0, After::Nothing)?;
    Ok(writer.out)
}

struct Writer {
    out: String,
    indent: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    Nothing,
    Key,
    Dash,
}

impl Writer {
    /// Write a value and end the line. Anything inside it starts at `column`.
    fn value(&mut self, value: &Value, column: usize, after: After) -> Result<(), ToolError> {
        too_large(self.out.len() > MAX_OUTPUT)?;
        let start_line = |out: &mut String, index: usize| {
            if index == 0 && after == After::Key {
                out.push('\n');
            }
            // The first item goes on the same line as the dash before it.
            if index > 0 || after == After::Key {
                out.extend(std::iter::repeat_n(' ', column));
            }
        };
        match value {
            Value::List(list) if !list.is_empty() => {
                for (index, item) in list.iter().enumerate() {
                    start_line(&mut self.out, index);
                    self.out.push_str("- ");
                    self.value(&item.value, column + 2, After::Dash)?;
                }
            }
            Value::Map(members) if !members.is_empty() => {
                for (index, (key, item)) in members.iter().enumerate() {
                    start_line(&mut self.out, index);
                    let key = written_text(key);
                    if key.len() > MAX_SIMPLE_KEY {
                        self.out.push_str("? ");
                        self.out.push_str(&key);
                        self.out.push('\n');
                        self.out.extend(std::iter::repeat_n(' ', column));
                    } else {
                        self.out.push_str(&key);
                    }
                    self.out.push(':');
                    self.value(&item.value, column + self.indent, After::Key)?;
                }
            }
            scalar => {
                if after == After::Key {
                    self.out.push(' ');
                }
                self.scalar(scalar, column.max(2));
                self.out.push('\n');
            }
        }
        Ok(())
    }

    fn scalar(&mut self, value: &Value, column: usize) {
        match value {
            Value::Null => self.out.push_str("null"),
            Value::Bool(value) => self.out.push_str(if *value { "true" } else { "false" }),
            Value::Int(digits) => self.out.push_str(digits),
            Value::Float(Float::Finite(text)) => self.out.push_str(&written_float(text)),
            Value::Float(other) => self.out.push_str(special_float(other)),
            Value::List(_) => self.out.push_str("[]"),
            Value::Map(_) => self.out.push_str("{}"),
            Value::String(text) if fits_block(text) => {
                let lines = text.strip_suffix('\n');
                self.out.push_str(if lines.is_some() { "|" } else { "|-" });
                for line in lines.unwrap_or(text).split('\n') {
                    self.out.push('\n');
                    if !line.is_empty() {
                        self.out.extend(std::iter::repeat_n(' ', column));
                        self.out.push_str(line);
                    }
                }
            }
            Value::String(text) => self.out.push_str(&written_text(text)),
        }
    }
}

/// A key of over 1024 characters needs a question mark before it.
const MAX_SIMPLE_KEY: usize = 1000;

/// YAML 1.1 parsers want a point and a signed exponent, or they read text.
fn written_float(text: &str) -> String {
    let Some(at) = text.find(['e', 'E']) else { return text.to_owned() };
    let (mantissa, exponent) = (&text[..at], &text[at + 1..]);
    let point = if mantissa.contains('.') { "" } else { ".0" };
    let sign = if exponent.starts_with(['-', '+']) { "" } else { "+" };
    format!("{mantissa}{point}e{sign}{exponent}")
}

/// Whether several lines can be written as they are, below a `|`.
fn fits_block(text: &str) -> bool {
    let body = text.strip_suffix('\n').unwrap_or(text);
    body.contains('\n')
        && !body.starts_with([' ', '\n', '\t'])
        // Spaces at the end would be hard to see, and more line breaks to keep.
        && !body.ends_with([' ', '\n', '\t'])
        && !body.contains("\n\t")
        && !text.chars().any(|c| c != '\n' && c != '\t' && needs_escape(c))
}

fn needs_escape(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}')
}

/// Text on one line, with quotes only where they matter.
fn written_text(text: &str) -> String {
    if text.chars().any(needs_escape) {
        let mut out = String::new();
        for c in quoted(text).chars() {
            if needs_escape(c) {
                out.push_str(&format!("\\u{:04x}", u32::from(c)));
            } else {
                out.push(c);
            }
        }
        out
    } else if is_plain(text) {
        text.to_owned()
    } else if text.contains('"') && !text.contains('\'') {
        format!("'{text}'")
    } else {
        quoted(text)
    }
}

/// Whether text without quotes reads back as the same text in either version.
fn is_plain(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else { return false };
    let indicator = match first {
        '-' | '?' => matches!(chars.next(), None | Some(' ')),
        _ => " ,[]{}#&*!|>'\"%@`:".contains(first),
    };
    let marker = text.starts_with("---") || text.starts_with("...");
    !indicator
        && !marker
        && !text.ends_with(':')
        // Other spaces are allowed, but nobody would see them.
        && !text.starts_with(is_space)
        && !text.ends_with(is_space)
        && !text.contains(": ")
        && !text.contains(" #")
        && !matches!(text, "=" | "<<" | "." | "+." | "-.")
        && !is_date(text)
        && !is_sexagesimal(text)
        && matches!(resolve_1_2(text), Value::String(_))
        && matches!(resolve_1_1(text), Value::String(_))
}

/// Text that YAML 1.1 parsers turn into a date.
fn is_date(text: &str) -> bool {
    let day = text.split([' ', 't', 'T']).next().unwrap_or_default();
    let mut parts = day.split('-');
    let mut digits = |min, max| {
        parts.next().is_some_and(|part| {
            (min..=max).contains(&part.len()) && is_all(part, |b| b.is_ascii_digit())
        })
    };
    digits(4, 4) && digits(1, 2) && digits(1, 2) && parts.next().is_none()
}
