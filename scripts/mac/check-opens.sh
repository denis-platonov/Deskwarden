#!/bin/bash
# Opens an .app the way a double-click does, and fails unless it puts a window
# on the screen and keeps it there. A process that stays alive proves neither.
#
#   scripts/mac/check-opens.sh <path to the .app> [folder for a picture]
set -uo pipefail

app=$1
pictures=${2:-}
name=$(basename "$app" .app)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Width, height and whether it is on screen, of each ordinary window of $name.
cat > "$work/windows.swift" <<'SWIFT'
import CoreGraphics
let name = CommandLine.arguments[1]
let all = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as? [[String: Any]] ?? []
for w in all where w[kCGWindowOwnerName as String] as? String == name {
    guard w[kCGWindowLayer as String] as? Int == 0 else { continue }
    let b = w[kCGWindowBounds as String] as? [String: Any] ?? [:]
    let seen = w[kCGWindowIsOnscreen as String] as? Bool ?? false
    print(b["Width"] ?? 0, b["Height"] ?? 0, seen ? "on-screen" : "hidden")
}
SWIFT
swiftc -o "$work/windows" "$work/windows.swift"

sw_vers
open --stdout "$work/out.txt" --stderr "$work/err.txt" "$app"
echo "open said $?"

good=0
for second in $(seq 1 20); do
  sleep 1
  pid=$(pgrep -x "$name" | head -1)
  windows=$("$work/windows" "$name")
  echo "${second}s: process ${pid:-none}; windows: ${windows:-none}"
  if [ -n "$pid" ] && grep -q on-screen <<<"$windows"; then good=$((good + 1)); else good=0; fi
done
if [ -n "$pictures" ]; then
  mkdir -p "$pictures"
  screencapture -x "$pictures/opened.png" || echo "no picture of the screen"
fi
echo "--- what it printed"
cat "$work/out.txt" "$work/err.txt" 2>/dev/null
pkill -x "$name"

if [ "$good" -lt 10 ]; then
  echo "--- crash reports"
  sleep 5
  for report in "$HOME/Library/Logs/DiagnosticReports/$name"*; do
    [ -e "$report" ] && head -c 12000 "$report"
  done
  echo "it did not open a window and keep it"
  exit 1
fi
echo "it opened and stayed open"
