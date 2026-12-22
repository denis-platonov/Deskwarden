#!/bin/bash
# Puts the built app in an older copy's place as an update does, opens it, and
# fails if anything but the right app is ever let in.
#
#   scripts/mac/check-update.sh <update_probe> <new .app> <its update archive>
set -uo pipefail

probe=$1
new=$2
archive=$3
work=$(mktemp -d)
trap 'pkill -f "$work" ; rm -rf "$work"' EXIT
apps=$work/Applications
old=$apps/Deskwarden.app
mkdir "$apps"

fail() {
  echo "$1" >&2
  exit 1
}
version_of() { /usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$1/Contents/Info.plist"; }
old_copy() {
  rm -rf "$old"
  cp -R "$new" "$old"
  /usr/libexec/PlistBuddy -c 'Set :CFBundleShortVersionString 0.0.1' "$old/Contents/Info.plist"
  codesign --force --sign - "$old"
}
# Must be refused, with the old copy as it was.
refused() {
  "$probe" "$2" "$old" "$3" && fail "$1 was let in"
  [ "$(version_of "$old")" = 0.0.1 ] && codesign --verify --strict "$old" || fail "$1 was refused, but the old copy was touched"
  [ "$(ls -A "$apps")" = Deskwarden.app ] || fail "$1 left something behind"
}
pack() { aa archive -d "$1" -o "$2" -a lzfse; }

version=$(version_of "$new")
old_copy

refused "another version than was asked for" "$archive" 9.9.9
head -c 100000 "$archive" > "$work/cut.aar"
refused "half an archive" "$work/cut.aar" "$version"
mkdir "$work/changed"
cp -R "$new" "$work/changed/"
echo "not signed for" > "$work/changed/Deskwarden.app/Contents/Resources/extra"
pack "$work/changed" "$work/changed.aar"
refused "an app changed since it was signed" "$work/changed.aar" "$version"
mkdir "$work/other"
cp -R "$new" "$work/other/"
/usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier com.example.other' "$work/other/Deskwarden.app/Contents/Info.plist"
codesign --force --sign - "$work/other/Deskwarden.app"
pack "$work/other" "$work/other.aar"
refused "another app" "$work/other.aar" "$version"

"$probe" "$archive" "$old" "$version" open || fail "the update was not put in"
[ "$(version_of "$old")" = "$version" ] || fail "the old version is still there"
codesign --verify --strict "$old" || fail "the new copy's signature does not hold"
cmp "$new/Contents/MacOS/Deskwarden" "$old/Contents/MacOS/Deskwarden" || fail "it is not the new copy"
[ "$(ls -A "$apps")" = Deskwarden.app ] || fail "something was left beside it"
sleep 5
pgrep -f "$old/Contents/MacOS/Deskwarden" > /dev/null || fail "the new copy did not stay open"
echo "0.0.1 became $version and opened; four wrong ones were refused"
