//! Convert between YAML, TOML and JSON.
//!
//! Every format is read into the same tree, in which each value knows where it
//! came from and numbers keep the digits they were written with.

mod json;
mod toml;
mod value;
mod yaml;

use std::collections::HashSet;

use crate::json::{Style, rounded_by_javascript};
use crate::text::{is_blank, short};
use crate::{ErrorKind, ToolError};
use value::{Float, Node, Problems, Step, Value, invalid, path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Yaml,
    Json,
    Toml,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Yaml => "YAML",
            Self::Json => "JSON",
            Self::Toml => "TOML",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// `None` to work it out.
    pub from: Option<Format>,
    pub to: Format,
    /// YAML has two or four spaces, and takes anything else as two. TOML has
    /// no indentation.
    pub style: Style,
    /// Which document of a YAML stream to convert, from 0. `None`, or one that
    /// is not there, converts them all.
    pub document: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversion {
    /// What the input was read as. `None` if there is no input.
    pub detected: Option<Format>,
    /// More than one only in a YAML stream.
    pub documents: usize,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing but spaces, or nothing but comments.
    Empty,
    /// The input is fine, and is already in the format asked for.
    SameFormat,
    Converted {
        text: String,
        /// What was lost, or could be misread.
        warnings: Vec<String>,
        /// What was done differently from what one might expect.
        notes: Vec<String>,
    },
    /// Never empty.
    Failed(Vec<ToolError>),
}

/// A text in one of the formats, once read.
struct Reading {
    format: Format,
    documents: Vec<Node>,
    /// Why it is not valid.
    errors: Problems,
    /// What is valid, but has no place in another format.
    unconvertible: Problems,
    warnings: Vec<String>,
    notes: Vec<String>,
    /// Whether there are comments that nothing has been said about yet.
    comments: bool,
    dates: usize,
}

impl Reading {
    fn new(format: Format) -> Self {
        Self {
            format,
            documents: Vec::new(),
            errors: Problems::default(),
            unconvertible: Problems::default(),
            warnings: Vec::new(),
            notes: Vec::new(),
            comments: false,
            dates: 0,
        }
    }
}

pub fn convert(input: &str, options: &Options) -> Conversion {
    // Invisible, and an error in JSON.
    let text = input.strip_prefix('\u{feff}').unwrap_or(input);
    if is_blank(text) {
        return Conversion { detected: None, documents: 0, outcome: Outcome::Empty };
    }
    let reading = match options.from {
        Some(format) => read(text, format),
        None => detect(text),
    };
    let detected = Some(reading.format);
    let documents = reading.documents.len();
    let outcome = finish(text, reading, options)
        .unwrap_or_else(|problems| Outcome::Failed(problems.finish()));
    Conversion { detected, documents, outcome }
}

fn read(text: &str, format: Format) -> Reading {
    let result = match format {
        Format::Yaml => return yaml::read(text),
        Format::Json => json::read(text),
        Format::Toml => toml::read(text),
    };
    result.unwrap_or_else(|error| Reading { errors: error.into(), ..Reading::new(format) })
}

/// The strictest format first: YAML accepts most JSON, and reads almost any
/// other text as one long string.
fn detect(text: &str) -> Reading {
    let json = read(text, Format::Json);
    if json.errors.is_empty() {
        return json;
    }
    let toml = read(text, Format::Toml);
    // Nothing but comments is valid too, but that is true of YAML as well.
    let is_empty = |d: &Node| matches!(&d.value, Value::Map(members) if members.is_empty());
    if toml.errors.is_empty() && !toml.documents.iter().all(is_empty) {
        return toml;
    }
    let guess = guess(text);
    let mut yaml = read(text, Format::Yaml);
    // `a = ` is a string in YAML, but that is not what anyone means by it.
    let only_text = yaml.unconvertible.is_empty()
        && yaml.documents.iter().all(|d| !matches!(d.value, Value::List(_) | Value::Map(_)));
    let accepted = yaml.errors.is_empty() && !(only_text && guess != Format::Yaml);
    match guess {
        Format::Json if !accepted => json,
        Format::Toml if !accepted => toml,
        Format::Json => {
            // Without its quotes or commas, JSON can be YAML with other values.
            let error = json.errors.finish().swap_remove(0);
            let place = error.position.map(|p| format!(" (line {}, column {})", p.line, p.column));
            yaml.warnings.push(format!(
                "This is not valid JSON{}, so it was read as YAML. Choose JSON under From to see \
                 what is wrong.",
                place.unwrap_or_default()
            ));
            yaml
        }
        _ => yaml,
    }
}

/// What the first line with content looks like, to choose whose errors to show.
fn guess(text: &str) -> Format {
    let mut lines = text.split(['\n', '\r']).map(str::trim);
    let Some(line) = lines.find(|line| !line.is_empty() && !line.starts_with('#')) else {
        return Format::Yaml;
    };
    let in_key = |c: char| c.is_ascii_alphanumeric() || "_.\"' -".contains(c);
    let starts_key = |c: char| c.is_ascii_alphanumeric() || "_\"'-".contains(c);
    let is_header = || {
        let double = line.starts_with("[[");
        let inside = line.trim_start_matches('[');
        let Some(end) = inside.find(']') else { return false };
        let (name, rest) = inside.split_at(end);
        let rest = rest.strip_prefix(if double { "]]" } else { "]" });
        !name.trim().is_empty()
            && name.chars().all(in_key)
            && rest.is_some_and(|rest| {
                let rest = rest.trim_start();
                rest.is_empty() || rest.starts_with('#')
            })
    };
    let is_assignment = || {
        line.starts_with(starts_key)
            && line.split_once('=').is_some_and(|(key, _)| key.chars().all(in_key))
    };
    if is_header() || is_assignment() {
        Format::Toml
    } else if line.starts_with(['{', '[']) || line.starts_with("//") || line.starts_with("/*") {
        Format::Json
    } else {
        Format::Yaml
    }
}

fn finish(text: &str, mut reading: Reading, options: &Options) -> Result<Outcome, Problems> {
    let to = options.to;
    if !reading.errors.is_empty() {
        return Err(reading.errors);
    }
    if reading.format == to {
        return Ok(Outcome::SameFormat);
    }
    if !reading.unconvertible.is_empty() {
        return Err(reading.unconvertible);
    }

    let documents = reading.documents.len();
    let picked = options.document.filter(|picked| *picked < documents);
    let root = match picked.unwrap_or(0) {
        _ if documents == 0 => return Ok(Outcome::Empty),
        _ if documents > 1 && picked.is_none() => {
            if to == Format::Toml {
                let message = format!("There are {documents} documents, and a TOML file holds one");
                return Err(invalid(message).hint("Pick the document to convert.").into());
            }
            reading.notes.push(format!(
                "{documents} YAML documents are written as one {} array, in order. Pick a document \
                 to convert just that one.",
                to.name()
            ));
            Node { at: 0, value: Value::List(reading.documents.into()) }
        }
        index => reading.documents.swap_remove(index),
    };

    let mut inspector = Inspector::new(text, to);
    inspector.inspect(&root, &mut Vec::new());
    if !inspector.nulls.is_empty() {
        return Err(inspector.nulls);
    }
    let output = match to {
        Format::Json => json::write(&root, options.style)?,
        Format::Yaml => yaml::write(&root, options.style)?,
        Format::Toml => toml::write(&root)?,
    };

    let mut warnings = reading.warnings;
    warnings.extend(inspector.warnings());
    let mut notes = reading.notes;
    if reading.dates > 0 {
        notes.push(format!(
            "{} written as text, because {} has no dates.",
            count(reading.dates, "date is", "dates are"),
            to.name()
        ));
    }
    if reading.comments {
        notes.push(format!("Comments are not carried over to {}.", to.name()));
    }
    Ok(Outcome::Converted { text: output, warnings, notes })
}

/// Looks for values that the target cannot hold, or that its readers may get
/// wrong.
struct Inspector<'a> {
    text: &'a str,
    to: Format,
    nulls: Problems,
    /// Positions of nulls that have been reported: an alias repeats them.
    seen: HashSet<usize>,
    rounded: Found,
    beyond_64_bits: Found,
    not_finite: Found,
}

/// How many there are, and a description of the first.
#[derive(Default)]
struct Found {
    total: usize,
    first: String,
}

impl Found {
    fn add(&mut self, describe: impl FnOnce() -> String) {
        if self.total == 0 {
            self.first = describe();
        }
        self.total += 1;
    }
}

impl<'a> Inspector<'a> {
    fn new(text: &'a str, to: Format) -> Self {
        Self {
            text,
            to,
            nulls: Problems::default(),
            seen: HashSet::new(),
            rounded: Found::default(),
            beyond_64_bits: Found::default(),
            not_finite: Found::default(),
        }
    }

    fn inspect<'n>(&mut self, node: &'n Node, steps: &mut Vec<Step<'n>>) {
        match &node.value {
            Value::Null if self.to == Format::Toml && self.seen.insert(node.at) => {
                self.nulls.add_at(self.text, node.at, || {
                    invalid(format!("{} is null, and TOML has no null", path(steps)))
                        .hint("Remove the key, or give it a value such as \"\" or false.")
                });
            }
            Value::Int(digits) if self.to == Format::Json => {
                if let Some(rounded) = rounded_by_javascript(digits) {
                    self.rounded.add(|| {
                        format!("{} = {}, read as {}", path(steps), short(digits), short(&rounded))
                    });
                }
            }
            Value::Int(digits) if self.to == Format::Toml && digits.parse::<i64>().is_err() => {
                self.beyond_64_bits.add(|| format!("{} = {}", path(steps), short(digits)));
            }
            Value::Float(Float::Infinite | Float::MinusInfinite | Float::NotANumber)
                if self.to == Format::Json =>
            {
                self.not_finite.add(|| path(steps));
            }
            Value::List(list) => {
                for (index, item) in list.iter().enumerate() {
                    steps.push(Step::Index(index));
                    self.inspect(item, steps);
                    steps.pop();
                }
            }
            Value::Map(members) => {
                for (key, item) in members.iter() {
                    steps.push(Step::Key(key));
                    self.inspect(item, steps);
                    steps.pop();
                }
            }
            _ => {}
        }
    }

    fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if let Found { total: total @ 1.., first } = &self.rounded {
            warnings.push(format!(
                "JavaScript rounds {}: {first}. The digits here are exact.",
                count(*total, "integer", "integers")
            ));
        }
        if let Found { total: total @ 1.., first } = &self.beyond_64_bits {
            warnings.push(format!(
                "{} not fit in 64 bits, and many TOML parsers refuse that: {first}.",
                count(*total, "integer does", "integers do")
            ));
        }
        if let Found { total: total @ 1.., first } = &self.not_finite {
            warnings.push(format!(
                "JSON has no NaN or infinity, so {} written as null: {first}.",
                count(*total, "value is", "values are")
            ));
        }
        warnings
    }
}

/// "1 alias is", "3 aliases are".
fn count(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn too_large(is_too_large: bool) -> Result<(), ToolError> {
    if is_too_large {
        return Err(ToolError::new(ErrorKind::TooLarge, "The result would be over 512 MB"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
