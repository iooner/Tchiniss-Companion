#!/usr/bin/env bash
# Construit « Tchiniss Companion.app » pour les Mac Apple et Intel, dans dist/.
# TARGETS permet de n'en construire qu'un : TARGETS=aarch64-apple-darwin packaging/macos.sh
set -euo pipefail
cd "$(dirname "$0")/.."

export MACOSX_DEPLOYMENT_TARGET=11.0
programs=()
for target in ${TARGETS:-aarch64-apple-darwin x86_64-apple-darwin}; do
  rustup target add "$target"
  cargo build --release --locked --target "$target"
  programs+=("target/$target/release/tchiniss-companion")
done

work="$(mktemp -d)"
app="$work/Tchiniss Companion.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist
lipo -create "${programs[@]}" -output "$app/Contents/MacOS/Tchiniss Companion"
cp Info.plist "$app/Contents/"
cp -R assets/en.lproj assets/fr.lproj assets/nl.lproj "$app/Contents/Resources/"
cp assets/AppIcon.icns assets/Inter-OFL.txt "$app/Contents/Resources/"
# Signature locale : sans compte développeur Apple, macOS demandera une confirmation à la première ouverture.
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ditto -c -k --keepParent "$app" dist/Tchiniss-Companion-macOS.zip
