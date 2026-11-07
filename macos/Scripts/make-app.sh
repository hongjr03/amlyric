#!/bin/bash
# Build a real .app bundle. A bare SwiftPM executable inherits Terminal's TCC
# identity; a bundled app needs its own Info.plist usage description.
set -euo pipefail
cd "$(dirname "$0")/.."

configuration="${1:-release}"
./Scripts/build-ffi.sh
swift build -c "$configuration"
binary="$(swift build -c "$configuration" --show-bin-path)/amlyric"
app="dist/Amlyric.app"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/amlyric"
cp App/Info.plist "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"

# Ad-hoc signature so macOS treats it as a stable, identifiable app for TCC.
codesign --force --sign - "$app" 2>/dev/null || true

echo "built: $app"
echo "run:   open $app"
