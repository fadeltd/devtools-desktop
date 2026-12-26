# DevTools Desktop: Phase 2

## Context

Phase 1 shipped the app shell with JSON, Diff and Base64. Phase 2 adds the encoding and auth tools: a JWT decoder, a URL encoder and decoder, and a hash and HMAC calculator. Two of them handle secrets, so this phase also brings the per-tool "Not saved" badge that Phase 1 postponed.

## Approaches

- **Port the web engines to Rust on the Phase 1 pattern (chosen):** keeps exact error positions, the original JSON digits and the warnings, and behaves like the web version. The cost is a second copy of the logic, which was accepted in Phase 1.
- **Use ready-made JWT and URL crates:** less code, but `jsonwebtoken` parses through `serde_json` values, and `percent-encoding` gives no error positions.

Hashing itself is never hand-written. It uses the RustCrypto crates `md-5`, `sha1`, `sha2` and `hmac`. `sha1` was not in the original list; it was approved because the web version has it and older checksums and webhooks still use it.

## Tools

**JWT Decoder**
- Shows the header, the payload, and the registered claims with UTC dates, relative times and a status: not expired, expired, not yet valid, no expiry or unreadable. The status updates while the token is on screen.
- Accepts `Bearer …`, a whole `Authorization:` line, quotes and wrapped lines. Errors point at the original paste. A bad part does not hide the good ones.
- Gives the web version's warnings, for example for `alg: none`, times in milliseconds and tokens that never expire.
- For an encrypted token, shows the header and the size of each part.
- Always says that the signature is not verified.
- JSON goes through the existing formatter, so digits and duplicate keys stay as sent.

**URL**
- Encodes and decodes a component (`encodeURIComponent`), a full URL (`encodeURI`) or form data (`URLSearchParams`), with the same output as those functions.
- Reports the position of a bad escape. "Skip malformed" leaves bad escapes as they are instead.
- Warns about input that is already encoded, double encoding, and a `+` that was kept.
- Escapes that decode to bytes that are not UTF-8 are an error, and the bytes can be saved as a file.

**Hash / HMAC**
- One tool with a switch. Shows MD5, SHA-1, SHA-256, SHA-384 and SHA-512 at once, for text or for the exact bytes of a file, as hex, uppercase hex, Base64 or Base64url.
- Checks a pasted hash in any of those formats, including `sha256=…`, `sha256-…` and `sha256sum` output.
- Points out a trailing newline, with an option to ignore one, and Windows line endings.
- The HMAC key is hidden by default and is read as text, hex or Base64.

**Secrets**
- The "Not saved" badge appears on JWT and in HMAC mode. JWT and Hash / HMAC have no Save button, so nothing from them can reach the disk.
- Clear also forgets the undo history, so the old secret cannot be brought back with undo.

## Out of scope

JWT signature verification, clock leeway and the example token; the URL query table; and the GitHub, Stripe and Slack webhook presets. The web version has them, but Phase 2 does not ask for them.

## Verification

The relevant web tests, the FIPS 180, RFC 1321, RFC 2202 and RFC 4231 vectors, window tests for each tool, `cargo test --workspace`, clippy with `-D warnings`, `cargo fmt --check`, `cargo deny check`, and a check of each tool in the running app. Nothing is pushed or tagged.
