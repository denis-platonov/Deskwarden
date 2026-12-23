#!/bin/bash
# The window has no title bar of the desktop's: tries moving it by its own top
# bar, resizing it by its edges, and its three buttons, with a real mouse
# pointer under a window manager.
#
#   scripts/linux/check-window.sh <the mac_demo program> [a folder for pictures]
#
# Needs xvfb, openbox, xdotool, imagemagick, dbus and xauth.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); demo=$1; pictures=${2:-}
if [ -z "${INSIDE:-}" ]; then
  export INSIDE=1
  exec timeout 100 xvfb-run -a -s "-screen 0 1400x900x24" dbus-run-session -- bash "$here/check-window.sh" "$demo" "$pictures"
fi
work=$(mktemp -d); mkdir "$work/run"; chmod 700 "$work/run"
export HOME=$work XDG_RUNTIME_DIR=$work/run LIBGL_ALWAYS_SOFTWARE=1 LANG=C.UTF-8
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
openbox > /dev/null 2>&1 & sleep 0.5
"$demo" "$work/demo" stay > "$work/app" 2>&1 & running=$!
class=io.github.denis_platonov.Deskwarden
ours=$(timeout 30 xdotool search --sync --onlyvisible --class $class | head -1); sleep 3

now() { eval "$(xdotool getwindowgeometry --shell "$ours")"; }
near() { local off=$(($1 - $2)); [ ${off#-} -le 12 ]; }
is() { # why x y width height, give or take what the pointer goes before a press is a drag
  for _ in $(seq 20); do now; near $X $2 && near $Y $3 && near $WIDTH $4 && near $HEIGHT $5 && return; sleep 0.1; done
  echo "FAILED: $1: wanted $2 $3 $4 $5, it is $X $Y $WIDTH $HEIGHT"; cat "$work/app"; exit 1
}
drag() { # from the window's corner, and how far
  now; xdotool mousemove $((X + $1)) $((Y + $2)); sleep 0.2; xdotool mousedown 1; sleep 0.2
  for _ in 1 2 3 4 5; do xdotool mousemove_relative -- $(($3 / 5)) $(($4 / 5)); sleep 0.05; done
  sleep 0.1; xdotool mouseup 1; sleep 0.3
}
click() { now; xdotool mousemove $((X + $1)) $((Y + $2)); sleep 0.2; xdotool click "${@:3}" 1; }

xdotool windowsize --sync "$ours" 1100 700; xdotool windowmove "$ours" 60 40; is "it has a frame around it" 60 40 1100 700
goes() { # why, and how much x y width and height change with the drag after it
  now; local x=$((X + $2)) y=$((Y + $3)) w=$((WIDTH + $4)) h=$((HEIGHT + $5))
  drag "${@:6}"; is "$1" $x $y $w $h
}
echo "== moved by its top bar, and by its logo right after"
goes "the bar did not move it" 50 30 0 0 770 20 50 30
goes "the logo did not move it" -40 20 0 0 200 40 -40 20
echo "== resized by every edge"
goes right 0 0 40 0 $((WIDTH - 2)) 400 40 0
goes bottom 0 0 0 30 600 $((HEIGHT - 2)) 0 30
goes "lower left" 30 0 -30 30 2 $((HEIGHT - 2)) 30 30
goes left -30 0 30 0 2 400 -30 0
goes top 0 -30 0 30 600 1 0 -30
goes "upper left" 30 30 -30 -30 3 3 30 30
now; drag $((WIDTH - 2)) $((HEIGHT - 2)) -500 -500; is "it was made too small" $X $Y 960 620
echo "== the first click after it is heard"
now; at="$X $Y"
[ -z "$pictures" ] || { mkdir -p "$pictures"; import -window root "$pictures/linux-window.png"; }
click 891 17; is "maximize" 0 0 1400 900
sleep 0.6; click 700 8 --repeat 2 --delay 90; is "a double click on the bar" $at 960 620
echo "== minimized and closed by its buttons"
click 845 17; sleep 0.7
[ -z "$(xdotool search --onlyvisible --class $class 2>/dev/null)" ] || { echo "FAILED: it was not minimized"; exit 1; }
xdotool windowactivate --sync "$ours"; sleep 0.7
click 940 17; for _ in $(seq 30); do kill -0 $running 2>/dev/null || break; sleep 0.1; done
! kill -0 $running 2>/dev/null || { echo "FAILED: it was not closed"; exit 1; }
echo "== all of it works"
