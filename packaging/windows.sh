#!/usr/bin/env bash
# Construit l'archive Windows, dans dist/. Se lance avec Git Bash.
set -euo pipefail
cd "$(dirname "$0")/.."

# Le programme se suffit à lui-même : pas de composant Microsoft à installer à côté.
export RUSTFLAGS="-C target-feature=+crt-static"
cargo build --release --locked
work="$(mktemp -d)"
mkdir -p dist
cp target/release/tchiniss-companion.exe "$work/Tchiniss Companion.exe"
cp assets/Inter-OFL.txt "$work/"
out="$PWD/dist/Tchiniss-Companion-Windows.zip"
(cd "$work" && 7z a -tzip "$out" "Tchiniss Companion.exe" Inter-OFL.txt)
