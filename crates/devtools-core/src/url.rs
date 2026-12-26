//! URL encoder and decoder.

use std::ops::Range;

use crate::{ErrorKind, Position, ToolError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    /// One value, like `encodeURIComponent`: every reserved character is escaped.
    Component,
    /// A whole URL, like `encodeURI`: `: / ? # & =` and the like stay as they are.
    FullUrl,
    /// `application/x-www-form-urlencoded`, like `URLSearchParams`: a space is `+`.
    Form,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub text: String,
    /// The text is right, but something about the input deserves a look.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub error: ToolError,
    /// The decoded bytes, when the only problem is that they are not UTF-8.
    pub bytes: Option<Vec<u8>>,
}

pub fn encode(input: &str, variant: Variant) -> Output {
    let mut text = String::with_capacity(input.len() + input.len() / 4);
    for byte in input.bytes() {
        if stays(byte, variant) {
            text.push(byte.into());
        } else if byte == b' ' && variant == Variant::Form {
            text.push('+');
        } else {
            text.push('%');
            for digit in [byte >> 4, byte & 15] {
                text.push(HEX[usize::from(digit)].into());
            }
        }
    }
    let mut warnings = Vec::new();
    let escapes = (0..input.len()).filter(|&at| escape_at(input.as_bytes(), at).is_some()).count();
    if escapes > 0 {
        warnings.push(format!(
            "The input already contains {}, so encoding it again turns %20 into %2520. \
             If it is already encoded, switch to Decode.",
            count(escapes, "percent-escape")
        ));
    }
    Output { text, warnings }
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// The characters that are URL syntax, which `encodeURI` and `decodeURI` leave be.
fn is_reserved(byte: u8) -> bool {
    b";,/?:@&=+$#".contains(&byte)
}

fn stays(byte: u8, variant: Variant) -> bool {
    byte.is_ascii_alphanumeric()
        || b"-_.*".contains(&byte)
        || (variant != Variant::Form && b"!~'()".contains(&byte))
        || (variant == Variant::FullUrl && is_reserved(byte))
}

fn escape_at(bytes: &[u8], at: usize) -> Option<u8> {
    let [b'%', high, low] = bytes.get(at..at + 3)? else { return None };
    let digit = |byte: u8| char::from(byte).to_digit(16);
    u8::try_from(digit(*high)? * 16 + digit(*low)?).ok()
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

pub fn decode(input: &str, variant: Variant, skip_malformed: bool) -> Result<Output, Failure> {
    let mut text = String::with_capacity(input.len());
    let mut skipped = 0;
    let mut first_skipped = None;
    // Only the first problem is located, because locating one takes a pass over
    // the text, and there can be thousands.
    let mut bad = |text: &mut String, problem: Problem, kept: &str| {
        if !skip_malformed {
            return Err(problem.fail(input, variant));
        }
        skipped += 1;
        first_skipped.get_or_insert(problem);
        text.push_str(kept);
        Ok(())
    };

    let mut at = 0;
    while let Some(found) = input[at..].find('%') {
        push_literal(&mut text, &input[at..at + found], variant);
        at += found;
        let run = Run::at(input, at, variant);
        if run.bytes.is_empty() {
            // Keep only the %. What follows is ordinary text, which may hold a
            // + or the start of a good escape.
            bad(&mut text, Problem::escape(input, at), "%")?;
            at += 1;
            continue;
        }
        let mut done = 0;
        while done < run.bytes.len() {
            let rest = &run.bytes[done..];
            let (valid, problem) = match str::from_utf8(rest) {
                Ok(valid) => (valid, None),
                Err(error) => {
                    let valid = str::from_utf8(&rest[..error.valid_up_to()]).unwrap_or_default();
                    (valid, Some(error.error_len()))
                }
            };
            text.push_str(valid);
            done += valid.len();
            if let Some(length) = problem {
                let end = length.map_or(run.bytes.len(), |length| done + length);
                let range = run.starts[done]..run.starts[end - 1] + 3;
                let kept = &input[range.clone()];
                bad(&mut text, Problem { range, cut_short: length.is_none(), utf8: true }, kept)?;
                done = end;
            }
        }
        at = run.end;
    }
    push_literal(&mut text, &input[at..], variant);

    let mut warnings = Vec::new();
    warnings.extend(double_encoding(input));
    if let Some(first) = first_skipped {
        warnings.push(format!(
            "Left {} as written. The first: {}.",
            count(skipped, "malformed sequence"),
            first.error(input)
        ));
    }
    if variant != Variant::Form && input.contains('+') {
        warnings.push(
            "“+” was kept as “+”. In a query string or form body it means a space; \
             choose Form for that."
                .into(),
        );
    }
    Ok(Output { text, warnings })
}

fn push_literal(text: &mut String, literal: &str, variant: Variant) {
    if variant == Variant::Form {
        text.extend(literal.chars().map(|c| if c == '+' { ' ' } else { c }));
    } else {
        text.push_str(literal);
    }
}

/// Well-formed escapes in a row, as the bytes they stand for. Characters often
/// span several escapes, so they can only be decoded together.
struct Run {
    bytes: Vec<u8>,
    /// Where in the input each byte was written.
    starts: Vec<usize>,
    end: usize,
}

impl Run {
    fn at(input: &str, start: usize, variant: Variant) -> Self {
        let mut run = Self { bytes: Vec::new(), starts: Vec::new(), end: start };
        while let Some(byte) = escape_at(input.as_bytes(), run.end) {
            let keep = variant == Variant::FullUrl && is_reserved(byte);
            let written = &input.as_bytes()[run.end..run.end + 3];
            let decoded = [byte];
            for &byte in if keep { written } else { &decoded[..] } {
                run.bytes.push(byte);
                run.starts.push(run.end);
            }
            run.end += 3;
        }
        run
    }
}

/// A sequence that cannot be decoded.
struct Problem {
    range: Range<usize>,
    /// Well-formed escapes that are not UTF-8, rather than a broken escape.
    utf8: bool,
    cut_short: bool,
}

impl Problem {
    /// The `%` and up to two characters after it, but not the next escape.
    fn escape(input: &str, at: usize) -> Self {
        let tail = input[at + 1..].char_indices().take(2).take_while(|(_, c)| *c != '%');
        let length = tail.last().map_or(0, |(offset, c)| offset + c.len_utf8());
        Self { range: at..at + 1 + length, utf8: false, cut_short: false }
    }

    fn error(&self, input: &str) -> ToolError {
        let sequence = &input[self.range.clone()];
        let (kind, problem, hint) = match self {
            Self { utf8: false, .. } => (
                ErrorKind::Invalid,
                "is not a valid escape",
                "% must be followed by two hex digits. A plain % is written %25.",
            ),
            Self { cut_short: true, .. } => (
                ErrorKind::NotUtf8,
                "is an incomplete UTF-8 character",
                "The text may have been cut off, or encoded as Latin-1 or another older encoding.",
            ),
            _ => (
                ErrorKind::NotUtf8,
                "is not UTF-8",
                "The text may have been encoded as Latin-1 or another older encoding.",
            ),
        };
        ToolError::new(kind, format!("“{sequence}” {problem}"))
            .hint(hint)
            .at(Position::at(input, self.range.start))
    }

    fn fail(&self, input: &str, variant: Variant) -> Failure {
        let bytes = if self.utf8 { raw_bytes(input, variant) } else { None };
        Failure { error: self.error(input), bytes }
    }
}

/// Everything decoded, text or not. `None` if an escape is broken.
fn raw_bytes(input: &str, variant: Variant) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(input.len());
    let mut at = 0;
    while let Some(&byte) = input.as_bytes().get(at) {
        if byte == b'%' {
            let run = Run::at(input, at, variant);
            if run.bytes.is_empty() {
                return None;
            }
            bytes.extend(&run.bytes);
            at = run.end;
        } else {
            bytes.push(if byte == b'+' && variant == Variant::Form { b' ' } else { byte });
            at += 1;
        }
    }
    Some(bytes)
}

/// `%2520` is `%20` encoded once more. A literal `%` before two hex digits is
/// the only other way to get it, and that is rare.
fn double_encoding(input: &str) -> Option<String> {
    let is_double = |at: &usize| {
        let escape = [b"%", input.as_bytes().get(at + 3..at + 5).unwrap_or_default()].concat();
        escape_at(&escape, 0).is_some()
    };
    let mut found = input.match_indices("%25").map(|(at, _)| at).filter(is_double);
    let first = found.next()?;
    let sample = &input[first..first + 5];
    let more = match found.count() {
        0 => String::new(),
        n => format!(" ({} such sequences)", n + 1),
    };
    Some(format!(
        "Looks double-encoded: “{sample}” decodes to “%{}”, which is still encoded{more}. \
         Swap and decode again.",
        &sample[3..]
    ))
}

#[cfg(test)]
mod tests {
    use super::Variant::{Component, Form, FullUrl};
    use super::*;

    fn enc(input: &str, variant: Variant) -> String {
        encode(input, variant).text
    }

    fn dec(input: &str, variant: Variant) -> String {
        decode(input, variant, false).unwrap().text
    }

    fn skip(input: &str, variant: Variant) -> Output {
        decode(input, variant, true).unwrap()
    }

    #[test]
    fn encodes_a_component_like_encode_uri_component() {
        assert_eq!(enc("a b&c=d/é?#", Component), "a%20b%26c%3Dd%2F%C3%A9%3F%23");
        assert_eq!(enc("AZaz09-_.!~*'()", Component), "AZaz09-_.!~*'()");
        assert_eq!(
            enc("\"%<>[]\\^`{|}\n\0\x7f", Component),
            "%22%25%3C%3E%5B%5D%5C%5E%60%7B%7C%7D%0A%00%7F"
        );
    }

    #[test]
    fn encodes_a_full_url_like_encode_uri() {
        assert_eq!(
            enc("https://x.dev/a b?q=1&r=é#top", FullUrl),
            "https://x.dev/a%20b?q=1&r=%C3%A9#top"
        );
        assert_eq!(enc(";,/?:@&=+$#-_.!~*'()", FullUrl), ";,/?:@&=+$#-_.!~*'()");
        assert_eq!(enc("[%]", FullUrl), "%5B%25%5D");
    }

    #[test]
    fn encodes_form_data_like_url_search_params() {
        assert_eq!(enc("a b+c!'()~*-._", Form), "a+b%2Bc%21%27%28%29%7E*-._");
    }

    #[test]
    fn encodes_emoji_as_utf8() {
        assert_eq!(enc("🎉", Component), "%F0%9F%8E%89");
        assert_eq!(enc("👨‍👩‍👧", Form), "%F0%9F%91%A8%E2%80%8D%F0%9F%91%A9%E2%80%8D%F0%9F%91%A7");
    }

    #[test]
    fn round_trips_in_every_variant() {
        let ascii: String = (0u8..128).map(char::from).collect();
        for text in [ascii.as_str(), "é 日本 😀 + % %41 a=b&c", "", "\r\n\t"] {
            for variant in [Component, FullUrl, Form] {
                assert_eq!(dec(&enc(text, variant), variant), text, "{variant:?}");
            }
        }
    }

    #[test]
    fn decodes_mixed_case_and_leaves_other_text_alone() {
        assert_eq!(dec("%c3%a9t%C3%A9", Component), "été");
        assert_eq!(dec("déjà%20vu", Component), "déjà vu");
        assert_eq!(dec("plain-text_123", Component), "plain-text_123");
        assert_eq!(dec("", Component), "");
    }

    #[test]
    fn a_full_url_keeps_its_reserved_escapes_as_written() {
        assert_eq!(dec("a%2Fb%2fc%20d", FullUrl), "a%2Fb%2fc d");
        let reserved = "%3B%2C%2F%3F%3A%40%26%3D%2B%24%23";
        assert_eq!(dec(reserved, FullUrl), reserved);
        // decodeURI turns %25 into a plain %, and so do we.
        assert_eq!(dec("%25%C3%A9%2F%C3%A9", FullUrl), "%é%2Fé");
    }

    #[test]
    fn a_plus_is_a_space_only_in_form_data() {
        assert_eq!(dec("a+b%2Bc", Component), "a+b+c");
        assert_eq!(dec("a+b%2Bc", Form), "a b+c");
        assert_eq!(dec("++", Form), "  ");
    }

    #[test]
    fn reports_the_first_bad_sequence_and_where_it_is() {
        for (input, column, sequence, problem) in [
            ("%", 1, "%", "escape"),
            ("abc%", 4, "%", "escape"),
            ("%G1", 1, "%G1", "escape"),
            ("ok%4", 3, "%4", "escape"),
            ("%4%41", 1, "%4", "escape"),
            ("é%é1x", 2, "%é1", "escape"),
            ("a%20%ZZ%FF", 5, "%ZZ", "escape"),
            ("x%E2%82", 2, "%E2%82", "incomplete"),
            ("%E2%82x", 1, "%E2%82", "incomplete"),
            ("%F0%9F%98", 1, "%F0%9F%98", "incomplete"),
            ("%FF", 1, "%FF", "not UTF-8"),
            ("%80", 1, "%80", "not UTF-8"),
            ("%C0%80", 1, "%C0", "not UTF-8"),
            ("%E2%28%A1", 1, "%E2", "not UTF-8"),
            ("%ED%A0%80", 1, "%ED", "not UTF-8"),
            ("%F4%90%80%80", 1, "%F4", "not UTF-8"),
            ("%41%42%E2%82%41", 7, "%E2%82", "not UTF-8"),
        ] {
            let error = decode(input, Component, false).unwrap_err().error;
            let position = error.position.unwrap();
            assert_eq!((position.line, position.column), (1, column), "{input}");
            assert!(error.message.contains(&format!("“{sequence}”")), "{input}: {error}");
            assert!(error.message.contains(problem), "{input}: {error}");
            let kind = if problem == "escape" { ErrorKind::Invalid } else { ErrorKind::NotUtf8 };
            assert_eq!(error.kind, kind, "{input}");
        }
        let error = decode("one\r\ntwo%", Component, false).unwrap_err().error;
        assert!(error.to_string().ends_with("at line 2, column 4"), "{error}");
    }

    #[test]
    fn hands_back_bytes_that_are_not_text() {
        let bytes = |input, variant| decode(input, variant, false).unwrap_err().bytes;
        assert_eq!(bytes("caf%E9", Component).unwrap(), b"caf\xe9");
        assert_eq!(bytes("a+%FF%2B", Form).unwrap(), b"a \xff+");
        assert_eq!(bytes("a+%FF%2F", FullUrl).unwrap(), b"a+\xff%2F");
        // Nobody can say what a broken escape stands for.
        assert_eq!(bytes("%FF%G1", Component), None);
        assert_eq!(bytes("%G1", Component), None);
    }

    #[test]
    fn skipping_leaves_bad_sequences_as_written() {
        let output = skip("%41%E2%82%20%G1%FF😀%F0%9F%98%80", Component);
        assert_eq!(output.text, "A%E2%82 %G1%FF😀😀");
        let [warning] = &output.warnings[..] else { panic!("{:?}", output.warnings) };
        assert!(warning.contains("3 malformed sequences"), "{warning}");
        assert!(warning.contains("“%E2%82”") && warning.contains("column 4"), "{warning}");
        // Only the % is kept, so what follows is still decoded.
        assert_eq!(skip("%%41", Component).text, "%A");
        assert_eq!(skip("%+1", Form).text, "% 1");
        assert!(skip("%FF", Component).warnings[0].contains("1 malformed sequence "));
        assert!(skip("a%20b", Component).warnings.is_empty());
    }

    #[test]
    fn decodes_a_large_input_in_one_pass() {
        assert_eq!(dec(&"%E2%82%AC".repeat(100_000), Component), "€".repeat(100_000));
        let bad = "%FF".repeat(100_000);
        let output = skip(&bad, Component);
        assert_eq!(output.text, bad);
        assert!(output.warnings[0].contains("100000 malformed"), "{:?}", output.warnings);
    }

    #[test]
    fn warns_about_double_encoding() {
        let twice = enc(&enc("a b/c", Component), Component);
        assert_eq!(twice, "a%2520b%252Fc");
        let output = decode(&twice, Component, false).unwrap();
        assert_eq!(output.text, "a%20b%2Fc");
        let [warning] = &output.warnings[..] else { panic!("{:?}", output.warnings) };
        for part in ["double-encoded", "“%2520”", "“%20”", "2 such sequences"] {
            assert!(warning.contains(part), "{warning}");
        }
        for clean in ["a%20b", "100%25 sure", "%25zz"] {
            assert!(decode(clean, Component, false).unwrap().warnings.is_empty(), "{clean}");
        }
    }

    #[test]
    fn warns_before_encoding_what_is_already_encoded() {
        let output = encode("a%20b%2fc%zz%", Component);
        assert!(output.text.starts_with("a%2520b"));
        assert!(output.warnings[0].contains("2 percent-escapes"), "{:?}", output.warnings);
        assert!(encode("a%20b", Form).warnings[0].contains("1 percent-escape,"));
        assert!(encode("hello world 100%", Component).warnings.is_empty());
    }

    #[test]
    fn points_out_a_plus_that_was_kept() {
        let warnings = |variant| decode("a+b", variant, false).unwrap().warnings;
        assert!(warnings(Component)[0].contains("Form"));
        assert_eq!(warnings(FullUrl).len(), 1);
        assert!(warnings(Form).is_empty());
    }
}
