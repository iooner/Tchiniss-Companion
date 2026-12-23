#!/usr/bin/env bash
# Construit l'archive Linux, dans dist/. Le programme et son dossier portent le nom technique, sans espace.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release --locked
arch="$(uname -m)"
work="$(mktemp -d)"
mkdir -p dist

# Range le programme et ce qui l'accompagne dans « $1/$2 ».
pack() {
  local folder="$work/$1"
  mkdir -p "$folder"
  install -m 755 target/release/tchiniss-companion "$folder/$2"
  install -m 644 packaging/tchiniss-companion.desktop assets/Inter-OFL.txt "$folder/"
  install -m 644 assets/icon.png "$folder/tchiniss-companion.png"
}

pack tchiniss-companion tchiniss-companion
tar -czf "dist/tchiniss-companion-linux-$arch.tar.gz" -C "$work" tchiniss-companion

# Plus d'archive à l'ancien nom « Tchiniss-Companion-Linux-… » : GitHub ne distingue pas les majuscules, et les deux
# noms se gênaient. Une 1.1.5 ou plus ancienne se met à jour à la main, une seule fois.
