#!/usr/bin/env bash
# Builds dist/DevTools-mas.pkg for the Mac App Store (Apple Silicon + Intel).
#
# Required environment variables:
#   MAS_PROVISIONING_PROFILE  Path to the Mac App Store .provisionprofile file.
#   MAS_BUILD_NUMBER          Monotonic CFBundleVersion (e.g. 1, 2, 3).
#
# Optional environment variables:
#   MAS_APP_IDENTITY          Signing identity for the .app (default: "Apple Distribution").
#   MAS_INSTALLER_IDENTITY    Signing identity for the .pkg (default: "3rd Party Mac Developer Installer").
#
# Pass --dev-sandbox to build a locally runnable sandboxed dist/DevTools.app
# signed with Apple Development (or ad-hoc with DEV_SIGNING_IDENTITY=-) and
# macos/entitlements-sandbox.plist, without embedding a provisioning profile.
set -euo pipefail
cd "$(dirname "$0")/.."

dev_sandbox=false
if [ "${1:-}" = "--dev-sandbox" ]; then
  dev_sandbox=true
elif [ $# -gt 0 ]; then
  echo "Usage: $0 [--dev-sandbox]" >&2
  exit 1
fi

die() {
  echo "Error: $*" >&2
  exit 1
}

require_cmd() {
  command -v "$1" >/dev/null 2>&1 || die "Required command '$1' not found on PATH."
}

require_identity() {
  local name="$1"
  local policy="$2"
  local identities
  if [ -n "$policy" ]; then
    identities=$(security find-identity -v -p "$policy" 2>/dev/null || true)
  else
    identities=$(security find-identity -v 2>/dev/null || true)
  fi
  grep -Fq "$name" <<< "$identities" \
    || die "Signing identity '$name' not found in your keychain. Check 'security find-identity -v'."
}

require_cmd cargo
require_cmd cargo-about
require_cmd lipo
require_cmd nm
require_cmd plutil
require_cmd codesign

if [ "$dev_sandbox" = false ]; then
  require_cmd productbuild
  require_cmd pkgutil

  [ -n "${MAS_PROVISIONING_PROFILE:-}" ] \
    || die "MAS_PROVISIONING_PROFILE is not set. Point it to your Mac App Store .provisionprofile file."
  [ -f "$MAS_PROVISIONING_PROFILE" ] \
    || die "MAS_PROVISIONING_PROFILE does not exist: $MAS_PROVISIONING_PROFILE"
  [ -n "${MAS_BUILD_NUMBER:-}" ] \
    || die "MAS_BUILD_NUMBER is not set. Set a monotonic integer build number (e.g. 1)."
  [[ "$MAS_BUILD_NUMBER" =~ ^[0-9]+(\.[0-9]+){0,2}$ ]] \
    || die "MAS_BUILD_NUMBER ('$MAS_BUILD_NUMBER') must be digits separated by at most two dots (e.g. 1 or 1.0.1)."

  app_identity="${MAS_APP_IDENTITY:-Apple Distribution}"
  installer_identity="${MAS_INSTALLER_IDENTITY:-3rd Party Mac Developer Installer}"
  require_identity "$app_identity" codesigning
  require_identity "$installer_identity" ""
  entitlements="macos/entitlements-mas.plist"
else
  MAS_BUILD_NUMBER="${MAS_BUILD_NUMBER:-1}"
  [[ "$MAS_BUILD_NUMBER" =~ ^[0-9]+(\.[0-9]+){0,2}$ ]] \
    || die "MAS_BUILD_NUMBER ('$MAS_BUILD_NUMBER') must be digits separated by at most two dots."
  app_identity="${DEV_SIGNING_IDENTITY:-Apple Development}"
  if [ "$app_identity" != "-" ]; then
    require_identity "$app_identity" codesigning
  fi
  entitlements="macos/entitlements-sandbox.plist"
fi

[ -f "$entitlements" ] || die "Entitlements file not found: $entitlements"

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
[ -n "$version" ] || die "Could not read workspace version from Cargo.toml."

export MACOSX_DEPLOYMENT_TARGET=11.0
app=dist/DevTools.app
pkg=dist/DevTools-mas.pkg

cargo build --release --locked -p devtools-app \
  --target aarch64-apple-darwin --target x86_64-apple-darwin

for target in aarch64-apple-darwin x86_64-apple-darwin; do
  bin="target/$target/release/devtools-desktop"
  if nm -u "$bin" | grep -Eq '_(CGS|SLS)[A-Z]'; then
    die "Private CoreGraphics/SkyLight symbol found in $bin:"$'\n'"$(nm -u "$bin" | grep -E '_(CGS|SLS)[A-Z]')"
  fi
done

mkdir -p target/package dist
lipo -create -output target/package/devtools-desktop \
  target/{aarch64,x86_64}-apple-darwin/release/devtools-desktop
cargo about generate about.hbs -o target/package/THIRD-PARTY-LICENSES.txt

rm -rf "$app"
if [ "$dev_sandbox" = false ]; then
  rm -f "$pkg"
fi

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/package/devtools-desktop "$app/Contents/MacOS/devtools-desktop"
cp crates/devtools-app/assets/icon.icns "$app/Contents/Resources/icon.icns"
cp LICENSE NOTICE target/package/THIRD-PARTY-LICENSES.txt "$app/Contents/Resources/"

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleDisplayName</key>
	<string>DevTools</string>
	<key>CFBundleExecutable</key>
	<string>devtools-desktop</string>
	<key>CFBundleIconFile</key>
	<string>icon.icns</string>
	<key>CFBundleIdentifier</key>
	<string>dev.fadeltd.devtools</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>DevTools</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>${version}</string>
	<key>CFBundleVersion</key>
	<string>${MAS_BUILD_NUMBER}</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.developer-tools</string>
	<key>LSMinimumSystemVersion</key>
	<string>11.0</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSHumanReadableCopyright</key>
	<string>Copyright (c) 2026 fadeltd</string>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist" >/dev/null

if [ "$dev_sandbox" = false ]; then
  cp "$MAS_PROVISIONING_PROFILE" "$app/Contents/embedded.provisionprofile"
  # A profile downloaded in a browser carries com.apple.quarantine, which App
  # Store Connect rejects (error 91109).
  xattr -cr "$app"
  if xattr -lr "$app" | grep -q com.apple.quarantine; then
    die "com.apple.quarantine is still set on files in $app."
  fi
  codesign --force --options runtime --timestamp \
    --entitlements "$entitlements" \
    --sign "$app_identity" \
    "$app"
  codesign --verify --deep --strict "$app"

  productbuild --component "$app" /Applications \
    --sign "$installer_identity" \
    "$pkg"
  pkgutil --check-signature "$pkg"
  echo "Built $pkg (version $version, build $MAS_BUILD_NUMBER)"
else
  if [ "$app_identity" = "-" ]; then
    codesign --force --entitlements "$entitlements" --sign - "$app"
  else
    codesign --force --timestamp --entitlements "$entitlements" --sign "$app_identity" "$app"
  fi
  codesign --verify --deep --strict "$app"
  echo "Built sandboxed local app at $app (version $version, build $MAS_BUILD_NUMBER)"
fi
