//! The engines behind DevTools Desktop.
//!
//! Every tool here is a pure function: text or bytes and options in, data or a
//! [`ToolError`] out. No UI, no I/O and no global state, so the same code can
//! serve the desktop app, a CLI and tests.

pub mod base64;
pub mod convert;
pub mod diff;
mod error;
pub mod hash;
pub mod json;
pub mod jwt;
pub mod list;
mod position;
mod text;
pub mod text_stats;
pub mod url;

pub use error::{ErrorKind, ToolError};
pub use position::Position;
