#!/usr/bin/env bash
# Builds the Windows installer or the Linux packages into dist/.
set -euo pipefail
cd "$(dirname "$0")/.."

case "$(uname -s)" in
  Linux) formats=deb,appimage exe= ;;
  MINGW* | MSYS*) formats=nsis exe=.exe ;;
  *) echo "Use scripts/package-macos.sh on macOS." >&2; exit 1 ;;
esac

cargo build --release --locked -p devtools-app
mkdir -p target/package dist
cp "target/release/devtools-desktop$exe" target/package/
cargo about generate about.hbs -o target/package/THIRD-PARTY-LICENSES.txt

if [ -z "$exe" ]; then
  # cargo-packager 0.11.8 downloads AppRun, which starts the app, with a mode
  # that lets only its owner run it. appimagetool refuses to package that. It
  # keeps a copy that is already in its cache, so put one there that is right.
  tools="${XDG_CACHE_HOME:-$HOME/.cache}/.cargo-packager/AppImage"
  mkdir -p "$tools"
  curl -fsSL --retry 3 -o "$tools/AppRun-x86_64" \
    https://github.com/tauri-apps/binary-releases/releases/download/apprun-old/AppRun-x86_64
  echo "f30140a43a0a59e46db21bdefdf749b9e9f2c6946e92afabbacf98b8ae73fb4f  $tools/AppRun-x86_64" | sha256sum --check --quiet
  chmod 755 "$tools/AppRun-x86_64"
fi
cargo packager --config Packager.toml --formats "$formats"

# Names without a version, so releases/latest/download/<name> never changes.
if [ -n "$exe" ]; then
  mv dist/*-setup.exe dist/DevTools-windows-x64-setup.exe
else
  mv dist/*.AppImage dist/DevTools-linux-x64.AppImage
  mv dist/*.deb dist/DevTools-linux-x64.deb
fi
