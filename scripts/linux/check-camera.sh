#!/bin/bash
# Reads a QR code off made-up webcams: one that gives raw pictures, one that
# gives JPEGs, one that is taken, one that is unplugged, and none at all.
#
#   sudo scripts/linux/check-camera.sh <the linux_probe program>
#
# Needs root, for the files it puts in /dev and takes away again, and a C
# compiler, qrencode, imagemagick and python3. Does nothing where the computer
# has a camera of its own.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); probe=$1
if compgen -G "/dev/video*" > /dev/null; then echo "this computer has a camera; nothing was tried"; exit 0; fi
work=$(mktemp -d); trap 'rm -f /dev/video0 /dev/video1 /dev/video2; rm -rf "$work"' EXIT
cc -shared -fPIC -Wall -Wno-nonnull -o "$work/fake.so" "$here/fake_camera.c" -ldl
code="otpauth://totp/Example:ann@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example"

fail() { echo "FAILED: $1"; cat "$work/out"; exit 1; }
look() { env LD_PRELOAD="$work/fake.so" "${@:2}" timeout 20 "$probe" camera "$1" > "$work/out" 2>&1 || true; }
has() { grep -qF -- "$1" "$work/out" || fail "it did not say: $1"; }

echo "== no camera"
look 0; has "refused NoCamera"

# Tilted, off the middle and not quite sharp, as a hand holds it.
qrencode -s 7 -o "$work/code.png" "$code"
magick=$(command -v magick || command -v convert)
"$magick" -size 640x480 xc:'#707880' \( "$work/code.png" -background '#707880' -rotate 8 \) -geometry +150+40 -composite -blur 0x0.8 "$work/seen.png"
"$magick" "$work/seen.png" -depth 8 "rgb:$work/seen.rgb"
python3 - "$work/seen.rgb" /dev/video1 <<'X'
import sys
seen = open(sys.argv[1], "rb").read()
light = [16 + 219 * green // 255 for green in seen[1::3]]
open(sys.argv[2], "wb").write(b"".join(bytes((y, 128)) for y in light))
X
: > /dev/video0
"$magick" "$work/seen.png" -quality 80 "jpg:/dev/video2"

echo "== raw pictures"
look 0; has "code $code"
[ "$(grep -c 'light' "$work/out")" = 2 ] && [ "$(grep -n 'light off\|^done' "$work/out" | head -1 | cut -d: -f2)" = "light off" ] || fail "the light did not go off"
echo "== the camera after it, which gives JPEGs"
look 1; has "code $code"; has "light off"
echo "== and round again"
look 2; has "code $code"
echo "== one another app has"
look 0 FAKE_BUSY=1; has "refused Lost"; ! grep -q "light on" "$work/out" || fail "it was turned on"
echo "== one that is unplugged"
head -c 614400 /dev/zero | tr '\0' '\200' > /dev/video1
look 0 FAKE_GONE=5; has "pictures of [640, 480], 921600 bytes, of 2 cameras"; has "refused Lost"
echo "== a broken JPEG is no picture, and no harm"
printf '\xff\xd8 and then nothing' > /dev/video2
look 1; has "light off"; ! grep -q "pictures of\|refused\|panicked" "$work/out" || fail "it was taken for one"
echo "== all of it works"
