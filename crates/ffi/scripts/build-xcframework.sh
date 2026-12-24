#!/usr/bin/env bash
# Builds candela-ffi for Apple platforms and writes the Swift package
# apps/apple/CandelaCore: CandelaFFI.xcframework (static libraries + C header)
# and Sources/CandelaCore/candela_ffi.swift (UniFFI bindings). Both are generated
# and git-ignored.
#
#   crates/ffi/scripts/build-xcframework.sh            # release, all slices
#   crates/ffi/scripts/build-xcframework.sh --debug    # faster builds while developing
#   crates/ffi/scripts/build-xcframework.sh --sim      # only the iOS Simulator and macOS slices
#
# Needs Xcode and the Rust targets aarch64-apple-ios, aarch64-apple-ios-sim,
# x86_64-apple-ios (Intel simulators), aarch64-apple-darwin and x86_64-apple-darwin
# (the script adds missing ones with rustup).
set -euo pipefail

cd "$(dirname "$0")/../../.."
ROOT=$(pwd)
PROFILE=release
CARGO_FLAGS=(--release)
ONLY_SIM=0
for arg in "$@"; do
  case "$arg" in
    --debug) PROFILE=debug; CARGO_FLAGS=() ;;
    --sim) ONLY_SIM=1 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

IOS=aarch64-apple-ios
SIM=(aarch64-apple-ios-sim x86_64-apple-ios)
MAC=(aarch64-apple-darwin x86_64-apple-darwin)
if [[ $ONLY_SIM == 1 ]]; then
  SIM=(aarch64-apple-ios-sim)
  MAC=(aarch64-apple-darwin)
  TARGETS=("${SIM[@]}" "${MAC[@]}")
else
  TARGETS=("$IOS" "${SIM[@]}" "${MAC[@]}")
fi

installed=$(rustup target list --installed)
for t in "${TARGETS[@]}"; do
  grep -qx "$t" <<<"$installed" || rustup target add "$t"
done

export IPHONEOS_DEPLOYMENT_TARGET=26.0
export MACOSX_DEPLOYMENT_TARGET=26.0
for t in "${TARGETS[@]}"; do
  echo "==> cargo build ($t, $PROFILE)"
  cargo build -p candela-ffi --lib --target "$t" "${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}"
done

OUT=apps/apple/CandelaCore
GEN=target/candela-ffi-swift
rm -rf "$GEN" "$OUT/CandelaFFI.xcframework"
mkdir -p "$GEN/headers" "$OUT/Sources/CandelaCore"

echo "==> uniffi-bindgen (swift)"
cargo run -q -p candela-ffi --features cli --bin uniffi-bindgen -- generate \
  --library "target/aarch64-apple-darwin/$PROFILE/libcandela_ffi.a" \
  --language swift --out-dir "$GEN"
cp "$GEN/candela_ffi.swift" "$OUT/Sources/CandelaCore/candela_ffi.swift"
cp "$GEN/candela_ffiFFI.h" "$GEN/headers/"
# Xcode looks for module.modulemap next to the header.
cp "$GEN/candela_ffiFFI.modulemap" "$GEN/headers/module.modulemap"

lib() { echo "target/$1/$PROFILE/libcandela_ffi.a"; }
fat() { # output, slices...
  local out=$1; shift
  mkdir -p "$(dirname "$out")"
  if [[ $# == 1 ]]; then cp "$(lib "$1")" "$out"; else
    lipo -create $(for t in "$@"; do lib "$t"; done) -output "$out"
  fi
}
fat "$GEN/sim/libcandela_ffi.a" "${SIM[@]}"
fat "$GEN/mac/libcandela_ffi.a" "${MAC[@]}"
ARGS=(-library "$GEN/sim/libcandela_ffi.a" -headers "$GEN/headers"
      -library "$GEN/mac/libcandela_ffi.a" -headers "$GEN/headers")
if [[ $ONLY_SIM == 0 ]]; then
  fat "$GEN/ios/libcandela_ffi.a" "$IOS"
  ARGS+=(-library "$GEN/ios/libcandela_ffi.a" -headers "$GEN/headers")
fi
echo "==> xcodebuild -create-xcframework"
xcodebuild -create-xcframework "${ARGS[@]}" -output "$OUT/CandelaFFI.xcframework" >/dev/null
echo "Wrote $ROOT/$OUT"
