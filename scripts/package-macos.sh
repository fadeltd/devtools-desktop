#!/usr/bin/env bash
# Builds dist/DevTools-macos-universal.dmg for Apple Silicon and Intel.
#
# With SIGNING_IDENTITY, NOTARY_KEY_FILE, NOTARY_KEY_ID and NOTARY_ISSUER set,
# the app and the disk image are signed, notarized and stapled. Without them
# the app gets an ad-hoc signature, which only runs on the Mac that built it
# or after an override in System Settings.
set -euo pipefail
cd "$(dirname "$0")/.."

export MACOSX_DEPLOYMENT_TARGET=11.0
app=dist/DevTools.app
dmg=dist/DevTools-macos-universal.dmg

cargo build --release --locked -p devtools-app \
  --target aarch64-apple-darwin --target x86_64-apple-darwin
mkdir -p target/package dist
lipo -create -output target/package/devtools-desktop \
  target/{aarch64,x86_64}-apple-darwin/release/devtools-desktop
cargo about generate about.hbs -o target/package/THIRD-PARTY-LICENSES.txt
rm -rf "$app" "$dmg"
cargo packager --config Packager.toml --formats app

# Prints Apple's log when it says no; notarytool itself only says "Invalid".
notarize() {
  local result id
  result=$(xcrun notarytool submit "$1" --wait --output-format json \
    --key "$NOTARY_KEY_FILE" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER")
  id=$(plutil -extract id raw -o - - <<< "$result")
  if [ "$(plutil -extract status raw -o - - <<< "$result")" != Accepted ]; then
    xcrun notarytool log "$id" \
      --key "$NOTARY_KEY_FILE" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER" >&2
    exit 1
  fi
}

if [ -n "${SIGNING_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp --sign "$SIGNING_IDENTITY" "$app"
  # The app gets its own ticket, so it opens offline once copied off the image.
  ditto -c -k --keepParent "$app" target/package/DevTools.zip
  notarize target/package/DevTools.zip
  xcrun stapler staple "$app"
else
  codesign --force --sign - "$app"
fi
codesign --verify --deep --strict "$app"

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
ditto "$app" "$staging/DevTools.app"
ln -s /Applications "$staging/Applications"
hdiutil create -quiet -volname DevTools -srcfolder "$staging" -format UDZO "$dmg"

if [ -n "${SIGNING_IDENTITY:-}" ]; then
  codesign --force --timestamp --sign "$SIGNING_IDENTITY" "$dmg"
  notarize "$dmg"
  xcrun stapler staple "$dmg"
  spctl --assess --type execute --verbose "$app"
fi
rm -rf "$app"
echo "Built $dmg"
