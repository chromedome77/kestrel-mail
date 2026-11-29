#!/usr/bin/env bash
# Builds Kestrel Mail for Apple silicon Macs and packs it into dist/KestrelMail-<version>-macos-arm64.zip
# (inside: "Kestrel Mail.app" and README.txt). Run it on a Mac with the Xcode command line tools and
# Rust (rustup) installed. GitHub Actions runs it too: .github/workflows/macos.yml.
#
#   bash dist-mac.sh             asks before replacing an earlier build in dist/
#   bash dist-mac.sh --replace   replaces an earlier build in dist/ without asking (for unattended runs)
#
# Signing: with KESTREL_MAC_SIGN_ID set to a "Developer ID Application: ..." identity from your keychain
# the app is signed with it; otherwise it gets an ad-hoc signature, which Apple silicon needs to run it.
set -euo pipefail
cd "$(dirname "$0")"

REPLACE=0
for a in "$@"; do
  case "$a" in
    --replace) REPLACE=1 ;;
    *) echo "Unknown option: $a" >&2; exit 2 ;;
  esac
done

RED=$'\033[1;31m'; OFF=$'\033[0m'
TARGET=aarch64-apple-darwin
VER=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
VER=${VER:-0.0.0}
STAGE="dist/KestrelMail-mac"
APP="$STAGE/Kestrel Mail.app"
ZIP="dist/KestrelMail-$VER-macos-arm64.zip"

# An earlier build is only replaced when you say so.
OLD=()
[ -e "$STAGE" ] && OLD+=("$STAGE")
[ -e "$ZIP" ] && OLD+=("$ZIP")
if [ ${#OLD[@]} -gt 0 ] && [ $REPLACE -eq 0 ]; then
  echo "${RED}WARNING: this deletes the earlier Mac build:${OFF}"
  for p in "${OLD[@]}"; do echo "${RED}  $(pwd)/$p${OFF}"; done
  printf "Type REPLACE to delete it and build again (anything else cancels): "
  ANSWER=""
  read -r ANSWER || true
  if [ "$ANSWER" != "REPLACE" ]; then echo "Cancelled. Nothing was changed."; exit 1; fi
fi

echo "Building Kestrel Mail $VER for $TARGET..."
rustup target add "$TARGET" >/dev/null
cargo build --release --target "$TARGET"
BIN="${CARGO_TARGET_DIR:-target}/$TARGET/release/kestrel-mail"

rm -rf "$STAGE" "$ZIP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/kestrel-mail"
cp icons/icon.icns "$APP/Contents/Resources/icon.icns"
sed "s/@VERSION@/$VER/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist" >/dev/null
cp packaging/macos/README.txt "$STAGE/README.txt"
cp ui/vendor/lucide-LICENSE.txt "$STAGE/" 2>/dev/null || true

if [ -n "${KESTREL_MAC_SIGN_ID:-}" ]; then
  codesign --force --options runtime --timestamp --sign "$KESTREL_MAC_SIGN_ID" "$APP"
  echo "Signed with $KESTREL_MAC_SIGN_ID."
else
  codesign --force --sign - "$APP"
  echo "Ad-hoc signed: KESTREL_MAC_SIGN_ID is not set, so macOS will ask before the first start (see README.txt)."
fi
codesign --verify --strict "$APP"
lipo -archs "$APP/Contents/MacOS/kestrel-mail"

ditto -c -k --sequesterRsrc --keepParent "$STAGE" "$ZIP"
echo "Done: $(pwd)/$ZIP"
