#!/bin/sh
# Installs the built app with its desktop entry, AppStream data and icons:
#   packaging/install.sh <binary> <prefix>        e.g. target/release/candela-linux /usr
# Used by every package (Flatpak, AppImage, .deb, tarball, AUR), so they all
# carry the same files. Paths are taken from this script's folder.
set -eu
bin=$1
prefix=$2
data=$(cd "$(dirname "$0")/../data" && pwd)
id=io.github.lofismusk.Candela

install -Dm755 "$bin" "$prefix/bin/candela-linux"
install -Dm644 "$data/$id.desktop" "$prefix/share/applications/$id.desktop"
install -Dm644 "$data/$id.metainfo.xml" "$prefix/share/metainfo/$id.metainfo.xml"
(cd "$data/icons" && find hicolor -type f) | while read -r icon; do
  install -Dm644 "$data/icons/$icon" "$prefix/share/icons/$icon"
done
# The licence (AGPL-3.0) goes with every copy. The Flatpak builds from apps/linux
# alone, where the repository's LICENSE is out of reach; its metainfo names it.
license="$(dirname "$0")/../../../LICENSE"
if [ -f "$license" ]; then
  install -Dm644 "$license" "$prefix/share/doc/candela/LICENSE"
fi
