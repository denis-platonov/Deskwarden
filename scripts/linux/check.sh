#!/bin/bash
# Tries the installed Deskwarden, and what it asks of a desktop, on a virtual
# screen. The desktop's portals are played by fake_portal.py: nobody is there
# to answer a dialog.
#
#   scripts/linux/check.sh <the linux_probe program> <a folder for a picture>
#
# Needs xvfb, openbox, xdotool, xclip, qrencode, imagemagick, dbus and
# python3-dbus, python3-gi.
set -euo pipefail
probe=$1; pictures=$2; mkdir -p "$pictures"
here=$(cd "$(dirname "$0")" && pwd)

if [ -z "${DW_INSIDE:-}" ]; then
  export DW_INSIDE=1 LIBGL_ALWAYS_SOFTWARE=1 LANG=C.UTF-8 HOME=$(mktemp -d) XDG_RUNTIME_DIR=$(mktemp -d) XDG_SESSION_TYPE=x11
  unset WAYLAND_DISPLAY; chmod 700 "$XDG_RUNTIME_DIR"
  exec timeout 170 xvfb-run -a -s "-screen 0 1400x900x24" dbus-run-session -- bash "$here/check.sh" "$probe" "$pictures"
fi

work=$(mktemp -d); trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
fail() { echo "FAILED: $1"; [ -z "${2:-}" ] || cat "$2"; exit 1; }
has() { grep -qF -- "$2" "$1" || fail "expected “$2”" "$1"; }
openbox >/dev/null 2>&1 &

echo "== the clipboard"
"$probe" copy "s3cret words" > "$work/copy" 2>&1 & one=$!
sleep 1; [ "$(xclip -o -selection clipboard)" = "s3cret words" ] || fail "another app could not paste it" "$work/copy"
xclip -o -selection clipboard -t TARGETS | grep -q x-kde-passwordManagerHint || fail "it is not marked as a password"
wait $one; has "$work/copy" "still ours: true"
"$probe" copy mine > "$work/copy2" 2>&1 & one=$!
sleep 1; printf theirs | xclip -i -selection clipboard; wait $one
has "$work/copy2" "still ours: false"
[ "$(xclip -o -selection clipboard)" = theirs ] || fail "it cleared what another app had copied"

echo "== QR codes"
code="otpauth://totp/Example:ann?secret=JBSWY3DPEHPK3PXP&issuer=Example"
qrencode -s 4 -o "$work/code.png" "$code"; qrencode -s 2 -o "$work/small.png" "$code"
convert "$work/code.png" -quality 80 "$work/code.jpg"; convert -size 1400x900 xc:white "$work/none.png"
convert "$work/none.png" "$work/code.png" -geometry +700+300 -composite "$work/screen.png"
for each in code.png small.png code.jpg screen.png; do
  "$probe" qr "$work/$each" > "$work/qr" 2>&1; has "$work/qr" "1 read: $code"
done
"$probe" qr "$work/none.png" > "$work/qr" 2>&1; has "$work/qr" "0 read"

echo "== the desktop's dialogs"
cp "$work/screen.png" "$work/shot one.png"
python3 "$here/fake_portal.py" "$work/chosen file.json" "$work/shot one.png" > "$work/portal" 2>&1 &
for _ in $(seq 1 30); do grep -q ready "$work/portal" && break; sleep 0.2; done
"$probe" open > "$work/open" 2>&1; has "$work/open" "chosen file.json"
"$probe" save > "$work/save" 2>&1; has "$work/save" "chosen file.json"; has "$work/portal" "vault.json"
"$probe" open > "$work/open" 2>&1; has "$work/open" "chosen: Ok(None)"
"$probe" browse https://example.com/page > "$work/browse" 2>&1; has "$work/portal" "opened https://example.com/page"
[ ! -s "$work/browse" ] || fail "opening a page complained" "$work/browse"
"$probe" browse "mailto:ann@example.com?subject=a%20link" > "$work/browse" 2>&1; has "$work/portal" "opened mailto:ann@example.com?subject=a%20link"
"$probe" browse file:///etc/passwd > "$work/browse" 2>&1; ! grep -q passwd "$work/portal" || fail "it opened a file"
"$probe" screens > "$work/shot" 2>&1; has "$work/shot" "1 read: $code"
[ ! -e "$work/shot one.png" ] || fail "the picture of the screen was left behind"

echo "== leaving, and one copy at a time"
"$probe" leaving > "$work/leaving" 2>&1 & one=$!
for _ in $(seq 1 30); do grep -q listening "$work/leaving" && break; sleep 0.2; done; sleep 1
dbus-send --session --type=signal /org/gnome/ScreenSaver org.gnome.ScreenSaver.ActiveChanged boolean:false
dbus-send --session --type=signal /org/gnome/ScreenSaver org.gnome.ScreenSaver.ActiveChanged boolean:true
"$probe" leaving > "$work/second" 2>&1; has "$work/second" "another copy is open"
wait $one; has "$work/leaving" "Away(WorkstationLocked)"; has "$work/leaving" "heard: Open"
[ "$(grep -c WorkstationLocked "$work/leaving")" = 1 ] || fail "unlocking the screen counted as leaving" "$work/leaving"

echo "== fonts"
"$probe" fonts > "$work/fonts" 2>&1; cat "$work/fonts"

echo "== the installed app"
deskwarden > "$work/app" 2>&1 & app=$!
window=$(timeout 30 xdotool search --sync --onlyvisible --class io.github.denis_platonov.Deskwarden | head -1)
[ -n "$window" ] || fail "no window" "$work/app"
sleep 3; import -window root "$pictures/linux-app.png"
timeout 20 deskwarden || fail "a second copy did not hand over to the first"
xdotool search --class io.github.denis_platonov.Deskwarden | wc -l
open=$(find "$HOME" -ipath "*deskwarden*" -perm /077)
[ -z "$open" ] || fail "other users can read its files: $open"
xdotool windowclose "$window"
for _ in $(seq 1 50); do kill -0 $app 2>/dev/null || break; sleep 0.2; done
kill -0 $app 2>/dev/null && fail "closing the window did not quit it" "$work/app"
echo "== all of it works"
