#!/bin/sh
# Fills the package-repository files with a release's version and checksums:
#   packaging/render.sh <version> <folder with the release files> <out dir>
# Writes <out>/homebrew/Casks/candela.rb, <out>/scoop/bucket/candela.json and
# <out>/aur/PKGBUILD. Fails when a file they point to is missing.
set -eu
version=$1
dist=$(cd "$2" && pwd)
out=$3
here=$(cd "$(dirname "$0")" && pwd)

sum() {
  [ -f "$dist/$1" ] || { echo "render: $1 is missing" >&2; exit 1; }
  sha256sum "$dist/$1" | cut -d' ' -f1
}
mac=$(sum "Candela-$version-macos.dmg")
win_x64=$(sum "Candela.Desktop-win-x64-Portable.zip")
win_arm64=$(sum "Candela.Desktop-win-arm64-Portable.zip")
tar_x64=$(sum "candela-$version-linux-x86_64.tar.gz")
tar_arm64=$(sum "candela-$version-linux-aarch64.tar.gz")

fill() {
  mkdir -p "$(dirname "$2")"
  sed -e "s/@VERSION@/$version/g" \
      -e "s/@PKGVER@/$(echo "$version" | tr - _)/g" \
      -e "s/@SHA256_MACOS_DMG@/$mac/g" \
      -e "s/@SHA256_WIN_X64_PORTABLE@/$win_x64/g" \
      -e "s/@SHA256_WIN_ARM64_PORTABLE@/$win_arm64/g" \
      -e "s/@SHA256_LINUX_X86_64_TAR@/$tar_x64/g" \
      -e "s/@SHA256_LINUX_AARCH64_TAR@/$tar_arm64/g" \
      "$1" > "$2"
  ! grep -n '@[A-Z0-9_]*@' "$2" || { echo "render: $2 has unfilled fields" >&2; exit 1; }
}
fill "$here/homebrew/candela.rb.in" "$out/homebrew/Casks/candela.rb"
fill "$here/scoop/candela.json.in" "$out/scoop/bucket/candela.json"
fill "$here/aur/PKGBUILD.in" "$out/aur/PKGBUILD"
echo "render: wrote $out"
