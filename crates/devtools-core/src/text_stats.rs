//! Counting characters, words, lines and sentences, and the words used most.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use icu_properties::props::{GeneralCategory, GeneralCategoryGroup as Group};
use icu_properties::{CodePointMapData, CodePointMapDataBorrowed};
use icu_segmenter::{GraphemeClusterSegmenter, SentenceSegmenter, WordSegmenter};

use crate::text::{collator, is_blank, is_space, split_lines};

#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    /// As a person counts them: a flag or a family emoji is one.
    pub characters: usize,
    pub characters_without_spaces: usize,
    pub code_points: usize,
    /// JavaScript's `String.length`.
    pub utf16_units: usize,
    pub bytes: usize,

    // Each code point is in exactly one of these.
    pub letters: usize,
    pub digits: usize,
    pub punctuation: usize,
    pub symbols: usize,
    pub whitespace: usize,
    pub other: usize,

    pub words: usize,
    /// Ignoring case.
    pub unique_words: usize,
    pub average_word_length: f64,
    pub longest_word: String,

    pub lines: usize,
    pub non_blank_lines: usize,
    pub sentences: usize,
    pub paragraphs: usize,
    pub longest_line: usize,

    pub reading_seconds: f64,
    pub speaking_seconds: f64,
}

/// Silent reading of English prose (Brysbaert 2019), and reading aloud.
const READING_WORDS_PER_MINUTE: f64 = 238.0;
const SPEAKING_WORDS_PER_MINUTE: f64 = 150.0;

const CATEGORIES: CodePointMapDataBorrowed<GeneralCategory> =
    CodePointMapData::<GeneralCategory>::new();

pub fn analyze(text: &str) -> Stats {
    let mut stats = Stats {
        characters: graphemes(text),
        characters_without_spaces: graphemes(&text.replace(is_space, "")),
        code_points: 0,
        utf16_units: 0,
        bytes: text.len(),
        letters: 0,
        digits: 0,
        punctuation: 0,
        symbols: 0,
        whitespace: 0,
        other: 0,
        words: 0,
        unique_words: 0,
        average_word_length: 0.0,
        longest_word: String::new(),
        lines: 0,
        non_blank_lines: 0,
        sentences: sentences(text),
        paragraphs: 0,
        longest_line: 0,
        reading_seconds: 0.0,
        speaking_seconds: 0.0,
    };

    for c in text.chars() {
        stats.code_points += 1;
        stats.utf16_units += c.len_utf16();
        let category = CATEGORIES.get(c);
        *if is_space(c) {
            &mut stats.whitespace
        } else if Group::Letter.contains(category) {
            &mut stats.letters
        } else if Group::Number.contains(category) {
            &mut stats.digits
        } else if Group::Punctuation.contains(category) {
            &mut stats.punctuation
        } else if Group::Symbol.contains(category) {
            &mut stats.symbols
        } else {
            &mut stats.other
        } += 1;
    }

    let mut unique = HashSet::new();
    let (mut total, mut longest) = (0, 0);
    for word in words(text) {
        let length = graphemes(word);
        stats.words += 1;
        total += length;
        if length > longest {
            longest = length;
            word.clone_into(&mut stats.longest_word);
        }
        unique.insert(lowercase(word));
    }
    stats.unique_words = unique.len();
    if stats.words > 0 {
        stats.average_word_length = total as f64 / stats.words as f64;
    }
    stats.reading_seconds = stats.words as f64 / READING_WORDS_PER_MINUTE * 60.0;
    stats.speaking_seconds = stats.words as f64 / SPEAKING_WORDS_PER_MINUTE * 60.0;

    // A paragraph is a run of lines that are not blank.
    let mut in_paragraph = false;
    for line in split_lines(text) {
        stats.lines += 1;
        stats.longest_line = stats.longest_line.max(graphemes(line));
        let blank = is_blank(line);
        if !blank {
            stats.non_blank_lines += 1;
            stats.paragraphs += usize::from(!in_paragraph);
        }
        in_paragraph = !blank;
    }
    // Nothing follows a final line ending, and empty text has no lines.
    if text.is_empty() || text.ends_with(['\n', '\r']) {
        stats.lines -= 1;
    }
    stats
}

fn graphemes(text: &str) -> usize {
    // The only ASCII characters that join are \r\n.
    if text.is_ascii() {
        return text.len() - text.matches("\r\n").count();
    }
    // The first boundary is the start of the text.
    GraphemeClusterSegmenter::new().segment_str(text).count().saturating_sub(1)
}

/// Words by the Unicode rules, with word lists for the languages that do not
/// put spaces between them. Punctuation is not a word.
fn words(text: &str) -> impl Iterator<Item = &str> {
    let mut start = 0;
    let boundaries = WordSegmenter::new_dictionary(Default::default());
    boundaries.segment_str(text).iter_with_word_type().filter_map(move |(end, kind)| {
        let word = &text[start..end];
        start = end;
        (kind.is_word_like() && !word.is_empty()).then_some(word)
    })
}

fn lowercase(word: &str) -> Cow<'_, str> {
    if word.bytes().all(|b| b.is_ascii() && !b.is_ascii_uppercase()) {
        Cow::Borrowed(word)
    } else {
        Cow::Owned(word.to_lowercase())
    }
}

/// A full stop after one of these does not end a sentence.
#[rustfmt::skip]
const ABBREVIATIONS: &[&str] = &[
    "dr", "mr", "mrs", "ms", "prof", "sr", "jr", "st", "mt", "rev", "hon",
    "inc", "ltd", "co", "corp", "dept", "est", "fig", "no", "vol", "pp",
    "approx", "appt", "apt", "ave", "blvd", "rd", "vs", "etc", "al",
    "jan", "feb", "mar", "apr", "jun", "jul", "aug", "sep", "sept", "oct", "nov", "dec",
    "mon", "tue", "wed", "thu", "fri", "sat", "sun",
    "e.g", "i.e", "a.m", "p.m", "u.s", "u.k",
];

fn sentences(text: &str) -> usize {
    let mut count = 0;
    let mut continues = false;
    let mut start = 0;
    for end in SentenceSegmenter::new(Default::default()).segment_str(text) {
        let sentence = &text[start..end];
        start = end;
        if is_blank(sentence) {
            continue;
        }
        count += usize::from(!continues);
        continues = ends_with_abbreviation(sentence);
    }
    count
}

fn ends_with_abbreviation(sentence: &str) -> bool {
    let Some(before) = sentence.trim_end_matches(is_space).strip_suffix('.') else { return false };
    let letters = |c: char| c == '.' || Group::Letter.contains(CATEGORIES.get(c));
    let word = &before[before.trim_end_matches(letters).len()..];
    let word = word.strip_suffix('.').unwrap_or(word).to_lowercase();
    // One letter is an initial, as in "J. R. R. Tolkien".
    word.chars().count() == 1 || ABBREVIATIONS.contains(&word.as_str())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrequencyOptions {
    /// How many words make a phrase. At least 1.
    pub size: usize,
    /// Leave out words such as "the" and "of".
    pub ignore_common: bool,
    /// Leave out words with fewer characters.
    pub min_length: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Phrase {
    pub text: String,
    pub count: usize,
    /// Out of all phrases that were counted, from 0 to 1.
    pub share: f64,
}

/// English only, and short on purpose: a longer list would hide real results.
#[rustfmt::skip]
const COMMON_WORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "nor", "so", "yet", "for",
    "of", "to", "in", "on", "at", "by", "from", "with", "about", "as",
    "into", "over", "after", "before", "between", "through", "during",
    "is", "are", "was", "were", "be", "been", "being", "am",
    "do", "does", "did", "have", "has", "had", "having",
    "will", "would", "shall", "should", "can", "could", "may", "might", "must",
    "i", "you", "he", "she", "it", "we", "they", "me", "him", "her", "us", "them",
    "my", "your", "his", "its", "our", "their", "this", "that", "these", "those",
    "not", "no", "if", "then", "than", "there", "here", "when", "where", "which",
    "who", "whom", "what", "why", "how", "all", "any", "both", "each", "few",
    "more", "most", "other", "some", "such", "only", "own", "same", "too", "very",
    "s", "t", "just", "now",
];

/// The most frequent words or phrases, ignoring case. Words that are left out
/// are gone before phrases form, so "speed of light" has the pair "speed light".
pub fn frequencies(text: &str, options: &FrequencyOptions) -> Vec<Phrase> {
    let common: HashSet<&str> = COMMON_WORDS.iter().copied().collect();
    let words: Vec<Cow<str>> = words(text)
        .map(lowercase)
        .filter(|word| {
            (options.min_length <= 1 || word.chars().count() >= options.min_length)
                && !(options.ignore_common && common.contains(&**word))
        })
        .collect();

    let mut counts: HashMap<&[Cow<str>], usize> = HashMap::new();
    let mut total = 0;
    for phrase in words.windows(options.size.max(1)) {
        *counts.entry(phrase).or_default() += 1;
        total += 1;
    }

    let mut phrases: Vec<_> = counts.into_iter().collect();
    // Only a tie at the cut needs the slower alphabetical comparison.
    if phrases.len() > options.limit && options.limit > 0 {
        let (_, cut, _) = phrases.select_nth_unstable_by(options.limit - 1, |a, b| b.1.cmp(&a.1));
        let least = cut.1;
        phrases.retain(|(_, count)| *count >= least);
    }
    let alphabetical = collator(false, true);
    let mut top: Vec<Phrase> = Vec::new();
    // Every phrase of a text can be tied, so most are compared only with the
    // last one of the list.
    for (words, count) in phrases {
        let phrase = Phrase { text: words.join(" "), count, share: count as f64 / total as f64 };
        let goes_after = |other: &Phrase| {
            let by_text = || alphabetical.compare(&other.text, &phrase.text);
            let by_code_point = || other.text.cmp(&phrase.text);
            (phrase.count.cmp(&other.count).then_with(by_text).then_with(by_code_point)).is_lt()
        };
        if top.len() >= options.limit {
            if top.last().is_none_or(goes_after) {
                continue;
            }
            top.pop();
        }
        top.insert(top.partition_point(goes_after), phrase);
    }
    top
}

/// Such as `1 min 30 sec`.
pub fn duration(seconds: f64) -> String {
    if seconds < 1.0 {
        return "< 1 sec".into();
    }
    let seconds = seconds.round() as u64;
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, s) => format!("{s} sec"),
        (0, m, 0) => format!("{m} min"),
        (0, m, s) => format!("{m} min {s} sec"),
        (h, m, _) => format!("{h} hr {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paragraphs(text: &str) -> usize {
        analyze(text).paragraphs
    }

    #[test]
    fn puts_each_code_point_in_one_class() {
        let s = analyze("Hi, 42! €");
        assert_eq!((s.letters, s.digits, s.punctuation), (2, 2, 2));
        assert_eq!((s.symbols, s.whitespace, s.other), (1, 2, 0));
        assert_eq!(analyze("héllo").letters, 5);
        assert_eq!(analyze("日本語").letters, 3);
        assert_eq!(analyze("Привет").letters, 6);
        let s = analyze("Hello, wörld! 123 € 日本 \n\t👍e\u{301}\u{0}");
        let classes = s.letters + s.digits + s.punctuation + s.symbols + s.whitespace + s.other;
        assert_eq!(classes, s.code_points);
        assert_eq!(s.other, 2);
    }

    #[test]
    fn counts_sentences() {
        assert_eq!(sentences("One. Two. Three."), 3);
        assert_eq!(sentences("Really? Yes! Fine."), 3);
        assert_eq!(sentences("no full stop here"), 1);
        assert_eq!(sentences(""), 0);
        assert_eq!(sentences("   \n  "), 0);
        assert_eq!(sentences("これは文です。もう一つ。"), 2);
    }

    #[test]
    fn an_abbreviation_does_not_end_a_sentence() {
        assert_eq!(sentences("Dr. Smith went home."), 1);
        assert_eq!(sentences("J. R. R. Tolkien wrote books."), 1);
        assert_eq!(sentences("We use Node.js etc. in production."), 1);
        assert_eq!(sentences("Acme Inc. shipped it."), 1);
        assert_eq!(sentences("Dr. Smith went home. He was tired."), 2);
    }

    #[test]
    fn counts_paragraphs() {
        assert_eq!(paragraphs("One line.\n\nTwo.\n\nThree."), 3);
        assert_eq!(paragraphs("line one\nline two\nline three"), 1);
        assert_eq!(paragraphs("only one\n\n\n"), 1);
        assert_eq!(paragraphs("one\r\n\r\ntwo"), 2);
        assert_eq!(paragraphs("one\r\ntwo"), 1);
        assert_eq!(paragraphs("one\n  \t\ntwo"), 2);
        assert_eq!(paragraphs(""), 0);
        assert_eq!(paragraphs("\n\n"), 0);
    }

    #[test]
    fn finds_words_in_any_language() {
        let list = |text| words(text).collect::<Vec<_>>();
        assert_eq!(list("Hello, world!"), ["Hello", "world"]);
        assert_eq!(list("well-known"), ["well", "known"]);
        assert_eq!(list("don't 3.14 a_b"), ["don't", "3.14", "a_b"]);
        assert_eq!(list("こんにちは世界"), ["こんにちは", "世界"]);
        assert_eq!(list("ทุกสองสัปดาห์"), ["ทุก", "สอง", "สัปดาห์"]);
        assert!(list("").is_empty());
        assert!(list(" ... ").is_empty());
    }

    #[test]
    fn counts_lines_without_a_phantom_last_one() {
        let count = |text| {
            let s = analyze(text);
            (s.lines, s.non_blank_lines)
        };
        assert_eq!(count(""), (0, 0));
        assert_eq!(count("a"), (1, 1));
        assert_eq!(count("a\n"), (1, 1));
        assert_eq!(count("a\r\n\r\nb\r\n"), (3, 2));
        assert_eq!(count("\n"), (1, 0));
    }

    #[test]
    fn counts_words_and_unique_words() {
        let s = analyze("The quick brown fox.\n\nIt jumped over the lazy dog. Twice!");
        assert_eq!((s.words, s.unique_words), (11, 10));
        assert_eq!((s.sentences, s.paragraphs), (3, 2));
        assert_eq!(analyze("hi there extraordinary ok").longest_word, "extraordinary");
        assert_eq!(analyze("ab cd ef").average_word_length, 2.0);
        assert_eq!(analyze("ab\nabcd\nabc").longest_line, 4);
    }

    #[test]
    fn reports_every_meaning_of_character() {
        let s = analyze("a👨‍👩‍👧‍👦");
        assert_eq!((s.characters, s.code_points, s.utf16_units, s.bytes), (2, 8, 12, 26));
        let s = analyze("a b\tc\nd");
        assert_eq!((s.characters, s.characters_without_spaces), (7, 4));
        // As in the web version, \r\n is one character.
        assert_eq!(analyze("a\r\nb").characters, 3);
        assert_eq!(analyze("é\r\nb").characters, 3);
    }

    #[test]
    fn estimates_the_time_to_read_it() {
        let s = analyze(&"word ".repeat(238));
        assert_eq!(s.words, 238);
        assert_eq!(s.reading_seconds.round(), 60.0);
        assert!(s.speaking_seconds > s.reading_seconds);
    }

    #[test]
    fn empty_text_is_all_zeros() {
        let s = analyze("");
        assert_eq!((s.characters, s.words, s.lines, s.sentences), (0, 0, 0, 0));
        assert_eq!((s.average_word_length, s.reading_seconds), (0.0, 0.0));
    }

    #[test]
    fn writes_durations() {
        assert_eq!(duration(0.0), "< 1 sec");
        assert_eq!(duration(45.0), "45 sec");
        assert_eq!(duration(60.0), "1 min");
        assert_eq!(duration(90.0), "1 min 30 sec");
        assert_eq!(duration(3660.0), "1 hr 1 min");
        assert_eq!(duration(3599.7), "1 hr 0 min");
    }

    const WORDS: FrequencyOptions =
        FrequencyOptions { size: 1, ignore_common: false, min_length: 1, limit: 20 };

    fn top(text: &str, options: FrequencyOptions) -> Vec<(String, usize)> {
        frequencies(text, &options).into_iter().map(|p| (p.text, p.count)).collect()
    }

    fn names(text: &str, options: FrequencyOptions) -> Vec<String> {
        frequencies(text, &options).into_iter().map(|p| p.text).collect()
    }

    #[test]
    fn ranks_words_by_count_then_alphabetically() {
        let expected = [("red".into(), 3), ("blue".into(), 2), ("green".into(), 1)];
        assert_eq!(top("red blue Red green RED blue", WORDS), expected);
        assert_eq!(names("zebra apple élan mango", WORDS), ["apple", "élan", "mango", "zebra"]);
        let two = FrequencyOptions { limit: 2, ..WORDS };
        assert_eq!(names("e d c b a", two), ["a", "b"]);
        assert_eq!(names("e e d c b a", two), ["e", "a"]);
        assert!(names("a", FrequencyOptions { limit: 0, ..WORDS }).is_empty());
    }

    #[test]
    fn shares_add_up_to_one() {
        let total: f64 = frequencies("a b c a b a", &WORDS).iter().map(|p| p.share).sum();
        assert!((total - 1.0).abs() < 1e-10);
    }

    #[test]
    fn leaves_out_common_and_short_words_when_asked() {
        let text = "the cat and the hat";
        assert_eq!(names(text, WORDS)[0], "the");
        let ignoring = FrequencyOptions { ignore_common: true, ..WORDS };
        assert_eq!(names(text, ignoring), ["cat", "hat"]);
        assert!(names("the and of", ignoring).is_empty());
        let longer = FrequencyOptions { min_length: 2, ..WORDS };
        assert_eq!(names("a bb ccc é", longer), ["bb", "ccc"]);
        assert!(names("   ", WORDS).is_empty());
        for kept in ["api", "key", "bug", "log", "run", "get", "set", "new"] {
            assert!(!COMMON_WORDS.contains(&kept));
        }
    }

    #[test]
    fn counts_phrases() {
        let pairs = FrequencyOptions { size: 2, ..WORDS };
        let triples = FrequencyOptions { size: 3, ..WORDS };
        assert_eq!(top("new york new york new jersey", pairs)[0], ("new york".into(), 2));
        assert_eq!(top("a b c a b c", triples)[0], ("a b c".into(), 2));
        assert!(names("one", triples).is_empty());
        let ignoring = FrequencyOptions { ignore_common: true, ..pairs };
        let found = names("speed of light and speed of sound", ignoring);
        assert_eq!(found, ["light speed", "speed light", "speed sound"]);
    }

    #[test]
    fn a_limit_gives_the_start_of_the_full_list() {
        let text = "b a d c b É e É z y x é w a";
        for size in 1..=3 {
            let all = frequencies(text, &FrequencyOptions { size, limit: 1000, ..WORDS });
            for limit in 0..=all.len() + 1 {
                let some = frequencies(text, &FrequencyOptions { size, limit, ..WORDS });
                assert_eq!(some, all[..limit.min(all.len())], "{size} {limit}");
            }
        }
    }
}
