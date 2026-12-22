#!/bin/bash
# Builds Deskwarden.app, Deskwarden.dmg and Deskwarden.aar for this Mac's chip, into the
# folder given as the first argument (default: deskwarden/target/mac). People
# get the .dmg; the .aar is the same app for the one already installed to
# update itself from.
#
#   scripts/mac/bundle.sh [folder]
#
# With MAC_SIGN_IDENTITY set (signing.sh does it for a release) the app is
# signed with that Developer ID, and Apple is asked to notarize it, so macOS
# opens it without a warning. Without, the signature is ad hoc: enough for
# Apple silicon to run it, not enough for that. Both run under the same rules,
# the hardened runtime Apple asks for, so what works in CI works signed.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$root/deskwarden/target/mac}
mkdir -p "$out"
out=$(cd "$out" && pwd)
app=$out/Deskwarden.app

# The app's version; a bundle's may only be numbers, so `-dev` goes.
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/deskwarden/Cargo.toml" | head -1)
numbers=${version%%-*}

export MACOSX_DEPLOYMENT_TARGET=13.0
[ -n "${RUSTFLAGS:-}" ] || RUSTFLAGS=$("$root/scripts/mac/touch-id.sh" "$out/touch-id")
export RUSTFLAGS
cd "$root/deskwarden"
cargo build --release --locked -p deskwarden-mac
target=${CARGO_TARGET_DIR:-$root/deskwarden/target}

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$target/release/deskwarden-mac" "$app/Contents/MacOS/Deskwarden"
# The words a person's fingerprint is read out in, and a passphrase's.
cp "$root/deskwarden/assets/eff_large_wordlist.txt" "$root/deskwarden/assets/wordlist.txt" "$app/Contents/Resources/"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
iconset=$work/Deskwarden.iconset
mkdir "$iconset"
sips -s format png "$root/deskwarden/assets/deskwarden.ico" --out "$work/icon.png" >/dev/null
for size in 16 32 128 256 512; do
  sips -z $size $size "$work/icon.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
  twice=$((size * 2))
  sips -z $twice $twice "$work/icon.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/Deskwarden.icns"

# What macOS's own dialogs may speak, and what System Settings offers for this
# app alone.
languages=$(cd "$root/deskwarden/locales" && for file in *.txt; do
  echo "    <string>${file%.txt}</string>"
done)

# What macOS adds to its question about the camera, in each of them.
camera_why() {
  tr -d '\r' < "$root/deskwarden/locales/$1.txt" | sed -n 's/^mac\.camera_why = //p'
}
for file in "$root/deskwarden/locales"/*.txt; do
  language=$(basename "$file" .txt)
  why=$(camera_why "$language")
  [ -n "$why" ] || { echo "$language does not say what the camera is for" >&2; exit 1; }
  mkdir "$app/Contents/Resources/$language.lproj"
  printf 'NSCameraUsageDescription = "%s";\n' "$why" > "$app/Contents/Resources/$language.lproj/InfoPlist.strings"
  plutil -lint -s "$app/Contents/Resources/$language.lproj/InfoPlist.strings"
done

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleLocalizations</key>
  <array>
$languages
  </array>
  <key>CFBundleName</key><string>Deskwarden</string>
  <key>CFBundleDisplayName</key><string>Deskwarden</string>
  <key>CFBundleIdentifier</key><string>io.github.denis-platonov.deskwarden</string>
  <key>CFBundleExecutable</key><string>Deskwarden</string>
  <key>CFBundleIconFile</key><string>Deskwarden</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$numbers</string>
  <key>CFBundleVersion</key><string>$numbers</string>
  <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSCameraUsageDescription</key><string>$(camera_why en)</string>
  <key>NSCameraUseContinuityCameraDeviceType</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
identity=${MAC_SIGN_IDENTITY:--}
sign() {
  local when=()
  [ "$identity" = - ] || when=(--timestamp)
  codesign --force ${when[@]+"${when[@]}"} --sign "$identity" "$@"
}
# Apple looks through $1, and its answer is fixed to $2, so that a Mac that is
# offline can read it.
notarize() {
  local said=$work/notary.json
  xcrun notarytool submit "$1" --key "$MAC_NOTARY_KEY_FILE" --key-id "$MAC_NOTARY_KEY_ID" \
    --issuer "$MAC_NOTARY_ISSUER" --wait --timeout 30m --output-format json > "$said" || true
  if ! grep -Eq '"status" *: *"Accepted"' "$said"; then
    echo "Apple did not notarize $(basename "$2"):" >&2
    cat "$said" >&2
    exit 1
  fi
  xcrun stapler staple "$2"
}
sign --options runtime --entitlements "$root/scripts/mac/deskwarden.entitlements" "$app"
codesign --verify --strict "$app"
if [ "$identity" != - ]; then
  ditto -c -k --keepParent "$app" "$work/app.zip"
  notarize "$work/app.zip" "$app"
fi

disk=$work/disk
mkdir "$disk"
cp -R "$app" "$disk/"
rm -f "$out/Deskwarden.aar"
aa archive -d "$disk" -o "$out/Deskwarden.aar" -a lzfse
ln -s /Applications "$disk/Applications"
# hdiutil now and then finds its own volume "busy", most often on a loaded CI
# machine, and works when asked again. A real fault still ends the build, with
# hdiutil's words above it.
for try in 1 2 3 4 5; do
  rm -f "$out/Deskwarden.dmg"
  if hdiutil create -volname Deskwarden -srcfolder "$disk" -format UDZO "$out/Deskwarden.dmg"; then
    break
  fi
  if [ "$try" = 5 ]; then
    echo "the disk image could not be made" >&2
    exit 1
  fi
  sleep $((try * 3))
done
if [ "$identity" != - ]; then
  sign "$out/Deskwarden.dmg"
  notarize "$out/Deskwarden.dmg" "$out/Deskwarden.dmg"
  spctl --assess --type execute --verbose "$app"
fi
echo "built $app ($version), $out/Deskwarden.dmg and $out/Deskwarden.aar"
