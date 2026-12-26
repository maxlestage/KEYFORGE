#!/usr/bin/env bash
# Dit si un commit peut partir sur TestFlight : il est dans master, et chaque vérification
# exigée y est verte. Échoue sinon, en disant laquelle manque et comment l'obtenir.
#
#   scripts/verifier-ci.sh <commit>
#
# Il faut `gh` (GH_TOKEN) et tout l'historique de master. Écrit le commit complet dans
# $GITHUB_OUTPUT, pour que la livraison construise celui-là et pas un autre.
set -euo pipefail
cd "$(dirname "$0")/.."

# Chaque tâche de core.yml, puis les tests de l'app. Un nom changé là-bas se change ici :
# une vérification introuvable refuse la livraison, elle ne l'autorise jamais.
coeur=(
  "Format, Clippy, politique hors ligne"
  "Tests, vecteurs et formats historiques"
  "Compatibilité Brocolis"
  "Audit des dépendances"
  "Fuzzing court des entrées hostiles"
  "Compilation iOS et pont Swift"
)
ios=("Build and test (simulator)")
# Signalés sans arrêter : à passer dans `ios` une fois stables sur les machines de GitHub.
# « Launch on the simulator (indicative) » n'a pas sa place ici : elle ne se lance qu'à la main.
indicatives=("Interface tests (simulator)")

depot="${GITHUB_REPOSITORY:-maxlestage/KEYFORGE}"
demande="${1:?usage : $0 <commit>}"

commit=$(git rev-parse --verify --quiet --end-of-options "$demande^{commit}") || {
  echo "::error::Commit inconnu : $demande"; exit 1
}
git merge-base --is-ancestor "$commit" origin/master || {
  echo "::error::$commit n'est pas dans master : seul un commit de master se livre."; exit 1
}
echo "Commit : $commit"

# La dernière exécution de chaque vérification fait foi, relances comprises. Les identifiants
# augmentent ; une exécution en attente n'a pas encore d'heure de début fiable.
etats=$(gh api --paginate "repos/$depot/commits/$commit/check-runs?per_page=100" \
  --jq '.check_runs[] | select(.app.slug == "github-actions") | [.id, .name, .conclusion // .status] | @tsv' \
  | sort -n | awk -F'\t' '{ dernier[$2] = $3 } END { for (nom in dernier) print nom "\t" dernier[nom] }')

etat() { awk -F'\t' -v nom="$1" '$1 == nom { print $2 }' <<<"$etats"; }

manque=()
exiger() { # exiger <fichier de workflow> <vérification>…
  local workflow=$1 nom resultat rouge=0; shift
  for nom in "$@"; do
    resultat=$(etat "$nom")
    echo "  ${resultat:-absente} : $nom"
    if [ "$resultat" != success ]; then
      echo "::error::« $nom » : ${resultat:-aucune exécution} sur ce commit."; rouge=1
    fi
  done
  [ "$rouge" -eq 0 ] || manque+=("$workflow")
}
exiger core.yml "${coeur[@]}"
exiger ios.yml "${ios[@]}"
for nom in "${indicatives[@]}"; do
  resultat=$(etat "$nom")
  [ "$resultat" = success ] || echo "::warning::« $nom » (indicative) : ${resultat:-aucune exécution}."
done

if [ "${#manque[@]}" -gt 0 ]; then
  # Les filtres de chemins sautent des commits : on ne devine pas un commit équivalent.
  echo "::error::Livraison refusée. Lancez ${manque[*]} à la main sur ce commit (Actions → Run workflow, sur master s'il en est le dernier, sinon sur une branche posée dessus), attendez le vert, puis recommencez."
  exit 1
fi
if [ -n "${GITHUB_OUTPUT:-}" ]; then echo "commit=$commit" >> "$GITHUB_OUTPUT"; fi
echo "Toutes les vérifications exigées sont vertes."
