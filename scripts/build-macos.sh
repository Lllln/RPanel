#!/usr/bin/env bash
set -euo pipefail

PROJECT_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST_DIR="$PROJECT_ROOT/dist"

TARGET=""
APP_VERSION=""
CREATE_DMG=1

while [[ $# -gt 0 ]]; do
  case "$1" in
    --target)
      TARGET="${2:?missing value for --target}"
      shift 2
      ;;
    --version)
      APP_VERSION="${2:?missing value for --version}"
      shift 2
      ;;
    --no-dmg)
      CREATE_DMG=0
      shift
      ;;
    *)
      echo "Unknown argument: $1" >&2
      exit 1
      ;;
  esac
done

if [[ -z "$APP_VERSION" ]]; then
  APP_VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$PROJECT_ROOT/Cargo.toml" | head -n 1)"
  APP_VERSION="${APP_VERSION:-0.1.0}"
fi
CLEAN_VERSION="${APP_VERSION#v}"

cd "$PROJECT_ROOT"

if [[ -n "$TARGET" ]]; then
  cargo build --locked --release -p rpanel --bin rpanel --target "$TARGET"
  BIN_PATH="$PROJECT_ROOT/target/$TARGET/release/rpanel"
else
  cargo build --locked --release -p rpanel --bin rpanel
  BIN_PATH="$PROJECT_ROOT/target/release/rpanel"
fi

if [[ ! -f "$BIN_PATH" ]]; then
  echo "Release binary not found: $BIN_PATH" >&2
  exit 1
fi

ARCH_LABEL=""
case "${TARGET:-$(uname -m)}" in
  aarch64-apple-darwin|arm64)
    ARCH_LABEL="arm64"
    ;;
  x86_64-apple-darwin|x86_64)
    ARCH_LABEL="x64"
    ;;
  *)
    ARCH_LABEL="$(uname -m)"
    ;;
esac

APP_BUNDLE="$DIST_DIR/RPanel.app"
CONTENTS_DIR="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"

rm -rf "$APP_BUNDLE"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"
cp "$BIN_PATH" "$MACOS_DIR/rpanel"
chmod +x "$MACOS_DIR/rpanel"
if [[ -f "$PROJECT_ROOT/assets/icon.icns" ]]; then
  cp "$PROJECT_ROOT/assets/icon.icns" "$RESOURCES_DIR/RPanel.icns"
fi

cat > "$CONTENTS_DIR/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>rpanel</string>
  <key>CFBundleIconFile</key>
  <string>RPanel.icns</string>
  <key>CFBundleIdentifier</key>
  <string>com.rpanel.app</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>RPanel</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${CLEAN_VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${CLEAN_VERSION}</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>LSUIElement</key>
  <true/>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
PLIST

# Ad-hoc sign so Apple Silicon macOS accepts the bundle structure cleanly.
if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP_BUNDLE"
fi

echo "macOS app bundle created: $APP_BUNDLE"

if [[ "$CREATE_DMG" -eq 1 ]]; then
  DMG_NAME="RPanel-v${CLEAN_VERSION}-macos-${ARCH_LABEL}.dmg"
  DMG_PATH="$DIST_DIR/$DMG_NAME"
  STAGING_DIR="$(mktemp -d "${TMPDIR:-/tmp}/rpanel-dmg.XXXXXX")"
  trap 'rm -rf "$STAGING_DIR"' EXIT

  cp -R "$APP_BUNDLE" "$STAGING_DIR/RPanel.app"
  ln -s /Applications "$STAGING_DIR/Applications"

  rm -f "$DMG_PATH"
  # Retry hdiutil a few times to avoid transient macOS CI Spotlight/diskimages busy errors.
  for attempt in 1 2 3; do
    if hdiutil create \
      -volname "RPanel" \
      -srcfolder "$STAGING_DIR" \
      -ov \
      -format UDZO \
      "$DMG_PATH" >/dev/null; then
      break
    fi
    if [[ "$attempt" -eq 3 ]]; then
      echo "hdiutil create failed after 3 attempts" >&2
      exit 1
    fi
    sleep 2
  done

  echo "macOS DMG created: $DMG_PATH"
fi
