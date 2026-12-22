#!/bin/bash
# Fills in a made-up sign-in window the way Fill does, and asks that window what
# arrived. The keyboard starts in the wrong box. See sign_in_form.swift.
#
#   scripts/mac/check-boxes.sh <the type_probe program>
#
# Where macOS allows no typing, it says so and passes, as check-typing.sh does.
set -euo pipefail

# Runs a command for so many seconds at most: a Mac has no `timeout`.
limited() { perl -e 'alarm shift; exec @ARGV' "$@"; }

probe=$1
here=$(cd "$(dirname "$0")" && pwd)
user='ann@example.com'
password='Pä55 wörd 🔑 (x)'
work=$(mktemp -d)
app="$work/SignInForm.app"
trap 'pkill -f "$app" 2>/dev/null || true; rm -rf "$work"' EXIT
mkdir -p "$app/Contents/MacOS"
limited 120 xcrun swiftc -o "$app/Contents/MacOS/SignInForm" "$here/sign_in_form.swift"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>SignInForm</string>
<key>CFBundleIdentifier</key><string>example.deskwarden.sign-in-form</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
echo "opening the made-up window"
limited 60 open -a "$app" --args "$work/holds"
for _ in $(seq 20); do
  [ ! -s "$work/holds" ] || break
  sleep 1
done
sleep 2
code=0
limited 60 "$probe" "$user" "$password" > "$work/said" 2>&1 || code=$?
cat "$work/said"
if [ "$code" = 3 ]; then
  echo "::warning::macOS allows no typing on this machine, so the boxes were not tried"
  exit 0
fi
sleep 1
want="|$user|$password|on"
got=$(cat "$work/holds")
if [ "$code" != 0 ] || [ "$got" != "$want" ]; then
  echo "::error::the login did not reach its boxes"
  echo "wanted: $want"
  echo "found:  $got"
  exit 1
fi
echo "each half reached its own box, and the window was told"
