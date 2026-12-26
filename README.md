<div align="center">

<img src="ios/KeyForge/Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png" width="96" alt="KeyForge"/>

# KeyForge

**Forgez des clés incassables.**

Mots de passe, phrases de passe et codes PIN impossibles à deviner, rangés derrière Face ID.
Sans compte, sans serveur, sans publicité.

[![Site](https://github.com/maxlestage/KEYFORGE/actions/workflows/site.yml/badge.svg)](https://github.com/maxlestage/KEYFORGE/actions/workflows/site.yml)
[![iOS](https://github.com/maxlestage/KEYFORGE/actions/workflows/ios.yml/badge.svg)](https://github.com/maxlestage/KEYFORGE/actions/workflows/ios.yml)
[![GitHub Pages](https://github.com/maxlestage/KEYFORGE/actions/workflows/pages.yml/badge.svg)](https://maxlestage.github.io/KEYFORGE/)

**[maxlestage.github.io/KEYFORGE](https://maxlestage.github.io/KEYFORGE/)**

</div>

---

Ce dépôt contient trois choses :

| Dossier | Contenu |
|---|---|
| [`ios/`](ios) | l'application **iOS** en Swift et SwiftUI (iPhone et iPad, iOS 17+), et son extension de remplissage automatique |
| [`crates/`](crates) | le **cœur Rust** de l'application : coffre, chiffrement, générateur, codes, sauvegarde, partage, synchronisation. Relié à Swift par UniFFI |
| [`site/`](site) | le site de présentation, en **Rust et WebAssembly uniquement**, écrit avec [Paquets 📦](https://github.com/maxlestage/Paquets) : pages rendues par le serveur, îlots WebAssembly, PWA installable et hors ligne |

Et ce qui les entoure :

| Dossier | Contenu |
|---|---|
| [`specifications/`](specifications) | le contrat technique, le plan des écrans, l'avancement |
| [`SECURITY.md`](SECURITY.md) | le modèle de menaces et ses limites |
| [`vectors/`](vectors), [`fuzz/`](fuzz) | les fichiers de référence qui figent chaque format, et les cibles de fuzzing |
| [`shared/`](shared) | la liste de 1 024 mots des phrases de passe, commune au site et à l'app |
| [`scripts/`](scripts) | construction du cœur pour iOS, vérifications sans Mac |
| [`.github/workflows/`](.github/workflows) | la CI du cœur, de l'app et du site, l'envoi sur TestFlight, le déploiement du site |

Le chiffrement post-quantique vient de [Brocolis 🥦](https://github.com/maxlestage/brocolis) (protocole v4 :
X25519 + ML-KEM-768). Le site utilise sa crate `brocolis-proto` ; le cœur de l'app écrit les mêmes formats,
vérifiés octet pour octet contre ses vecteurs.

## Le site

Une application Paquets : le serveur rend chaque page en HTML fini (SEO, Open Graph, JSON-LD,
Content-Security-Policy stricte quand il le sert lui-même), et les parties interactives sont des îlots Rust compilés en
WebAssembly. Aucune ligne de JavaScript n'est écrite à la main.

- **Pages** : accueil, sécurité, guide des mots de passe, centre d'aide, nouveautés, kit presse,
  confidentialité, conditions, mentions légales, accessibilité et 404, **en français et en
  anglais**, thèmes **sombre et clair**.
- **Chiffrement post-quantique, par Brocolis 🥦** : [`brocolis-proto`](https://github.com/maxlestage/brocolis),
  compilé en WebAssembly, fait tout le travail dans le navigateur.
  - *Échange* : une identité X25519 + Ed25519 + **ML-KEM-768** (FIPS 203) par onglet, son
    paquet de clés à partager, et le chiffrement pour le paquet de quelqu'un avec le
    **protocole v4** (établissement hybride façon PQXDH, identité de l'expéditeur cachée,
    en-têtes chiffrés, triple cliquet) : `[[BROCOLIS:v4:…]]`. Il faudrait casser X25519
    **et** ML-KEM-768. Un paquet sans ML-KEM est refusé, un rejeu aussi.
  - *Scelleur à phrase* : une clé de 256 bits protégée par Argon2id (`[[BROCOLIS-CLE:v2:…]]`)
    et le texte en message v4 (mode clé partagée). C'était le format de la sauvegarde
    de KeyForge 1, que l'app restaure toujours ; les anciens scellés v1 s'ouvrent aussi.
- **Îlots** : le générateur (le même moteur que l'app, avec `crypto.getRandomValues`), le testeur
  de robustesse, la bascule de thème (en cercle, View Transitions) et le statut PWA (en ligne /
  hors ligne, bouton « Installer »).
- **PWA** : manifeste par langue, service worker hors ligne, icônes, Apple touch icon.
- **Footer très complet** : bandeau défilant, appel « restez informé » (flux RSS des versions),
  marque et badge App Store, statut réseau en direct, réseaux, quatre colonnes de liens
  (produit, ressources, assistance, légal), garanties, mot-symbole géant animé, langue,
  retour en haut avec anneau de progression.
- **Animations (beaucoup, et aucune 3D)** : introduction (la clé se dessine, rideau), titres mot
  par mot, apparitions en cascade, machine à écrire, secrets « déchiffrés » en direct, braises
  en canvas 2D, blobs qui se déforment, grille qui défile, rayons, téléphone animé (onglets,
  curseur, interrupteurs, toast, Dynamic Island), badges flottants, orbites, bandeaux
  défilants, compteurs, halo qui suit le pointeur, curseur personnalisé, boutons magnétiques,
  ondes au clic, reflets, bordures en dégradé qui tournent, ligne qui se dessine au défilement,
  bouclier radar, FAQ en accordéon, galerie à faire glisser, barre de lecture, navigation qui
  se cache, menu mobile en cercle… Tout se calme avec « réduire les animations ».

### Développer

```sh
cd site
./build.sh --wasm      # les îlots en WebAssembly (pkg/)
cargo run              # http://localhost:3000
cargo test             # chaque page dans chaque langue, la PWA, le moteur du générateur
```

`./build.sh` sans argument construit aussi le serveur en release. Il faut `rustup` : il prend le Rust de
`rust-toolchain.toml`, et le script ajoute la cible `wasm32-unknown-unknown` et la bonne version de
`wasm-bindgen`.

### GitHub Pages (statique)

[`pages.yml`](.github/workflows/pages.yml) publie le site sur
**[maxlestage.github.io/KEYFORGE](https://maxlestage.github.io/KEYFORGE/)** après chaque CI
verte de `master`. `keyforge-site export dist` rend tout le site en fichiers statiques depuis le
serveur Paquets lui-même : chaque page dans chaque langue, le bundle WebAssembly, la PWA (hors
ligne comprise), le plan du site, avec chaque adresse derrière `/KEYFORGE` (`BASE_PATH`). Le
générateur, le testeur et le chiffrement post-quantique tournent dans le navigateur : rien ne
manque sans serveur.

```sh
cd site && ./build.sh && BASE_PATH=/KEYFORGE ./target/release/keyforge-site export dist
```

Réglage unique : *Settings → Pages → Build and deployment → Source* : **GitHub Actions**.

### Render et Docker

Render redéploie le site à chaque push sur `master`. L'image Docker
([`site/Dockerfile`](site/Dockerfile)) tourne aussi telle quelle ailleurs :
`docker build -f site/Dockerfile -t keyforge-site .`

Si les dépôts de Paquets sont privés, le secret `REPOS_TOKEN` (*Settings → Secrets and variables →
Actions*), un jeton GitHub qui peut les lire, sert aux workflows du site.

## L'application iOS

SwiftUI pour iPhone et iPad, iOS 17+. Un coffre pour les identifiants, passkeys, codes de validation, cartes,
notes, clés, certificats, secrets de développeur et documents ; un générateur ; le remplissage automatique ;
le partage chiffré pour un seul destinataire ; des sauvegardes chiffrées et vérifiables ; un tableau de bord
qui dit quoi corriger. Détails et architecture : [`ios/README.md`](ios/README.md).

Par défaut, le coffre reste sur l'appareil. La **synchronisation iCloud** est une option, coupée par défaut :
chaque élément, scellé par KeyForge sous une clé réservée à cet usage, passe alors par le trousseau iCloud de
l'utilisateur, chiffré de bout en bout par Apple. Les clés du coffre ne quittent pas l'appareil. L'app ne
contient aucun client réseau : c'est iOS qui transporte.

```sh
scripts/build-ios.sh          # le cœur Rust, à refaire après chaque changement de crates/
open ios/KeyForge.xcodeproj   # Xcode 16 ou plus récent
```

La CI [`ios.yml`](.github/workflows/ios.yml) compile le cœur et l'app, lance les tests sur un simulateur
iPhone et publie une capture de chaque écran.

## Le cœur Rust

Un espace de travail Cargo ; une crate par responsabilité, et
[`CONTRAT.md`](specifications/architecture/CONTRAT.md) pour règle commune.

- **Stockage** : une base `redb` où chaque enregistrement est scellé à part en XChaCha20-Poly1305, avec un
  manifeste qui détecte une base altérée ou incomplète.
- **Clés** : 256 bits, tirées sur l'appareil, enveloppées par la Secure Enclave quand le verrouillage
  biométrique est actif.
- **Sauvegardes** : fichiers `.keyforge` protégés par une phrase (Argon2id), vérifiables sans restaurer.
- **Hors ligne** : [`scripts/verifier-hors-ligne.sh`](scripts/verifier-hors-ligne.sh) refuse toute dépendance
  ou API réseau, dans le cœur comme dans l'app.

```sh
cargo test --workspace              # tous les tests du cœur
cargo clippy --workspace --all-targets -- -D warnings
scripts/tester-session-swift.sh     # la logique de l'app contre le vrai cœur, sans Mac
```

Aucun audit de sécurité externe n'a encore eu lieu. [`SECURITY.md`](SECURITY.md) dit ce que KeyForge protège,
et ce qu'il ne protège pas.

## Licence

© 2026 Maxime Nathan Lestage. Tous droits réservés.
