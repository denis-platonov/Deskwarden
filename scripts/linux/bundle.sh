#!/bin/bash
# Builds Deskwarden's .deb for this computer's processor, or for the one named
# in ARCH (amd64 or arm64, with that compiler installed), and the folder tree
# the Flatpak is made from (flatpak.sh), into the folder given as the first
# argument (default: deskwarden/target/linux).
#
#   scripts/linux/bundle.sh [folder]
#
# Build it on the oldest Ubuntu it should run on: it needs at least the C
# library it was built with.
set -euo pipefail

id=io.github.denis_platonov.Deskwarden
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
out=${1:-$root/deskwarden/target/linux}
rm -rf "$out/tree"
mkdir -p "$out/tree"
out=$(cd "$out" && pwd)
tree=$out/tree
version=$(sed -n 's/^version = "\([^"]*\)".*/\1/p' "$root/deskwarden/Cargo.toml" | head -1)

cd "$root/deskwarden"
target=${CARGO_TARGET_DIR:-$root/deskwarden/target}
arch=${ARCH:-$(dpkg --print-architecture)}
if [ "$arch" = "$(dpkg --print-architecture)" ]; then
  cargo build --release --locked -p deskwarden-mac
else
  case $arch in arm64) cpu=aarch64 ;; amd64) cpu=x86_64 ;; *) echo "no Linux app for $arch"; exit 1 ;; esac
  export CARGO_TARGET_${cpu^^}_UNKNOWN_LINUX_GNU_LINKER=$cpu-linux-gnu-gcc
  cargo build --release --locked -p deskwarden-mac --target "$cpu-unknown-linux-gnu"
  target=$target/$cpu-unknown-linux-gnu
fi

install -Dm755 "$target/release/deskwarden-mac" "$tree/usr/bin/deskwarden"
text() { # from, to: no carriage returns, whatever git made of them
  mkdir -p "$(dirname "$2")"
  tr -d '\r' < "$1" | sed "s/@VERSION@/$version/; s/@DATE@/$(date -u +%F)/" > "$2"
  chmod 644 "$2"
}
text "$here/$id.desktop" "$tree/usr/share/applications/$id.desktop"
text "$here/$id.metainfo.xml" "$tree/usr/share/metainfo/$id.metainfo.xml"
for size in 48 128 256; do
  install -Dm644 "assets/linux/deskwarden-$size.png" "$tree/usr/share/icons/hicolor/${size}x$size/apps/$id.png"
done
# What the desktop asks before the vault is unlocked with the computer's login,
# in every language the app has.
policy=$tree/usr/share/polkit-1/actions/$id.unlock.policy
mkdir -p "$(dirname "$policy")"
{
  cat <<'POLICY'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE policyconfig PUBLIC "-//freedesktop//DTD PolicyKit Policy Configuration 1.0//EN" "http://www.freedesktop.org/standards/PolicyKit/1/policyconfig.dtd">
<policyconfig>
POLICY
  echo "  <action id=\"$id.unlock\">"
  for part in description message; do
    for words in locales/en.txt $(ls locales/*.txt | grep -v /en.txt); do
      lang=$(basename "$words" .txt); lang=${lang/zh-Hans/zh_CN}; lang=${lang/zh-Hant/zh_TW}; lang=${lang/-/_}
      [ "$lang" = en ] && of="" || of=" xml:lang=\"$lang\""
      echo "    <$part$of>Deskwarden: $(tr -d '\r' < "$words" | sed -n 's/^mac.pc_unlock = //p')</$part>"
    done
  done
  cat <<POLICY
    <icon_name>$id</icon_name>
    <defaults>
      <allow_any>no</allow_any>
      <allow_inactive>no</allow_inactive>
      <allow_active>auth_self</allow_active>
    </defaults>
  </action>
</policyconfig>
POLICY
} > "$policy"
chmod 644 "$policy"
# The words a person's fingerprint is read out in, and a passphrase's.
for words in eff_large_wordlist.txt wordlist.txt; do
  install -Dm644 "assets/$words" "$tree/usr/share/deskwarden/$words"
done
desktop-file-validate "$tree/usr/share/applications/$id.desktop"
appstreamcli validate --no-net "$tree/usr/share/metainfo/$id.metainfo.xml" || [ $? = 3 ]

# Debian's own: what the package needs, and its papers.
deb=$out/deb
rm -rf "$deb"
cp -r "$tree" "$deb"
doc=$deb/usr/share/doc/deskwarden
mkdir -p "$doc" "$deb/DEBIAN"
cat > "$doc/copyright" <<PAPER
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Deskwarden
Source: https://github.com/denis-platonov/deskwarden

Files: *
Copyright: Denis Platonov
License: AGPL-3.0-or-later
 This program is free software: you can redistribute it and/or modify it under
 the terms of the GNU Affero General Public License as published by the Free
 Software Foundation, either version 3 of the License, or (at your option) any
 later version. The full text is at https://www.gnu.org/licenses/agpl-3.0.txt
PAPER
# `~` sorts before the release a -dev build comes before.
number=${version/-/\~}
printf 'deskwarden (%s) unstable; urgency=medium\n\n  * See https://github.com/denis-platonov/deskwarden/blob/main/CHANGELOG.md\n\n -- Denis Platonov <denis-platonov@users.noreply.github.com>  %s\n' \
  "$number" "$(date -uR)" | gzip -9n > "$doc/changelog.gz"
chmod 644 "$doc"/*
# The display libraries are opened by name while it runs, so no tool finds them.
cat > "$deb/DEBIAN/control" <<CONTROL
Package: deskwarden
Version: $number
Architecture: $arch
Maintainer: Denis Platonov <denis-platonov@users.noreply.github.com>
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Depends: libc6 (>= $(ldd --version | sed -n '1s/.* //p')), libgcc-s1, libxkbcommon0, libxkbcommon-x11-0, libegl1, libgl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, libwayland-client0, libwayland-egl1, xdg-desktop-portal
Recommends: polkitd | policykit-1, gnome-keyring | kwalletmanager, xdg-desktop-portal-gtk | xdg-desktop-portal-backend, fonts-noto-cjk
Section: utils
Priority: optional
Homepage: https://github.com/denis-platonov/deskwarden
Description: Your Bitwarden-compatible vault on your desktop
 Deskwarden opens the vault on a Bitwarden-compatible server that you host
 yourself, such as Vaultwarden: logins, cards, notes, one-time codes, sharing
 links and password health.
 .
 It is an independent app and is not made by Bitwarden, Inc.
CONTROL
file=$out/deskwarden_${number}_$arch.deb
rm -f "$out"/*_"$arch".deb
dpkg-deb --root-owner-group -Zxz --build "$deb" "$file" >/dev/null
rm -rf "$deb"
echo "$file"
