#!/bin/bash
# Tries typing a login into other apps, and the shortcuts that work in them,
# on a virtual X11 screen.
#
#   scripts/linux/check-fill.sh <the linux_probe program> <the app> <a folder for pictures> [tk|gtk|rest] [mac_demo]
#
# With the mac_demo program, `rest` also picks a login out of its made-up vault.
# The parts need nothing of each other, and can be run at the same time.
#
# Needs what check.sh does, and python3-tk, gir1.2-gtk-3.0 and x11-xkb-utils.
set -euo pipefail
probe=$1; app=$2; pictures=$3; part=${4:-all}; demo=${5:-}; mkdir -p "$pictures"
here=$(cd "$(dirname "$0")" && pwd)

if [ -z "${DW_INSIDE:-}" ]; then
  export DW_INSIDE=1 LIBGL_ALWAYS_SOFTWARE=1 LANG=C.UTF-8 HOME=$(mktemp -d) XDG_RUNTIME_DIR=$(mktemp -d) XDG_SESSION_TYPE=x11
  unset WAYLAND_DISPLAY; chmod 700 "$XDG_RUNTIME_DIR"
  exec timeout 170 xvfb-run -a -s "-screen 0 1400x900x24" dbus-run-session -- bash "$here/check-fill.sh" "$probe" "$app" "$pictures" "$part" "$demo"
fi

work=$(mktemp -d); trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
fail() { echo "FAILED: $1"; [ -z "${2:-}" ] || tail -20 "$2"; exit 1; }
openbox >/dev/null 2>&1 & sleep 1
name='ann.wörd@example.com' password='Pä55 w€Rd_~^`"Жя<>{}|日'

made_up='ann@example.com|correct horse battery'

form() { # which: opens it, in front
  python3 "$here/sign_in_form.py" "$1" > "$work/form" 2>&1 & form=$!
  window=
  for _ in $(seq 1 75); do
    # A window that closes while it is being looked at fails the whole search.
    window=$(xdotool search --onlyvisible --name '^Sign in$' 2>/dev/null | tail -1) || true
    [ -z "$window" ] || break
    sleep 0.2
  done
  [ -n "$window" ] || fail "the made-up app did not open" "$work/form"
  xdotool windowactivate --sync "$window"; sleep 1
}
filled() { # why
  sleep 0.5
  [ "$(tail -1 "$work/form")" = "$name|$password" ] || { cat "$work/fill"; fail "$1: wanted $name|$password" "$work/form"; }
  kill $form; wait $form 2>/dev/null || true; sleep 0.5
}
fill() { "$probe" fill "$name" "$password" > "$work/fill" 2>&1; }

before=$(xmodmap -pke | md5sum)
for kit in tk gtk; do
  [ $part = all ] || [ $part = $kit ] || continue
  echo "== $kit"
  form $kit; fill; filled "typing"
  echo "== $kit, with Caps Lock on"
  form $kit; xdotool key Caps_Lock; fill; filled "Caps Lock"
  xset q | grep -q "Caps Lock: *on" || fail "Caps Lock was not put back"
  xdotool key Caps_Lock
  echo "== $kit, on a Greek and then a French keyboard"
  setxkbmap -layout gr,us; sleep 0.5; form $kit; fill; filled "Greek"
  setxkbmap -layout fr; sleep 0.5; form $kit; fill; filled "French"
  setxkbmap -layout us; sleep 0.5
done
setxkbmap -layout us; sleep 0.5

if [ $part = all ] || [ $part = rest ]; then
echo "== another window comes to the front"
form tk; first=$window; cp "$work/form" "$work/kept"
xterm -T Other -e "cat > $work/other" & sleep 1
xdotool windowactivate --sync "$first"; sleep 0.5
long=$(printf 'abcdefgh%.0s' $(seq 1 20))
"$probe" fill "$long" "$password" > "$work/fill" 2>&1 & one=$!
sleep 0.9; xdotool search --name '^Other$' windowactivate --sync; wait $one
grep -q "auto-type stopped" "$work/fill" || fail "it did not stop" "$work/fill"
xdotool key Return; sleep 0.3
[ "$(tr -d '\n' < "$work/other" | wc -c)" -le 1 ] || fail "the other window was typed into" "$work/other"
echo "stopped, and the other window got $(tr -d '\n' < "$work/other" | wc -c) letters"
pkill -P $$ xterm || true; kill $form; wait $form 2>/dev/null || true
fi

echo "== the keyboard is as it was"
sleep 0.5; [ "$(xmodmap -pke | md5sum)" = "$before" ] || { xmodmap -pke > "$work/map"; fail "keys were left changed"; }

if [ $part = all ] || [ $part = rest ]; then
echo "== the app's own shortcuts"
"$app" > "$work/app" 2>&1 & running=$!
id=io.github.denis_platonov.Deskwarden
ours=$(timeout 30 xdotool search --sync --onlyvisible --class $id | head -1); sleep 3
form gtk
front() { xdotool getactivewindow; }
wait_front() { for _ in $(seq 1 30); do [ "$(front)" = "$1" ] && return; sleep 0.1; done; fail "$2" "$work/app"; }
xdotool key ctrl+alt+b; wait_front "$ours" "the Fill shortcut did not bring it up"
sleep 1; import -window root "$pictures/linux-fill-locked.png"
xdotool windowminimize --sync "$ours"; xdotool windowactivate --sync "$window"
xdotool key ctrl+alt+d; wait_front "$ours" "the Open shortcut did not bring it back"
xdotool key Num_Lock; xdotool windowactivate --sync "$window"
xdotool key ctrl+alt+d; wait_front "$ours" "the shortcut does not work with Num Lock on"
kill $running $form; wait $running $form 2>/dev/null || true

if [ -n "$demo" ]; then
  echo "== a login is picked, and typed into the app it was called from"
  "$demo" "$work/demo-pictures" stay > "$work/app" 2>&1 & running=$!
  ours=$(timeout 30 xdotool search --sync --onlyvisible --class $id | head -1); sleep 5
  form gtk; called=$window
  xdotool key ctrl+alt+b; wait_front "$ours" "the Fill shortcut did not bring it up"; sleep 1.5
  xdotool type --delay 60 github; sleep 1; import -window root "$pictures/linux-fill-panel.png"
  xdotool key Return; wait_front "$called" "the app did not come back to the front"
  sleep 3; import -window root "$pictures/linux-fill-filled.png"
  [ "$(tail -1 "$work/form")" = "$made_up" ] || fail "wanted $made_up" "$work/form"
  echo "== called again, and closed with Esc"
  xdotool key ctrl+alt+b; wait_front "$ours" "it did not come up again"; sleep 1
  xdotool key Escape; wait_front "$called" "Esc did not go back to the app"
fi
fi
echo "== all of it works"
