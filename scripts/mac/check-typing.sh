#!/bin/bash
# Types a made-up login into TextEdit the way Fill does, and reads it back.
#
#   scripts/mac/check-typing.sh <the type_probe program>
#
# Where macOS allows this no typing, it says so and passes: that switch is the
# user's, and a build machine may not have it on.
set -euo pipefail

# Runs a command for so many seconds at most: a Mac has no `timeout`.
limited() { perl -e 'alarm shift; exec @ARGV' "$@"; }

probe=$1
user='ann@example.com'
password='Pä55 wörd 🔑 (x)'
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
: > "$work/typed.txt"

# TextEdit's own autocorrect makes "word" of "wörd" once a space follows it. It
# is off for this launch alone: nothing is saved, and what is read back is what
# was typed.
echo "opening TextEdit"
limited 60 open -a TextEdit "$work/typed.txt" --args \
  -CorrectSpellingAutomatically NO -NSAutomaticSpellingCorrectionEnabled NO \
  -NSAutomaticTextCompletionEnabled NO -NSAutomaticInlinePredictionEnabled NO
sleep 5
code=0
limited 60 "$probe" --read "$user" "$password" > "$work/said" || code=$?
cat "$work/said"
if [ "$code" = 3 ]; then
  echo "::warning::macOS allows no typing on this machine, so Fill was not tried"
  exit 0
fi
[ "$code" = 0 ]
got=$(sed -n 's/^holds: //p' "$work/said")
want="$user"$'\t'"$password"
if [ "$got" != "$want" ]; then
  echo "typed: $want"
  echo "found: $got"
  exit 1
fi
echo "typed into TextEdit and read back"
# Only on a build machine: elsewhere it may hold somebody's own documents.
[ -z "${CI:-}" ] || pkill -x TextEdit || true
