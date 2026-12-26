//! Hashes and HMAC signatures.

use hmac::{Hmac, KeyInit, Mac};
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest as _, Sha256, Sha384, Sha512};

use crate::{ErrorKind, Position, ToolError, base64};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    Md5,
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Algorithm {
    pub fn name(self) -> &'static str {
        match self {
            Self::Md5 => "MD5",
            Self::Sha1 => "SHA-1",
            Self::Sha256 => "SHA-256",
            Self::Sha384 => "SHA-384",
            Self::Sha512 => "SHA-512",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digest {
    pub algorithm: Algorithm,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEncoding {
    Text,
    Hex,
    Base64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Hex,
    UpperHex,
    Base64,
    /// With `-` and `_`, and without padding.
    Base64Url,
}

/// What would surprise someone comparing the hash of this text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Notes {
    /// How many `\r\n` line breaks there are.
    pub crlf: usize,
    /// Line breaks at the very end. `echo` adds one and `printf` does not, which
    /// is the usual reason a hash does not match.
    pub trailing_newlines: usize,
}

/// Hash the exact bytes with every algorithm, in the order of [`Algorithm`].
pub fn digests(data: &[u8]) -> Vec<Digest> {
    vec![
        Digest { algorithm: Algorithm::Md5, bytes: Md5::digest(data).to_vec() },
        Digest { algorithm: Algorithm::Sha1, bytes: Sha1::digest(data).to_vec() },
        Digest { algorithm: Algorithm::Sha256, bytes: Sha256::digest(data).to_vec() },
        Digest { algorithm: Algorithm::Sha384, bytes: Sha384::digest(data).to_vec() },
        Digest { algorithm: Algorithm::Sha512, bytes: Sha512::digest(data).to_vec() },
    ]
}

/// Sign the exact bytes with every algorithm, in the order of [`Algorithm`].
pub fn hmacs(key: &[u8], data: &[u8]) -> Vec<Digest> {
    macro_rules! sign {
        ($hash:ty) => {
            Hmac::<$hash>::new_from_slice(key)
                .expect("HMAC takes a key of any length")
                .chain_update(data)
                .finalize()
                .into_bytes()
                .to_vec()
        };
    }
    vec![
        Digest { algorithm: Algorithm::Md5, bytes: sign!(Md5) },
        Digest { algorithm: Algorithm::Sha1, bytes: sign!(Sha1) },
        Digest { algorithm: Algorithm::Sha256, bytes: sign!(Sha256) },
        Digest { algorithm: Algorithm::Sha384, bytes: sign!(Sha384) },
        Digest { algorithm: Algorithm::Sha512, bytes: sign!(Sha512) },
    ]
}

/// The bytes of an HMAC key. Text is used exactly as it is: most webhook
/// secrets are signed with as written, prefix included.
pub fn parse_key(key: &str, encoding: KeyEncoding) -> Result<Vec<u8>, ToolError> {
    match encoding {
        KeyEncoding::Text => Ok(key.as_bytes().to_vec()),
        KeyEncoding::Hex => parse_hex(key),
        KeyEncoding::Base64 => match base64::decode(key) {
            Err(error) if error.kind == ErrorKind::Empty => Ok(Vec::new()),
            result => result,
        },
    }
}

/// Hex in either case, with an optional `0x` and any whitespace.
fn parse_hex(input: &str) -> Result<Vec<u8>, ToolError> {
    let start = input.len() - input.trim_start().len();
    let prefixed = input[start..].starts_with("0x") || input[start..].starts_with("0X");
    let start = if prefixed { start + 2 } else { start };
    let mut digits = Vec::with_capacity(input.len());
    for (offset, c) in input[start..].char_indices().filter(|(_, c)| !c.is_whitespace()) {
        let digit = c.to_digit(16).and_then(|digit| u8::try_from(digit).ok()).ok_or_else(|| {
            ToolError::new(ErrorKind::Invalid, format!("{c:?} is not a hex digit"))
                .at(Position::at(input, start + offset))
        })?;
        digits.push(digit);
    }
    if digits.len() % 2 == 1 {
        let message = format!("There is an odd number of hex digits ({})", digits.len());
        return Err(ToolError::new(ErrorKind::Invalid, message).hint("Every byte needs two."));
    }
    Ok(digits.chunks(2).map(|pair| pair[0] << 4 | pair[1]).collect())
}

pub fn format(bytes: &[u8], format: Format) -> String {
    let base64 =
        |url_safe| base64::encode(bytes, &base64::EncodeOptions { url_safe, padding: !url_safe });
    match format {
        Format::Hex => bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
        Format::UpperHex => bytes.iter().map(|byte| format!("{byte:02X}")).collect(),
        Format::Base64 => base64(false),
        Format::Base64Url => base64(true),
    }
}

/// Which of the digests a pasted one is. It may be hex or Base64, carry a label
/// such as `sha256=` or `sha256-`, or be a line of `sha256sum` output.
pub fn find(expected: &str, digests: &[Digest]) -> Result<Option<Algorithm>, ToolError> {
    let is_hex = |text: &str| text.bytes().all(|b| b.is_ascii_hexdigit());
    let is_digest =
        |text: &str| is_hex(text) && digests.iter().any(|d| d.bytes.len() * 2 == text.len());

    let expected = without_label(expected.trim());
    let first_word = expected.split_whitespace().next().unwrap_or_default();
    let compact: String = if is_digest(first_word) {
        first_word.into()
    } else {
        expected.split_whitespace().collect()
    };
    if compact.is_empty() {
        return Err(ToolError::new(ErrorKind::Empty, "There is no hash to compare"));
    }
    // A Base64 digest of only hex digits is too unlikely to matter.
    let bytes = if compact.len() % 2 == 0 && is_hex(&compact) {
        parse_hex(&compact)
    } else {
        base64::decode(&compact)
    };
    let bytes = bytes.map_err(|_| {
        ToolError::new(ErrorKind::Invalid, "This is not a hash: it is neither hex nor Base64")
    })?;
    Ok(digests.iter().find(|digest| digest.bytes == bytes).map(|digest| digest.algorithm))
}

/// Drop `sha256=` as GitHub writes it, `v1=` as Stripe does, `sha256:` as
/// Docker does or `sha384-` from a web page's integrity attribute.
fn without_label(text: &str) -> &str {
    let Some((label, rest)) = text.split_once(['=', ':', '-']) else { return text };
    let label = label.to_ascii_lowercase();
    // `sha-256` has the separator in its own name.
    if label == "sha" {
        return rest.split_once(['=', ':', '-']).map_or(text, |(_, rest)| rest);
    }
    let known = ["md5", "sha1", "sha256", "sha384", "sha512"].contains(&label.as_str())
        || matches!(label.as_bytes(), [b'v', digit] if digit.is_ascii_digit());
    if known { rest } else { text }
}

pub fn inspect(text: &str) -> Notes {
    let mut trailing_newlines = 0;
    let mut rest = text;
    while rest.ends_with('\n') {
        rest = without_final_newline(rest);
        trailing_newlines += 1;
    }
    Notes { crlf: text.matches("\r\n").count(), trailing_newlines }
}

/// The text without the one line break that `echo` adds.
pub fn without_final_newline(text: &str) -> &str {
    text.strip_suffix("\r\n").or_else(|| text.strip_suffix('\n')).unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(digests: &[Digest]) -> Vec<String> {
        digests.iter().map(|digest| format(&digest.bytes, Format::Hex)).collect()
    }

    const ABC: [&str; 5] = [
        "900150983cd24fb0d6963f7d28e17f72",
        "a9993e364706816aba3e25717850c26c9cd0d89d",
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7",
        "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
    ];

    #[test]
    fn matches_the_fips_180_vectors() {
        assert_eq!(hex(&digests(b"abc")), ABC);
        let empty = [
            "d41d8cd98f00b204e9800998ecf8427e",
            "da39a3ee5e6b4b0d3255bfef95601890afd80709",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b",
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e",
        ];
        assert_eq!(hex(&digests(b"")), empty);
        let long = hex(&digests(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"));
        assert_eq!(
            long[1..],
            [
                "84983e441c3bd26ebaae4aa1f95129e5e54670f1",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
                "3391fdddfc8dc7393707a65b1b4709397cf8b1d162af05abfe8f450de5f36bc6b0455a8520bc4e6f5fe95b1fe3c8452b",
                "204a8fc6dda82f0a0ced7beb8e08a41657c16ef468b228a8279be331a703c33596fd15c13b1b07f9aa1d3bea57789ca031ad85c7a71dd70354ec631238ca3445",
            ]
        );
    }

    #[test]
    fn matches_the_rfc_1321_vectors() {
        for (input, expected) in [
            ("a", "0cc175b9c0f1b6a831c399e269772661"),
            ("message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
            ("abcdefghijklmnopqrstuvwxyz", "c3fcd3d76192e4007dfb496cca67e13b"),
        ] {
            assert_eq!(hex(&digests(input.as_bytes()))[0], expected);
        }
    }

    #[test]
    fn names_the_algorithms_in_order() {
        let names: Vec<_> = digests(b"").iter().map(|digest| digest.algorithm.name()).collect();
        assert_eq!(names, ["MD5", "SHA-1", "SHA-256", "SHA-384", "SHA-512"]);
        let names: Vec<_> = hmacs(b"", b"").iter().map(|digest| digest.algorithm.name()).collect();
        assert_eq!(names, ["MD5", "SHA-1", "SHA-256", "SHA-384", "SHA-512"]);
    }

    #[test]
    fn never_trims_the_input() {
        // `echo abc | shasum -a 256` hashes "abc\n".
        assert_eq!(
            hex(&digests(b"abc\n"))[2],
            "edeaaff3f1774ad2888673770c6d64097e391bc362d7d6fb34982ddf0efd18cb"
        );
        assert_ne!(digests(b"abc\r\n"), digests(b"abc\n"));
    }

    /// RFC 4231, without case 5, whose output is cut to 128 bits.
    #[test]
    fn matches_the_rfc_4231_vectors() {
        let counting: Vec<u8> = (1..=25).collect();
        let large = [0xaa; 131];
        let cases: [(&[u8], &[u8], [&str; 3]); 6] = [
            (&[0x0b; 20], b"Hi There", [
                "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
                "afd03944d84895626b0825f4ab46907f15f9dadbe4101ec682aa034c7cebc59cfaea9ea9076ede7f4af152e8b2fa9cb6",
                "87aa7cdea5ef619d4ff0b4241a1d6cb02379f4e2ce4ec2787ad0b30545e17cdedaa833b7d6b8a702038b274eaea3f4e4be9d914eeb61f1702e696c203a126854",
            ]),
            (b"Jefe", b"what do ya want for nothing?", [
                "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
                "af45d2e376484031617f78d2b58a6b1b9c7ef464f5a01b47e42ec3736322445e8e2240ca5e69e2c78b3239ecfab21649",
                "164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea2505549758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737",
            ]),
            (&[0xaa; 20], &[0xdd; 50], [
                "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe",
                "88062608d3e6ad8a0aa2ace014c8a86f0aa635d947ac9febe83ef4e55966144b2a5ab39dc13814b94e3ab6e101a34f27",
                "fa73b0089d56a284efb0f0756c890be9b1b5dbdd8ee81a3655f83e33b2279d39bf3e848279a722c806b485a47e67c807b946a337bee8942674278859e13292fb",
            ]),
            (&counting, &[0xcd; 50], [
                "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b",
                "3e8a69b7783c25851933ab6290af6ca77a9981480850009cc5577c6e1f573b4e6801dd23c4a7d679ccf8a386c674cffb",
                "b0ba465637458c6990e5a8c5f61d4af7e576d97ff94b872de76f8050361ee3dba91ca5c11aa25eb4d679275cc5788063a5f19741120c4f2de2adebeb10a298dd",
            ]),
            (&large, b"Test Using Larger Than Block-Size Key - Hash Key First", [
                "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54",
                "4ece084485813e9088d2c63a041bc5b44f9ef1012a2b588f3cd11f05033ac4c60c2ef6ab4030fe8296248df163f44952",
                "80b24263c7c1a3ebb71493c1dd7be8b49b46d1f41b4aeec1121b013783f8f3526b56d037e05f2598bd0fd2215d6a1e5295e64f73f63f0aec8b915a985d786598",
            ]),
            (&large, b"This is a test using a larger than block-size key and a larger than block-size data. The key needs to be hashed before being used by the HMAC algorithm.", [
                "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2",
                "6617178e941f020d351e2f254e8fd32c602420feb0b8fb9adccebb82461e99c5a678cc31e799176d3860e6110c46523e",
                "e37b6a775dc87dbaa4dfa9f96e5e3ffddebd71f8867289865df5a32d20cdc944b6022cac3c4982b10d5eeb55c3e4de15134676fb6de0446065c97440fa8c6a58",
            ]),
        ];
        for (key, data, expected) in cases {
            assert_eq!(hex(&hmacs(key, data))[2..], expected);
        }
    }

    #[test]
    fn matches_the_rfc_2202_vectors() {
        let counting: Vec<u8> = (1..=25).collect();
        let first = "Test Using Larger Than Block-Size Key - Hash Key First";
        let both = "Test Using Larger Than Block-Size Key and Larger Than One Block-Size Data";
        // The RFC uses 16-byte keys for MD5 and 20-byte keys for SHA-1 in cases 1, 3 and 5.
        for (key, data, md5) in [
            (&[0x0b; 16][..], &b"Hi There"[..], "9294727a3638bb1c13f48ef8158bfc9d"),
            (b"Jefe", b"what do ya want for nothing?", "750c783e6ab0b503eaa86e310a5db738"),
            (&[0xaa; 16], &[0xdd; 50], "56be34521d144c88dbb8c733f0e8b3f6"),
            (&counting, &[0xcd; 50], "697eaf0aca3a3aea3a75164746ffaa79"),
            (&[0x0c; 16], b"Test With Truncation", "56461ef2342edc00f9bab995690efd4c"),
            (&[0xaa; 80], first.as_bytes(), "6b1ab7fe4bd7bf8f0b62e6ce61b9d0cd"),
            (&[0xaa; 80], both.as_bytes(), "6f630fad67cda0ee1fb1f562db3aa53e"),
        ] {
            assert_eq!(hex(&hmacs(key, data))[0], md5);
        }
        for (key, data, sha1) in [
            (&[0x0b; 20][..], &b"Hi There"[..], "b617318655057264e28bc0b6fb378c8ef146be00"),
            (b"Jefe", b"what do ya want for nothing?", "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79"),
            (&[0xaa; 20], &[0xdd; 50], "125d7342b9ac11cd91a39af48aa17b4f63f175d3"),
            (&counting, &[0xcd; 50], "4c9007f4026250c6bc8414f9bf50c86c2d7235da"),
            (&[0x0c; 20], b"Test With Truncation", "4c1a03424b55e07fe7f27be1d58bb9324a9a5a04"),
            (&[0xaa; 80], first.as_bytes(), "aa4ae5e15272d00e95705637ce8a3b55ed402112"),
            (&[0xaa; 80], both.as_bytes(), "e8e99d0f45237d786d6bbaa7965c7808bbff1a91"),
        ] {
            assert_eq!(hex(&hmacs(key, data))[1], sha1);
        }
    }

    #[test]
    fn accepts_an_empty_key() {
        for encoding in [KeyEncoding::Text, KeyEncoding::Hex, KeyEncoding::Base64] {
            let key = parse_key("", encoding).unwrap();
            assert_eq!(
                hex(&hmacs(&key, b""))[2],
                "b613679a0814d9ec772f95d778c35fc5ff1697c493715653c6c712144292c5ad"
            );
        }
    }

    #[test]
    fn reads_the_same_key_as_text_hex_and_base64() {
        for (key, encoding) in [
            ("Jefe", KeyEncoding::Text),
            ("4a656665", KeyEncoding::Hex),
            ("4A 65 66 65\n", KeyEncoding::Hex),
            (" 0x4a656665", KeyEncoding::Hex),
            ("SmVmZQ==", KeyEncoding::Base64),
            ("SmVmZQ", KeyEncoding::Base64),
        ] {
            assert_eq!(parse_key(key, encoding).unwrap(), b"Jefe", "{key}");
        }
        assert_eq!(parse_key("whsec_é ", KeyEncoding::Text).unwrap(), "whsec_é ".as_bytes());
        assert_eq!(parse_key("-_-_\n", KeyEncoding::Base64).unwrap(), [0xfb, 0xff, 0xbf]);
    }

    #[test]
    fn says_where_a_key_is_wrong() {
        for (key, encoding, column) in [
            ("4a6g", KeyEncoding::Hex, 4),
            ("ab cd zz", KeyEncoding::Hex, 7),
            ("é1", KeyEncoding::Hex, 1),
            ("SmV*ZQ==", KeyEncoding::Base64, 4),
            ("Sm=VmZQ", KeyEncoding::Base64, 4),
        ] {
            let error = parse_key(key, encoding).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Invalid);
            assert_eq!(error.position.unwrap().column, column, "{key}");
        }
        let odd = parse_key("abc", KeyEncoding::Hex).unwrap_err();
        assert!(odd.message.contains("odd number"), "{odd}");
        assert!(parse_key("SmVmZ", KeyEncoding::Base64).is_err());
    }

    #[test]
    fn writes_every_format() {
        let bytes = [0x00, 0xfb, 0xff, 0xfe, 0x0a];
        assert_eq!(format(&bytes, Format::Hex), "00fbfffe0a");
        assert_eq!(format(&bytes, Format::UpperHex), "00FBFFFE0A");
        assert_eq!(format(&bytes, Format::Base64), "APv//go=");
        assert_eq!(format(&bytes, Format::Base64Url), "APv__go");
        assert_eq!(
            format(&digests(b"")[2].bytes, Format::Base64),
            "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="
        );
    }

    #[test]
    fn finds_a_pasted_hash_however_it_is_written() {
        let all = digests(b"abc");
        let sha256 = ABC[2];
        let bytes = &all[2].bytes;
        let grouped: String = sha256
            .as_bytes()
            .chunks(8)
            .map(|c| format!("{} ", str::from_utf8(c).unwrap()))
            .collect();
        for pasted in [
            sha256.to_owned(),
            sha256.to_uppercase(),
            format!("  {sha256}\n"),
            grouped,
            format!("sha256={sha256}"),
            format!("SHA256:{sha256}"),
            format!("sha-256:{sha256}"),
            format!("v1={sha256}"),
            format!("{sha256}  -"),
            format!("{sha256}  my file.txt"),
            format!("sha256={sha256} my file.txt"),
            super::format(bytes, Format::Base64),
            super::format(bytes, Format::Base64Url),
            format!("sha256-{}", super::format(bytes, Format::Base64)),
        ] {
            assert_eq!(find(&pasted, &all), Ok(Some(Algorithm::Sha256)), "{pasted}");
        }
        for (hash, digest) in ABC.iter().zip(&all) {
            assert_eq!(find(hash, &all), Ok(Some(digest.algorithm)));
            let base64 = super::format(&digest.bytes, Format::Base64);
            assert_eq!(find(&base64, &all), Ok(Some(digest.algorithm)));
        }
        assert_eq!(find(&format!("md5:{}", ABC[0]), &all), Ok(Some(Algorithm::Md5)));
        assert_eq!(find(&format!("{}  a.iso", ABC[0]), &all), Ok(Some(Algorithm::Md5)));
    }

    #[test]
    fn says_when_no_hash_matches_or_it_is_not_one() {
        let all = digests(b"abc");
        assert_eq!(find(&hex(&digests(b"abc\n"))[2], &all), Ok(None));
        assert_eq!(find("not a hash!", &all).unwrap_err().kind, ErrorKind::Invalid);
        assert_eq!(find("é", &all).unwrap_err().kind, ErrorKind::Invalid);
        assert_eq!(find(" \n", &all).unwrap_err().kind, ErrorKind::Empty);
        assert_eq!(find("sha256=", &all).unwrap_err().kind, ErrorKind::Empty);
    }

    #[test]
    fn notices_line_breaks_that_change_the_hash() {
        let notes = |text| {
            let Notes { crlf, trailing_newlines } = inspect(text);
            (crlf, trailing_newlines)
        };
        assert_eq!(notes(""), (0, 0));
        assert_eq!(notes("abc"), (0, 0));
        assert_eq!(notes("a\r\nb\r\nc"), (2, 0));
        assert_eq!(notes("a\nb\rc"), (0, 0));
        assert_eq!(notes("\r\n\r\n"), (2, 2));
        assert_eq!(notes("abc\n"), (0, 1));
        assert_eq!(notes("abc\n\r\n\n"), (1, 3));
        assert_eq!(notes("abc\r"), (0, 0));
    }

    #[test]
    fn removes_exactly_one_final_newline() {
        for (text, expected) in [
            ("abc\n", "abc"),
            ("abc\r\n", "abc"),
            ("abc\n\n", "abc\n"),
            ("abc", "abc"),
            ("abc\r", "abc\r"),
            ("", ""),
        ] {
            assert_eq!(without_final_newline(text), expected);
        }
    }
}
