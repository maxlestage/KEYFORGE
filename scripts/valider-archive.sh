#!/usr/bin/env bash
# Relit l'app construite avant qu'elle ne parte : l'extension est là et bien déclarée, les versions
# concordent, les manifestes de confidentialité y sont, aucune bibliothèque réseau n'est liée, les
# droits et la signature sont les bons. Échoue en disant tout ce qui manque.
#
#   scripts/valider-archive.sh KeyForge.xcarchive [build]
#   scripts/valider-archive.sh --sans-signature KeyForge.app    build du simulateur, non signé
#
# Il faut les outils de Xcode (codesign, otool) et python3.
#
# `get-task-allow` n'est pas vérifié : l'archive peut porter une signature de développement, et
# Xcode signe de nouveau à l'envoi, sans rien laisser sur le disque.
set -euo pipefail

signee=1
if [ "${1:-}" = --sans-signature ]; then signee=0; shift; fi
produit="${1:?usage : $0 [--sans-signature] <KeyForge.xcarchive | KeyForge.app> [build]}"
build="${2:-}"
app="$produit"
[ "$signee" -eq 0 ] || app="$produit/Products/Applications/KeyForge.app"
appex="$app/PlugIns/KeyForgeAutoFill.appex"

status=0
erreur() { echo "::error::$*"; status=1; }

[ -d "$app" ] || { echo "::error::App absente : $app"; exit 1; }
[ -d "$appex" ] || { echo "::error::L'extension KeyForgeAutoFill.appex n'est pas dans l'app."; exit 1; }

# valeur <plist> <clé>… : ce que contient cette clé, ou rien. Une liste donne une ligne par élément.
valeur() {
  python3 -c '
import plistlib, sys
with open(sys.argv[1], "rb") as file:
    value = plistlib.load(file)
for key in sys.argv[2:]:
    value = value.get(key) if isinstance(value, dict) else None
if value is not None:
    print("\n".join(map(str, value)) if isinstance(value, list) else value)
' "$@"
}

# 1. L'extension, à la place où iOS la cherche.
point=$(valeur "$appex/Info.plist" NSExtension NSExtensionPointIdentifier)
[ "$point" = com.apple.authentication-services-credential-provider-ui ] \
  || erreur "Point d'extension inattendu : ${point:-aucun}"

# 2. Une seule version et un seul build : App Store Connect refuse une extension qui diffère de l'app.
for cle in CFBundleShortVersionString CFBundleVersion; do
  de_app=$(valeur "$app/Info.plist" "$cle"); de_ext=$(valeur "$appex/Info.plist" "$cle")
  echo "$cle : $de_app"
  [ -n "$de_app" ] || erreur "$cle manque dans l'app."
  [ "$de_app" = "$de_ext" ] || erreur "$cle : l'app a « $de_app », l'extension « $de_ext »."
done
if [ -n "$build" ] && [ "$(valeur "$app/Info.plist" CFBundleVersion)" != "$build" ]; then
  erreur "Le build attendu est $build."
fi

for paquet in "$app" "$appex"; do
  nom=$(basename "$paquet")
  executable="$paquet/$(valeur "$paquet/Info.plist" CFBundleExecutable)"
  if [ ! -f "$executable" ]; then erreur "$nom : exécutable absent."; continue; fi

  # 3. Confidentialité : le manifeste, et aucune exception réseau (KeyForge n'a pas de réseau).
  if [ ! -f "$paquet/PrivacyInfo.xcprivacy" ]; then
    erreur "$nom : PrivacyInfo.xcprivacy manque."
  elif [ "$(valeur "$paquet/PrivacyInfo.xcprivacy" NSPrivacyTracking)" != False ]; then
    erreur "$nom : PrivacyInfo.xcprivacy ne dit pas « aucun suivi »."
  fi
  [ -z "$(valeur "$paquet/Info.plist" NSAppTransportSecurity)" ] || erreur "$nom : NSAppTransportSecurity est déclaré."

  # 4. Les bibliothèques liées. En Debug, Xcode met le code dans une bibliothèque à côté.
  binaires=("$executable")
  while IFS= read -r binaire; do binaires+=("$binaire"); done < <(find "$paquet" -maxdepth 1 -name '*.dylib')
  for binaire in "${binaires[@]}"; do
    liees=$(otool -L "$binaire")
    if grep -E '/(Network|WebKit|CloudKit|MultipeerConnectivity|MetricKit)\.framework/' <<<"$liees"; then
      erreur "$nom : une bibliothèque réseau est liée."
    fi
  done

  [ "$signee" -eq 1 ] || continue

  # 5. L'entrée des tests d'interface (KeyForgeApp.swift) ne se compile qu'en Debug.
  if grep -q KeyForgeEssaiInterface "$executable"; then
    erreur "$nom : l'entrée des tests d'interface est dans l'app livrée."
  fi

  # 6. Les droits. L'extension n'a que le groupe partagé : celui de l'app garde les clés du coffre.
  droits=$(mktemp)
  codesign -d --entitlements - --xml "$paquet" > "$droits" 2>/dev/null || true
  if [ ! -s "$droits" ]; then erreur "$nom : aucun droit dans la signature."; rm -f "$droits"; continue; fi
  [ "$(valeur "$droits" com.apple.developer.authentication-services.autofill-credential-provider)" = True ] \
    || erreur "$nom : le droit de fournir des identifiants manque."
  # Sans le préfixe de l'équipe, qui n'est pas à afficher.
  groupes=$(valeur "$droits" keychain-access-groups | sed 's/^[^.]*\.//')
  attendus=com.maxlestage.KeyForge.shared
  [ "$paquet" = "$appex" ] || attendus+=$'\n'com.maxlestage.KeyForge
  [ "$groupes" = "$attendus" ] || erreur "$nom : groupes de trousseau inattendus : ${groupes//$'\n'/, }"
  rm -f "$droits"
done

# 7. La signature, extension comprise.
if [ "$signee" -eq 1 ]; then
  codesign --verify --deep --strict --verbose=2 "$app" || erreur "Signature invalide."
fi

[ "$status" -eq 0 ] && echo "$(basename "$produit") : conforme."
exit $status
