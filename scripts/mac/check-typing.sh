#!/bin/bash
# Types a made-up login into TextEdit the way Fill does, and reads it back.
#
#   scripts/mac/check-typing.sh <the type_probe program>
#
# Where macOS allows this no typing, it says so and passes: that switch is the
# user's, and a build machine may not have it on.
set -euo pipefail

probe=$1
user='ann@example.com'
password='Pä55 wörd 🔑 (x)'
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
: > "$work/typed.txt"

open -a TextEdit "$work/typed.txt"
sleep 5
code=0
"$probe" "$user" "$password" || code=$?
if [ "$code" = 3 ]; then
  echo "::warning::macOS allows no typing on this machine, so Fill was not tried"
  exit 0
fi
[ "$code" = 0 ]
sleep 1
# Not left waiting for a permission nobody is there to give.
got=$(perl -e 'alarm 30; exec @ARGV' osascript -e 'tell application "TextEdit" to get text of document 1')
want="$user"$'\t'"$password"
if [ "$got" != "$want" ]; then
  echo "typed: $want"
  echo "found: $got"
  exit 1
fi
echo "typed into TextEdit and read back"
osascript -e 'tell application "TextEdit" to quit saving no' || true
