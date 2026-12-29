#!/bin/sh
# Puts the release version into the package and its AppStream data (CI only;
# the repository keeps the version of the last release):
#   packaging/set-version.sh 1.2.3
set -eu
version=$1
here=$(cd "$(dirname "$0")/.." && pwd)   # apps/linux
date=$(date -u +%Y-%m-%d)
# Cargo wants SemVer; a pre-release such as 1.2.0-beta.1 already is.
sed -i "0,/^version = .*/s//version = \"$version\"/" "$here/Cargo.toml"
sed -i "/name = \"candela-linux\"/{n;s/^version = .*/version = \"$version\"/}" "$here/Cargo.lock"
grep -q "release version=\"$version\"" "$here/data/io.github.lofismusk.Candela.metainfo.xml" ||
  sed -i "s|<releases>|<releases>\n    <release version=\"$version\" date=\"$date\"/>|" \
    "$here/data/io.github.lofismusk.Candela.metainfo.xml"
