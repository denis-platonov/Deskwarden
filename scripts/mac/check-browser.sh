#!/bin/bash
# Opens a made-up sign-in page in Safari and in Chrome, has type_probe say which
# website it sees and type a login there, and asks the page what arrived. The
# page's title and its fields claim to be another site.
#
#   scripts/mac/check-browser.sh <the type_probe program>
#
# Where macOS allows no typing, it says so and passes, as check-typing.sh does.
set -euo pipefail

probe=$1
work=$(mktemp -d)
mkdir "$work/site"
cat > "$work/site/index.html" <<'PAGE'
<!doctype html><title>bank.example</title>
<input id="urlbar-input" aria-label="Address and search bar" value="https://bank.example/">
<form><input id="u" autofocus autocomplete="off"><input id="p" type="password" autocomplete="off"></form>
<script>
const field = id => document.getElementById(id);
const say = () => fetch('/typed?u=' + encodeURIComponent(field('u').value) + '&p=' + encodeURIComponent(field('p').value));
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
  if [ "$browser" = Safari ]; then
    open -a "$browser" "$url"
  else
    open -na "$browser" --args --no-first-run --no-default-browser-check --user-data-dir="$work/profile" "$url"
  fi
  sleep 12
  code=0
  "$probe" ann@example.com 'pa55-word' > "$work/said" 2>&1 || code=$?
  cat "$work/said"
  if [ "$code" = 3 ]; then
    echo "::warning::macOS allows no typing on this machine, so no browser was tried"
    exit 0
  fi
  sleep 2
  if ! grep -q "page: http://127.0.0.1:$port/ (whole: true)" "$work/said"; then
    echo "::error::$browser: the page was not told"
    failed=1
  fi
  if ! grep -q "/typed?u=ann%40example.com&p=pa55-word " "$work/asked"; then
    echo "::error::$browser: the login did not arrive"
    tail -3 "$work/asked"
    failed=1
  fi
  # Only on a build machine: elsewhere it may be somebody's own.
  [ -z "${CI:-}" ] || pkill -x "$browser" || true
  sleep 2
done
exit "$failed"
