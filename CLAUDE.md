# DevTools Desktop

An offline desktop developer toolbox in Rust, the companion to devtools.fadeltd.dev. **Nothing the user pastes ever leaves the machine**, and nothing is written to disk unless they save it.

## Commands

| Command | What |
|---|---|
| `cargo run --release -p devtools-app` | Run the app |
| `cargo test --workspace` | All tests |
| `cargo clippy --workspace --all-targets -- -D warnings` | Lint |
| `cargo deny check` | Licences, advisories and banned network crates |
| `cargo test -p devtools-app screenshots -- --ignored` | Draw every tool into `target/screenshots` |
| `python3 scripts/app-store-screenshots.py [folder]` | Draw the Mac App Store screenshots into `docs/app-store`; needs Pillow |
| `cargo test --release -p devtools-app timings -- --ignored --nocapture` | Time large inputs |
| `scripts/package-macos.sh` | Build the disk image; needs `cargo-about` and `cargo-packager` |

## Rules

- **Adding a tool** is an engine in `crates/devtools-core`, a UI in `crates/devtools-app/src/tools`, and one entry in `registry.rs`. If something else needs editing, fix the abstraction.
- **Engines are pure:** no UI crate, no I/O, no global state. All logic worth testing goes there.
- **No network, ever.** `deny.toml` bans HTTP and TLS crates. Do not loosen it.
- **Never enable eframe's `persistence` feature.** The footer says "Nothing saved", and it has to stay true.
- **Tools for secrets** show `controls::not_saved`, have no Save button, and call `forget_undo` for every field on Clear.
- **Engines run through `Job`**, never on the UI thread.
- **Never lay out large text in a `TextEdit`.** `TextPane` switches to the row viewer by itself; use it.
- **Never replace invalid UTF-8.** Return an error, and offer the bytes as a file.
- **JSON formatting changes whitespace only.** Do not go through `serde_json::Value`: it drops duplicate keys, and `arbitrary_precision` rewrites `1e5`.
- **Dark only, no shadows or gradients.** `theme::ACCENT` is for focus and active state; green, red and amber are for diff and validation.
- **Behaviour follows the web version** (`packages/core` in `fadeltd/devtools`). A fix to an engine probably belongs in both.
- Never hard-wrap prose in Markdown.
- Never write `${{ }}` in a workflow `run:` script; pass values through `env:`. Run `actionlint` after changing a workflow.
