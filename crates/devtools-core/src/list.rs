//! Sorting, removing duplicates and trimming, one item per line.
//!
//! The steps always run in the same order: trim, then duplicates, then sort.
//! A final line ending belongs to the last line. It never becomes a blank one.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use icu_normalizer::{ComposingNormalizer, ComposingNormalizerBorrowed};

use crate::text::{collator, is_blank, is_space, split_lines};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub trim: Trim,
    pub duplicates: Duplicates,
    /// Of lines that are the same, keep the last one instead of the first.
    pub keep_last: bool,
    pub sort: Option<Sort>,
    pub descending: bool,
    pub blanks: Blanks,
    /// For duplicates and for sorting.
    pub case_sensitive: bool,
    /// End lines with `\n`. Otherwise they end the way they did.
    pub strip_cr: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            trim: Trim::default(),
            duplicates: Duplicates::Keep,
            keep_last: false,
            sort: Some(Sort::Natural),
            descending: false,
            blanks: Blanks::InOrder,
            case_sensitive: false,
            strip_cr: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Trim {
    pub start: bool,
    pub end: bool,
    /// Turn several spaces inside a line into one.
    pub inner: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Duplicates {
    Keep,
    Remove,
    /// One of each line that appears more than once.
    OnlyRepeated,
    /// The lines that appear exactly once.
    OnlyUnique,
    /// One of each line, after its count and a tab.
    Count,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    /// Alphabetical, with `item9` before `item10`.
    Natural,
    Alphabetical,
    CodePoint,
    Length,
}

/// Where sorting puts blank lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blanks {
    InOrder,
    First,
    Last,
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Lf,
    CrLf,
    Cr,
    Mixed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub text: String,
    pub lines_in: usize,
    pub lines_out: usize,
    /// How the lines of the input ended.
    pub ending: Ending,
    /// Lines in the output that look the same as another one but are encoded
    /// differently, such as é as one character or as two.
    pub lookalikes: usize,
}

const NFC: ComposingNormalizerBorrowed = ComposingNormalizer::new_nfc();

type Lines<'a> = Vec<Cow<'a, str>>;

pub fn run(input: &str, options: &Options) -> Output {
    let document = parse(input);
    let lines_in = document.lines.len();

    let lines = document.lines.into_iter().map(|line| trimmed(line, options.trim)).collect();
    let mut lines = deduplicate(lines, options);
    if let Some(sort) = options.sort {
        lines = sorted(lines, sort, options);
    }

    let ending = match document.ending {
        _ if options.strip_cr => "\n",
        Ending::Lf | Ending::Mixed => "\n",
        Ending::CrLf => "\r\n",
        Ending::Cr => "\r",
    };
    let mut text = String::with_capacity(input.len());
    if document.bom {
        text.push('\u{feff}');
    }
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            text.push_str(ending);
        }
        text.push_str(line);
    }
    if document.final_ending && !lines.is_empty() {
        text.push_str(ending);
    }
    Output {
        lookalikes: if input.is_ascii() { 0 } else { count_lookalikes(&lines) },
        text,
        lines_in,
        lines_out: lines.len(),
        ending: document.ending,
    }
}

struct Document<'a> {
    lines: Vec<&'a str>,
    ending: Ending,
    final_ending: bool,
    bom: bool,
}

fn parse(input: &str) -> Document<'_> {
    let text = input.strip_prefix('\u{feff}').unwrap_or(input);
    let bom = text.len() < input.len();

    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    let cr = text.matches('\r').count() - crlf;
    let ending = match (lf > 0, crlf > 0, cr > 0) {
        (_, false, false) => Ending::Lf,
        (false, true, false) => Ending::CrLf,
        (false, false, true) => Ending::Cr,
        _ => Ending::Mixed,
    };

    let mut lines: Vec<&str> = split_lines(text).collect();
    let final_ending = text.ends_with(['\n', '\r']);
    if final_ending || text.is_empty() {
        lines.pop();
    }
    Document { lines, ending, final_ending, bom }
}

fn trimmed(mut line: &str, trim: Trim) -> Cow<'_, str> {
    if trim.start {
        line = line.trim_start_matches(is_space);
    }
    if trim.end {
        line = line.trim_end_matches(is_space);
    }
    let collapsed = if trim.inner { collapse(line) } else { None };
    collapsed.map_or(Cow::Borrowed(line), Cow::Owned)
}

/// The line with every run of two or more spaces as one, if it has any. A
/// single tab stays: only runs are likely to be padding.
fn collapse(line: &str) -> Option<String> {
    let mut out = String::new();
    let mut found = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if is_space(c) && chars.next_if(|next| is_space(*next)).is_some() {
            while chars.next_if(|next| is_space(*next)).is_some() {}
            out.push(' ');
            found = true;
        } else {
            out.push(c);
        }
    }
    found.then_some(out)
}

fn deduplicate<'a>(lines: Lines<'a>, options: &Options) -> Lines<'a> {
    if options.duplicates == Duplicates::Keep {
        return lines;
    }
    struct Group {
        first: usize,
        last: usize,
        count: usize,
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut by_key: HashMap<Cow<str>, usize> = HashMap::new();
    for (index, line) in lines.iter().enumerate() {
        // Composed first, so that é in either form has one lowercase.
        let mut key = NFC.normalize(line);
        if !options.case_sensitive {
            key = Cow::Owned(key.to_lowercase());
        }
        let group = *by_key.entry(key).or_insert_with(|| {
            groups.push(Group { first: index, last: index, count: 0 });
            groups.len() - 1
        });
        groups[group].last = index;
        groups[group].count += 1;
    }
    drop(by_key);

    let mut lines = lines;
    let mut take = |group: &Group| {
        std::mem::take(&mut lines[if options.keep_last { group.last } else { group.first }])
    };
    groups
        .iter()
        .filter_map(|group| match options.duplicates {
            Duplicates::Keep | Duplicates::Remove => Some(take(group)),
            Duplicates::OnlyRepeated => (group.count > 1).then(|| take(group)),
            Duplicates::OnlyUnique => (group.count == 1).then(|| take(group)),
            Duplicates::Count => Some(format!("{}\t{}", group.count, take(group)).into()),
        })
        .collect()
}

fn sorted<'a>(lines: Lines<'a>, sort: Sort, options: &Options) -> Lines<'a> {
    let is_blank_line = |line: &Cow<str>| match line.split_once('\t') {
        Some((_, line)) if options.duplicates == Duplicates::Count => is_blank(line),
        _ => is_blank(line),
    };
    let (mut blanks, mut body) = match options.blanks {
        Blanks::InOrder => (Vec::new(), lines),
        _ => lines.into_iter().partition(is_blank_line),
    };
    match sort {
        Sort::Natural | Sort::Alphabetical => {
            let collator = collator(sort == Sort::Natural, options.case_sensitive);
            body.sort_by(|a, b| collator.compare(a, b));
        }
        Sort::CodePoint if options.case_sensitive => body.sort(),
        Sort::CodePoint => body.sort_by_cached_key(|line| line.to_lowercase()),
        Sort::Length => body.sort_by_cached_key(|line| line.encode_utf16().count()),
    }
    if options.descending {
        body.reverse();
    }
    match options.blanks {
        Blanks::InOrder | Blanks::Remove => body,
        Blanks::First => {
            blanks.append(&mut body);
            blanks
        }
        Blanks::Last => {
            body.append(&mut blanks);
            body
        }
    }
}

fn count_lookalikes(lines: &Lines) -> usize {
    // Of two forms, at least one is not the composed one. Most text has none,
    // and remembering every line would take several times the memory.
    let mut forms: HashMap<Cow<str>, HashSet<&str>> = lines
        .iter()
        .filter(|line| !NFC.is_normalized(line))
        .map(|line| (NFC.normalize(line), HashSet::new()))
        .collect();
    if forms.is_empty() {
        return 0;
    }
    for line in lines {
        if let Some(forms) = forms.get_mut(&NFC.normalize(line)) {
            forms.insert(line);
        }
    }
    forms.values().map(HashSet::len).filter(|count| *count > 1).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No step is on, and line endings stay as they are.
    const NONE: Options = Options {
        trim: Trim { start: false, end: false, inner: false },
        duplicates: Duplicates::Keep,
        keep_last: false,
        sort: None,
        descending: false,
        blanks: Blanks::InOrder,
        case_sensitive: true,
        strip_cr: false,
    };

    fn text(input: &str, options: Options) -> String {
        run(input, &options).text
    }

    fn sort_by(sort: Sort) -> Options {
        Options { sort: Some(sort), ..NONE }
    }

    fn dedupe(duplicates: Duplicates) -> Options {
        Options { duplicates, ..NONE }
    }

    fn lines(input: &str) -> Vec<&str> {
        parse(input).lines
    }

    #[test]
    fn a_final_line_ending_is_not_another_line() {
        assert_eq!(lines("a\nb\n"), ["a", "b"]);
        assert_eq!(lines("a"), ["a"]);
        assert_eq!(lines("a\n"), ["a"]);
        assert!(lines("").is_empty());
        assert_eq!(lines("\n"), [""]);
        assert_eq!(lines("a\n\nb"), ["a", "", "b"]);
        for sort in [Sort::Natural, Sort::Alphabetical, Sort::CodePoint, Sort::Length] {
            assert_eq!(text("bb\na\n", sort_by(sort)), "a\nbb\n");
        }
        assert_eq!(text("b\na", sort_by(Sort::Natural)), "a\nb");
    }

    #[test]
    fn knows_how_lines_end() {
        assert_eq!(parse("a\r\nb\r\n").ending, Ending::CrLf);
        assert_eq!(parse("a\rb").ending, Ending::Cr);
        assert_eq!(parse("a\nb").ending, Ending::Lf);
        assert_eq!(parse("a").ending, Ending::Lf);
        assert_eq!(parse("a\r\nb\nc").ending, Ending::Mixed);
        assert_eq!(parse("a\r\nb\rc").ending, Ending::Mixed);
        assert_eq!(lines("a\r\nb\r\n"), ["a", "b"]);
        assert_eq!(lines("a\rb"), ["a", "b"]);
    }

    #[test]
    fn changes_nothing_when_every_step_is_off() {
        for input in [
            "",
            "a",
            "a\n",
            "\n",
            "\n\n",
            "a\nb",
            "a\nb\n",
            "a\r\nb\r\n",
            "a\rb",
            "\u{feff}a\nb\n",
            "  spaced  \n\ttabbed\t\n",
        ] {
            assert_eq!(text(input, NONE), input);
        }
        assert_eq!(text("a\r\nb\nc", NONE), "a\nb\nc");
    }

    #[test]
    fn strips_carriage_returns_when_asked() {
        let strip = Options { strip_cr: true, ..NONE };
        assert_eq!(text("a\r\nb\r\n", strip), "a\nb\n");
        assert_eq!(text("a\rb", strip), "a\nb");
        assert_eq!(text("a\r\nb\nc\r", strip), "a\nb\nc\n");
        // What is left never compares as different because of a hidden \r.
        let unique = Options { duplicates: Duplicates::Remove, ..strip };
        assert_eq!(text("a\r\na\n", unique), "a\n");
    }

    #[test]
    fn keeps_a_byte_order_mark_out_of_the_first_line() {
        assert_eq!(text("\u{feff}b\na", sort_by(Sort::CodePoint)), "\u{feff}a\nb");
    }

    #[test]
    fn sorts_by_code_point() {
        assert_eq!(text("c\na\nb", sort_by(Sort::CodePoint)), "a\nb\nc");
        assert_eq!(text("b\nA\na\nB", sort_by(Sort::CodePoint)), "A\nB\na\nb");
        let ignoring_case = Options { case_sensitive: false, ..sort_by(Sort::CodePoint) };
        assert_eq!(text("b\nA\na\nB", ignoring_case), "A\na\nb\nB");
        let descending = Options { descending: true, ..sort_by(Sort::CodePoint) };
        assert_eq!(text("a\nb\nc", descending), "c\nb\na");
    }

    #[test]
    fn sorts_numbers_inside_text_by_value() {
        let natural = sort_by(Sort::Natural);
        assert_eq!(text("item10\nitem9\nitem1", natural), "item1\nitem9\nitem10");
        assert_eq!(text("1.9.0\n1.10.2\n1.2.0", natural), "1.2.0\n1.9.0\n1.10.2");
        assert_eq!(
            text("1.99999999999999999999\n1.99999999999999999998", natural),
            "1.99999999999999999998\n1.99999999999999999999"
        );
        assert_eq!(text("item10\nitem9", sort_by(Sort::Alphabetical)), "item10\nitem9");
    }

    #[test]
    fn sorts_letters_as_a_person_would() {
        // By code point, é comes after z and Z before a.
        assert_eq!(
            text("zebra\nécole\napple\nZoo\neclair", sort_by(Sort::Alphabetical)),
            "apple\neclair\nécole\nzebra\nZoo"
        );
        assert_eq!(text("B\nb\nA\na", sort_by(Sort::Natural)), "a\nA\nb\nB");
        let ignoring_case = Options { case_sensitive: false, ..sort_by(Sort::Natural) };
        assert_eq!(text("B\nb\nÁ\nA\na", ignoring_case), "A\na\nÁ\nB\nb");
    }

    #[test]
    fn sorts_by_length() {
        assert_eq!(text("xxx\nx\nxx", sort_by(Sort::Length)), "x\nxx\nxxx");
    }

    #[test]
    fn equal_lines_keep_their_order() {
        let ignoring_case = Options { case_sensitive: false, ..sort_by(Sort::CodePoint) };
        assert_eq!(text("b1\nB2\nb3", ignoring_case), "b1\nB2\nb3");
    }

    #[test]
    fn puts_blank_lines_where_asked() {
        let input = "b\n\na\n\nc";
        let with = |blanks| text(input, Options { blanks, ..sort_by(Sort::CodePoint) });
        assert_eq!(with(Blanks::InOrder), "\n\na\nb\nc");
        assert_eq!(with(Blanks::First), "\n\na\nb\nc");
        assert_eq!(with(Blanks::Last), "a\nb\nc\n\n");
        assert_eq!(with(Blanks::Remove), "a\nb\nc");
    }

    #[test]
    fn removes_duplicates() {
        let remove = dedupe(Duplicates::Remove);
        assert_eq!(text("a\nb\na\nc", remove), "a\nb\nc");
        let ignoring_case = Options { case_sensitive: false, ..remove };
        assert_eq!(text("Apple\napple\nBee", ignoring_case), "Apple\nBee");
        let last = Options { keep_last: true, ..ignoring_case };
        assert_eq!(text("Apple\nb\napple", last), "apple\nb");
    }

    #[test]
    fn finds_repeated_and_unique_lines_and_counts() {
        assert_eq!(text("a\nb\na\nc\nb", dedupe(Duplicates::OnlyRepeated)), "a\nb");
        assert_eq!(text("a\nb\na\nc", dedupe(Duplicates::OnlyUnique)), "b\nc");
        assert_eq!(text("a\nb\na", dedupe(Duplicates::Count)), "2\ta\n1\tb");
    }

    #[test]
    fn both_forms_of_an_accent_are_one_line() {
        let (one, two) = ("caf\u{e9}", "cafe\u{301}");
        let input = format!("{one}\n{two}");
        assert_eq!(text(&input, dedupe(Duplicates::Remove)), one);
        assert_eq!(run(&input, &NONE).lookalikes, 2);
        assert_eq!(run(&input, &dedupe(Duplicates::Remove)).lookalikes, 0);
        assert_eq!(run("é\né\ne", &NONE).lookalikes, 0);
    }

    #[test]
    fn trims() {
        let trim = |start, end, inner| Options { trim: Trim { start, end, inner }, ..NONE };
        assert_eq!(text("  a  \n\tb\t", trim(true, true, false)), "a\nb");
        assert_eq!(text("  a  ", trim(true, false, false)), "a  ");
        assert_eq!(text("  a  ", trim(false, true, false)), "  a");
        assert_eq!(text("a    b\tc\t \td", trim(false, false, true)), "a b\tc d");
        assert_eq!(text("  é   x  ", trim(true, true, true)), "é x");
        assert_eq!(text(" \u{3000}日本\u{a0}", trim(true, true, false)), "日本");
        assert_eq!(text("   \nb", trim(true, true, false)), "\nb");
    }

    #[test]
    fn trims_then_deduplicates_then_sorts() {
        let all = Options {
            trim: Trim { start: true, end: true, inner: false },
            duplicates: Duplicates::Remove,
            sort: Some(Sort::Natural),
            case_sensitive: false,
            ..NONE
        };
        let output = run("key10\n key2\nKEY2 \nkey1\n", &all);
        assert_eq!(output.text, "key1\nkey2\nkey10\n");
        assert_eq!((output.lines_in, output.lines_out), (4, 3));
        let counted = Options { duplicates: Duplicates::Count, ..all };
        assert_eq!(text("b\na\nb\n", counted), "1\ta\n2\tb\n");
    }

    #[test]
    fn nothing_left_is_nothing() {
        let output = run("a\na\n", &dedupe(Duplicates::OnlyUnique));
        assert_eq!((output.text.as_str(), output.lines_out), ("", 0));
        assert_eq!(run("", &Options::default()).text, "");
    }

    #[test]
    fn keeps_the_last_one_in_every_mode() {
        let last =
            |duplicates| Options { keep_last: true, case_sensitive: false, ..dedupe(duplicates) };
        let input = "Apple\nb\napple\n";
        assert_eq!(text(input, last(Duplicates::Remove)), "apple\nb\n");
        assert_eq!(text(input, last(Duplicates::OnlyRepeated)), "apple\n");
        assert_eq!(text(input, last(Duplicates::Count)), "2\tapple\n1\tb\n");
        assert_eq!(text(input, last(Duplicates::OnlyUnique)), "b\n");
    }

    #[test]
    fn a_counted_blank_line_is_still_blank() {
        let counted = |blanks| Options {
            blanks,
            ..Options { sort: Some(Sort::Natural), ..dedupe(Duplicates::Count) }
        };
        let input = "b\n\n\na\n";
        assert_eq!(text(input, counted(Blanks::Remove)), "1\ta\n1\tb\n");
        assert_eq!(text(input, counted(Blanks::Last)), "1\ta\n1\tb\n2\t\n");
        assert_eq!(text(input, counted(Blanks::First)), "2\t\n1\ta\n1\tb\n");
    }
}
