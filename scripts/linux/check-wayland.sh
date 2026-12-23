#!/bin/bash
# On Wayland, a vault nobody can see has to lock all the same: the desktop
# stops asking such a window for pictures. Uses sway on a virtual screen, and
# the demo's made-up vault.
#
#   scripts/linux/check-wayland.sh <the mac_demo program>
#
# Needs sway, xwayland, dbus and jq.
set -euo pipefail
demo=$1
here=$(cd "$(dirname "$0")" && pwd)

if [ -z "${DW_INSIDE:-}" ]; then
  export DW_INSIDE=1 LIBGL_ALWAYS_SOFTWARE=1 LANG=C.UTF-8 HOME=$(mktemp -d) XDG_RUNTIME_DIR=$(mktemp -d) XDG_SESSION_TYPE=wayland
  export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
  unset DISPLAY WAYLAND_DISPLAY; chmod 700 "$XDG_RUNTIME_DIR"
  exec timeout 60 dbus-run-session -- bash "$here/check-wayland.sh" "$demo"
fi

work=$(mktemp -d); trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
fail() { echo "FAILED: $1"; cat "$work/app" "$work/sway" | grep -v "keysym\|xkbcomp" | tail -30; exit 1; }
touch "$work/app"
echo 'exec env > '"$work/env" > "$work/config"
echo 'xwayland force' >> "$work/config"
sway -c "$work/config" > "$work/sway" 2>&1 &
for _ in $(seq 1 50); do grep -q ^WAYLAND_DISPLAY "$work/env" 2>/dev/null && break; sleep 0.2; done
eval "export $(grep -E '^(WAYLAND_DISPLAY|DISPLAY|SWAYSOCK)=' "$work/env" | tr '\n' ' ')"
[ -n "${DISPLAY:-}" ] || fail "sway offers no X11"

"$demo" "$work/pictures" stay > "$work/app" 2>&1 & app=$!
for _ in $(seq 1 75); do grep -qx unlocked "$work/app" && break; sleep 0.2; done
grep -qx unlocked "$work/app" || fail "the made-up vault did not open"
seen() { swaymsg -t get_tree | jq "[.. | objects | select(.pid? == $app)][0].visible"; }
[ "$(seen)" = true ] || fail "its window is not on the screen"
swaymsg "[pid=$app] move to scratchpad" > /dev/null; sleep 2
[ "$(seen)" = false ] || fail "its window is still on the screen"
dbus-send --session --type=signal /org/gnome/ScreenSaver org.gnome.ScreenSaver.ActiveChanged boolean:true
for _ in $(seq 1 25); do grep -qx locked "$work/app" && break; sleep 0.2; done
grep -qx locked "$work/app" || fail "the vault stayed open while nobody could see it"
echo "== it locks while nobody can see it"
