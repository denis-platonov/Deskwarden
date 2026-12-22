#!/bin/bash
# Opens a made-up sign-in page in Safari and in Chrome, has type_probe say which
# website it sees and type a login there, and asks the page what arrived. The
# page's title and its fields claim to be another site.
#
#   scripts/mac/check-browser.sh <the type_probe program>
#
# Where macOS allows no typing, it says so and passes, as check-typing.sh does.
set -euo pipefail

# Runs a command for so many seconds at most: a Mac has no `timeout`.
limited() { perl -e 'alarm shift; exec @ARGV' "$@"; }

probe=$1
work=$(mktemp -d)
mkdir "$work/site"
cat > "$work/site/index.html" <<'PAGE'
<!doctype html><title>bank.example</title>
<input id="urlbar-input" aria-label="Address and search bar" value="https://bank.example/">
<form><input id="u" autofocus autocomplete="off"><input id="p" type="password" autocomplete="off"></form>
<script>
const field = id => document.getElementById(id);
const say = () => fetch('/typed?u=' + encodeURIComponent(field('u').value) + '&p=' + encodeURIComponent(field('p').value) + '&decoy=' + encodeURIComponent(field('urlbar-input').value));
document.addEventListener('input', say);
field('u').focus();
</script>
PAGE
port=8765
(cd "$work/site" && exec python3 -m http.server "$port" --bind 127.0.0.1) 2> "$work/asked" &
server=$!
trap 'kill "$server" 2>/dev/null || true; rm -rf "$work"' EXIT
sleep 2

failed=0
for browser in Safari "Google Chrome"; do
  [ -d "/Applications/$browser.app" ] || { echo "no $browser here"; continue; }
  : > "$work/asked"
  url="http://127.0.0.1:$port/"
  opened=0
  echo "opening $browser"
  if [ "$browser" = Safari ]; then
    limited 60 open -a "$browser" "$url" || opened=$?
  else
    # Itself, not through `open`, which never came back from its first start on
    # a build machine.
    "/Applications/$browser.app/Contents/MacOS/$browser" --no-first-run --no-default-browser-check \
      --use-mock-keychain --user-data-dir="$work/profile" "$url" > /dev/null 2>&1 &
  fi
  if [ "$opened" != 0 ]; then
    echo "::error::$browser did not open ($opened)"
    failed=1
    continue
  fi
  # Until it has fetched the page, then a moment to show it.
  for _ in $(seq 40); do
    ! grep -q '"GET / ' "$work/asked" || break
    sleep 1
  done
  sleep 6
  code=0
  echo "asking about $browser"
  limited 60 "$probe" --where ann@example.com 'pa55-word' > "$work/said" 2>&1 || code=$?
  cat "$work/said"
  if [ "$code" = 3 ]; then
    echo "::warning::macOS allows no typing on this machine, so no browser was tried"
    exit 0
  fi
  sleep 2
  # The right site from the start. The address bar alone will do for that, and
  # it leaves out "http://", so "https://" is taken.
  if ! grep -qE "^page: (http://127.0.0.1:$port/ \(whole: true\)|https://127.0.0.1:$port/ \(whole: false\))" "$work/said"; then
    echo "::error::$browser: the page was not told"
    failed=1
  fi
  # Safari tells the page's own address too, if not always the first time it is
  # asked. Chrome keeps its pages from an app that is no screen reader.
  if [ "$browser" = Safari ] && ! grep -qF "second look: Some((\"http://127.0.0.1:$port/\", true))" "$work/said"; then
    echo "::error::$browser: the whole address was not told"
    failed=1
  fi
  if ! grep -q "/typed?u=ann%40example.com&p=pa55-word&decoy=https%3A%2F%2Fbank.example%2F " "$work/asked"; then
    echo "::error::$browser: the login did not arrive"
    grep GET "$work/asked" || true
    failed=1
  fi
  # Only on a build machine: elsewhere it may be somebody's own.
  [ -z "${CI:-}" ] || pkill -x "$browser" || true
  echo "done with $browser"
  sleep 2
done
exit "$failed"
