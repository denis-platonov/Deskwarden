#!/bin/bash
# Tries the icon in the tray, closing the window into it, and opening at login,
# on a virtual X11 screen with a made-up tray.
#
#   scripts/linux/check-tray.sh <the linux_probe program> <the app> <the mac_demo program>
#
# Needs what check.sh does, and wmctrl.
set -euo pipefail
probe=$1; app=$2; demo=$3
here=$(cd "$(dirname "$0")" && pwd)

if [ -z "${DW_INSIDE:-}" ]; then
  export DW_INSIDE=1 LIBGL_ALWAYS_SOFTWARE=1 LANG=C.UTF-8 HOME=$(mktemp -d) XDG_RUNTIME_DIR=$(mktemp -d) XDG_SESSION_TYPE=x11
  unset WAYLAND_DISPLAY XDG_CONFIG_HOME; chmod 700 "$XDG_RUNTIME_DIR"
  exec timeout 110 xvfb-run -a -s "-screen 0 1400x900x24" dbus-run-session -- bash "$here/check-tray.sh" "$probe" "$app" "$demo"
fi

work=$(mktemp -d); trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
fail() { echo "FAILED: $1"; [ -z "${2:-}" ] || tail -20 "$2"; exit 1; }
until_() { # why, then what has to come true
  local why=$1; shift
  for _ in $(seq 1 50); do ! "$@" || return 0; sleep 0.2; done
  fail "$why" "$work/tray"
}
id=io.github.denis_platonov.Deskwarden
openbox >/dev/null 2>&1 & sleep 1
open_() { "$@" > "$work/app" 2>&1 & running=$!; ours=$(timeout 30 xdotool search --sync --onlyvisible --class $id | head -1); sleep 3; }
# Asked of the window manager: a made-up Alt+F4 is lost now and then.
close_() { wmctrl -i -c "$ours"; }
gone() { ! kill -0 $running 2>/dev/null; }
seen() { xdotool search --onlyvisible --class $id >/dev/null 2>&1; }
unseen() { ! seen; }
listed() { ! xprop -id "$ours" _NET_WM_STATE | grep -q SKIP_TASKBAR; }
unlisted() { ! listed; }
last_menu() { grep '^menu' "$work/tray" | tail -1 | grep -qxF "menu $1"; }
click() { # a row's number
  dbus-send --session --print-reply --dest="$item" /MenuBar com.canonical.dbusmenu.Event int32:"$1" string:clicked variant:int32:0 uint32:0 > /dev/null
}
: > "$work/tray"

echo "== with no tray, closing the window quits"
open_ "$app"; close_; until_ "it did not quit" gone
[ "$("$probe" login | tail -1)" = "after: None" ] || fail "opening at login is offered with nowhere to wait"
rm -rf "$HOME/.config/autostart"

echo "== a tray that comes later is found"
open_ "$demo" "$work/pictures" stay
python3 "$here/fake_tray.py" >> "$work/tray" 2>&1 &
until_ "it did not join the tray" grep -q '^item' "$work/tray"
item=$(sed -n 's/^item \([^ ]*\) .*/\1/p' "$work/tray" | tail -1)
grep '^item' "$work/tray" | grep -qF "Deskwarden /MenuBar [(48, 48, 9216), (128, 128, 65536)]" || fail "the icon is wrong" "$work/tray"
rows="Open Deskwarden | Fill a login in the app in front | -- | Lock | Sync | -- | Quit"
until_ "the menu is wrong" last_menu "$rows"

echo "== closing the window leaves it in the tray alone"
close_
until_ "the window did not go" unseen; until_ "it is still in the taskbar" unlisted
sleep 1; ! gone || fail "it quit" "$work/app"
echo "== Open, and a click on the icon, bring it back"
click 1; until_ "Open did not bring it back" seen; until_ "it is not in the taskbar" listed
close_; until_ "the window did not go again" unseen
dbus-send --session --print-reply --dest="$item" /StatusNotifierItem org.kde.StatusNotifierItem.Activate int32:0 int32:0 > /dev/null
until_ "the icon did not bring it back" seen
echo "== Lock works while it is out of sight, and is then switched off"
close_; until_ "the window did not go a third time" unseen
click 4; until_ "it did not lock" last_menu "${rows/Lock | Sync/Lock (off) | Sync (off)}"; ! seen || fail "locking brought it back"
echo "== Quit does"
click 7; until_ "it did not quit" gone

echo "== opening at login"
[ "$("$probe" login | tr '\n' ' ')" = "before: Some(Off) said: None after: Some(On) " ] || fail "it was not switched on"
desktop-file-validate "$HOME/.config/autostart/$id.desktop"
"$app" --at-login > "$work/app" 2>&1 & running=$!
until_ "it is not in the tray" bash -c "[ \$(grep -c '^item' '$work/tray') -ge 3 ]"
sleep 4; ! seen || fail "it opened a window"
! gone || fail "it quit" "$work/app"
echo "== opened again, it comes out"
timeout 20 "$app"; until_ "the second copy did not bring it out" seen
"$probe" login off | grep -q "after: Some(Off)" || fail "it was not switched off"
[ ! -e "$HOME/.config/autostart/$id.desktop" ] || fail "its file was left"
echo "== a link from a security key's page reaches the copy that is open"
kill $running; until_ "it did not end" gone
"$probe" leaving > "$work/heard" 2>&1 &
heard() { grep -qxF "$1" "$work/heard"; }
until_ "the probe did not start" heard listening
link='bitwarden://webauthn-callback?data=%7B%22a%22%3A1%7D'
gio open "$link"; until_ "the link did not arrive" heard "heard: Back(a link of ${#link})"
gio open 'bitwarden://something-else'; until_ "any other link does more than open the window" heard "heard: Open"
echo "== all of it works"
