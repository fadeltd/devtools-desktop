use std::fmt;

use crate::Position;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// There was nothing to work on. A UI should prompt, not complain.
    Empty,
    /// The input is malformed.
    Invalid,
    /// The bytes are fine, but they are not UTF-8 text.
    NotUtf8,
    /// The result would be unreasonably large.
    TooLarge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    pub kind: ErrorKind,
    /// What is wrong, without the position.
    pub message: String,
    /// What to do about it.
    pub hint: Option<&'static str>,
    pub position: Option<Position>,
}

impl ToolError {
    pub(crate) fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), hint: None, position: None }
    }

    pub(crate) fn hint(mut self, hint: &'static str) -> Self {
        self.hint = Some(hint);
        self
    }

    pub(crate) fn at(mut self, position: Position) -> Self {
        self.position = Some(position);
        self
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        if let Some(position) = self.position {
            write!(f, " at {position}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ToolError {}
