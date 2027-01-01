#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

[[ "$(uname -sm)" == "Darwin arm64" ]] || { echo "Requires an Apple Silicon Mac" >&2; exit 1; }

export MACOSX_DEPLOYMENT_TARGET=11.0
RUST_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target/beta}"
SWIFT_DIR="$PWD/macos/SoteriaApp"
APP_OUT="$PWD/target/macos/Soteria.app"
BUNDLE_ID="${SOTERIA_BUNDLE_ID:-in.himavarasagar.soteria}"
DEFAULT_CODESIGN_ID="Soteria Local Dev"
USER_CODESIGN_ID="${SOTERIA_CODESIGN_IDENTITY:-${CODESIGN_IDENTITY:-}}"
REQUESTED_CODESIGN_ID="${USER_CODESIGN_ID:-$DEFAULT_CODESIGN_ID}"

if [[ ! -f "$PWD/macos/AppIcon.icns" ]]; then
  echo "==> Generating macOS AppIcon.icns..."
  swift "$PWD/scripts/generate-app-icon.swift"
  rm -rf "$PWD/target/iconbuild"
fi

echo "==> Building unified Rust engine (soteria: CLI + TUI + UDS daemon, aarch64-apple-darwin, release)..."
CARGO_TARGET_DIR="$RUST_TARGET_DIR" \
  cargo build --target aarch64-apple-darwin --locked --release --bin soteria

echo "==> Building SwiftUI macOS host (arm64-apple-macos14.0, release)..."
(cd "$SWIFT_DIR" && swift build -c release)
SWIFT_BIN="$(cd "$SWIFT_DIR" && swift build -c release --show-bin-path)/Soteria"
[[ -x "$SWIFT_BIN" ]] || { echo "Missing built Swift binary at $SWIFT_BIN" >&2; exit 1; }

echo "==> Assembling unified single bundle at $APP_OUT..."
rm -rf "$APP_OUT"
mkdir -p \
  "$APP_OUT/Contents/MacOS" \
  "$APP_OUT/Contents/Resources" \
  "$APP_OUT/Contents/SharedSupport/bin"

cp "$PWD/macos/Info.plist" "$APP_OUT/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $BUNDLE_ID" "$APP_OUT/Contents/Info.plist"
cp "$PWD/macos/AppIcon.icns" "$APP_OUT/Contents/Resources/AppIcon.icns"
cp "$SWIFT_BIN" "$APP_OUT/Contents/MacOS/Soteria"
cp "$RUST_TARGET_DIR/aarch64-apple-darwin/release/soteria" "$APP_OUT/Contents/SharedSupport/bin/soteria"

chmod 755 \
  "$APP_OUT/Contents/MacOS/Soteria" \
  "$APP_OUT/Contents/SharedSupport/bin/soteria"

AVAILABLE_IDENTITIES="$(security find-identity -v -p codesigning 2>/dev/null || true)"
RESOLVED_CODESIGN_ID="$REQUESTED_CODESIGN_ID"
PERSISTENT_CERT_MISSING=0

if [[ "$REQUESTED_CODESIGN_ID" == "-" ]]; then
  echo "WARN: SOTERIA_CODESIGN_IDENTITY='-' forces ad-hoc signing; macOS TCC permissions will re-prompt after rebuilds." >&2
elif ! grep -Fq "\"$REQUESTED_CODESIGN_ID\"" <<<"$AVAILABLE_IDENTITIES" && ! grep -Fq "$REQUESTED_CODESIGN_ID" <<<"$AVAILABLE_IDENTITIES"; then
  APPLE_DEV_ID="$(grep -Eo '"Apple Development:[^"]+"' <<<"$AVAILABLE_IDENTITIES" | head -n 1 | tr -d '"' || true)"
  if [[ -z "$USER_CODESIGN_ID" && -n "$APPLE_DEV_ID" ]]; then
    echo "==> '$DEFAULT_CODESIGN_ID' not found; using persistent Keychain identity: $APPLE_DEV_ID"
    RESOLVED_CODESIGN_ID="$APPLE_DEV_ID"
  else
    PERSISTENT_CERT_MISSING=1
    if [[ "${STRICT_CODESIGN:-0}" == "1" ]]; then
      echo "ERROR: Code signing identity '$REQUESTED_CODESIGN_ID' not found in Keychain (STRICT_CODESIGN=1)." >&2
      exit 1
    fi
    RESOLVED_CODESIGN_ID="-"
  fi
fi

echo "==> Signing unified bundle (identity: $RESOLVED_CODESIGN_ID, identifier: $BUNDLE_ID)..."
ENTITLEMENTS_PLIST="$PWD/macos/Soteria.entitlements"
HELPER_FLAGS=(--force --options runtime --sign "$RESOLVED_CODESIGN_ID")
BUNDLE_FLAGS=(--force --deep --options runtime --entitlements "$ENTITLEMENTS_PLIST" --identifier "$BUNDLE_ID" --sign "$RESOLVED_CODESIGN_ID")
if [[ "$RESOLVED_CODESIGN_ID" != "-" ]]; then
  if [[ "${CODESIGN_TIMESTAMP:-0}" == "1" ]]; then
    HELPER_FLAGS+=(--timestamp)
    BUNDLE_FLAGS+=(--timestamp)
  else
    HELPER_FLAGS+=(--timestamp=none)
    BUNDLE_FLAGS+=(--timestamp=none)
  fi
fi

codesign "${HELPER_FLAGS[@]}" "$APP_OUT/Contents/SharedSupport/bin/soteria"
codesign "${BUNDLE_FLAGS[@]}" "$APP_OUT"
codesign --verify --deep --strict "$APP_OUT"
touch "$APP_OUT"

LSREGISTER="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
FINAL_APP="$APP_OUT"

if [[ "${INSTALL_TO_APPLICATIONS:-1}" == "1" ]]; then
  if [[ -w "/Applications" ]]; then
    DEST_DIR="/Applications"
  else
    DEST_DIR="$HOME/Applications"
    mkdir -p "$DEST_DIR"
  fi
  INSTALLED_APP="$DEST_DIR/Soteria.app"
  echo "==> Installing standalone app bundle to $INSTALLED_APP..."
  rm -rf "$INSTALLED_APP"
  ditto "$APP_OUT" "$INSTALLED_APP"
  codesign --verify --deep --strict "$INSTALLED_APP"
  touch "$INSTALLED_APP"
  # Remove staged target copy & unregister it from LaunchServices so Spotlight/Finder
  # only index the single installed /Applications/Soteria.app bundle.
  "$LSREGISTER" -u "$APP_OUT" >/dev/null 2>&1 || true
  rm -rf "$APP_OUT"
  "$LSREGISTER" -f "$INSTALLED_APP" >/dev/null 2>&1 || true
  # Evict stale IconServices / Dock tile caches so pinned Dock icons never show an older logo.
  if [[ "${REFRESH_DOCK_ICON_CACHE:-1}" == "1" ]]; then
    killall iconservicesagent >/dev/null 2>&1 || true
    killall Dock >/dev/null 2>&1 || true
  fi
  FINAL_APP="$INSTALLED_APP"
fi

# Link ~/.local/bin/soteria directly into the installed Soteria.app bundle so CLI and GUI share one installation.
if [[ "${SKIP_CLI_LINK:-0}" != "1" ]]; then
  LOCAL_BIN="$HOME/.local/bin"
  mkdir -p "$LOCAL_BIN"
  ln -sfn "$FINAL_APP/Contents/SharedSupport/bin/soteria" "$LOCAL_BIN/soteria"
  echo "==> Linked CLI: $LOCAL_BIN/soteria -> $FINAL_APP/Contents/SharedSupport/bin/soteria"
fi

if [[ "$PERSISTENT_CERT_MISSING" == "1" ]]; then
  cat <<EOF

================================================================================
[One-Time Setup] Persistent macOS Code Signing (Stops Recurring TCC Prompts)
--------------------------------------------------------------------------------
Identity "$REQUESTED_CODESIGN_ID" was not found in your Keychain, so this build
used fallback signing. Because ad-hoc CDHashes change every rebuild, macOS will
re-prompt for Accessibility and Screen Recording until a persistent cert is used.

1. Create "$DEFAULT_CODESIGN_ID" once (or set SOTERIA_CODESIGN_IDENTITY to an existing
   Keychain identity such as an "Apple Development: ..." certificate):
   - Open Keychain Access -> menu bar: Keychain Access > Certificate Assistant >
     Create a Certificate...
   - Name: $DEFAULT_CODESIGN_ID
   - Identity Type: Self Signed Root
   - Certificate Type: Code Signing
   - Click Create (stored in login keychain).

2. Rebuild & reset stale TCC entries once so future rebuilds preserve grants:
   ./scripts/build-macos-app.sh
   tccutil reset Accessibility $BUNDLE_ID
   tccutil reset ScreenCapture $BUNDLE_ID
================================================================================

EOF
elif [[ "$RESOLVED_CODESIGN_ID" != "-" ]]; then
  cat <<EOF
==> Persistent signature verified ($RESOLVED_CODESIGN_ID, $BUNDLE_ID).
    One-time TCC reset (run once if migrating from earlier ad-hoc builds):
      tccutil reset Accessibility $BUNDLE_ID
      tccutil reset ScreenCapture $BUNDLE_ID
EOF
fi

echo "==> Installed unified bundle: $FINAL_APP"
"$FINAL_APP/Contents/SharedSupport/bin/soteria" --version
"$FINAL_APP/Contents/MacOS/Soteria" --version
