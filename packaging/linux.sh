#!/usr/bin/env bash
# Construit l'archive Linux, dans dist/.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release --locked
work="$(mktemp -d)"
folder="$work/Tchiniss Companion"
mkdir -p "$folder" dist
install -m 755 target/release/tchiniss-companion "$folder/Tchiniss Companion"
install -m 644 packaging/tchiniss-companion.desktop assets/Inter-OFL.txt "$folder/"
install -m 644 assets/icon.png "$folder/tchiniss-companion.png"
tar -czf "dist/Tchiniss-Companion-Linux-$(uname -m).tar.gz" -C "$work" "Tchiniss Companion"
