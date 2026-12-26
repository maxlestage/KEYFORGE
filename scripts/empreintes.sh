#!/usr/bin/env bash
# Écrit EMPREINTES.txt, publié et attesté avec chaque livraison (testflight.yml) : de quels fichiers
# un build est fait. Les empreintes de la source se recalculent ici ; celles du build viennent du
# Mac qui l'a construit.
#
#   scripts/empreintes.sh <construction.txt> <commit complet> <sortie>
set -euo pipefail
construction=$(cat "$1"); commit="$2"; sortie="$3"
[[ "$sortie" = /* ]] || sortie="$PWD/$sortie"
cd "$(dirname "$0")/.."

lire() { # lire <nom> <forme attendue> : ce fichier vient d'une autre machine, rien n'en est cru sur parole.
  local ligne
  ligne=$(sed -n "s/^$1=//p" <<<"$construction")
  [[ "$ligne" =~ ^$2$ ]] || { echo "::error::$1 : valeur inattendue « $ligne »" >&2; exit 1; }
  echo "$ligne"
}
sha='[0-9a-f]{64}'
version=$(lire version '[0-9]+(\.[0-9]+){1,2}')
build=$(lire build '[0-9]+')
xcode=$(lire xcode '[A-Za-z0-9. ]+')
rust=$(lire rust '[A-Za-z0-9.() -]+')
coeur=$(lire coeur "$sha")
archive=$(lire archive "$sha")

[ "$(git rev-parse HEAD)" = "$commit" ] || { echo "::error::Ce n'est pas le commit livré." >&2; exit 1; }
source=$(git archive --format=tar "$commit" | sha256sum | cut -d' ' -f1)
verrou=$(git show "$commit:Cargo.lock" | sha256sum | cut -d' ' -f1)

cat > "$sortie" <<FIN
KeyForge $version ($build)

commit   $commit
xcode    $xcode
rust     $rust

SHA-256
$source  git archive --format=tar $commit
$verrou  Cargo.lock
$coeur  libkeyforge_ffi.a (aarch64-apple-ios)
$archive  KeyForge.xcarchive.zip (non publiée)

Ces empreintes prouvent la source et la construction, pas les octets du téléphone : Apple signe et
chiffre de nouveau l'app avant de la livrer.
FIN
cat "$sortie"
if [ -n "${GITHUB_OUTPUT:-}" ]; then
  { echo "titre=KeyForge $version ($build)"; echo "etiquette=v$version-build.$build"; } >> "$GITHUB_OUTPUT"
fi
