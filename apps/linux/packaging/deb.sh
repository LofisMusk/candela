#!/bin/sh
# Builds a .deb for Ubuntu 24.04 / Debian 13 and later from the release build:
#   packaging/deb.sh <version> <out dir>
# GTK, libadwaita and WebKitGTK come from the system (dependencies below).
set -eu
version=$1
out=$(mkdir -p "$2" && cd "$2" && pwd)
here=$(cd "$(dirname "$0")/.." && pwd)   # apps/linux
arch=$(dpkg --print-architecture)        # amd64 or arm64
debversion=$(echo "$version" | tr - '~')  # 1.2.0-beta.1 sorts before 1.2.0 as 1.2.0~beta.1
root=${RUNNER_TEMP:-/tmp}/candela-deb

rm -rf "$root"
"$here/packaging/install.sh" "$here/target/release/candela-linux" "$root/usr"
mkdir -p "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: candela
Version: $debversion
Architecture: $arch
Maintainer: LofisMusk <https://github.com/LofisMusk/candela>
Homepage: https://github.com/LofisMusk/candela
Section: misc
Priority: optional
Depends: libgtk-4-1 (>= 4.14), libadwaita-1-0 (>= 1.5), libwebkitgtk-6.0-4 (>= 2.42), glib-networking
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Description: Charting and paper trading on your own server
 Candela shows the web app of a Candela server (charts, Pine scripts,
 paper trading, alerts) in its own windows.
CONTROL
dpkg-deb --root-owner-group --build "$root" "$out/candela_${debversion}_$arch.deb"
