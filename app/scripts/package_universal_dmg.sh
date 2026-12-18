#!/usr/bin/env bash
# Build a universal (arm64 + x86_64) "Am I Changed.app" and an ad-hoc signed .dmg, then verify both.
# Usage: app/scripts/package_universal_dmg.sh [version]
#   version (e.g. 1.2.0) is written into src-tauri/Cargo.toml first; omit it to keep the current one.
# Output: app/release/AmIChanged-<version>-universal.dmg and its .sha256
set -euo pipefail
cd "$(dirname "$0")/.."   # app/

if [[ $# -gt 0 ]]; then
  [[ "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$ ]] || { echo "not a semver version: $1" >&2; exit 2; }
  # Only the [package] version starts a line with `version =`; dependency versions are inline.
  sed -i '' -E "s/^version = \"[^\"]*\"/version = \"$1\"/" src-tauri/Cargo.toml
fi
VERSION=$(sed -nE 's/^version = "([^"]*)"/\1/p' src-tauri/Cargo.toml | head -1)
echo "==> Building Am I Changed $VERSION (universal)"

if command -v rustup >/dev/null; then
  rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
fi
npm ci --no-audit --no-fund
npm run tauri -- build --target universal-apple-darwin --bundles app,dmg

BUNDLE=src-tauri/target/universal-apple-darwin/release/bundle
APP="$BUNDLE/macos/Am I Changed.app"
DMG=$(ls "$BUNDLE"/dmg/*.dmg | head -1)
BIN="$APP/Contents/MacOS/am-i-changed"

echo "==> Verifying"
fail() { echo "FAIL: $*" >&2; exit 1; }
archs=$(lipo -archs "$BIN")
[[ "$archs" == *arm64* && "$archs" == *x86_64* ]] || fail "binary is not universal: $archs"
echo "architectures: $archs"
# Only Apple system frameworks and libraries: nothing a fresh Mac lacks.
# Library lines start with a tab; the per-architecture header lines don't.
foreign=$(otool -L "$BIN" | grep $'^\t' | awk '{print $1}' | grep -Ev '^(/System/Library/|/usr/lib/)' || true)
[[ -z "$foreign" ]] || fail "links outside the OS: $foreign"
echo "links: Apple system libraries only"
codesign --verify --deep --strict "$APP" || fail "signature does not verify"
ents=$(codesign -d --entitlements - --xml "$APP" 2>/dev/null)
[[ "$ents" == *com.apple.security.app-sandbox* ]] || fail "App Sandbox entitlement missing"
# network.client is only there because WebKit refuses to start without it (see Entitlements.plist).
[[ "$ents" != *com.apple.security.network.server* ]] || fail "network.server entitlement is present"
echo "signature: ad-hoc, sandboxed, no network.server entitlement"
# So "offline" rests on the code: no HTTP/socket client crate may be compiled in.
netcrates=$(cd src-tauri && cargo tree -e normal --prefix none | sed 's/ v.*//' | sort -u |
  grep -xE 'reqwest|hyper|hyper-util|ureq|curl|isahc|surf|attohttpc|tungstenite|tokio-tungstenite|rustls|native-tls|openssl|tauri-plugin-http|tauri-plugin-updater|tauri-plugin-websocket' || true)
[[ -z "$netcrates" ]] || fail "network client code is compiled in: $netcrates"
echo "code: no network client crates"
hdiutil verify -quiet "$DMG" || fail "dmg does not verify"

mkdir -p release
OUT="release/AmIChanged-$VERSION-universal.dmg"
cp "$DMG" "$OUT"
(cd release && shasum -a 256 "$(basename "$OUT")" > "$(basename "$OUT").sha256")
echo "==> $PWD/$OUT"
cat "$OUT.sha256"
