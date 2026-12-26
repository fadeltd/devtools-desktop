# DevTools Desktop Phase 2 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task (Native execution). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a JWT decoder, a URL encoder and decoder, and a hash and HMAC calculator to the desktop app.

**Architecture:** Three pure engines in `devtools-core`, each with one UI file and one registry entry in `devtools-app`. Engines run through `Job`. Clock-dependent JWT checks take the time as an argument.

**Tech Stack:** Rust 1.101 (minimum 1.95), eframe/egui 0.38.1, `md-5` 0.11, `sha1` 0.11, `sha2` 0.11, `hmac` 0.13.

**Spec:** `docs/superpowers/specs/2026-12-26-desktop-phase-2-design.md`

## Global Constraints

- Run cargo with `/opt/homebrew/opt/rustup/bin` first on `PATH`.
- No new dependencies beyond the four hash crates. No network crates.
- JSON never goes through `serde_json::Value`. Invalid UTF-8 is never replaced.
- Positions are 1-based lines and character columns in the original paste.
- JWT and Hash / HMAC have no Save button. The badge text is exactly `Not saved`.
- Text from the user that is shown in a label is clipped; only `TextPane` shows text of any length.
- Commit messages carry no AI attribution. Nothing is pushed or tagged. `../devtools` is not changed.

## Review Focus

- A key pasted with its trailing newline, which a one-line field turns into a space: say that the space is part of the key (Task 5).
- Undo after Clear must not bring a token or key back (Tasks 5 and 6).
- A new token pasted while the old one is still ticking: the old status never shows next to the new token (Task 6).
- `%E9` from a Latin-1 site: a clear error and the bytes as a file, not a replacement character (Tasks 1 and 4).
- A multi-megabyte claim, algorithm name or number inside a token: clipped wherever it is shown in a label (Tasks 3 and 6).

---

### Task 1: URL engine

**Files:** Create `crates/devtools-core/src/url.rs`; modify `lib.rs`.

**Interfaces (produces):**
- `url::Variant { Component, FullUrl, Form }`
- `url::Output { text: String, warnings: Vec<String> }`
- `url::encode(input: &str, variant: Variant) -> Output`
- `url::decode(input: &str, variant: Variant, skip_malformed: bool) -> Result<Output, Failure>`
- `url::Failure { error: ToolError, bytes: Option<Vec<u8>> }`; `bytes` is set when every escape is well formed but the result is not UTF-8

- [ ] Port `codec.test.ts` and `convert.test.ts` as failing tests, except lone surrogates, which a Rust string cannot hold. Include the whole table of bad sequences with their positions, and `caf%E9` giving `bytes == b"caf\xe9"`.
- [ ] Run `cargo test -p devtools-core url`, expect failures. Implement: collect each run of escapes and let `str::from_utf8` find the bad ones, since `error_len` is the maximal subpart the web version reports. Expect PASS. Commit.

### Task 2: Hash engine

**Files:** Create `crates/devtools-core/src/hash.rs`; modify `lib.rs`, `Cargo.toml`.

**Interfaces (produces):**
- `hash::Algorithm { Md5, Sha1, Sha256, Sha384, Sha512 }` with `name() -> &'static str`; `hash::Digest { algorithm: Algorithm, bytes: Vec<u8> }`
- `hash::digests(data: &[u8]) -> Vec<Digest>`, `hash::hmacs(key: &[u8], data: &[u8]) -> Vec<Digest>`, both in enum order
- `hash::KeyEncoding { Text, Hex, Base64 }`, `hash::parse_key(key: &str, encoding: KeyEncoding) -> Result<Vec<u8>, ToolError>`
- `hash::Format { Hex, UpperHex, Base64, Base64Url }`, `hash::format(bytes: &[u8], format: Format) -> String`
- `hash::find(expected: &str, digests: &[Digest]) -> Result<Option<Algorithm>, ToolError>`; blank is `ErrorKind::Empty`
- `hash::Notes { crlf: usize, trailing_newlines: usize }`, `hash::inspect(text: &str) -> Notes`, `hash::without_final_newline(text: &str) -> &str`

- [ ] Port `digest`, `hmac`, `input` and `compare` tests as failing tests. Add the RFC 1321 MD5 vectors and the RFC 2202 HMAC-MD5 vectors.
- [ ] Run, expect failures. Implement with the RustCrypto crates and the existing Base64 engine. Expect PASS. Commit.

### Task 3: JWT engine

**Files:** Create `crates/devtools-core/src/jwt.rs`; modify `lib.rs`, `json.rs`.

**Interfaces:**
- Produces in `json.rs`: `pub(crate) fn members(json: &str) -> Option<Vec<(Cow<'_, str>, &str)>>`, the members of a valid top-level object with each value as written, or `None` for anything else
- `jwt::decode(input: &str) -> Result<Token, ToolError>`; it fails only for empty input or the wrong number of parts
- `jwt::Token { header: Option<Json>, payload: Option<Json>, algorithm: Option<String>, body: Body, claims: Option<Vec<Claim>>, errors: Vec<ToolError>, warnings: Vec<String> }`
- `jwt::Body { Signed { signature_bytes: Option<usize> }, Encrypted { sizes: Vec<(&'static str, usize)> } }`
- `jwt::Json { text: String, valid: bool }`
- `jwt::Claim { name: &'static str, label: &'static str, value: String, seconds: Option<f64>, date: Option<String> }`; dates read `2026-01-01 01:00:00 UTC`
- `jwt::check(claims: &[Claim], now: f64) -> Validity`, `Validity { status: Status, relative: Vec<Option<String>>, warnings: Vec<String> }`; `relative` is parallel to `claims`
- `jwt::Status { Valid, Expired, NotYetValid, NoExpiry, Unknown }`

- [ ] Port `jwt.test.ts` as failing tests, without skew and `exampleToken`. Add: an error position after `Bearer ` and a line wrap; duplicate claims shown twice, with the last one judged; an escaped claim name; dates before 1970 and on 29 February; a long `alg` clipped in warnings.
- [ ] Run, expect failures. Implement. Expect PASS. Commit.

### Task 4: URL tool

**Files:** Create `crates/devtools-app/src/tools/url.rs`; modify `tools/mod.rs`, `registry.rs`, tests in `app.rs`.

- [ ] Write failing window tests: encoding as text is typed; a bad escape shows its column; `caf%E9` offers "Save as file…"; Swap carries the result over.
- [ ] Implement like the Base64 tool: Encode / Decode, Swap, variant, and "Skip malformed" when decoding. Warnings are strips under the output. Ids `url-input`, `url-output`. Expect PASS. Commit.

### Task 5: Hash / HMAC tool

**Files:** Create `crates/devtools-app/src/tools/hash.rs`; modify `tools/mod.rs`, `registry.rs`, `widgets/controls.rs`, `widgets/text_pane.rs`, tests in `app.rs`.

**Interfaces (produces):** `controls::not_saved(ui: &mut Ui)`, the badge; `text_pane::forget_undo(ctx: &Context, id: &str)`.

- [ ] Write failing window tests: hashes of `abc`; a dropped file hashed byte for byte; a pasted hash names its algorithm; the trailing newline note and its option; HMAC of RFC 4231 case 2 with the badge visible, the key masked and no Save button; a bad hex key shows its position; a key ending in a space is pointed out; undo after Clear leaves the key empty.
- [ ] Implement. The job keeps the digests, so changing only the expected hash does not hash a large file again. Ids `hash-input`, `hash-key`, `hash-expected`. Expect PASS. Commit.

### Task 6: JWT tool

**Files:** Create `crates/devtools-app/src/tools/jwt.rs`; modify `tools/mod.rs`, `registry.rs`, tests in `app.rs`.

- [ ] Write failing window tests: a token shows its header, payload, claims, "Expired", "Signature not verified" and the badge, with no Save button; a bad payload still shows the header; an encrypted token shows its sizes; a token expires while on screen; undo after Clear leaves the token empty.
- [ ] Implement. One job holds the decoded token and its status together. Once a second, when idle, it runs `check` again on the same token. Id `jwt-input`. Expect PASS. Commit.

### Task 7: Docs and verification

**Files:** Modify `README.md`, `CLAUDE.md`, `Packager.toml`, `crates/devtools-app/Cargo.toml`, screenshots test in `app.rs`.

- [ ] Describe the new tools, and add the rule that tools for secrets show the badge and have no Save button.
- [ ] Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check` and `cargo deny check`. Draw and look at the screenshots.
- [ ] Launch the app and check each new tool. Commit.
- [ ] Have a fresh reviewer read the whole branch, and fix what holds up. Summarize and stop.
