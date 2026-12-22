#!/bin/bash
# Makes Deskwarden.flatpak, one file that installs on any distribution with
# Flatpak, from the tree bundle.sh left in the folder given as the first
# argument (default: deskwarden/target/linux).
#
#   scripts/linux/flatpak.sh [folder]
#
# Needs flatpak and flatpak-builder; the runtime comes from Flathub.
set -euo pipefail

id=io.github.denis_platonov.Deskwarden
here=$(cd "$(dirname "$0")" && pwd)
out=$(cd "${1:-$here/../../deskwarden/target/linux}" && pwd)
flathub=https://dl.flathub.org/repo/flathub.flatpakrepo
work=$out/flatpak
rm -rf "$work"
mkdir -p "$work"
tr -d '\r' < "$here/$id.yml" > "$work/$id.yml"
cp -r "$out/tree" "$work/tree"
cd "$work"
flatpak remote-add --user --if-not-exists flathub "$flathub"
flatpak-builder --user --install-deps-from=flathub --disable-rofiles-fuse --force-clean --repo=repo build "$id.yml"
version=$(sed -n 's/.*<release version="\([^"]*\)".*/\1/p' "tree/usr/share/metainfo/$id.metainfo.xml")
file=$out/Deskwarden-$version-$(uname -m).flatpak
flatpak build-bundle --runtime-repo="$flathub" repo "$file" "$id"
cd "$out"
rm -rf "$work"
echo "$file"
