# DevTools Desktop: Phase 1

## Context

`devtools_rust_desktop_prompt.md` asks for a standalone, offline, MIT-licensed desktop version of devtools.fadeltd.dev in pure Rust, built in phases in its own repo. The site already works offline through a service worker, so this app exists to be a real native app and to provide Rust engines that a CLI can reuse later.

Phase 1 is the app shell, three tools (JSON, Diff, Base64) and a release workflow. Then I stop for your review.

**Your decisions**
- Pure Rust with `eframe`/`egui`, as written. You accept that engine fixes have to be made in both repos.
- Install rustup for the toolchain.
- Notarize macOS releases from the start.

**Approaches considered**
- **egui with Rust engines (chosen):** native, reusable engines, but a second copy of the logic.
- **Tauri around the existing site:** every tool on day one, but not pure Rust and no Rust engines.
- **Rust library and CLI first:** lowest risk, but delays the app.

## Where the work happens

- New local repo: `/Users/fadeltd/Personal/opensource/devtools-desktop`.
- **I will not create the GitHub repo, push, or tag.** `fadeltd/devtools-desktop` does not exist yet; publishing it is your call after review.
- Nothing changes in the `devtools` repo. The download link waits until a release exists.

## Layout

```
Cargo.toml  rust-toolchain.toml  deny.toml  LICENSE  NOTICE  README.md  CLAUDE.md
crates/devtools-core/src/   lib.rs  error.rs  position.rs  json.rs  diff.rs  base64.rs
crates/devtools-app/src/    main.rs  app.rs  registry.rs  theme.rs  palette.rs  job.rs
                            widgets/ (text pane, viewer, toolbar)   tools/ (json, diff, base64)
crates/devtools-app/assets/ fonts and their OFL licences, icons
.github/workflows/          ci.yml  release.yml
```

Versions checked today: eframe/egui 0.38.1 (needs Rust 1.95), rfd 0.18, arboard 3.7, similar 3.3, base64 0.23, serde_json 1.0.157.

## Engines (`devtools-core`)

No UI dependencies. Typed options in, `Result<T, ToolError>` out. `ToolError` carries a message, an optional hint and an optional line/column. Columns count characters, not bytes. Behaviour follows the TypeScript engines in `packages/core/src/{json,diff,base64,text}`, and I port their relevant test cases.

**JSON**
- `serde_json` validates and gives the error position. The output is then written from the original tokens, so formatting changes only whitespace.
- This is deliberate: `serde_json`'s `arbitrary_precision` rewrites `1e5` as `1e+5`, and its `Value` drops duplicate keys.
- Options: 2 spaces, 4 spaces, tabs or minify, plus sort keys. Sorting is deep, in natural order (`a2` before `a10`), and never reorders arrays.
- Large integers keep every digit. A warning lists the ones a JavaScript number would change, using an exact comparison so `9007199254740992` is not a false alarm.

**Diff**
- `similar` line diff with word-level highlights and a time limit, so a bad input cannot hang it. If the limit is hit, the result is marked approximate.
- Counts match the site: `+added −removed ~changed`.
- Says so when the only difference is line endings or a final newline.

**Base64**
- Standard and URL-safe, with optional padding. Decoding ignores whitespace and detects the alphabet.
- Invalid characters are reported at their position in the original paste.
- Decoded bytes that are not UTF-8 produce an error plus **Save as file**, never replacement characters.

## App (`devtools-app`)

- **Registry:** one list drives both the sidebar and the palette, like the site's `src/lib/registry/index.ts`. Adding a tool means one engine, one UI file and one entry.
- **Shell:** sidebar, split panes, and `Cmd/Ctrl+K` palette with arrows, Enter and Esc. Panes stack in a narrow window.
- **Actions:** copy, paste, clear, swap, open file, save output, and file drop. Swap flips encode/decode in Base64, swaps sides in Diff, and moves output to input in JSON.
- **Theme:** the tokens from `src/styles/global.css` (`#121316`, `#1c1d22`, `#24252c`, `#2d2e37`, accent `#38bdf8`), 28px controls, 4px/6px radii, no shadows. Bundled Inter and JetBrains Mono as TTF, since egui cannot load the site's woff2 files. Other scripts and emoji fall back to system fonts.
- **Never freezes:** engines run on a background thread, only when input changes, and the newest result wins. Text over 1 MiB switches to a read-only viewer that draws only visible rows and clips very long lines. Copy and save always use the full text. Files over 100 MiB are refused.
- **Nothing on disk:** eframe's `persistence` feature stays off, so the app writes only files you explicitly save. The footer says "Offline · Nothing saved". The per-tool "Not saved" badge arrives with JWT in Phase 2.
- **No network, enforced:** `cargo-deny` fails CI if an HTTP or TLS crate enters the dependency tree, or a licence is incompatible with MIT distribution.

## Release workflow

Runs on `v*` tags. A manual run builds unsigned test artifacts without publishing.

| Platform | Output | Note |
|---|---|---|
| macOS | `DevTools-macos-universal.dmg` | One file for Apple Silicon and Intel, because a browser cannot reliably tell them apart |
| Windows | `DevTools-windows-x64-setup.exe` | Unsigned, so SmartScreen will warn |
| Linux | `DevTools-linux-x64.AppImage` and `.deb` | Built on `ubuntu-22.04`, not `ubuntu-latest`, so it runs on older distributions |

- Packaging uses `cargo-packager`, which signs, notarizes and staples the macOS app. The workflow then notarizes and staples the DMG.
- A final job creates the GitHub Release only after every platform succeeds, with checksums, so `releases/latest` is never half-filled.
- A tag build fails if the Apple secrets are missing, rather than shipping an unsigned Mac app.
- `ci.yml` runs tests, clippy, formatting and `cargo-deny` on all three systems.
- Same workflow rules as this repo: no `${{ }}` inside `run:` scripts, no early-exiting readers under `pipefail`.

**What you need to do before the first tag** (I never handle these credentials)
1. Have a paid Apple Developer membership and create a **Developer ID Application** certificate. This Mac has only an Apple Development one.
2. Create an App Store Connect API key for notarization.
3. Add both as GitHub secrets. The README will list the exact names and commands.

## Steps

1. Install rustup through Homebrew, leaving Homebrew's Rust in place, and add the Intel Mac target. I put rustup first on `PATH` only in my own commands, and give you the `~/.zshrc` line to add.
2. Create the repo and workspace. Commit this design to `docs/superpowers/specs/`, then write the detailed task plan with the writing-plans skill. I recommend Native execution, since there are fewer than 8 tasks.
3. `devtools-core`: errors and positions, then JSON, Diff and Base64, tests first.
4. App shell: theme, fonts, registry, sidebar, palette, panes, background jobs.
5. Wire in the three tools.
6. CI, release workflow, packaging, README, licences.
7. Verify, summarize and stop.

## Verification

- `cargo test --workspace`, covering: CRLF, trailing newlines with no phantom line, invalid UTF-8, empty input, malformed JSON positions (including after multi-byte characters and at end of file), `1e5` and `1.0` unchanged, duplicate keys kept, `2^53` boundaries, very deep nesting, unpadded and mixed-alphabet Base64.
- `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, `cargo deny check`, `actionlint`.
- `cargo build --release`, launch the app, and check each tool, the palette, file drop, a 20 MB JSON file, and Japanese and emoji text, with screenshots.
- While the app runs, confirm with `lsof` that it opens no network connections, and that it leaves no files in `~/Library`.
- Build the universal DMG locally, unsigned, and check it contains both architectures.
- **Not verifiable in Phase 1:** notarization, and the Windows and Linux builds. They need the GitHub repo and your Apple secrets. After you push, a manual workflow run tests the builds, and the first tag tests signing.

## Out of scope

Phases 2 to 4, the CLI, the site's download link, auto-update, Windows signing, and the site's extra features in these tools (JSON auto-fix and tree view, diff ignore options and patches, Base64 image and data URI handling).
