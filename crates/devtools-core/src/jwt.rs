//! JWT decoder. It reads tokens and never verifies them.

use std::borrow::Cow;

use crate::json::{self, Options, Style};
use crate::{ErrorKind, Position, ToolError, base64};

/// A token taken apart. A part that cannot be read is `None` or invalid and has
/// an entry in `errors`; the others are still there.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub header: Option<Json>,
    /// Always `None` for an encrypted token.
    pub payload: Option<Json>,
    /// The header's `alg`, when it is text.
    pub algorithm: Option<String>,
    pub body: Body,
    /// The registered claims, or `None` when there is no payload to read any from.
    pub claims: Option<Vec<Claim>>,
    /// Positions refer to the text as it was pasted.
    pub errors: Vec<ToolError>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// Three parts. The size is `None` when the signature is not Base64url.
    Signed { signature_bytes: Option<usize> },
    /// Five parts. Sizes in bytes of the ones that cannot be read.
    Encrypted { sizes: Vec<(&'static str, usize)> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Json {
    /// Formatted, or as it was sent when that is not possible.
    pub text: String,
    pub valid: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Claim {
    pub name: &'static str,
    pub label: &'static str,
    /// Text as it is, a list of texts joined, anything else as JSON.
    pub value: String,
    /// For `exp`, `nbf` and `iat`: seconds since 1970, when it is a number.
    pub seconds: Option<f64>,
    /// The same as a UTC date, when a calendar can hold it.
    pub date: Option<String>,
}

/// Judged by the clock alone. The signature is never part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Valid,
    Expired,
    NotYetValid,
    NoExpiry,
    /// `exp` or `nbf` is there but is not a number.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validity {
    pub status: Status,
    /// For each claim, how far away its time is: `in 2 h 5 min`.
    pub relative: Vec<Option<String>>,
    pub warnings: Vec<String>,
}

const CLAIMS: [(&str, &str); 7] = [
    ("iss", "Issuer"),
    ("sub", "Subject"),
    ("aud", "Audience"),
    ("exp", "Expires"),
    ("nbf", "Not before"),
    ("iat", "Issued at"),
    ("jti", "JWT ID"),
];

const SIGNING: &[&str] = &[
    "HS256",
    "HS384",
    "HS512",
    "RS256",
    "RS384",
    "RS512",
    "ES256",
    "ES384",
    "ES512",
    "PS256",
    "PS384",
    "PS512",
    "ES256K",
    "EdDSA",
    "Ed25519",
    "Ed448",
    "ML-DSA-44",
    "ML-DSA-65",
    "ML-DSA-87",
];

const KEY_MANAGEMENT: &[&str] = &[
    "dir",
    "RSA1_5",
    "RSA-OAEP",
    "RSA-OAEP-256",
    "RSA-OAEP-384",
    "RSA-OAEP-512",
    "A128KW",
    "A192KW",
    "A256KW",
    "A128GCMKW",
    "A192GCMKW",
    "A256GCMKW",
    "ECDH-ES",
    "ECDH-ES+A128KW",
    "ECDH-ES+A192KW",
    "ECDH-ES+A256KW",
    "PBES2-HS256+A128KW",
    "PBES2-HS384+A192KW",
    "PBES2-HS512+A256KW",
];

/// A time this large, past the year 5138, was almost certainly in milliseconds.
const MILLISECONDS: f64 = 1e11;
const TEN_YEARS: f64 = 10.0 * 365.0 * 86_400.0;
/// The largest time a JavaScript date can hold, in seconds.
const MAX_DATE: f64 = 8.64e12;

/// Past this, deep nesting has made the indentation far larger than the token.
const MAX_FORMATTED: usize = 64 * 1024 * 1024;

/// Take a token apart. Fails only when there is no token, or it has the wrong
/// number of parts to be one.
pub fn decode(input: &str) -> Result<Token, ToolError> {
    let source = Source::new(input);
    let token: Cow<str> = if source.token.contains(char::is_whitespace) {
        source.token.split_whitespace().collect::<String>().into()
    } else {
        source.token.into()
    };
    if token.is_empty() {
        return Err(ToolError::new(ErrorKind::Empty, "Nothing to decode"));
    }
    let count = token.split('.').count();
    if count != 3 && count != 5 {
        return Err(wrong_count(count));
    }

    let mut reader = Reader { source: &source, errors: Vec::new(), warnings: Vec::new() };
    if token.len() != source.token.len() {
        reader.warnings.push(
            "Removed whitespace inside the token. A JWT never contains any, so it was probably \
             wrapped when it was copied."
                .into(),
        );
    }
    let mut start = 0;
    let mut parts = token.split('.').map(|text| {
        let part = (start, text);
        start += text.len() + 1;
        part
    });
    let mut next = || parts.next().unwrap_or_default();

    let header = reader.json("header", next());
    let header_members = header.as_ref().filter(|json| json.valid).and_then(|json| {
        let members = json::members(&json.text);
        if members.is_none() {
            let message = "The header is JSON, but not an object";
            reader.errors.push(ToolError::new(ErrorKind::Invalid, message));
        }
        members
    });

    let mut payload = None;
    let mut claims = None;
    let mut claim_warnings = Vec::new();
    let body = if count == 3 {
        payload = reader.json("payload", next());
        if let Some(json) = payload.as_ref().filter(|json| json.valid) {
            match json::members(&json.text) {
                Some(members) => claims = Some(read_claims(&members, &mut claim_warnings)),
                None => claim_warnings
                    .push("The payload is JSON but not an object, so it holds no claims.".into()),
            }
        }
        Body::Signed { signature_bytes: reader.bytes("signature", next()).map(|b| b.len()) }
    } else {
        let mut sizes = Vec::new();
        for (label, name) in [
            ("Encrypted key", "encrypted key"),
            ("Initialization vector", "initialization vector"),
            ("Ciphertext", "ciphertext"),
            ("Authentication tag", "authentication tag"),
        ] {
            sizes.extend(reader.bytes(name, next()).map(|bytes| (label, bytes.len())));
        }
        Body::Encrypted { sizes }
    };

    let mut algorithm = None;
    if let Some(members) = &header_members {
        algorithm = member(members, "alg").and_then(text);
        check_header(members, algorithm.as_deref(), &body, &mut reader.warnings);
    }
    let Reader { errors, mut warnings, .. } = reader;
    warnings.append(&mut claim_warnings);
    Ok(Token { header, payload, algorithm, body, claims, errors, warnings })
}

fn wrong_count(count: usize) -> ToolError {
    if count == 1 {
        return ToolError::new(ErrorKind::Invalid, "This is not a JWT")
            .hint("A JWT is three Base64url parts with dots between them, and this has no dots.");
    }
    let message = format!("A JWT has 3 parts, or 5 if it is encrypted, but this has {count}");
    let error = ToolError::new(ErrorKind::Invalid, message);
    if count == 2 {
        return error.hint("The signature may be missing. Even an unsigned token ends with a dot.");
    }
    error
}

/// The token inside what was pasted.
struct Source<'a> {
    input: &'a str,
    /// Where `token` starts in `input`.
    start: usize,
    /// Still with any whitespace inside it.
    token: &'a str,
}

impl<'a> Source<'a> {
    fn new(input: &'a str) -> Self {
        let input = input.strip_prefix('\u{feff}').unwrap_or(input);
        let mut token = without_scheme(input.trim());
        // A token copied out of JSON or a script often keeps its quotes.
        for quote in ['"', '\''] {
            if let Some(inner) = token.strip_prefix(quote).and_then(|t| t.strip_suffix(quote)) {
                token = inner.trim();
                break;
            }
        }
        // Every step above cut a slice out of `input`.
        let start = token.as_ptr().addr() - input.as_ptr().addr();
        Self { input, start, token }
    }

    /// Where a byte of the token, counted without whitespace, was pasted.
    fn position(&self, offset: usize) -> Position {
        let mut left = offset;
        for (at, c) in self.token.char_indices().filter(|(_, c)| !c.is_whitespace()) {
            if left == 0 {
                return Position::at(self.input, self.start + at);
            }
            left = left.saturating_sub(c.len_utf8());
        }
        Position::at(self.input, self.start + self.token.len())
    }
}

/// Drop `Bearer`, with or without `Authorization:` before it, in any case.
fn without_scheme(text: &str) -> &str {
    let after = |text: &'_ str, word: &str| {
        text.get(..word.len()).is_some_and(|start| start.eq_ignore_ascii_case(word))
    };
    let mut rest = text;
    if after(rest, "authorization")
        && let Some(value) = rest["authorization".len()..].trim_start().strip_prefix(':')
    {
        rest = value.trim_start();
    }
    if after(rest, "bearer") {
        let token = &rest["bearer".len()..];
        if token.is_empty() || token.starts_with(char::is_whitespace) {
            return token.trim_start();
        }
    }
    text
}

/// Reads one part after another, collecting what is wrong with them.
struct Reader<'a> {
    source: &'a Source<'a>,
    errors: Vec<ToolError>,
    warnings: Vec<String>,
}

impl Reader<'_> {
    fn fail<T>(&mut self, kind: ErrorKind, message: String, offset: usize) -> Option<T> {
        self.errors.push(ToolError::new(kind, message).at(self.source.position(offset)));
        None
    }

    fn bytes(&mut self, name: &str, (start, part): (usize, &str)) -> Option<Vec<u8>> {
        let body = part.trim_end_matches('=');
        if body.len() < part.len() {
            self.warnings.push(format!(
                "The {name} is padded with =, which JWTs do not allow. Strict libraries will \
                 reject this token."
            ));
        }
        let is_base64url = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if let Some((at, c)) = body.char_indices().find(|(_, c)| !is_base64url(*c)) {
            let message = format!("The {name} contains {c:?}, which is not Base64url");
            let mut error =
                ToolError::new(ErrorKind::Invalid, message).at(self.source.position(start + at));
            if c == '+' || c == '/' {
                error = error
                    .hint("This looks like standard Base64. JWTs use - and _ instead of + and /.");
            }
            self.errors.push(error);
            return None;
        }
        if body.len() % 4 == 1 {
            let message = format!("The {name} is cut off");
            return self.fail(ErrorKind::Invalid, message, start + part.len());
        }
        if body.is_empty() {
            return Some(Vec::new());
        }
        base64::decode(body).map_err(|error| self.errors.push(error)).ok()
    }

    fn json(&mut self, name: &str, (start, part): (usize, &str)) -> Option<Json> {
        if part.is_empty() {
            return self.fail(ErrorKind::Invalid, format!("The {name} is empty"), start);
        }
        let Ok(sent) = String::from_utf8(self.bytes(name, (start, part))?) else {
            return self.fail(ErrorKind::NotUtf8, format!("The {name} is not UTF-8 text"), start);
        };
        let style = Options { style: Style::Two, sort_keys: false };
        let done = match json::format_within(&sent, &style, MAX_FORMATTED) {
            Ok(done) => done,
            Err(error) if error.kind == ErrorKind::TooLarge => {
                self.warnings.push(format!(
                    "The {name} is too large to format, so it is shown as it was sent."
                ));
                return Some(Json { text: sent, valid: true });
            }
            Err(error) => {
                // Its position is inside the decoded text, so it goes in the message.
                let message = match error.kind {
                    ErrorKind::Empty => format!("The {name} is not valid JSON: it is blank"),
                    _ => format!("The {name} is not valid JSON: {error}"),
                };
                self.errors.push(ToolError { message, position: None, ..error });
                return Some(Json { text: sent, valid: false });
            }
        };
        if let Some(first) = done.lossy.first() {
            let more = match done.lossy_total {
                1 => String::new(),
                total => format!(", and {} more like it", total - 1),
            };
            self.warnings.push(format!(
                "In the {name}, {} is too large for a JavaScript number. It is shown as it was \
                 sent, but JavaScript would read it as {}{more}.",
                short(&first.literal),
                short(&first.as_double)
            ));
        }
        Some(Json { text: done.text, valid: true })
    }
}

type Members<'a> = [(Cow<'a, str>, &'a str)];

/// The last one counts, as it does for `JSON.parse`.
fn member<'a>(members: &Members<'a>, name: &str) -> Option<&'a str> {
    members.iter().rfind(|(key, _)| key == name).map(|(_, value)| *value)
}

/// What a JSON string says. `None` for anything else, and for a lone surrogate,
/// which UTF-8 cannot hold.
fn text(json: &str) -> Option<String> {
    serde_json::from_str(json).ok()
}

/// Values can be megabytes long, and nobody wants them in a sentence.
fn short(value: &str) -> String {
    const MAX: usize = 40;
    match value.char_indices().nth(MAX) {
        Some((end, _)) => format!("{}…", &value[..end]),
        None => value.to_owned(),
    }
}

fn describe(json: &str) -> String {
    match json.as_bytes().first() {
        Some(b'"') => match text(json) {
            Some(text) => format!("the string {:?}", short(&text)),
            None => "text that is not valid Unicode".into(),
        },
        Some(b'{') => "an object".into(),
        Some(b'[') => "a list".into(),
        Some(b't' | b'f' | b'n') => json.into(),
        _ => "a number".into(),
    }
}

fn read_claims(members: &Members, warnings: &mut Vec<String>) -> Vec<Claim> {
    let mut claims = Vec::new();
    for (name, label) in CLAIMS {
        let Some(json) = member(members, name) else { continue };
        let list = || serde_json::from_str::<Vec<String>>(json).ok();
        let is_time = matches!(name, "exp" | "nbf" | "iat");
        let mut seconds = None;
        if is_time {
            // JSON numbers are a subset of what Rust reads. 1e999 is infinite.
            let is_number = json.starts_with(|c: char| c == '-' || c.is_ascii_digit());
            let number = json.parse().ok().filter(|n: &f64| is_number && n.is_finite());
            seconds = number;
            let what = if is_number { "too large".into() } else { describe(json) };
            if number.is_none() {
                warnings.push(format!(
                    "\"{name}\" is {what}, not a number of seconds since 1970, so it cannot be \
                     checked."
                ));
            }
        } else if name == "aud" {
            if text(json).is_none() && list().is_none() {
                warnings.push(format!(
                    "\"aud\" should be text or a list of texts, but it is {}.",
                    describe(json)
                ));
            }
        } else if text(json).is_none() {
            warnings.push(format!("\"{name}\" should be text, but it is {}.", describe(json)));
        }

        let date = seconds.and_then(date);
        if seconds.is_some_and(|seconds| seconds.abs() >= MILLISECONDS) {
            let when = match date.as_ref().and_then(|date| date.rsplitn(3, '-').nth(2)) {
                Some(year) => format!("in the year {year}"),
                None => "beyond any date".into(),
            };
            warnings.push(format!(
                "\"{name}\" looks like milliseconds. It should be in seconds, so as written it \
                 is {when}."
            ));
        }
        let value = text(json)
            .or_else(|| list().map(|texts| texts.join(", ")))
            .unwrap_or_else(|| minified(json));
        claims.push(Claim { name, label, value, seconds, date });
    }

    match (seconds_of(&claims, "exp"), seconds_of(&claims, "iat")) {
        (Some(exp), Some(iat)) if exp < iat => {
            warnings.push(
                "\"exp\" is earlier than \"iat\": the token expired before it was issued.".into(),
            );
        }
        _ if member(members, "exp").is_none() => {
            warnings.push("There is no \"exp\" claim, so this token never expires.".into());
        }
        _ => {}
    }
    claims
}

fn seconds_of(claims: &[Claim], name: &str) -> Option<f64> {
    claims.iter().find(|claim| claim.name == name)?.seconds
}

fn minified(json: &str) -> String {
    let style = Options { style: Style::Minified, sort_keys: false };
    json::format(json, &style).map_or_else(|_| json.to_owned(), |done| done.text)
}

fn check_header(
    members: &Members,
    algorithm: Option<&str>,
    body: &Body,
    warnings: &mut Vec<String>,
) {
    let encrypted = matches!(body, Body::Encrypted { .. });
    let signature = match body {
        Body::Signed { signature_bytes } => *signature_bytes,
        Body::Encrypted { .. } => None,
    };
    let mut warn = |message: String| warnings.push(message);

    match (member(members, "alg"), algorithm) {
        (None, _) => warn("The header has no \"alg\". Every JWT must name its algorithm.".into()),
        (Some(json), None) => {
            warn(format!("\"alg\" should be text, but it is {}.", describe(json)));
        }
        (_, Some(alg)) if alg.eq_ignore_ascii_case("none") => {
            let casing = if alg == "none" {
                ""
            } else {
                " Odd casings of \"none\" have been used to slip past checks for it."
            };
            warn(format!(
                "\"alg\" is \"{alg}\": the token is unsigned, so anyone can make one.{casing}"
            ));
            if signature.is_some_and(|bytes| bytes > 0) {
                warn(
                    "\"alg\" is \"none\", yet the token carries a signature. It may have been \
                     tampered with."
                        .into(),
                );
            }
        }
        (_, Some(alg)) => {
            if !encrypted && KEY_MANAGEMENT.contains(&alg) {
                warn(format!(
                    "\"{alg}\" is an algorithm for encrypted tokens, which have 5 parts, but this \
                     token has 3."
                ));
            }
            if encrypted && SIGNING.contains(&alg) {
                warn(format!(
                    "\"{alg}\" is a signing algorithm, but this token has the 5 parts of an \
                     encrypted one."
                ));
            }
            if signature == Some(0) {
                warn(format!(
                    "The signature is empty, but \"alg\" is \"{}\". A verifier will reject this \
                     token.",
                    short(alg)
                ));
            }
        }
    }

    if let Some(json) = member(members, "typ") {
        let what = match text(json) {
            Some(typ) if is_jwt_type(&typ) => None,
            Some(typ) => Some(format!("{:?}", short(&typ))),
            None => Some(describe(json)),
        };
        if let Some(what) = what {
            warn(format!(
                "\"typ\" is {what}, which is not a JWT type. This may be some other kind of token."
            ));
        }
    }
    match (encrypted, member(members, "enc").is_some()) {
        (true, false) => warn(
            "An encrypted token must name its content encryption in \"enc\", and this header does \
             not."
                .into(),
        ),
        (false, true) => warn(
            "The header has \"enc\", which only encrypted tokens use, but this token has the 3 \
             parts of a signed one."
                .into(),
        ),
        _ => {}
    }
}

/// `JWT`, `application/jwt`, a more exact type such as `at+jwt`, or `JOSE`.
fn is_jwt_type(typ: &str) -> bool {
    let typ = typ.to_ascii_lowercase();
    let typ = typ.strip_prefix("application/").unwrap_or(&typ);
    let exact = |prefix: &str| {
        let allowed = |b: u8| b.is_ascii_alphanumeric() || b"_.-".contains(&b);
        !prefix.is_empty() && prefix.bytes().all(allowed)
    };
    matches!(typ, "jwt" | "jose" | "jose+json") || typ.strip_suffix("+jwt").is_some_and(exact)
}

/// Judge the claims at a moment, in seconds since 1970.
pub fn check(claims: &[Claim], now: f64) -> Validity {
    let seconds = |name| seconds_of(claims, name);
    let has = |name| claims.iter().any(|claim| claim.name == name);
    let unreadable = |name| has(name) && seconds(name).is_none();
    let (exp, nbf) = (seconds("exp"), seconds("nbf"));

    let mut warnings = Vec::new();
    if let Some(exp) = exp
        && exp - now > TEN_YEARS
        && exp < MILLISECONDS
    {
        warnings.push(format!(
            "\"exp\" is {} away. A token that lives that long is a risk if it leaks.",
            duration(exp - now)
        ));
    }
    if let Some(iat) = seconds("iat")
        && iat > now
        && iat <= MAX_DATE
    {
        warnings.push(format!(
            "\"iat\" is {}: the token claims to be issued in the future. The issuer's clock may \
             be ahead.",
            relative(iat - now)
        ));
    }

    let status = if unreadable("exp") || unreadable("nbf") {
        Status::Unknown
    } else if exp.is_some_and(|exp| now >= exp) {
        Status::Expired
    } else if nbf.is_some_and(|nbf| now < nbf) {
        Status::NotYetValid
    } else if exp.is_none() {
        Status::NoExpiry
    } else {
        Status::Valid
    };
    let relative = claims
        .iter()
        .map(|claim| {
            // Beyond any date, the number of years says nothing.
            claim.date.as_ref()?;
            Some(relative(claim.seconds? - now))
        })
        .collect();
    Validity { status, relative, warnings }
}

fn relative(seconds: f64) -> String {
    if seconds.abs() < 1.0 {
        "now".into()
    } else if seconds > 0.0 {
        format!("in {}", duration(seconds))
    } else {
        format!("{} ago", duration(seconds))
    }
}

/// At most two units, because `3 d 4 h` reads faster than all of them.
fn duration(seconds: f64) -> String {
    const UNITS: [(&str, u64); 5] =
        [("y", 365 * 86_400), ("d", 86_400), ("h", 3_600), ("min", 60), ("s", 1)];
    let mut rest = seconds.abs() as u64;
    let first = UNITS.iter().position(|(_, size)| rest >= *size).unwrap_or(UNITS.len() - 1);
    let mut parts = Vec::new();
    for (unit, size) in UNITS.iter().skip(first).take(2) {
        if rest >= *size {
            parts.push(format!("{} {unit}", rest / size));
            rest %= size;
        }
    }
    parts.join(" ")
}

/// A UTC date in the calendar in use today, extended to all years.
fn date(seconds: f64) -> Option<String> {
    if seconds.abs() > MAX_DATE {
        return None;
    }
    let seconds = seconds.floor() as i64;
    let (days, time) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Count from 1 March of year 0, so the leap day ends a year. 400 years
    // always have 146,097 days, and the months from March on repeat a pattern
    // of 153 days every five months.
    let days = days + 719_468;
    let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    let (hour, minute, second) = (time / 3_600, time / 60 % 60, time % 60);
    Some(format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base64::{EncodeOptions, encode};

    /// 2026-01-01 00:00:00 UTC.
    const NOW: f64 = 1_767_225_600.0;
    const T: i64 = 1_767_225_600;
    const HS256: &str = r#"{"alg":"HS256","typ":"JWT"}"#;

    fn part(bytes: impl AsRef<[u8]>) -> String {
        encode(bytes.as_ref(), &EncodeOptions { url_safe: true, padding: false })
    }

    fn signature() -> String {
        part([0xa5; 32])
    }

    fn token(header: &str, payload: &str) -> String {
        format!("{}.{}.{}", part(header), part(payload), signature())
    }

    fn decoded(input: &str) -> Token {
        decode(input).unwrap()
    }

    fn payload(payload: &str) -> Token {
        decoded(&token(HS256, payload))
    }

    fn validity(json: &str) -> Validity {
        check(&payload(json).claims.unwrap(), NOW)
    }

    fn status(json: &str) -> Status {
        validity(json).status
    }

    /// Every warning about a payload, from both functions.
    fn claim_warnings(json: &str) -> String {
        [payload(json).warnings, validity(json).warnings].concat().join("\n")
    }

    fn header_warnings(header: &str, signature: &str) -> String {
        let exp = part(format!(r#"{{"exp":{}}}"#, T + 1));
        decoded(&format!("{}.{exp}.{signature}", part(header))).warnings.join("\n")
    }

    fn column(error: &ToolError) -> usize {
        error.position.unwrap().column
    }

    #[test]
    fn decodes_a_known_token() {
        // Written out, so that it does not depend on our own encoder.
        let token = decoded(
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9\
             .eyJzdWIiOiJ0ZXN0LXVzZXIiLCJpYXQiOjE3NjcyMjU2MDAsImV4cCI6MTc2NzIyOTIwMH0\
             .AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8",
        );
        assert_eq!(token.errors, []);
        assert_eq!(token.warnings, [""; 0]);
        assert_eq!(token.algorithm.as_deref(), Some("HS256"));
        assert_eq!(token.body, Body::Signed { signature_bytes: Some(32) });
        assert_eq!(token.header.unwrap().text, "{\n  \"alg\": \"HS256\",\n  \"typ\": \"JWT\"\n}");
        assert_eq!(
            token.payload.unwrap(),
            Json {
                text:
                    "{\n  \"sub\": \"test-user\",\n  \"iat\": 1767225600,\n  \"exp\": 1767229200\n}"
                        .into(),
                valid: true
            }
        );
        let claims = token.claims.unwrap();
        let names: Vec<_> = claims.iter().map(|claim| (claim.name, claim.label)).collect();
        assert_eq!(names, [("sub", "Subject"), ("exp", "Expires"), ("iat", "Issued at")]);
        assert_eq!(claims[0].value, "test-user");
        assert_eq!(claims[1].date.as_deref(), Some("2026-01-01 01:00:00 UTC"));
        let validity = check(&claims, NOW);
        assert_eq!(validity.status, Status::Valid);
        assert_eq!(validity.relative, [None, Some("in 1 h".into()), Some("now".into())]);
    }

    #[test]
    fn accepts_a_token_however_it_was_copied() {
        let plain = token(HS256, r#"{"sub":"a","exp":1}"#);
        let expected = decoded(&plain);
        for input in [
            format!("Bearer {plain}"),
            format!("bearer   {plain}"),
            format!("Authorization: Bearer {plain}"),
            format!("authorization : bearer {plain}\r\n"),
            format!("\n  {plain}  \n"),
            format!("\"{plain}\""),
            format!("'{plain}'"),
            format!("\u{feff}{plain}"),
        ] {
            assert_eq!(decoded(&input), expected, "{input}");
        }
        let wrapped = decoded(&format!("{}\r\n  {}", &plain[..20], &plain[20..]));
        assert_eq!(wrapped.payload, expected.payload);
        assert!(wrapped.warnings.join("\n").contains("whitespace"), "{:?}", wrapped.warnings);
    }

    #[test]
    fn empty_input_is_not_an_error_in_the_token() {
        for input in ["", "  \n", "\"\"", "Bearer "] {
            assert_eq!(decode(input).unwrap_err().kind, ErrorKind::Empty, "{input:?}");
        }
    }

    #[test]
    fn explains_the_wrong_number_of_parts() {
        let error = |input: &str| {
            let error = decode(input).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Invalid);
            format!("{error} {}", error.hint.unwrap_or_default())
        };
        assert!(error("hello").contains("no dots"));
        let two = error("a.b");
        assert!(two.contains("this has 2") && two.contains("signature may be missing"), "{two}");
        assert!(error("a.b.c.d").contains("this has 4"));
        assert!(error(&".".repeat(5)).contains("this has 6"));
    }

    #[test]
    fn names_an_empty_part_and_still_shows_the_others() {
        let token = decoded(&format!(".{}.{}", part("{}"), signature()));
        let [error] = &token.errors[..] else { panic!("{:?}", token.errors) };
        assert_eq!(error.message, "The header is empty");
        assert_eq!(column(error), 1);
        assert!(token.header.is_none() && token.payload.is_some());
    }

    #[test]
    fn shows_only_the_header_and_sizes_of_an_encrypted_token() {
        let header = r#"{"alg":"RSA-OAEP-256","enc":"A256GCM","typ":"JWT"}"#;
        let sizes = [256, 12, 40, 16];
        let parts = sizes.map(|size| part(vec![0; size]));
        let token = decoded(&format!("{}.{}", part(header), parts.join(".")));
        assert_eq!((&token.errors[..], &token.warnings[..]), (&[][..], &[][..]));
        assert!(token.header.unwrap().valid);
        assert_eq!((token.payload, token.claims), (None, None));
        assert_eq!(
            token.body,
            Body::Encrypted {
                sizes: vec![
                    ("Encrypted key", 256),
                    ("Initialization vector", 12),
                    ("Ciphertext", 40),
                    ("Authentication tag", 16)
                ]
            }
        );
        // With "dir" there is no encrypted key.
        let direct =
            decoded(&format!("{}..AAAA.AAAA.AAAA", part(r#"{"alg":"dir","enc":"A128GCM"}"#)));
        assert_eq!(direct.errors, []);
        let Body::Encrypted { sizes } = direct.body else { panic!() };
        assert_eq!(sizes[0], ("Encrypted key", 0));
    }

    #[test]
    fn warns_about_an_encrypted_token_with_a_signing_header() {
        let warnings = decoded(&format!("{}..AAAA.AAAA.AAAA", part(HS256))).warnings.join("\n");
        assert!(warnings.contains("content encryption in \"enc\""), "{warnings}");
        assert!(warnings.contains("\"HS256\" is a signing algorithm"), "{warnings}");
    }

    #[test]
    fn points_at_a_character_that_is_not_base64url() {
        let (header, body) = (part(HS256), part(r#"{"sub":"x"}"#));
        let bad = format!("{header}.{}!{}.{}", &body[..3], &body[4..], signature());
        let token = decoded(&bad);
        let [error] = &token.errors[..] else { panic!("{:?}", token.errors) };
        assert!(error.message.contains("payload") && error.message.contains("'!'"), "{error}");
        assert_eq!(column(error), header.len() + 1 + 3 + 1);
        assert!(token.header.unwrap().valid);
        assert_eq!(token.body, Body::Signed { signature_bytes: Some(32) });

        // The position is where it was pasted, not where it is after cleaning up.
        let pasted = format!("Bearer {}\n  {}", &bad[..10], &bad[10..]);
        let position = decoded(&pasted).errors[0].position.unwrap();
        assert_eq!((position.line, position.column), (2, header.len() + 1 + 3 + 1 - 10 + 2));
    }

    #[test]
    fn recognises_standard_base64() {
        let token = decoded(&format!("{}.{}.ab+/", part(HS256), part("{}")));
        assert!(token.errors[0].message.contains("signature"));
        assert!(token.errors[0].hint.unwrap().contains("standard Base64"));
    }

    #[test]
    fn reports_a_truncated_part() {
        let token = decoded(&format!("{}.abcde.{}", part(HS256), signature()));
        assert!(token.errors[0].message.contains("payload is cut off"), "{:?}", token.errors);
        assert_eq!(column(&token.errors[0]), part(HS256).len() + 1 + 5 + 1);
    }

    #[test]
    fn tolerates_padding_at_the_end_of_a_part_only() {
        let header = part(r#"{"alg":"HS256","kid":"k"}"#);
        let padded = decoded(&format!("{header}==.{}.{}", part(r#"{"exp":1}"#), signature()));
        assert_eq!(padded.errors, []);
        assert!(padded.header.unwrap().valid);
        assert!(padded.warnings[0].contains("header is padded"), "{:?}", padded.warnings);
        let middle = decoded(&format!("{}.ab=cd.{}", part(HS256), signature()));
        assert!(middle.errors[0].message.contains("'='"), "{:?}", middle.errors);
    }

    #[test]
    fn keeps_the_text_of_a_part_that_is_not_json() {
        let token = payload("hello, world");
        assert_eq!(token.errors.len(), 1);
        assert!(token.errors[0].message.starts_with("The payload is not valid JSON"));
        assert_eq!(token.payload, Some(Json { text: "hello, world".into(), valid: false }));
        assert_eq!(token.claims, None);
        assert!(payload("").errors[0].message.contains("empty"));
        assert!(payload(" ").errors[0].message.contains("it is blank"));
    }

    #[test]
    fn never_replaces_bytes_that_are_not_text() {
        let token =
            decoded(&format!("{}.{}.{}", part(HS256), part([0x7b, 0xff, 0x7d]), signature()));
        assert_eq!(token.errors[0].kind, ErrorKind::NotUtf8);
        assert_eq!(token.payload, None);
        assert!(payload(r#"{"name":"Zoë 日本 🎉"}"#).payload.unwrap().text.contains("Zoë 日本 🎉"));
    }

    #[test]
    fn only_an_object_can_be_a_header_or_hold_claims() {
        let header = decoded(&token("[1,2]", "{}"));
        assert_eq!(header.errors[0].message, "The header is JSON, but not an object");
        let list = payload("\"just a string\"");
        assert_eq!(list.errors, []);
        assert!(list.warnings[0].contains("not an object"));
        assert_eq!(list.claims, None);
    }

    #[test]
    fn keeps_every_digit_and_every_duplicate() {
        let json = r#"{"id":12345678901234567890,"n":1e5,"exp":1,"exp":1767229200}"#;
        let token = payload(json);
        let text = token.payload.unwrap().text;
        for kept in ["12345678901234567890", "1e5", "\"exp\": 1,", "\"exp\": 1767229200"] {
            assert!(text.contains(kept), "{text}");
        }
        assert!(token.warnings.join("\n").contains("12345678901234567890 is too large"));
        // Like JSON.parse, the last one counts.
        assert_eq!(status(json), Status::Valid);
        let safe = claim_warnings(
            r#"{"id":9007199254740992,"s":"12345678901234567890","exp":1767229200}"#,
        );
        assert_eq!(safe, "");
    }

    #[test]
    fn reads_claims_only_from_the_top_level_and_by_their_meaning() {
        let claims = payload(
            r#"{"nested":{"exp":5,"list":[{"iss":"no"}]},"\u0069ss":"yes","exp":1.7672292e9}"#,
        )
        .claims
        .unwrap();
        let found: Vec<_> = claims.iter().map(|c| (c.name, c.value.as_str(), c.seconds)).collect();
        assert_eq!(found, [("iss", "yes", None), ("exp", "1.7672292e9", Some(1_767_229_200.0))]);
    }

    #[test]
    fn expires_exactly_at_exp() {
        assert_eq!(status(&format!(r#"{{"exp":{}}}"#, T + 1)), Status::Valid);
        assert_eq!(status(&format!(r#"{{"exp":{T}}}"#)), Status::Expired);
        assert_eq!(status(&format!(r#"{{"exp":{}}}"#, T - 1)), Status::Expired);
        assert_eq!(status(&format!(r#"{{"exp":{T}.5}}"#)), Status::Valid);
    }

    #[test]
    fn is_valid_from_nbf_onwards() {
        let nbf = |nbf| status(&format!(r#"{{"exp":{},"nbf":{nbf}}}"#, T + 100));
        assert_eq!(nbf(T), Status::Valid);
        assert_eq!(nbf(T + 1), Status::NotYetValid);
    }

    #[test]
    fn a_token_without_exp_never_expires() {
        assert_eq!(status(r#"{"sub":"x"}"#), Status::NoExpiry);
        assert!(claim_warnings(r#"{"sub":"x"}"#).contains("no \"exp\""));
    }

    #[test]
    fn a_time_that_is_not_a_number_cannot_be_judged() {
        let json = r#"{"exp":"1767229200"}"#;
        assert_eq!(status(json), Status::Unknown);
        assert!(
            claim_warnings(json).contains("\"exp\" is the string \"1767229200\", not a number")
        );
        assert_eq!(payload(json).claims.unwrap()[0].value, "1767229200");
        assert_eq!(status(r#"{"exp":1e999}"#), Status::Unknown);
        assert_eq!(status(r#"{"exp":1767229200,"nbf":null}"#), Status::Unknown);
        // iat does not decide anything.
        let iat = r#"{"exp":1767229200,"iat":null}"#;
        assert_eq!(status(iat), Status::Valid);
        assert!(claim_warnings(iat).contains("\"iat\" is null"));
    }

    #[test]
    fn warns_about_suspicious_times() {
        let exp = |seconds: i64| claim_warnings(&format!(r#"{{"exp":{seconds}}}"#));
        assert!(exp(T * 1000).contains("\"exp\" looks like milliseconds"));
        assert!(exp(T * 1000).contains("in the year 57971"), "{}", exp(T * 1000));
        assert!(exp(i64::MAX).contains("beyond any date"));
        assert!(exp(T + 11 * 365 * 86_400).contains("\"exp\" is 11 y away"));
        assert_eq!(exp(T + 9 * 365 * 86_400), "");
        assert!(
            claim_warnings(&format!(r#"{{"exp":{},"iat":{}}}"#, T + 100, T + 30))
                .contains("in the future")
        );
        assert!(
            claim_warnings(&format!(r#"{{"exp":{},"iat":{}}}"#, T - 100, T - 50))
                .contains("before it was issued")
        );
    }

    #[test]
    fn does_not_count_the_years_to_a_time_beyond_any_date() {
        let json = r#"{"exp":1767229200,"iat":1e20}"#;
        assert_eq!(validity(json).relative, [Some("in 1 h".into()), None]);
        assert_eq!(validity(json).warnings, [""; 0]);
        assert!(claim_warnings(json).contains("beyond any date"));
    }

    #[test]
    fn lists_header_warnings_before_claim_warnings() {
        let warnings = decoded(&token(r#"{"alg":"none"}"#, r#"{"sub":1}"#)).warnings;
        assert!(warnings[0].contains("unsigned"), "{warnings:?}");
        assert!(warnings.last().unwrap().contains("exp"), "{warnings:?}");
    }

    #[test]
    fn warns_about_claims_of_the_wrong_type() {
        let warn = |claim: &str| claim_warnings(&format!(r#"{{"exp":1767229200,{claim}}}"#));
        assert!(warn(r#""sub":42"#).contains("\"sub\" should be text, but it is a number"));
        assert!(warn(r#""iss":{}"#).contains("it is an object"));
        assert!(warn(r#""jti":true"#).contains("it is true"));
        assert!(warn(r#""aud":["a",1]"#).contains("\"aud\" should be text or a list of texts"));
        assert_eq!(warn(r#""aud":["a","b"]"#), "");
    }

    #[test]
    fn shows_claims_as_text() {
        let value = |json: &str| payload(json).claims.unwrap()[0].value.clone();
        assert_eq!(value(r#"{"aud":["api","web"]}"#), "api, web");
        assert_eq!(value(r#"{"aud":[ "a", 1 ]}"#), r#"["a",1]"#);
        assert_eq!(value(r#"{"sub":"a\nb\u00e9"}"#), "a\nbé");
        assert_eq!(value(r#"{"sub":"\ud800"}"#), r#""\ud800""#);
    }

    #[test]
    fn writes_dates_the_calendar_way() {
        let date = |seconds: &str| {
            payload(&format!(r#"{{"exp":{seconds}}}"#)).claims.unwrap()[0].date.clone()
        };
        for (seconds, expected) in [
            ("0", "1970-01-01 00:00:00 UTC"),
            ("-1", "1969-12-31 23:59:59 UTC"),
            ("-0.5", "1969-12-31 23:59:59 UTC"),
            ("951827696.9", "2000-02-29 12:34:56 UTC"),
            ("1709164800", "2024-02-29 00:00:00 UTC"),
            ("4107542400", "2100-03-01 00:00:00 UTC"),
            ("253402300799", "9999-12-31 23:59:59 UTC"),
            ("-62135596800", "0001-01-01 00:00:00 UTC"),
        ] {
            assert_eq!(date(seconds).as_deref(), Some(expected), "{seconds}");
        }
        assert_eq!(date("1e20"), None);
    }

    #[test]
    fn warns_about_unsigned_tokens() {
        let none = header_warnings(r#"{"alg":"none"}"#, "");
        assert!(none.contains("unsigned") && !none.contains("casing"), "{none}");
        assert!(header_warnings(r#"{"alg":"nOnE"}"#, "").contains("casing"));
        assert!(header_warnings(r#"{"alg":"none"}"#, &signature()).contains("carries a signature"));
        assert!(header_warnings(HS256, "").contains("signature is empty"));
    }

    #[test]
    fn warns_about_headers_that_do_not_fit() {
        let warn = |header: &str| header_warnings(header, &signature());
        assert!(warn(r#"{"typ":"JWT"}"#).contains("no \"alg\""));
        assert!(warn(r#"{"alg":5}"#).contains("\"alg\" should be text, but it is a number"));
        assert!(warn(r#"{"alg":"RSA-OAEP"}"#).contains("for encrypted tokens"));
        assert!(warn(r#"{"alg":"ECDH-ES+A128KW"}"#).contains("for encrypted tokens"));
        assert!(warn(r#"{"alg":"HS256","enc":"A128GCM"}"#).contains("\"enc\""));
        assert!(warn(r#"{"alg":"HS256","typ":"JWE"}"#).contains("\"typ\" is \"JWE\""));
        assert!(warn(r#"{"alg":"HS256","typ":7}"#).contains("\"typ\" is a number"));
        for typ in [
            "JWT",
            "jwt",
            "at+jwt",
            "application/secevent+jwt",
            "application/jwt",
            "JOSE",
            "jose+json",
            "dpop+jwt",
        ] {
            assert_eq!(warn(&format!(r#"{{"alg":"ES256","typ":"{typ}"}}"#)), "", "{typ}");
        }
        assert!(warn(r#"{"alg":"ES256","typ":"a b+jwt"}"#).contains("typ"));
    }

    #[test]
    fn never_repeats_a_huge_value_in_a_message() {
        let huge = "x".repeat(100_000);
        let digits = "9".repeat(100_000);
        let header = format!(r#"{{"alg":"RSA-OAEP","typ":"{huge}"}}"#);
        let json = format!(r#"{{"id":{digits},"exp":"{huge}"}}"#);
        let token = decoded(&token(&header, &json));
        let validity = check(&token.claims.unwrap(), NOW);
        for message in token.warnings.iter().chain(&validity.warnings) {
            assert!(message.chars().count() < 400, "{} characters", message.chars().count());
        }
        assert!(token.warnings.len() >= 4);
    }

    #[test]
    fn deep_nesting_is_shown_as_sent_and_still_has_claims() {
        let deep = format!(r#"{{"aud":{}{},"exp":1}}"#, "[".repeat(6_000), "]".repeat(6_000));
        let token = payload(&deep);
        assert_eq!(token.errors, []);
        assert_eq!(token.payload, Some(Json { text: deep, valid: true }));
        assert_eq!(token.claims.unwrap().len(), 2);
        assert!(token.warnings.join("\n").contains("too large to format"));
    }

    #[test]
    fn says_how_far_away_a_time_is() {
        for (seconds, expected) in [
            (0.0, "now"),
            (0.4, "now"),
            (-0.4, "now"),
            (1.0, "in 1 s"),
            (-45.0, "45 s ago"),
            (3600.0, "in 1 h"),
            (3725.0, "in 1 h 2 min"),
            (-90_061.0, "1 d 1 h ago"),
            (400.0 * 86_400.0, "in 1 y 35 d"),
            (365.0 * 86_400.0 + 5.0, "in 1 y"),
        ] {
            assert_eq!(relative(seconds), expected, "{seconds}");
        }
    }

    #[test]
    fn survives_any_text_with_dots() {
        let pieces =
            ["", "=", "é", "eyJ", "e30", "bnVsbA", "Im4i", "+/", " ", "\u{feff}", "\"", "WzFd"];
        for a in pieces {
            for b in pieces {
                for c in pieces {
                    if let Ok(token) = decode(&format!("{a}.{b}.{c}")) {
                        check(&token.claims.unwrap_or_default(), NOW);
                    }
                    let _ = decode(&format!("{a}.{b}.{c}.{a}.{b}"));
                }
            }
        }
    }
}
