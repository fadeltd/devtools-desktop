//! Line diff with word-level highlights.
//!
//! Lines are compared without their terminators. Otherwise a file saved on
//! Windows would show every line as changed and bury the real edits. The
//! difference in line endings is reported on its own instead.

use std::fmt;
use std::time::{Duration, Instant};

use similar::{Algorithm, ChangeTag, DiffOp, TextDiff};

/// Changed blocks longer than this on either side are not searched for changed
/// words. Highlights in a block that size help nobody and cost the most.
const MAX_REFINED_BYTES: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    pub rows: Vec<Row>,
    pub stats: Stats,
    /// The time limit was reached, so the diff is right but not minimal.
    pub approximate: bool,
    /// The two sides end their lines differently, such as CRLF against LF.
    pub line_endings_differ: bool,
    /// Only one side ends with a line break.
    pub final_newline_differs: bool,
}

/// One displayed line, without its terminator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    /// 1-based line number on the old side, if the line is there.
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub segments: Vec<Segment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Same,
    Removed,
    Added,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    /// The part of a changed line that actually changed.
    pub emphasized: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub added: usize,
    pub removed: usize,
    /// Lines on both sides that differ, counted once rather than as both an
    /// addition and a removal.
    pub changed: usize,
}

impl fmt::Display for Stats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if *self == Self::default() {
            return f.write_str("identical");
        }
        let mut separator = "";
        for (sign, count) in [("+", self.added), ("−", self.removed), ("~", self.changed)] {
            if count > 0 {
                write!(f, "{separator}{sign}{count}")?;
                separator = " ";
            }
        }
        Ok(())
    }
}

/// Compare two texts, settling for a cruder diff once `limit` has passed.
pub fn compare(old: &str, new: &str, limit: Duration) -> Diff {
    let start = Instant::now();
    let deadline = start + limit;
    let (old_side, new_side) = (Lines::split(old), Lines::split(new));
    let text_diff = TextDiff::configure()
        .algorithm(Algorithm::Myers)
        .deadline(deadline)
        .diff_slices(&old_side.lines, &new_side.lines);

    let mut stats = Stats::default();
    let mut rows = Vec::with_capacity(old_side.lines.len().max(new_side.lines.len()));
    for op in text_diff.ops() {
        if !matches!(op, DiffOp::Equal { .. }) {
            let (removed, added) = (op.old_range().len(), op.new_range().len());
            let changed = removed.min(added);
            stats.changed += changed;
            stats.removed += removed - changed;
            stats.added += added - changed;
        }
        if refine(op, &old_side.lines, &new_side.lines) && Instant::now() < deadline {
            let refined =
                text_diff.iter_inline_changes_deadline(op, Some(deadline)).map(|change| {
                    let segments = change
                        .values()
                        .iter()
                        .map(|(emphasized, text)| Segment {
                            text: (*text).to_owned(),
                            emphasized: *emphasized,
                        })
                        .collect();
                    row(change.tag(), change.old_index(), change.new_index(), segments)
                });
            push_every_line(&mut rows, refined, op, &old_side.lines, &new_side.lines);
        } else {
            for change in text_diff.iter_changes(op) {
                let segments = vec![Segment { text: change.value().to_owned(), emphasized: false }];
                rows.push(row(change.tag(), change.old_index(), change.new_index(), segments));
            }
        }
    }

    let final_newline_differs = !old.is_empty()
        && !new.is_empty()
        && old_side.ends_with_newline != new_side.ends_with_newline;
    let line_endings_differ = match (old_side.ending, new_side.ending) {
        (Some(a), Some(b)) if a != b => true,
        // Both mixed, but not in the same places.
        _ => stats == Stats::default() && !final_newline_differs && old != new,
    };
    Diff {
        rows,
        stats,
        approximate: start.elapsed() >= limit,
        line_endings_differ,
        final_newline_differs,
    }
}

/// Whether to look for the changed words inside a changed block.
fn refine(op: &DiffOp, old: &[&str], new: &[&str]) -> bool {
    let small = |lines: &[&str]| lines.iter().map(|l| l.len()).sum::<usize>() <= MAX_REFINED_BYTES;
    matches!(op, DiffOp::Replace { .. })
        && small(&old[op.old_range()])
        && small(&new[op.new_range()])
}

/// Add the refined rows of a changed block, removed lines before added ones.
/// `similar` leaves out blank lines at the end of a side, so any line it did
/// not return is added here as it stands.
fn push_every_line(
    rows: &mut Vec<Row>,
    refined: impl Iterator<Item = Row>,
    op: &DiffOp,
    old: &[&str],
    new: &[&str],
) {
    let plain = |text: &str| vec![Segment { text: text.to_owned(), emphasized: false }];
    let mut refined = refined.peekable();
    for i in op.old_range() {
        let found = refined.next_if(|r| r.kind == RowKind::Removed && r.old_line == Some(i + 1));
        rows.push(found.unwrap_or_else(|| row(ChangeTag::Delete, Some(i), None, plain(old[i]))));
    }
    for i in op.new_range() {
        let found = refined.next_if(|r| r.kind == RowKind::Added && r.new_line == Some(i + 1));
        rows.push(found.unwrap_or_else(|| row(ChangeTag::Insert, None, Some(i), plain(new[i]))));
    }
}

fn row(tag: ChangeTag, old: Option<usize>, new: Option<usize>, segments: Vec<Segment>) -> Row {
    let kind = match tag {
        ChangeTag::Equal => RowKind::Same,
        ChangeTag::Delete => RowKind::Removed,
        ChangeTag::Insert => RowKind::Added,
    };
    Row { kind, old_line: old.map(|i| i + 1), new_line: new.map(|i| i + 1), segments }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    Lf,
    CrLf,
    Cr,
    Mixed,
}

struct Lines<'a> {
    /// Without terminators. A final one does not start another, empty line.
    lines: Vec<&'a str>,
    ending: Option<Ending>,
    ends_with_newline: bool,
}

impl<'a> Lines<'a> {
    fn split(text: &'a str) -> Self {
        let mut result = Self { lines: Vec::new(), ending: None, ends_with_newline: false };
        let mut rest = text;
        while let Some(at) = rest.find(['\n', '\r']) {
            let (ending, length) = if rest[at..].starts_with("\r\n") {
                (Ending::CrLf, 2)
            } else if rest[at..].starts_with('\n') {
                (Ending::Lf, 1)
            } else {
                (Ending::Cr, 1)
            };
            result.ending = match result.ending {
                Some(seen) if seen != ending => Some(Ending::Mixed),
                _ => Some(ending),
            };
            result.lines.push(&rest[..at]);
            rest = &rest[at + length..];
        }
        result.ends_with_newline = rest.is_empty() && !text.is_empty();
        if !rest.is_empty() {
            result.lines.push(rest);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn diff(old: &str, new: &str) -> Diff {
        compare(old, new, Duration::from_secs(5))
    }

    fn stats(old: &str, new: &str) -> (usize, usize, usize) {
        let s = diff(old, new).stats;
        (s.added, s.removed, s.changed)
    }

    fn emphasized(d: &Diff, kind: RowKind) -> Vec<&str> {
        d.rows
            .iter()
            .filter(|r| r.kind == kind)
            .flat_map(|r| &r.segments)
            .filter(|s| s.emphasized)
            .map(|s| s.text.as_str())
            .collect()
    }

    fn side(d: &Diff, skip: RowKind) -> Vec<String> {
        d.rows
            .iter()
            .filter(|r| r.kind != skip)
            .map(|r| r.segments.iter().map(|s| s.text.as_str()).collect())
            .collect()
    }

    #[test]
    fn identical_texts() {
        let d = diff("a\nb\n", "a\nb\n");
        assert_eq!(d.stats, Stats::default());
        assert!(!d.line_endings_differ && !d.final_newline_differs && !d.approximate);
        assert!(d.rows.iter().all(|r| r.kind == RowKind::Same));
        assert_eq!(d.stats.to_string(), "identical");
    }

    #[test]
    fn a_final_newline_adds_no_phantom_line() {
        assert_eq!(diff("a\nb\n", "a\nb\n").rows.len(), 2);
        assert_eq!(diff("a\n\n", "a\n\n").rows.len(), 2);
        assert_eq!(diff("", "").rows.len(), 0);
    }

    #[test]
    fn highlights_only_the_changed_word() {
        let d = diff("the quick brown fox\n", "the quick red fox\n");
        assert_eq!(emphasized(&d, RowKind::Removed), ["brown"]);
        assert_eq!(emphasized(&d, RowKind::Added), ["red"]);
        assert_eq!(stats("the quick brown fox\n", "the quick red fox\n"), (0, 0, 1));
    }

    #[test]
    fn counts_the_overlap_as_changed_and_the_rest_as_added_or_removed() {
        assert_eq!(stats("a\nb\n", "a\nx\nb\n"), (1, 0, 0));
        assert_eq!(stats("a\nx\nb\n", "a\nb\n"), (0, 1, 0));
        assert_eq!(stats("one\n", "1\n2\n3\n"), (2, 0, 1));
        assert_eq!(stats("", "a\nb"), (2, 0, 0));
        assert_eq!(stats("a\nb", ""), (0, 2, 0));
        assert_eq!(Stats { added: 1, removed: 2, changed: 3 }.to_string(), "+1 −2 ~3");
        assert_eq!(Stats { added: 0, removed: 2, changed: 0 }.to_string(), "−2");
    }

    #[test]
    fn numbers_lines_on_each_side() {
        let d = diff("a\nb\n", "x\na\nb\n");
        let numbers: Vec<_> = d.rows.iter().map(|r| (r.old_line, r.new_line)).collect();
        assert_eq!(numbers, [(None, Some(1)), (Some(1), Some(2)), (Some(2), Some(3))]);
    }

    #[test]
    fn line_endings_are_reported_once_not_on_every_line() {
        let d = diff("a\r\nb\r\nc\r\n", "a\nX\nc\n");
        assert!(d.line_endings_differ);
        assert_eq!((d.stats.added, d.stats.removed, d.stats.changed), (0, 0, 1));
        assert!(!diff("a\nb", "a\nb\nc").line_endings_differ);
        assert!(!diff("a", "a\r\nb").line_endings_differ);
    }

    #[test]
    fn mixed_line_endings_never_pass_as_identical() {
        assert!(diff("a\r\nb\nc", "a\nb\r\nc").line_endings_differ);
    }

    #[test]
    fn a_missing_final_newline_is_reported() {
        let d = diff("a", "a\n");
        assert!(d.final_newline_differs && !d.line_endings_differ);
        assert_eq!(d.stats, Stats::default());
        assert!(!diff("", "a\n").final_newline_differs);
    }

    #[test]
    fn rows_rebuild_both_sides() {
        let old = "fn a() {}\n\n  let é = 1;\nsame\n日本\n";
        let new = "fn b() {}\n  let é = 2;\nsame\n日本語\nend";
        let d = diff(old, new);
        assert_eq!(side(&d, RowKind::Added), old.lines().collect::<Vec<_>>());
        assert_eq!(side(&d, RowKind::Removed), new.lines().collect::<Vec<_>>());
    }

    #[test]
    fn blank_lines_next_to_an_edited_line_keep_their_rows() {
        let numbered = |d: &Diff| -> Vec<_> {
            d.rows.iter().map(|r| (r.kind, r.old_line, r.new_line)).collect()
        };
        let d = diff("import os, sys\n\ndef main():\n", "import os\ndef main():\n");
        assert_eq!(
            numbered(&d),
            [
                (RowKind::Removed, Some(1), None),
                (RowKind::Removed, Some(2), None),
                (RowKind::Added, None, Some(1)),
                (RowKind::Same, Some(3), Some(2)),
            ]
        );
        let d = diff("title: old\nbody\n", "title: new\n\nbody\n");
        assert_eq!(side(&d, RowKind::Removed), ["title: new", "", "body"]);
    }

    #[test]
    fn any_small_diff_rebuilds_both_sides() {
        const LINES: [&str; 6] = ["", " ", "a b", "a c", "x", "é b"];
        // A fixed xorshift sequence, so a failure can be repeated.
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % below).unwrap()
        };
        for _ in 0..20_000 {
            let mut text = || -> String {
                let count = next(7);
                (0..count).map(|_| format!("{}\n", LINES[next(6)])).collect()
            };
            let (old, new) = (text(), text());
            let d = diff(&old, &new);
            assert_eq!(
                side(&d, RowKind::Added),
                old.lines().collect::<Vec<_>>(),
                "{old:?} {new:?}"
            );
            assert_eq!(
                side(&d, RowKind::Removed),
                new.lines().collect::<Vec<_>>(),
                "{old:?} {new:?}"
            );
        }
    }

    #[test]
    fn stays_near_its_time_limit() {
        // The same thousand lines in two unrelated orders: the worst case for Myers.
        let old: String = (0..60_000u64).map(|i| format!("{}\n", (i * 7919) % 1_000)).collect();
        let new: String = (0..60_000u64).map(|i| format!("{}\n", (i * 104_729) % 1_000)).collect();
        let start = Instant::now();
        let d = compare(&old, &new, Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(5), "took {:?}", start.elapsed());
        assert!(d.approximate);
        assert_eq!(side(&d, RowKind::Added).len(), 60_000);
    }
}
