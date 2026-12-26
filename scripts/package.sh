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
cargo packager --config Packager.toml --formats "$formats"

# Names without a version, so releases/latest/download/<name> never changes.
if [ -n "$exe" ]; then
  mv dist/*-setup.exe dist/DevTools-windows-x64-setup.exe
else
  mv dist/*.AppImage dist/DevTools-linux-x64.AppImage
  mv dist/*.deb dist/DevTools-linux-x64.deb
fi
