#!/bin/sh
# Builds the AppImage: packaging/appimage.sh <version> <out dir>
# Run on Ubuntu 24.04 (the oldest system we support) after `cargo build --release`,
# with libgtk-4-dev libadwaita-1-dev libwebkitgtk-6.0-dev glib-networking installed.
# Writes <out>/Candela-<version>-<arch>.AppImage and its .zsync.
#
# GTK, libadwaita and WebKitGTK go into the AppImage (linuxdeploy and its GTK
# plugin). WebKitGTK looks for its helper processes at a path fixed when it was
# built (/usr/lib/<triplet>/webkitgtk-6.0), so that string is patched in the
# bundled library to the same-length "././/lib/<triplet>/webkitgtk-6.0", and the
# AppRun hook starts the app in $APPDIR/usr. WebKit's bubblewrap sandbox binds
# the folders in LD_LIBRARY_PATH, so the hook lists $APPDIR/usr there, which
# makes the bundled helpers and libraries visible inside the sandbox.
set -eu
version=$1
out=$(mkdir -p "$2" && cd "$2" && pwd)
here=$(cd "$(dirname "$0")/.." && pwd)   # apps/linux
id=io.github.lofismusk.Candela
arch=$(uname -m)                          # x86_64 or aarch64
triplet=$(gcc -print-multiarch)           # x86_64-linux-gnu or aarch64-linux-gnu
work=${RUNNER_TEMP:-/tmp}/candela-appimage
appdir=$work/AppDir

rm -rf "$work" && mkdir -p "$work/tools"
cd "$work/tools"
# The tools publish only rolling "continuous" builds.
curl -fsSLo linuxdeploy "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-$arch.AppImage"
curl -fsSLo linuxdeploy-plugin-gtk.sh "https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/master/linuxdeploy-plugin-gtk.sh"
curl -fsSLo appimagetool "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$arch.AppImage"
chmod +x linuxdeploy linuxdeploy-plugin-gtk.sh appimagetool
export PATH="$work/tools:$PATH" APPIMAGE_EXTRACT_AND_RUN=1

"$here/packaging/install.sh" "$here/target/release/candela-linux" "$appdir/usr"

# WebKit's helper processes and the injected bundle, at the patched path.
webkit=/usr/lib/$triplet/webkitgtk-6.0
mkdir -p "$appdir/usr/lib/$triplet"
cp -a "$webkit" "$appdir/usr/lib/$triplet/"
# TLS for the network process (glib-networking), and the proxy resolver.
mkdir -p "$appdir/usr/lib/gio/modules"
cp -a /usr/lib/$triplet/gio/modules/libgiognutls.so "$appdir/usr/lib/gio/modules/"
cp -a /usr/lib/$triplet/gio/modules/libgiolibproxy.so "$appdir/usr/lib/gio/modules/" 2>/dev/null || true

mkdir -p "$appdir/apprun-hooks"
cat > "$appdir/apprun-hooks/candela-webkit.sh" <<'HOOK'
# Candela: let WebKit find and sandbox its bundled helper processes.
export LD_LIBRARY_PATH="$APPDIR/usr/lib:$APPDIR/usr${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export GIO_EXTRA_MODULES="$APPDIR/usr/lib/gio/modules${GIO_EXTRA_MODULES:+:$GIO_EXTRA_MODULES}"
cd "$APPDIR/usr" || exit 1
HOOK

DEPLOY_GTK_VERSION=4 linuxdeploy --appdir "$appdir" \
  --executable "$appdir/usr/bin/candela-linux" \
  --desktop-file "$appdir/usr/share/applications/$id.desktop" \
  --icon-file "$appdir/usr/share/icons/hicolor/256x256/apps/$id.png" \
  --deploy-deps-only "$appdir/usr/lib/$triplet/webkitgtk-6.0" \
  --deploy-deps-only "$appdir/usr/lib/$triplet/webkitgtk-6.0/injected-bundle" \
  --deploy-deps-only "$appdir/usr/lib/gio/modules" \
  --plugin gtk

lib=$(find "$appdir/usr/lib" -maxdepth 1 -name 'libwebkitgtk-6.0.so*' -type f | head -n 1)
[ -n "$lib" ] || { echo "appimage: libwebkitgtk-6.0 was not bundled" >&2; exit 1; }
grep -q "/usr/lib/$triplet/webkitgtk-6.0" "$lib" || { echo "appimage: WebKit's helper path not found in $lib" >&2; exit 1; }
sed -i "s|/usr/lib/$triplet/webkitgtk-6.0|././/lib/$triplet/webkitgtk-6.0|g" "$lib"

cd "$out"
name="Candela-$version-$arch.AppImage"
ARCH=$arch VERSION=$version appimagetool \
  -u "gh-releases-zsync|LofisMusk|candela|latest|Candela-*-$arch.AppImage.zsync" \
  "$appdir" "$name"
echo "appimage: wrote $out/$name"
