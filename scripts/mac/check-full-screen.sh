#!/bin/bash
# Brings a window up over a made-up app that has the screen to itself, the way
# the Fill panel does, and fails unless both can be seen. Then fills that app
# in. See src/mac/examples/over_probe.rs and sign_in_form.swift.
#
#   scripts/mac/check-full-screen.sh <over_probe> <type_probe> [folder for a picture]
set -euo pipefail

limited() { perl -e 'alarm shift; exec @ARGV' "$@"; }

over=$1
types=$2
pictures=${3:-}
here=$(cd "$(dirname "$0")" && pwd)
user='ann@example.com'
password='Pa55 word (x)'
work=$(mktemp -d)
app="$work/SignInForm.app"
probe=
trap 'pkill -f "$app" 2>/dev/null || true; [ -z "$probe" ] || kill "$probe" 2>/dev/null || true; rm -rf "$work"' EXIT
mkdir -p "$app/Contents/MacOS"
limited 120 xcrun swiftc -o "$app/Contents/MacOS/SignInForm" "$here/sign_in_form.swift"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>SignInForm</string>
<key>CFBundleIdentifier</key><string>example.deskwarden.full-screen-form</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
# The app in front, then every app with an ordinary window that can be seen.
cat > "$work/seen.swift" <<'SWIFT'
import AppKit
let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
let names = all.filter { $0[kCGWindowLayer as String] as? Int == 0 }.compactMap { $0[kCGWindowOwnerName as String] as? String }
print("front=\(NSWorkspace.shared.frontmostApplication?.localizedName ?? "none")", names.joined(separator: ","))
SWIFT
# Presses a key as the keyboard sends it, by its number: with Control and
# Option held, unless a second word is there.
cat > "$work/press.swift" <<'SWIFT'
import CoreGraphics
import Foundation
let key = CGKeyCode(CommandLine.arguments[1])!
let source = CGEventSource(stateID: .hidSystemState)
for down in [true, false] {
    let event = CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: down)!
    event.flags = CommandLine.arguments.count > 2 ? [] : [.maskControl, .maskAlternate]
    event.post(tap: .cghidEventTap)
    usleep(50_000)
}
SWIFT
limited 120 xcrun swiftc -o "$work/seen" "$work/seen.swift" &
seen=$!
limited 120 xcrun swiftc -o "$work/press" "$work/press.swift"
wait "$seen"

"$over" "$work" > "$work/said" &
probe=$!
sleep 4
touch "$work/away"
sleep 2
echo "opening the made-up app over the whole screen"
limited 60 open -a "$app" --args "$work/holds" full
sleep 6
alone=$("$work/seen")
echo "alone: $alone"
# Control-Option-B, the Fill shortcut.
"$work/press" 11
sleep 4
both=$("$work/seen")
echo "with the window over it: $both"
if [ -n "$pictures" ]; then
  mkdir -p "$pictures"
  screencapture -x "$pictures/over-full-screen.png" || echo "no picture of the screen"
fi
case "$both" in
  # An x, which has to reach the window.
  *"front=over_probe"*) "$work/press" 7 plain; sleep 1 ;;
  *) touch "$work/lift"; sleep 3; echo "asked through accessibility: $("$work/seen")" ;;
esac
touch "$work/away"
sleep 3
after=$("$work/seen")
echo "after: $after"

failed=0
has() { case "$1" in *"$2"*) ;; *) echo "::error::$3"; failed=1 ;; esac; }
has "$(cat "$work/said")" "the shortcut was heard" "the Fill shortcut did not reach the window's app"
has "$alone" "front=SignInForm" "the made-up app did not come up"
has "$both" "front=over_probe" "the window did not come to the front"
has "$(cat "$work/said")" "typed: x" "a key pressed over the full-screen app did not reach the window"
has "$both" ",SignInForm" "the full-screen app went out of sight"
has "$after" "front=SignInForm" "the full-screen app was not given back"

code=0
limited 60 "$types" "$user" "$password" || code=$?
if [ "$code" = 3 ]; then
  echo "::warning::macOS allows no typing on this machine, so none was tried"
else
  sleep 1
  got=$(cat "$work/holds")
  has "$got" "|$user|$password|on" "the login did not reach the full-screen app: $got"
fi
# For comparison: what macOS does for an app that nobody called, and without
# being asked to float.
touch "$work/over"
sleep 4
echo "with nobody calling it: $("$work/seen")"
touch "$work/away"
sleep 3
touch "$work/plain"
sleep 4
echo "not floating: $("$work/seen")"
touch "$work/quit"
echo "the probe said:"
cat "$work/said"
exit "$failed"
