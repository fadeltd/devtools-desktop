//! Base64 encoder and decoder.

use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig, general_purpose};

use crate::{ErrorKind, Position, ToolError};

/// `decode` checks and strips padding itself, and like browsers it ignores
/// leftover bits in the last character.
const LENIENT: GeneralPurposeConfig = GeneralPurposeConfig::new()
    .with_decode_padding_mode(DecodePaddingMode::Indifferent)
    .with_decode_allow_trailing_bits(true);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodeOptions {
    /// Use `-` and `_` instead of `+` and `/`.
    pub url_safe: bool,
    /// End with `=` up to a multiple of four characters.
    pub padding: bool,
}

/// Bytes that turned out not to be UTF-8, handed back so they can be saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotText {
    pub bytes: Vec<u8>,
    pub error: ToolError,
}

pub fn encode(bytes: &[u8], options: &EncodeOptions) -> String {
    match (options.url_safe, options.padding) {
        (false, true) => general_purpose::STANDARD.encode(bytes),
        (false, false) => general_purpose::STANDARD_NO_PAD.encode(bytes),
        (true, true) => general_purpose::URL_SAFE.encode(bytes),
        (true, false) => general_purpose::URL_SAFE_NO_PAD.encode(bytes),
    }
}

/// Decode either alphabet, padded or not, ignoring whitespace.
pub fn decode(input: &str) -> Result<Vec<u8>, ToolError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let invalid = |message: String, offset: usize| {
        ToolError::new(ErrorKind::Invalid, message).at(Position::at(input, offset))
    };
    let mut data = Vec::with_capacity(input.len());
    let mut padding = 0;
    // The first character that belongs to only one of the two alphabets.
    let mut alphabet_mark = None;
    for (offset, c) in input.char_indices() {
        if c.is_whitespace() {
            continue;
        }
        if c == '=' && padding < 2 && !data.is_empty() {
            padding += 1;
            continue;
        }
        if padding > 0 || c == '=' {
            return Err(invalid("Unexpected padding or text after it".into(), offset)
                .hint("= may only appear once or twice, at the very end. Decode joined values one at a time."));
        }
        match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' => {}
            '+' | '/' | '-' | '_' => {
                let url_safe = matches!(c, '-' | '_');
                if *alphabet_mark.get_or_insert(url_safe) != url_safe {
                    return Err(invalid(format!("Unexpected character {c}"), offset).hint(
                        "This mixes standard Base64 (+ and /) with the URL-safe kind (- and _).",
                    ));
                }
            }
            _ => return Err(invalid(format!("Unexpected character {c:?}"), offset)),
        }
        data.push(c as u8);
    }
    if data.is_empty() {
        return Err(ToolError::new(ErrorKind::Empty, "Nothing to decode"));
    }
    if data.len() % 4 == 1 {
        return Err(invalid("The Base64 ends too early".into(), input.trim_end().len())
            .hint("One leftover character cannot hold a byte, so something was cut off."));
    }
    let alphabet =
        if alphabet_mark == Some(true) { &alphabet::URL_SAFE } else { &alphabet::STANDARD };
    GeneralPurpose::new(alphabet, LENIENT)
        .decode(&data)
        .map_err(|e| ToolError::new(ErrorKind::Invalid, e.to_string()))
}

/// Read bytes as text, without ever substituting replacement characters.
pub fn utf8(bytes: Vec<u8>) -> Result<String, NotText> {
    String::from_utf8(bytes).map_err(|e| {
        let position = e.utf8_error().valid_up_to() + 1;
        let bytes = e.into_bytes();
        let message = format!(
            "These {} bytes are not UTF-8 text (byte {position} is 0x{:02x})",
            bytes.len(),
            bytes[position - 1]
        );
        NotText { bytes, error: ToolError::new(ErrorKind::NotUtf8, message) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STANDARD: EncodeOptions = EncodeOptions { url_safe: false, padding: true };
    const URL: EncodeOptions = EncodeOptions { url_safe: true, padding: false };

    fn error_at(input: &str) -> (usize, usize) {
        let error = decode(input).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Invalid);
        let p = error.position.unwrap();
        (p.line, p.column)
    }

    #[test]
    fn matches_the_rfc_4648_vectors() {
        for (plain, encoded) in [
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(encode(plain.as_bytes(), &STANDARD), encoded);
            assert_eq!(decode(encoded).unwrap(), plain.as_bytes());
        }
        assert_eq!(encode(b"", &STANDARD), "");
    }

    #[test]
    fn round_trips_non_ascii_text() {
        let text = "é😀日本";
        let encoded = encode(text.as_bytes(), &STANDARD);
        assert_eq!(encoded, "w6nwn5iA5pel5pys");
        assert_eq!(utf8(decode(&encoded).unwrap()).unwrap(), text);
    }

    #[test]
    fn supports_the_url_safe_alphabet_with_and_without_padding() {
        let bytes = [0xfb, 0xff, 0xfe, 0xff];
        assert_eq!(encode(&bytes, &STANDARD), "+//+/w==");
        assert_eq!(encode(&bytes, &URL), "-__-_w");
        assert_eq!(encode(&bytes, &EncodeOptions { url_safe: true, padding: true }), "-__-_w==");
        for input in ["+//+/w==", "+//+/w", "-__-_w", "-__-_w=="] {
            assert_eq!(decode(input).unwrap(), bytes, "{input}");
        }
    }

    #[test]
    fn ignores_line_wrapping_and_a_byte_order_mark() {
        assert_eq!(decode("\u{feff}Zm9v\r\n  YmFy\n").unwrap(), b"foobar");
    }

    #[test]
    fn empty_input_is_not_a_syntax_error() {
        assert_eq!(decode(" \n").unwrap_err().kind, ErrorKind::Empty);
    }

    #[test]
    fn reports_a_bad_character_where_it_was_pasted() {
        assert_eq!(error_at("Zm9v\r\nab$d"), (2, 3));
        assert_eq!(error_at("Zm9vé"), (1, 5));
        assert_eq!(error_at("\u{feff}Zm9v$"), (1, 5));
        assert!(decode("ab$d").unwrap_err().message.contains('$'));
    }

    #[test]
    fn rejects_mixing_the_two_alphabets() {
        assert_eq!(error_at("ab+d-f=="), (1, 5));
        assert_eq!(error_at("ab-d+f=="), (1, 5));
    }

    #[test]
    fn rejects_text_after_the_padding() {
        assert_eq!(error_at("Zg==Zg=="), (1, 5));
        assert_eq!(error_at("Zm9v==="), (1, 7));
    }

    #[test]
    fn rejects_a_truncated_group() {
        assert_eq!(error_at("Zm9vY"), (1, 6));
        assert_eq!(error_at("="), (1, 1));
    }

    #[test]
    fn accepts_leftover_bits_like_browsers_do() {
        assert_eq!(decode("Zh==").unwrap(), b"f");
    }

    #[test]
    fn hands_back_bytes_that_are_not_text() {
        let result = utf8(vec![b'o', b'k', 0xff, 0xfe]).unwrap_err();
        assert_eq!(result.bytes, [b'o', b'k', 0xff, 0xfe]);
        assert_eq!(result.error.kind, ErrorKind::NotUtf8);
        assert!(result.error.message.contains("byte 3"), "{}", result.error.message);
    }

    #[test]
    fn round_trips_every_byte_at_every_length() {
        let all: Vec<u8> = (0..=255).collect();
        for length in 0..all.len() {
            for options in [STANDARD, URL] {
                let encoded = encode(&all[..length], &options);
                assert_eq!(decode(&encoded).unwrap_or_default(), all[..length]);
            }
        }
    }
}
