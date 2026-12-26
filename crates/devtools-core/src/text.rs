//! Rules about text that several tools share. Those for whitespace, lines and
//! order follow JavaScript, so results match the web version.

use icu_collator::options::{CollatorOptions, Strength};
use icu_collator::preferences::CollationNumericOrdering;
use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences};

/// `\s`: Unicode whitespace, plus the byte order mark, minus U+0085.
pub(crate) fn is_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

pub(crate) fn is_blank(text: &str) -> bool {
    text.chars().all(is_space)
}

/// The lines of a text without their endings, which are `\n`, `\r\n` or a lone
/// `\r`. A final line ending gives one more, empty line.
pub(crate) fn split_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let current = rest?;
        let Some(end) = current.find(['\n', '\r']) else {
            rest = None;
            return Some(current);
        };
        let skip = if current[end..].starts_with("\r\n") { 2 } else { 1 };
        rest = Some(&current[end + skip..]);
        Some(&current[..end])
    })
}

/// The standard Unicode order, which browsers use too when no language needs
/// something else. Ignoring case still tells `a` from `á`.
pub(crate) fn collator(numeric: bool, case_sensitive: bool) -> CollatorBorrowed<'static> {
    let mut preferences = CollatorPreferences::default();
    if numeric {
        preferences.numeric_ordering = Some(CollationNumericOrdering::True);
    }
    let mut options = CollatorOptions::default();
    options.strength = Some(if case_sensitive { Strength::Tertiary } else { Strength::Secondary });
    Collator::try_new(preferences, options).expect("the root collation is compiled in")
}

/// Values can be megabytes long, and nobody wants them in a sentence.
pub(crate) fn short(value: &str) -> String {
    const MAX: usize = 40;
    match value.char_indices().nth(MAX) {
        Some((end, _)) => format!("{}…", &value[..end]),
        None => value.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_is_what_javascript_says() {
        assert!(is_blank(" \t\u{a0}\u{3000}\u{feff}\r\n"));
        assert!(is_blank(""));
        assert!(!is_space('\u{85}'));
        assert!(!is_space('\u{200b}'));
    }

    #[test]
    fn splits_at_every_kind_of_line_ending() {
        let lines = |text| split_lines(text).collect::<Vec<_>>();
        assert_eq!(lines("a\nb\r\nc\rd"), ["a", "b", "c", "d"]);
        assert_eq!(lines("a\r\n"), ["a", ""]);
        assert_eq!(lines("\n\r"), ["", "", ""]);
        assert_eq!(lines(""), [""]);
    }
}
