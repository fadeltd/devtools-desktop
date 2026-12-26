//! What a document says, whichever format it is written in.

use std::collections::HashMap;
use std::rc::Rc;

use crate::text::short;
use crate::{ErrorKind, Position, ToolError};

/// Deeper input is refused. Reading and writing recurse once per level.
pub(super) const MAX_DEPTH: usize = 200;

/// A value and where it is, or where its key is: `"port": null` reads better
/// with the caret under `"port"`. Copies share their contents, so that a YAML
/// alias costs nothing until it is written out.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Node {
    /// A byte offset into the input.
    pub at: usize,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value {
    Null,
    Bool(bool),
    /// Digits with an optional minus sign. Any size.
    Int(Rc<str>),
    Float(Float),
    String(Rc<str>),
    List(Rc<[Node]>),
    Map(Rc<[(Rc<str>, Node)]>),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Float {
    /// Written as in JSON, with a fraction, an exponent or both.
    Finite(Rc<str>),
    Infinite,
    MinusInfinite,
    NotANumber,
}

/// Converting to decimal takes time that grows with the square of the length.
const MAX_CONVERTED_DIGITS: usize = 10_000;

/// The digits of an integer in base 2, 8, 10 or 16, as a decimal of any size.
/// `None` if converting it would take too long.
pub(super) fn decimal(digits: &str, radix: u32) -> Option<Rc<str>> {
    let (sign, digits) = match digits.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", digits.strip_prefix('+').unwrap_or(digits)),
    };
    let digits: String = digits.chars().filter(|c| *c != '_').collect();
    let decimal = if radix == 10 {
        digits.trim_start_matches('0').to_owned()
    } else if let Ok(small) = u128::from_str_radix(&digits, radix) {
        small.to_string().trim_start_matches('0').to_owned()
    } else if digits.len() <= MAX_CONVERTED_DIGITS {
        large_decimal(&digits, radix)
    } else {
        return None;
    };
    Some(match decimal.as_str() {
        "" => "0".into(),
        decimal => format!("{sign}{decimal}").into(),
    })
}

/// Long multiplication, nine decimal digits at a time.
fn large_decimal(digits: &str, radix: u32) -> String {
    const LIMB: u64 = 1_000_000_000;
    let mut limbs: Vec<u64> = vec![0];
    for digit in digits.chars().filter_map(|c| c.to_digit(radix)) {
        let mut carry = u64::from(digit);
        for limb in &mut limbs {
            let sum = *limb * u64::from(radix) + carry;
            *limb = sum % LIMB;
            carry = sum / LIMB;
        }
        if carry > 0 {
            limbs.push(carry);
        }
    }
    let all: String = limbs.iter().rev().map(|limb| format!("{limb:09}")).collect();
    all.trim_start_matches('0').to_owned()
}

/// A decimal fraction as YAML and TOML allow it, written as JSON does: digits
/// on both sides of the point, no plus sign and no underscores.
pub(super) fn float(text: &str) -> Float {
    let text: String = text.chars().filter(|c| *c != '_').collect();
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text.strip_prefix('+').unwrap_or(&text)),
    };
    match text.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "nan" => return Float::NotANumber,
        "inf" if sign == "-" => return Float::MinusInfinite,
        "inf" => return Float::Infinite,
        _ => {}
    }
    let (mantissa, exponent) = match text.find(['e', 'E']) {
        Some(at) => text.split_at(at),
        None => (text, ""),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, "")) => (whole, Some("0")),
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    let whole = match whole.trim_start_matches('0') {
        "" => "0",
        digits => digits,
    };
    let fraction = match fraction {
        Some(digits) => format!(".{digits}"),
        None if exponent.is_empty() => ".0".into(),
        None => String::new(),
    };
    Float::Finite(format!("{sign}{whole}{fraction}{exponent}").into())
}

/// The members of a map while it is being read, in order of first appearance.
#[derive(Default)]
pub(super) struct Members {
    list: Vec<(Rc<str>, Node)>,
    /// Kept only once searching the list would be slow.
    index: HashMap<Rc<str>, usize>,
}

impl Members {
    const SEARCHED: usize = 16;

    pub fn find(&self, key: &str) -> Option<usize> {
        if self.list.len() <= Self::SEARCHED {
            self.list.iter().position(|(known, _)| **known == *key)
        } else {
            self.index.get(key).copied()
        }
    }

    pub fn push(&mut self, key: Rc<str>, node: Node) {
        self.list.push((key, node));
        let count = self.list.len();
        if count == Self::SEARCHED + 1 {
            self.index = self.list.iter().enumerate().map(|(i, (k, _))| (k.clone(), i)).collect();
        } else if count > Self::SEARCHED {
            self.index.insert(self.list[count - 1].0.clone(), count - 1);
        }
    }

    pub fn replace(&mut self, index: usize, node: Node) {
        self.list[index].1 = node;
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn finish(self) -> Value {
        Value::Map(self.list.into())
    }
}

/// Errors with positions. A file can have a million of the same kind, and each
/// position takes a walk through the text, so only the first few are kept.
#[derive(Debug, Default)]
pub(super) struct Problems {
    list: Vec<ToolError>,
    total: usize,
}

impl Problems {
    const LISTED: usize = 20;

    pub fn add(&mut self, error: impl FnOnce() -> ToolError) {
        self.total += 1;
        if self.list.len() < Self::LISTED {
            self.list.push(error());
        }
    }

    pub fn add_at(&mut self, text: &str, at: usize, error: impl FnOnce() -> ToolError) {
        self.add(|| error().at(Position::at(text, at)));
    }

    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    pub fn finish(mut self) -> Vec<ToolError> {
        match self.total - self.list.len() {
            0 => {}
            1 => self.list.push(invalid("There is 1 more problem")),
            more => self.list.push(invalid(format!("There are {more} more problems"))),
        }
        self.list
    }
}

impl From<ToolError> for Problems {
    fn from(error: ToolError) -> Self {
        Self { list: vec![error], total: 1 }
    }
}

pub(super) fn invalid(message: impl Into<String>) -> ToolError {
    ToolError::new(ErrorKind::Invalid, message)
}

/// A parser's message with a capital first letter.
pub(super) fn sentence(message: &str) -> String {
    let mut chars = message.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

pub(super) fn too_deep(text: &str, at: usize) -> ToolError {
    invalid(format!("Nested more than {MAX_DEPTH} levels deep")).at(Position::at(text, at))
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Step<'a> {
    Key(&'a str),
    Index(usize),
}

/// The way to a value as `jq` writes it, such as `.servers[0].host`.
pub(super) fn path(steps: &[Step]) -> String {
    let mut out = String::new();
    for step in steps {
        if out.is_empty() && !matches!(step, Step::Key(key) if is_identifier(key)) {
            out.push('.');
        }
        match step {
            Step::Index(index) => out.push_str(&format!("[{index}]")),
            Step::Key(key) if is_identifier(key) => {
                out.push('.');
                out.push_str(&short(key));
            }
            Step::Key(key) => out.push_str(&format!("[{:?}]", short(key))),
        }
    }
    if out.is_empty() { ".".into() } else { out }
}

fn is_identifier(key: &str) -> bool {
    key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_integers_of_any_size_in_decimal() {
        let text = |digits: &str, radix| decimal(digits, radix).unwrap().to_string();
        assert_eq!(text("+1_000", 10), "1000");
        assert_eq!(text("-007", 10), "-7");
        assert_eq!(text("-0", 10), "0");
        assert_eq!(text("ff", 16), "255");
        assert_eq!(text("-1010", 2), "-10");
        // 2^128 + 1 and 2^200, which do not fit in a u128.
        let zeros = "0".repeat(31);
        assert_eq!(text(&format!("1{zeros}1"), 16), "340282366920938463463374607431768211457");
        assert_eq!(
            text(&format!("1{}", "0".repeat(50)), 16),
            "1606938044258990275541962092341162602522202993782792835301376"
        );
        let long = "1".repeat(MAX_CONVERTED_DIGITS + 1);
        assert_eq!(text(&long, 10), long);
        assert_eq!(decimal(&long, 16), None);
    }

    #[test]
    fn writes_fractions_as_json_does() {
        let text = |input: &str| match float(input) {
            Float::Finite(text) => text.to_string(),
            other => format!("{other:?}"),
        };
        for (input, expected) in [
            ("1.0", "1.0"),
            ("+.5", "0.5"),
            ("-1.", "-1.0"),
            ("001.50", "1.50"),
            ("1_0.2_5", "10.25"),
            ("1e5", "1e5"),
            ("1.E+05", "1.0E+05"),
            ("12", "12.0"),
            (".NaN", "NotANumber"),
            ("-.inf", "MinusInfinite"),
            ("+inf", "Infinite"),
        ] {
            assert_eq!(text(input), expected, "{input}");
        }
    }

    #[test]
    fn writes_paths_as_jq_does() {
        assert_eq!(path(&[]), ".");
        assert_eq!(path(&[Step::Key("a"), Step::Index(0), Step::Key("b c")]), r#".a[0]["b c"]"#);
        assert_eq!(path(&[Step::Index(2), Step::Key("x")]), ".[2].x");
        assert_eq!(path(&[Step::Key("a-b")]), r#".["a-b"]"#);
    }

    #[test]
    fn finds_members_in_small_and_large_maps() {
        let mut members = Members::default();
        for i in 0..100 {
            let key: Rc<str> = format!("k{i}").into();
            assert_eq!(members.find(&key), None);
            members.push(key.clone(), Node { at: i, value: Value::Null });
            assert_eq!(members.find(&key), Some(i));
        }
        assert_eq!(members.find("k3"), Some(3));
        assert_eq!(members.find("k100"), None);
    }
}
