#!/bin/bash
# Makes a QR code, reads it out of its file, then shows it on the screen and
# reads it from there.
#
#   scripts/mac/check-qr.sh <the qr_probe program> <a folder for a picture>
#
# Where macOS allows no pictures of the screen, it says so and passes.
set -euo pipefail

# Runs a command for so many seconds at most: a Mac has no `timeout`.
limited() { perl -e 'alarm shift; exec @ARGV' "$@"; }

probe=$1
pictures=$2
code='otpauth://totp/Example:ann@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example'
work=$(mktemp -d)
# On somebody's own Mac, Preview may hold their work.
trap '[ -z "${CI:-}" ] || pkill -x Preview || true; rm -rf "$work"' EXIT

cat > "$work/make.swift" <<'SWIFT'
import AppKit
import CoreImage
let filter = CIFilter(name: "CIQRCodeGenerator")!
filter.setValue(Data(CommandLine.arguments[1].utf8), forKey: "inputMessage")
let code = filter.outputImage!.samplingNearest().transformed(by: CGAffineTransform(scaleX: 6, y: 6))
let area = code.extent.insetBy(dx: -40, dy: -40)
let sheet = code.composited(over: CIImage(color: .white).cropped(to: area))
let picture = CIContext().createCGImage(sheet, from: area)!
let png = NSBitmapImageRep(cgImage: picture).representation(using: .png, properties: [:])!
try png.write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
SWIFT
limited 120 xcrun swiftc -o "$work/make" "$work/make.swift"
limited 30 "$work/make" "$code" "$work/code.png"

got=$(limited 60 "$probe" picture "$work/code.png")
if [ "$got" != "$code" ]; then
  echo "::error::the code was not read out of its picture"
  echo "found: $got"
  exit 1
fi
echo "read out of a picture"

echo "not a picture" > "$work/words.png"
if limited 60 "$probe" picture "$work/words.png"; then
  echo "::error::a file of words was read as a picture"
  exit 1
fi

# None of GitHub's Macs has a camera, so this is as far as it goes there: the
# app has to say so, and not ask, wait or fall over.
if [ -n "${CI:-}" ]; then
  status=0
  limited 60 "$probe" camera || status=$?
  case $status in
    0) echo "the camera works" ;;
    4) echo "there is no camera, and it says so" ;;
    *) echo "::error::the camera check ended with $status"; exit 1 ;;
  esac
fi

limited 60 open -a Preview "$work/code.png"
for try in 1 2 3 4 5; do
  sleep 3
  status=0
  got=$(limited 60 "$probe" screens) || status=$?
  if [ "$status" = 3 ]; then
    echo "::warning::macOS allows no pictures of the screen on this machine, so the scan was not tried"
    exit 0
  fi
  if [ "$status" = 0 ] && [ "$got" = "$code" ]; then
    echo "read off the screen"
    exit 0
  fi
  echo "try $try: ended with $status, found: $got"
done
mkdir -p "$pictures"
limited 30 screencapture -x "$pictures/qr-not-found.png" || true
echo "::error::the code was not read off the screen"
exit 1
