#!/usr/bin/env bash
# Écrit ios/KeyForge/Resources/licences.json : les bibliothèques liées dans l'app iOS, leur version, leur
# licence et son texte, pour la page « Licences » des réglages. Tout vient de `cargo metadata` et des
# sources des crates. À relancer quand Cargo.lock change ; --verifier échoue si le fichier est périmé.
set -euo pipefail
cd "$(dirname "$0")/.."
cible=ios/KeyForge/Resources/licences.json
neuf=$(mktemp)
trap 'rm -f "$neuf"' EXIT
cargo metadata --locked --format-version 1 --filter-platform aarch64-apple-ios | python3 -c '
import json, os, sys

metadata = json.load(sys.stdin)
packages = {p["id"]: p for p in metadata["packages"]}
nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}

# Ce qui est lié dans l’app : ni les tests, ni les outils de compilation, ni les macros.
linked, queue = set(), [i for i, p in packages.items() if p["name"] == "keyforge-ffi"]
while queue:
    current = queue.pop()
    if current in linked or any("proc-macro" in t["kind"] for t in packages[current]["targets"]):
        continue
    linked.add(current)
    queue += [d["pkg"] for d in nodes[current]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

mpl = open("scripts/licences/MPL-2.0.txt", encoding="utf-8").read()

def text(package):
    folder, licence = os.path.dirname(package["manifest_path"]), package["license"]
    if licence == "MPL-2.0":
        return mpl
    # Au choix, la licence MIT : son texte nomme les auteurs.
    names = ["LICENSE-MIT", "LICENSE-MIT.md", "LICENSE", "LICENSE.txt", "LICENSE.md"] if "MIT" in licence else ["LICENSE", "LICENSE-APACHE"]
    for name in names:
        path = os.path.join(folder, name)
        if os.path.exists(path):
            return open(path, encoding="utf-8").read()
    sys.exit("Pas de texte de licence : " + package["name"])

def clean(value):
    return "\n".join(line.rstrip() for line in value.strip().splitlines())

texts, components = [], []
def add(name, version, licence, url, body):
    body = clean(body)
    if body not in texts:
        texts.append(body)
    components.append({"name": name, "version": version, "licence": licence, "url": url, "text": texts.index(body)})

for package in sorted((packages[i] for i in linked), key=lambda p: (p["name"], p["version"])):
    # Les crates de KeyForge et de Brocolis sont du même auteur que l’app.
    if not (package["source"] or "").startswith("registry+"):
        continue
    url = package["repository"] or "https://crates.io/crates/" + package["name"]
    licence = package["license"].replace("/", " OR ")
    add(package["name"], package["version"], licence, url, text(package))
    if package["name"] == "psl":
        add("Public Suffix List", "", "MPL-2.0", "https://publicsuffix.org/list/", mpl)

json.dump({"components": components, "texts": texts}, sys.stdout, ensure_ascii=False, indent=1)
print()
' > "$neuf"
if [ "${1:-}" = --verifier ]; then
  cmp -s "$neuf" "$cible" || { echo "::error::$cible est périmé : lancez scripts/generer-licences.sh"; exit 1; }
  echo "Licences à jour."
else
  cp "$neuf" "$cible"
  echo "$cible : $(grep -c '"name"' "$cible") bibliothèques."
fi
