#!/bin/sh
# Builds the Flatpak bundle: packaging/flatpak.sh <version> <out dir>
# Needs flatpak and flatpak-builder; installs the GNOME SDK from Flathub for
# the user. Writes <out>/Candela-<version>-<arch>.flatpak.
set -eu
version=$1
out=$(mkdir -p "$2" && cd "$2" && pwd)
here=$(cd "$(dirname "$0")/.." && pwd)   # apps/linux
id=io.github.lofismusk.Candela
arch=$(flatpak --default-arch)
work=${RUNNER_TEMP:-/tmp}/candela-flatpak

cd "$here"
packaging/set-version.sh "$version"
# The sandbox has no network: vendor the crates for an offline build.
cargo vendor --locked --versioned-dirs vendor >/dev/null

flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak-builder --user --install-deps-from=flathub --force-clean --disable-rofiles-fuse \
  --state-dir "$work/state" --repo "$work/repo" "$work/build" "flatpak/$id.yml"
flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
  "$work/repo" "$out/Candela-$version-$arch.flatpak" "$id"
echo "flatpak: wrote $out/Candela-$version-$arch.flatpak"
