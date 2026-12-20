#!/usr/bin/env bash
# Inscrit le numéro de version partout où il figure : packaging/version.sh v1.0.0
# v1 et v1.0 conviennent aussi, et une version d'essai s'écrit v1.0.0-test.
set -euo pipefail
cd "$(dirname "$0")/.."

part='(0|[1-9][0-9]*)'
if ! [[ "$1" =~ ^[vV]?$part(\.$part)?(\.$part)?(-[A-Za-z][0-9A-Za-z.]*)?$ ]]; then
  echo "L'étiquette de la release doit ressembler à v1.0.0 ou v1.0.0-test, et non à « $1 »." >&2
  exit 1
fi
# macOS n'accepte que des chiffres.
export NUMBERS="${BASH_REMATCH[1]}.${BASH_REMATCH[3]:-0}.${BASH_REMATCH[5]:-0}"
export VERSION="$NUMBERS${BASH_REMATCH[6]}"

perl -0pi -e 's/(name = "tchiniss-companion"\s+version = ")[^"]*/$1$ENV{VERSION}/' Cargo.toml Cargo.lock
perl -0pi -e 's/(<key>CFBundle(?:ShortVersionString|Version)<\/key><string>)[^<]*/$1$ENV{NUMBERS}/g' Info.plist
echo "Version $VERSION"
