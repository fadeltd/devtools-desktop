//! TOML in and out.

use std::rc::Rc;

use toml::Spanned;
use toml::de::{DeTable, DeValue};

use super::json::quoted;
use super::value::{Float, Node, Problems, Value, decimal, float, invalid, sentence};
use super::{Format, Reading, too_large};
use crate::json::MAX_OUTPUT;
use crate::{Position, ToolError};

pub(super) fn read(text: &str) -> Result<Reading, ToolError> {
    let table = DeTable::parse(text).map_err(|error| explain(text, &error))?;
    let mut reader = Reader { text, dates: 0 };
    let mut reading = Reading::new(Format::Toml);
    reading.documents.push(Node { at: 0, value: reader.table(table.get_ref())? });
    reading.dates = reader.dates;
    reading.comments = has_comments(text);
    Ok(reading)
}

fn explain(text: &str, error: &toml::de::Error) -> ToolError {
    let message = error.message();
    let lower = message.to_lowercase();
    let mut result = invalid(sentence(message));
    if lower.contains("duplicate") {
        result = result.hint("Each key and table can be defined only once in TOML.");
    } else if lower.contains("string values must be quoted") || lower.contains("missing value") {
        result = result.hint("Strings need quotes in TOML: key = \"value\".");
    }
    match error.span() {
        Some(span) => result.at(Position::at(text, span.start)),
        None => result,
    }
}

/// Whether valid TOML has a `#` outside of its strings.
fn has_comments(text: &str) -> bool {
    let mut rest = text;
    while let Some(at) = rest.find(['#', '"', '\'']) {
        rest = &rest[at..];
        let quote = &rest[..1];
        if quote == "#" {
            return true;
        }
        let long = rest.starts_with(&quote.repeat(3));
        let end = if long { &rest[..3] } else { quote };
        rest = &rest[end.len()..];
        while !rest.is_empty() && !rest.starts_with(end) {
            let escape = quote == "\"" && rest.starts_with('\\');
            let mut chars = rest.chars();
            chars.nth(usize::from(escape));
            rest = chars.as_str();
        }
        rest = rest.strip_prefix(end).unwrap_or_default();
        // A long string can have one or two more quotes right before its end.
        if long {
            rest = rest.trim_start_matches(quote);
        }
    }
    false
}

/// A date the way it was written, with the usual `T` and `Z`. The parser would
/// leave out zeros at the end of a second, and digits after the ninth.
fn written_date(source: &str) -> String {
    let mut date = source.to_ascii_uppercase();
    if date.as_bytes().get(10) == Some(&b' ') {
        date.replace_range(10..11, "T");
    }
    date
}

struct Reader<'a> {
    text: &'a str,
    dates: usize,
}

/// The parser refuses input nested over 80 levels deep, so this cannot recurse
/// too far.
impl Reader<'_> {
    fn table(&mut self, table: &DeTable) -> Result<Value, ToolError> {
        let mut members: Vec<(Rc<str>, Node)> = Vec::with_capacity(table.len());
        for (key, value) in table {
            let value = self.value(value)?;
            members.push((key.get_ref().as_ref().into(), Node { at: key.span().start, value }));
        }
        Ok(Value::Map(members.into()))
    }

    fn value(&mut self, value: &Spanned<DeValue>) -> Result<Value, ToolError> {
        Ok(match value.get_ref() {
            DeValue::String(text) => Value::String(text.as_ref().into()),
            DeValue::Integer(integer) => match decimal(integer.as_str(), integer.radix()) {
                Some(digits) => Value::Int(digits),
                None => {
                    let position = Position::at(self.text, value.span().start);
                    return Err(invalid("This number is too long to convert").at(position));
                }
            },
            DeValue::Float(number) => Value::Float(float(number.as_str())),
            DeValue::Boolean(value) => Value::Bool(*value),
            DeValue::Datetime(_) => {
                self.dates += 1;
                Value::String(written_date(&self.text[value.span()]).into())
            }
            DeValue::Array(array) => {
                let item = |item: &Spanned<DeValue>| {
                    Ok(Node { at: item.span().start, value: self.value(item)? })
                };
                Value::List(array.iter().map(item).collect::<Result<_, ToolError>>()?)
            }
            DeValue::Table(table) => self.table(table)?,
        })
    }
}

/// Write a document that holds no null.
pub(super) fn write(node: &Node) -> Result<String, Problems> {
    let kind = match &node.value {
        Value::Map(members) => {
            let mut out = String::new();
            write_table(members, &mut String::new(), &mut out)?;
            return Ok(out);
        }
        Value::List(_) => "a list",
        Value::String(_) => "text",
        Value::Bool(_) => "true or false",
        Value::Int(_) | Value::Float(_) => "a number",
        Value::Null => "null",
    };
    Err(invalid(format!("TOML needs a table at the top level, but this document is {kind}"))
        .hint("Put it under a key, for example { \"items\": … }.")
        .into())
}

type Member = (Rc<str>, Node);

/// Plain values come first: anything after a table's header belongs to it.
fn write_table(members: &[Member], path: &mut String, out: &mut String) -> Result<(), ToolError> {
    for (key, node) in members {
        if tables(&node.value).is_none() {
            out.push_str(&written_key(key));
            out.push_str(" = ");
            write_inline(&node.value, out)?;
            out.push('\n');
        }
    }
    for (key, node) in members {
        let Some(tables) = tables(&node.value) else { continue };
        let length = path.len();
        if length > 0 {
            path.push('.');
        }
        path.push_str(&written_key(key));
        let many = matches!(node.value, Value::List(_));
        for table in tables {
            // Without values of its own, a table needs no header unless it
            // would disappear.
            let implied = !table.is_empty() && table.iter().all(|(_, n)| is_tables(&n.value));
            if many || !implied {
                if !out.is_empty() {
                    out.push('\n');
                }
                let (open, close) = if many { ("[[", "]]\n") } else { ("[", "]\n") };
                out.push_str(open);
                out.push_str(path);
                out.push_str(close);
            }
            write_table(table, path, out)?;
            too_large(out.len() > MAX_OUTPUT)?;
        }
        path.truncate(length);
    }
    Ok(())
}

fn is_tables(value: &Value) -> bool {
    tables(value).is_some()
}

/// The tables that get their own header: a map, or a list of nothing but maps.
fn tables(value: &Value) -> Option<Vec<&[Member]>> {
    match value {
        Value::Map(members) => Some(vec![members]),
        Value::List(list) if !list.is_empty() => list
            .iter()
            .map(|node| match &node.value {
                Value::Map(members) => Some(&**members),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

fn write_inline(value: &Value, out: &mut String) -> Result<(), ToolError> {
    match value {
        Value::Null => unreachable!("null is refused before writing"),
        Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Value::Int(digits) | Value::Float(Float::Finite(digits)) => out.push_str(digits),
        Value::Float(Float::Infinite) => out.push_str("inf"),
        Value::Float(Float::MinusInfinite) => out.push_str("-inf"),
        Value::Float(Float::NotANumber) => out.push_str("nan"),
        Value::String(text) => out.push_str(&written_string(text)),
        Value::List(list) if list.is_empty() => out.push_str("[]"),
        Value::Map(members) if members.is_empty() => out.push_str("{}"),
        Value::List(list) => {
            for (index, node) in list.iter().enumerate() {
                out.push_str(if index == 0 { "[ " } else { ", " });
                write_inline(&node.value, out)?;
            }
            out.push_str(" ]");
        }
        Value::Map(members) => {
            for (index, (key, node)) in members.iter().enumerate() {
                out.push_str(if index == 0 { "{ " } else { ", " });
                out.push_str(&written_key(key));
                out.push_str(" = ");
                write_inline(&node.value, out)?;
            }
            out.push_str(" }");
        }
    }
    too_large(out.len() > MAX_OUTPUT)
}

fn written_key(key: &str) -> String {
    let bare = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    if !key.is_empty() && key.bytes().all(bare) { key.to_owned() } else { written_string(key) }
}

/// TOML has every escape that JSON has, and also escapes U+007F.
fn written_string(text: &str) -> String {
    quoted(text).replace('\u{7f}', "\\u007f")
}
