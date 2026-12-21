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

# Pour les versions jusqu'à la 1.1.5, qui cherchent ce fichier et « Tchiniss Companion/Tchiniss Companion » dedans
# pour se mettre à jour seules. Au premier lancement, la nouvelle version se range sous le nom sans espace.
# À retirer quand plus personne n'utilise ces versions.
pack "Tchiniss Companion" "Tchiniss Companion"
tar -czf "dist/Tchiniss-Companion-Linux-$arch.tar.gz" -C "$work" "Tchiniss Companion"
