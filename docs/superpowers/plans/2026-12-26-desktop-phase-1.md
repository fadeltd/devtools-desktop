# DevTools Desktop Phase 1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task (Native execution was approved with the design). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A native, offline desktop app with JSON, Diff and Base64 tools, backed by a reusable Rust engine crate and a release workflow.

**Architecture:** `devtools-core` holds pure functions with no UI and no I/O. `devtools-app` is an egui shell whose registry drives the sidebar and palette; each tool runs its engine on a background thread and draws the result through shared panes.

**Tech Stack:** Rust 1.101 (minimum 1.95), eframe/egui 0.38.1, rfd 0.18, arboard 3.7, similar 3.3, base64 0.23, serde_json 1.0.157, cargo-packager, cargo-deny.

**Spec:** `docs/superpowers/specs/2026-12-26-desktop-phase-1-design.md`

## Global Constraints

- `devtools-core` depends on no UI crate and does no I/O. `unsafe_code` is forbidden in both crates.
- No HTTP or TLS crate anywhere in the dependency tree. eframe's `persistence` feature stays off.
- Columns are 1-based and count characters, not bytes.
- Text over 1 MiB is read-only in a row-virtualised viewer. Files over 100 MiB are refused before being read.
- Colours: bg `#121316`, surface `#1c1d22`, surface-2 `#24252c`, border `#2d2e37`, border-strong `#3e404d`, fg `#ededed`, muted `#8b8d98`, faint `#52545d`, accent `#38bdf8`, add `#22c55e`, del `#ef4444`, warn `#f59e0b`, gutter `#16171b`. Accent only for focus and active state. No shadows or gradients.
- Markdown is never hard-wrapped. Commit messages carry no AI attribution. Nothing is pushed or tagged.

## Review Focus

- A UTF-8 file with a byte-order mark, common from Windows: JSON parses it and positions are not shifted (Task 1).
- A lone surrogate escape such as `"\ud800"`: valid JSON, so it is kept as written, also as a sorted key (Task 1).
- A UTF-16 or binary file opened in JSON or Diff: a clear error, and the existing input is untouched (Task 4).
- Clearing or editing while a slow result is still computing: the old result never appears afterwards (Task 4).
- A multi-megabyte file on a single line: shown clipped, copied and saved in full (Task 4).

---

### Task 1: Errors, positions and the JSON engine

**Files:** Create `crates/devtools-core/src/{lib,error,position,json}.rs`, tests inline in each module.

**Interfaces (produces):**
- `Position { line: usize, column: usize }`, `Position::at(text: &str, byte_offset: usize) -> Position`
- `ErrorKind { Empty, Invalid, NotUtf8 }`, `ToolError { kind, message: String, hint: Option<&'static str>, position: Option<Position> }`, implements `Display` and `Error`
- `json::Style { Two, Four, Tab, Minified }`, `json::Options { style: Style, sort_keys: bool }`
- `json::format(input: &str, options: &Options) -> Result<Formatted, ToolError>`, `Formatted { text: String, lossy: Vec<LossyNumber>, lossy_total: usize }`, `LossyNumber { literal: String, as_double: String, position: Position }`; `lossy` holds at most 100

- [ ] Write failing tests: each style; `{}` and `[]` stay compact; `1e5`, `1.0`, `-0` and `"\u00e9"` unchanged; duplicate keys kept; key order kept unsorted; sort is deep, natural (`a2` < `a10`) and leaves arrays alone; empty input is `ErrorKind::Empty`; `{"a":1,}` reports line 1 column 8; an error after `é` and after CRLF lines counts characters; an unterminated object reports the end of the input; BOM; lone surrogate; 100,000 nested arrays minify and 100,000 nested objects sort without a stack overflow; `9007199254740992` not flagged, `9007199254740993` and `12345678901234567890` flagged, digits inside strings not flagged.
- [ ] Run `cargo test -p devtools-core`, expect failures.
- [ ] Implement. Validate with `serde_json::from_str::<IgnoredAny>`, whose scan is iterative and checks grammar. Then one lexer over the validated text feeds a writer. Sorting builds spans with an explicit stack, not recursion. Lossy check: `format!("{:.0}", literal.parse::<f64>())` compared with the literal.
- [ ] Run tests, expect PASS. Commit.

### Task 2: Diff engine

**Files:** Create `crates/devtools-core/src/diff.rs`.

**Interfaces (produces):**
- `diff::compare(old: &str, new: &str, limit: Duration) -> Diff`. It cannot fail, so it returns no `Result`.
- `Diff { rows: Vec<Row>, stats: Stats, approximate: bool, only: Option<OnlyDifference> }`, `Stats { added, removed, changed }` with `Display` giving `+1 −2 ~3` or `identical`, `OnlyDifference { LineEndings, FinalNewline }`
- `Row { kind: RowKind, old_line: Option<usize>, new_line: Option<usize>, segments: Vec<Segment> }`, `RowKind { Same, Removed, Added }`, `Segment { text: String, emphasized: bool }`. Rows carry no line terminator.

- [ ] Write failing tests: identical; one changed word is the only emphasized segment on each side and counts `~1`; pure insert `+1`; replace of 1 line by 3 counts `~1 +2`; `"a\nb\n"` gives 2 rows, not 3; CRLF against LF sets `LineEndings`; `"a"` against `"a\n"` sets `FinalNewline`; both empty; one side empty; 20,000 scattered edits finish within the limit plus overhead; rebuilding each side from the rows gives its original lines.
- [ ] Run, expect failures. Implement with `TextDiff::configure().timeout(limit).diff_lines` and inline changes under the same deadline. Run, expect PASS. Commit.

### Task 3: Base64 engine

**Files:** Create `crates/devtools-core/src/base64.rs`.

**Interfaces (produces):**
- `base64::EncodeOptions { url_safe: bool, padding: bool }`, `base64::encode(bytes: &[u8], options: &EncodeOptions) -> String`
- `base64::decode(input: &str) -> Result<Vec<u8>, ToolError>`, `base64::utf8(bytes: Vec<u8>) -> Result<String, NotText>`, `NotText { bytes: Vec<u8>, error: ToolError }`

- [ ] Write failing tests: RFC 4648 vectors; `é😀日本` both ways; `??>` URL-safe; unpadded input; line-wrapped input; empty input; `ab$d` on line 2 reports its original line and column; mixing `+` and `-` is an error at the later one; one leftover character is an error; `=` in the middle is an error; bytes `ff fe` give `NotUtf8` and return the bytes; all 256 byte values round-trip.
- [ ] Run, expect failures. Implement: strip whitespace, choose the alphabet, locate the first bad character in the original text, decode with `DecodePaddingMode::Indifferent`. Run, expect PASS. Commit.

### Task 4: App foundations

**Files:** Create `crates/devtools-app/src/{main,app,registry,theme,palette,job,files}.rs`, `widgets/{mod,document,viewer,input,controls}.rs`.

**Interfaces (produces):**
- `Job<T>`: `submit(&mut self, ctx, f: impl FnOnce() -> T + Send + 'static)`, `poll(&mut self)`, `clear(&mut self)`, `result(&self) -> Option<&T>`, `busy(&self) -> bool`
- `Document::new(text: String)`, `line_count()`, `line(i) -> &str` without terminator, `clipped_line(i) -> (&str, usize)` at most 2,000 characters plus the count left out, `text() -> &Arc<str>`
- `files::read(path) -> Result<Vec<u8>, String>` (refuses over 100 MiB), `files::to_text(bytes) -> Result<String, String>` (strips a BOM)
- `InputPane`: `set_text`, `clear`, `shared() -> Arc<str>`, `ui(...) -> bool` (changed)
- `trait Tool { fn ui(&mut self, ui: &mut egui::Ui); fn accept_file(&mut self, ctx: &egui::Context, file: OpenedFile); }`, `ToolDef { title, blurb, keywords, create: fn() -> Box<dyn Tool> }`, `TOOLS: &[ToolDef]`
- `palette::matches(query: &str) -> Vec<usize>`

- [ ] Write failing tests for the logic: `Job` never yields a superseded or cleared result; `Document` line counts for `""`, `"a\n"`, CRLF, and clipping on a character boundary; `files::to_text` rejects UTF-16 and strips a BOM; palette matching by title and keyword, title first.
- [ ] Implement, plus theme and shell, which are checked by eye in Task 7. Run tests, expect PASS. Commit.

### Task 5: The three tools

**Files:** Create `crates/devtools-app/src/tools/{mod,json,diff,base64}.rs`; modify `registry.rs`.

- [ ] JSON: style and sort controls, error with position, lossy-number notice, swap moves output to input.
- [ ] Diff: two inputs above a unified result with line numbers, stats, swap sides.
- [ ] Base64: encode/decode, URL-safe and padding toggles, encodes dropped binary files, offers **Save as file** for non-text bytes, swap flips direction and carries the output over.
- [ ] Run `cargo test --workspace` and clippy. Launch once. Commit.

### Task 6: CI, packaging and docs

**Files:** Create `deny.toml`, `.github/workflows/{ci,release}.yml`, `crates/devtools-app/{Packager.toml,entitlements.plist}`, icons, `README.md`, `CLAUDE.md`, `NOTICE`.

- [ ] `cargo deny check` passes, and fails when `ureq` is added temporarily.
- [ ] `actionlint` passes. Asset names match the spec's table. A tag build without Apple secrets fails; a manual run publishes nothing.
- [ ] Commit.

### Task 7: Verification

- [ ] Every command and manual check in the spec's Verification section, with evidence. Then one fresh reviewer over the whole branch, fixes, summary, stop.
