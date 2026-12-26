# DevTools Desktop Phase 3 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task (Native execution). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a YAML / TOML / JSON converter, list tools and text statistics to the desktop app.

**Architecture:** Three pure engines in `devtools-core`, each with one UI file and one registry entry in `devtools-app`. Engines run through `Job`. The converter reads every format into one value tree that keeps digits and byte offsets, then writes the target from it.

**Tech Stack:** Rust 1.101 (minimum 1.95), eframe/egui 0.38.1, `granit-parser` 3, `toml` 1.2, `toml_writer` 1.2, ICU4X 2.4 (`icu_collator`, `icu_segmenter`, `icu_normalizer`, `icu_properties`).

**Spec:** `docs/superpowers/specs/2026-12-26-desktop-phase-3-design.md`

## Global Constraints

- Run cargo with `/opt/homebrew/opt/rustup/bin` first on `PATH`.
- No new dependencies beyond the seven listed. No network crates.
- JSON never goes through `serde_json::Value`. Numbers keep the digits they were written with.
- Positions are 1-based lines and character columns in the original text.
- Text from the user that is shown in a label is clipped; only `TextPane` shows text of any length.
- Commit messages carry no AI attribution. Nothing is pushed or tagged. `../devtools` and `feat/mac-app-store` are not changed.

## Review Focus

- A config file with Windows line endings: positions stay right, and no `\r` ends up inside values (Task 4).
- Text that looks like something else in YAML (`no`, `0755`, `~`, `1e3`, `- x`, a trailing space, several lines) reads back as the same text (Task 5).
- Very deep nesting or an alias bomb: an error, not a crash or a full memory (Task 4).
- Swap after a multi-document or failed conversion: the input is never lost (Task 6).
- One word or line of several megabytes: clipped wherever it is shown in a label (Task 6).

---

### Task 1: List engine

**Files:** Create `crates/devtools-core/src/list.rs`; modify `lib.rs`, `Cargo.toml`.

**Interfaces (produces):**
- `list::Options { trim: Trim, duplicates: Duplicates, keep_last: bool, sort: Option<Sort>, descending: bool, blanks: Blanks, case_sensitive: bool, strip_cr: bool }`; `Default` is natural sort, strip `\r`, everything else off
- `list::Trim { start: bool, end: bool, inner: bool }`
- `list::Duplicates { Keep, Remove, OnlyRepeated, OnlyUnique, Count }`
- `list::Sort { Natural, Alphabetical, CodePoint, Length }`, `list::Blanks { InOrder, First, Last, Remove }`
- `list::run(input: &str, options: &Options) -> Output`
- `list::Output { text: String, lines_in: usize, lines_out: usize, ending: Ending, lookalikes: usize }`, `list::Ending { Lf, CrLf, Cr, Mixed }`

- [ ] Port `lines.test.ts` and the sort, dedupe, trim and Unicode-form tests as failing tests. Add: CRLF kept or stripped; a final line break never becomes a blank line under each sort.
- [ ] Run `cargo test -p devtools-core list`, expect failures. Implement. Expect PASS. Commit.

### Task 2: Text statistics engine

**Files:** Create `crates/devtools-core/src/text_stats.rs`; modify `lib.rs`.

**Interfaces (produces):**
- `text_stats::analyze(text: &str) -> Stats`, with the web version's fields in snake case, flat
- `text_stats::frequencies(text: &str, options: &FrequencyOptions) -> Vec<Phrase>`; `FrequencyOptions { size: usize, ignore_common: bool, min_length: usize, limit: usize }`, `Phrase { text: String, count: usize, share: f64 }`
- `text_stats::duration(seconds: f64) -> String`

- [ ] Port `stats.test.ts` and `frequency.test.ts` as failing tests. Implement. Expect PASS. Commit.

### Task 3: Converter values, JSON and TOML reading

**Files:** Create `crates/devtools-core/src/convert/{mod,value,json,toml}.rs`; modify `json.rs`, `lib.rs`.

**Interfaces (produces):**
- `convert::Format { Json, Yaml, Toml }` with `name() -> &'static str`
- `convert::Options { from: Option<Format>, to: Format, style: json::Style, document: Option<usize> }`
- `convert::convert(input: &str, options: &Options) -> Conversion`
- `convert::Conversion { detected: Option<Format>, documents: usize, outcome: Outcome }`
- `convert::Outcome { Empty, SameFormat, Converted { text: String, warnings: Vec<String>, notes: Vec<String> }, Failed(Vec<ToolError>) }`
- Internal: `Node { at: usize, value: Value }`; `Value { Null, Bool(bool), Int(String), Float(String), Date(String), String(String), List(Vec<Node>), Map(Vec<(String, Node)>) }`

- [ ] Port the JSON and TOML reading tests as failing tests. Add: duplicate JSON keys warn; nesting past the limit is an error. Implement. Expect PASS. Commit with Task 4.

### Task 4: YAML reading

**Files:** Create `crates/devtools-core/src/convert/yaml.rs`.

- [ ] Port the "YAML specifics", "positioned errors" and "auto-detection" tests. Add: CRLF positions, 200 references to one anchor convert, a ten-level alias bomb is refused.
- [ ] Implement the 1.2 core schema, `%YAML 1.1`, merge keys, tags, anchors and the notes. Expect PASS. Commit.

### Task 5: Writing JSON, YAML and TOML

**Files:** Modify `crates/devtools-core/src/convert/{mod,json,yaml,toml}.rs`.

- [ ] Port the round-trip and output tests. Add a generated round trip of random values through each format, and one over a list of awkward strings.
- [ ] Implement. Expect PASS. Compare the output for sample files with the web engine. Commit.

### Task 6: Tool screens

**Files:** Create `crates/devtools-app/src/tools/{convert,list,text_stats}.rs`; modify `tools/mod.rs`, `registry.rs`, `widgets/controls.rs`, tests in `app.rs`.

- [ ] For each tool, write failing window tests, implement, expect PASS, commit:
  - **List:** typing sorts; a CRLF file loses its `\r` and keeps it with the option off; removing duplicates shows lines in and out. Ids `list-input`, `list-output`.
  - **Text Stats:** counts and frequencies appear; a word of 1 MB is clipped; Clear empties the results. Id `stats-input`.
  - **Converter:** YAML typed becomes JSON; a null for TOML shows its line; the same format is explained; a multi-document stream offers a choice of document; Swap carries the result over and keeps the input after an error. Ids `convert-input`, `convert-output`.

### Task 7: Docs and verification

**Files:** Modify `README.md`, `Packager.toml`, `crates/devtools-app/Cargo.toml`, screenshots and timings tests in `app.rs`.

- [ ] Describe the new tools. Run the four checks. Draw and look at the screenshots, and time large inputs.
- [ ] Launch the app and check each new tool. Commit.
- [ ] Have a fresh reviewer read the whole branch, and fix what holds up. Summarize and stop.
