# DevTools Desktop

An offline developer toolbox for macOS, Windows and Linux, written in Rust. It is the desktop companion to [devtools.fadeltd.dev](https://devtools.fadeltd.dev).

**Nothing you paste leaves your machine.** The app makes no network requests: no telemetry, no update checks. It writes nothing to disk except files you choose to save. (macOS keeps its own cache of the app's compiled graphics code, as it does for every app. It contains nothing you typed.)

![The JSON Formatter, with a compact order on the left and the same order formatted on the right](docs/app-store/01-json.png)

| | |
|---|---|
| ![The Diff Checker, with changed words highlighted in red and green](docs/app-store/02-diff.png) | ![The JWT Decoder, showing a token's header, payload and expiry](docs/app-store/03-jwt.png) |
| ![YAML / TOML / JSON, converting YAML with anchors to JSON](docs/app-store/04-convert.png) | ![Hash / HMAC, showing that a file matches a pasted SHA-256 checksum](docs/app-store/06-hash.png) |
| ![List Tools, with a list of servers sorted and its duplicates removed](docs/app-store/07-list.png) | ![Text Stats, counting the characters, words and lines of a release note](docs/app-store/08-stats.png) |

## Tools

- **JSON Formatter:** pretty-print, minify, sort keys and validate, with the line and column of any error. Only whitespace changes, so `1e5`, `1.0` and 20-digit integers come out exactly as they went in. It tells you which integers JavaScript would get wrong.
- **Diff Checker:** a line diff with changed words highlighted. Differences in line endings are reported once instead of marking every line.
- **Base64:** standard and URL-safe, for text and for any file. Bytes that are not text are offered as a file, never shown with replacement characters.
- **JWT Decoder:** the header, the payload and the registered claims with readable dates, and whether the token has expired. It accepts a whole `Authorization` header, and warns about unsigned tokens and times in milliseconds. It does not verify signatures.
- **URL Encoder:** percent-encode and decode a component, a full URL or form data, exactly as `encodeURIComponent`, `encodeURI` and `URLSearchParams` do. It shows where a bad escape is, and warns about text that is encoded twice.
- **Hash / HMAC:** MD5, SHA-1, SHA-256, SHA-384 and SHA-512 of text or of any file, with or without a key. Paste a hash you expect, and it says which one matches. It points out the line break at the end that `echo` adds.
- **YAML / TOML / JSON:** convert between any two of them. It works out the input format, points at every error, and resolves YAML anchors and merge keys. Numbers keep all their digits. It says what a conversion drops, such as comments, and quotes text such as `no` and `0755` that older YAML parsers misread.
- **List Tools:** sort lines (`item9` before `item10`), remove or count duplicates, trim, and turn Windows line endings into `\n`. A final line break never becomes a blank line.
- **Text Stats:** characters, words, sentences, lines, bytes and reading time, and the most frequent words or phrases. It counts an emoji as one character, and finds words in Chinese, Japanese and Thai.

Tools that handle secrets, JWT Decoder and HMAC, are marked **Not saved** and have no Save button. **Clear** also removes the undo history, so nothing can bring the secret back.

Press `Cmd+K` or `Ctrl+K` to jump between tools. Drop a file on the window to open it, or use **Open…** (dropping files does not work under Wayland on Linux). Files can be up to 100 MB (10 MB per side in Diff); text over 256 KB opens read-only.

Pasting turns Windows line breaks (`\r\n`) into `\n`, as browsers do. Open the file instead when they matter, for example to compare line endings or to encode the exact bytes.

## Install

Download the latest version from [Releases](https://github.com/fadeltd/devtools-desktop/releases/latest).

| System | File |
|---|---|
| macOS 11 or later, Apple Silicon or Intel | `DevTools-macos-universal.dmg` |
| Windows 10 or later, 64-bit | `DevTools-windows-x64-setup.exe` |
| Linux, 64-bit | `DevTools-linux-x64.AppImage` or `DevTools-linux-x64.deb` |

The Windows installer is not signed yet, so SmartScreen warns about it. Choose **More info**, then **Run anyway**.

## Build from source

You need [rustup](https://rustup.rs), which installs the right Rust version by itself.

```sh
cargo run --release -p devtools-app
cargo test --workspace
```

The code is two crates. `crates/devtools-core` holds the engines: pure functions with no UI and no I/O. `crates/devtools-app` is the window, built with [egui](https://github.com/emilk/egui).

## Releasing

1. Set the same version in `Cargo.toml` and `Packager.toml`, and commit.
2. Push a tag such as `v0.1.0`. The Release workflow tests, builds and signs everything, then publishes the release once all platforms have succeeded.

To try the packages first, run the Release workflow by hand from the Actions tab. That builds them unsigned and publishes nothing.

### Mac App Store screenshots

The screenshots in [docs/app-store](docs/app-store) are 2880 × 1800, numbered in upload order. To draw them again from the current code, on a Mac with Python 3:

```sh
python3 -m pip install Pillow
python3 scripts/app-store-screenshots.py
```

This replaces the images. Pass a folder to write them somewhere else. The captions are in the script, and the sample data is in the `store_shots` test in `crates/devtools-app/src/app.rs`.

### Signing for macOS

A tagged release fails without these repository secrets. They need a paid Apple Developer membership.

1. In Xcode, open **Settings > Accounts > Manage Certificates** and create a **Developer ID Application** certificate. In Keychain Access, export it with its private key as a `.p12` file with a password.
2. In App Store Connect, open **Users and Access > Integrations** and create a team API key with the Developer role. Download the `.p8` file, and note the key ID and the issuer ID.
3. Store them. Commands without a file ask for the value, so it stays out of your shell history.

```sh
base64 -i certificate.p12 | gh secret set APPLE_CERTIFICATE
gh secret set APPLE_CERTIFICATE_PASSWORD
gh secret set APPLE_NOTARY_KEY < AuthKey_XXXXXXXXXX.p8
gh secret set APPLE_NOTARY_KEY_ID
gh secret set APPLE_NOTARY_ISSUER
```

### Mac App Store

To build a signed installer package (`dist/DevTools-mas.pkg`) for App Store Connect, you need the **Apple Distribution** and **3rd Party Mac Developer Installer** certificates in your keychain, `cargo-about`, and a Mac App Store provisioning profile for `dev.fadeltd.devtools`.

```sh
MAS_PROVISIONING_PROFILE=/path/to/DevTools_MAS.provisionprofile \
MAS_BUILD_NUMBER=1 \
scripts/package-mac-app-store.sh
```

Increment `MAS_BUILD_NUMBER` for every upload of the same version. Override the default keychain identities with `MAS_APP_IDENTITY` and `MAS_INSTALLER_IDENTITY` if needed.

Because an App Store–signed bundle will not launch locally, pass `--dev-sandbox` to build `dist/DevTools.app` signed with **Apple Development** (or `DEV_SIGNING_IDENTITY=-` for ad-hoc) and the same App Sandbox entitlements for local testing:

```sh
scripts/package-mac-app-store.sh --dev-sandbox
```

## License

[MIT](LICENSE). The bundled fonts have their own licence; see [NOTICE](NOTICE).
