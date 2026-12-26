# DevTools Desktop: Phase 3

## Context

Phases 1 and 2 shipped the shell and six tools. Phase 3 adds the three "Formats & Lists" tools: a YAML / TOML / JSON converter, List Tools, and Text / Word Stats. They follow the Phase 2 pattern and behave like the engines in `../devtools/packages/core/src/{yaml-toml,list,text-stats}`.

## Approaches

- **Port the web engines, with libraries for parsing and Unicode (chosen).** Keeps error positions, big integers and the difference between `1` and `1.0`.
- **Convert through `serde` values.** Less code, but it loses all three, and TOML integers over 64 bits fail.
- **Port the full 15-step list pipeline.** Matches the web screen, but Phase 3 lists only sort, dedupe, trim and strip `\r`.

New dependencies in `devtools-core` (none does networking; the licences are already allowed in `deny.toml`):

| Crate | For | Why this one |
|---|---|---|
| `granit-parser` | Reading YAML | Every node has a position; also reports `%YAML 1.1`, tags and unknown aliases |
| `toml` (`parse`, `preserve_order`) | Reading TOML | Integers keep their digits at any size |
| `icu_collator`, `icu_segmenter`, `icu_normalizer`, `icu_properties` | Sorting, words and sentences, NFC, letter classes | Same Unicode rules as `Intl` in browsers, including word lists for Chinese, Japanese and Thai |

The ICU data makes the app larger. I will measure by how much and report it.

## Tools

**YAML / TOML / JSON** (`convert/`)
- From: Auto, YAML, JSON or TOML. To: YAML, JSON or TOML. Indent: 2 or 4 spaces, plus tabs and minified for JSON. Swap moves the result to the input. It is off while one document of several is picked, because the others would be lost.
- Auto-detection tries JSON, then TOML, then YAML. For broken input it shows the errors of the format the text looks like.
- A stream with several YAML documents becomes a JSON array, or you pick one document. TOML needs a pick.
- **Same format in and out:** says "This is already YAML" and converts nothing. Errors in the input are still shown.
- Errors have a line, column and excerpt: syntax errors, duplicate YAML keys, unknown aliases, custom tags, and `null` for TOML (with its path).
- Warnings and notes as on the web: `no`/`on`, `0755` and `22:22` under YAML 1.1, resolved aliases and merge keys, dropped comments, dates written as text, integers JavaScript would round, NaN, and JSON with comments.
- YAML output quotes text that an older YAML 1.1 reader would misread.

**List Tools** (`list.rs`)
- Fixed order: trim, then duplicates, then sort. No reordering and no other operations.
- Trim: start, end, repeated inner spaces. Duplicates: keep all, remove (keep first or last), only repeated, only unique, or with counts. Sort: off, natural, alphabetical, code point or length; descending; blank lines in order, first, last or removed. One "Case-sensitive" switch covers duplicates and sorting.
- Strip `\r` is on by default. When off, the original line endings are kept; mixed endings become `\n`, with a warning.
- `a\nb\n` is two lines. The final line break is kept but never becomes a blank line.
- Starts like the web: natural sort on, everything else off. Shows lines in and out, and warns about lines that differ only in Unicode form.

**Text Stats** (`text_stats.rs`)
- Characters (as people count them, without whitespace, code points, UTF-16 units, bytes, and by class), words, unique words, average and longest word, lines, sentences, paragraphs, longest line, reading and speaking time.
- The 25 most frequent words or 2- or 3-word phrases, with options for common words and minimum length.
- "Copy stats" copies the summary.

**Where the desktop differs from the web on purpose**
- Numbers keep the digits they were written with: JSON `1.0` stays `1.0` in YAML and TOML, where the web writes `1`. Exponents may be respelled for YAML 1.1 readers, with the same value.
- A duplicate key in JSON gives a warning. The web keeps the last one silently.
- An alias bomb is stopped by the size it would expand to, not by the number of aliases, so a normal file with over 100 references still converts.
- Sorting uses the standard Unicode order, not the order of the user's language. Code point order compares code points, where the web compares UTF-16 units, so emoji sort last.
- Keys that look like numbers keep their place. JavaScript moves them to the front.
- Dates keep the precision they were written with. The web adds `.000`.
- A list or a map as a YAML key is an error. The web turns it into text.
- Half of a `\u` escape pair in JSON is an error, because it is not a character.
- JSON with comments is recognised without choosing JSON first. The web reads some of it as YAML.
- YAML output puts text with tabs, or with line breaks at either end, in double quotes. The value is the same.
- A list with no lines left is empty. The web keeps the final line break.
- `a\r\nb` is one paragraph. The web counts two, which is a bug there.
- Text that looks like JSON but is only valid as YAML, such as `{"a":1 "b":2}`, is converted with a warning. The web says nothing.
- A number such as `08901` gets a note that its zero is lost. The web has that note only for octal digits.
- A file with nothing but comments is empty when the format is detected. The web reads it as TOML and writes `{}`.
- Comments after a value in TOML are noted as dropped, too. The web only sees whole lines.
- "Keep the last one" also applies to "Only repeated lines" and "Count", and a counted blank line is still blank to "Blank lines". On the web both are ignored.
- Chinese, Japanese and Thai word breaks depend on the version of the Unicode data, so a few differ.

**Out of scope:** YAML to YAML formatting, the other 11 list operations, chained steps and shareable links.

## Verification

With `/opt/homebrew/opt/rustup/bin` first on `PATH`:

- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo fmt --check`
- `cargo deny check`
- Run the same samples through the web engine, read-only, and compare. Every difference must be in the list above.
- Time large inputs, and look at the screenshots of the new tools.
- Launch the release app and check each new tool: typing, opening a CRLF file, an error, Copy and Clear, and Swap in the converter.
- One fresh reviewer (Opus) reads the whole branch; I fix what holds up and run the checks again.

Then I summarize and stop. Nothing is pushed or tagged, and no pull request is opened.
