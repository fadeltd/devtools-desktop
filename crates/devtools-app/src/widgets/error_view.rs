//! What went wrong and where, with the offending line.

use devtools_core::{Position, ToolError};
use eframe::egui::{Frame, Label, Margin, RichText, Ui};

use crate::theme;

/// How much of the line to show on each side of the problem.
const CONTEXT_CHARS: usize = 48;

/// The part of a line around a problem.
#[derive(Debug, PartialEq, Eq)]
pub struct Excerpt {
    pub line: String,
    /// How many characters come before the problem.
    pub caret: usize,
}

pub fn excerpt(text: &str, position: Position) -> Excerpt {
    let mut rest = text.strip_prefix('\u{feff}').unwrap_or(text);
    for _ in 1..position.line {
        let Some(at) = rest.find(['\n', '\r']) else { break };
        rest = &rest[at + if rest[at..].starts_with("\r\n") { 2 } else { 1 }..];
    }
    let line = rest.split(['\n', '\r']).next().unwrap_or_default();

    let caret = position.column - 1;
    let from = caret.saturating_sub(CONTEXT_CHARS);
    let mut chars = line.chars().skip(from);
    let mut shown: String = if from > 0 { "…".into() } else { String::new() };
    // One column per character, so a tab cannot push the caret out of line.
    let window = chars.by_ref().take(caret - from + 1 + CONTEXT_CHARS);
    shown.extend(window.map(|c| if c == '\t' { ' ' } else { c }));
    if chars.next().is_some() {
        shown.push('…');
    }
    Excerpt { line: shown, caret: caret - from + usize::from(from > 0) }
}

pub fn error_view(ui: &mut Ui, error: &ToolError, excerpt: Option<&Excerpt>) {
    Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(RichText::new(&error.message).font(theme::semibold(13.0)).color(theme::DEL));
        if let Some(position) = error.position {
            ui.label(
                RichText::new(format!("Line {}, column {}", position.line, position.column))
                    .color(theme::MUTED),
            );
        }
        if let Some(Excerpt { line, caret }) = excerpt {
            Frame::new()
                .fill(theme::GUTTER)
                .stroke(theme::HAIRLINE)
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add(Label::new(RichText::new(line).monospace()).extend());
                    let pointer = format!("{}^", " ".repeat(*caret));
                    ui.label(RichText::new(pointer).monospace().color(theme::DEL));
                });
        }
        if let Some(hint) = error.hint {
            ui.label(hint);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, line: usize, column: usize) -> Excerpt {
        excerpt(text, Position { line, column })
    }

    #[test]
    fn shows_the_line_with_the_problem() {
        assert_eq!(
            at("{\r\n  \"é\": x\r\n}", 2, 8),
            Excerpt { line: "  \"é\": x".into(), caret: 7 }
        );
        assert_eq!(at("a\n", 2, 1), Excerpt { line: String::new(), caret: 0 });
    }

    #[test]
    fn keeps_the_caret_aligned_after_tabs() {
        assert_eq!(at("\t\tx", 1, 3), Excerpt { line: "  x".into(), caret: 2 });
    }

    #[test]
    fn cuts_long_lines_around_the_problem() {
        let text = format!("{}X{}", "a".repeat(500), "b".repeat(500));
        let Excerpt { line, caret } = at(&text, 1, 501);
        assert_eq!(line.chars().nth(caret), Some('X'));
        assert!(line.chars().count() <= 2 * CONTEXT_CHARS + 3, "{line}");
        assert!(line.starts_with('…') && line.ends_with('…'));
    }
}
