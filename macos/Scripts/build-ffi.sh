#!/bin/bash
# Build the shared Rust core as a static library the Swift package links.
set -euo pipefail
cd "$(dirname "$0")/../.."

# Match Package.swift's .macOS(.v14). `nix develop` exports its own value, so it
# must be passed through `env` rather than exported before the call.
target="${AMLYRIC_DEPLOYMENT_TARGET:-14.0}"

if command -v cargo >/dev/null 2>&1; then
  MACOSX_DEPLOYMENT_TARGET="$target" cargo build -p amlyric-ffi --release
elif command -v nix >/dev/null 2>&1; then
  nix develop -c env MACOSX_DEPLOYMENT_TARGET="$target" \
    cargo build -p amlyric-ffi --release
else
  echo "需要 cargo 或 nix 来构建 amlyric-ffi" >&2
  exit 1
fi

mkdir -p macos/.build/ffi
cp target/release/libamlyric_ffi.a macos/.build/ffi/
echo "built: macos/.build/ffi/libamlyric_ffi.a"
