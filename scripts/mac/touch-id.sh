#!/bin/bash
# Builds the Swift files beside it that the app calls into the folder given as
# the first argument, and prints the RUSTFLAGS that link them. On a Mac nothing of `deskwarden-mac` links without.
#
#   export RUSTFLAGS=$(scripts/mac/touch-id.sh <folder>)
set -euo pipefail

mkdir -p "$1"
out=$(cd "$1" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
sdk=$(xcrun --sdk macosx --show-sdk-path)
swiftc=$(xcrun --sdk macosx --find swiftc)

"$swiftc" -O -parse-as-library -emit-library -static -module-name DeskwardenTouchID \
  -sdk "$sdk" -target "$(uname -m)-apple-macosx${MACOSX_DEPLOYMENT_TARGET:-13.0}" \
  -o "$out/libdeskwarden_touch_id.a" "$here/touch_id.swift" "$here/read_qr.swift" \
  "$here/read_camera.swift" "$here/replace_app.swift" "$here/key_page.swift" >&2

# Where the linker finds what Swift's objects ask for: the system's own Swift,
# and the compiler's small compatibility archives.
echo "-L native=$out -L native=$sdk/usr/lib/swift -L native=$(dirname "$(dirname "$swiftc")")/lib/swift/macosx"
