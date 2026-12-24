# Le site de KeyForge

Une application [Paquets 📦](https://github.com/maxlestage/Paquets) : le serveur et le
navigateur partagent la même crate Rust.

Le site présente **KeyForge 2**. Ce qu'il dit de l'app se vérifie dans [`ios/`](../ios),
[`crates/`](../crates), [`CONTRAT.md`](../specifications/architecture/CONTRAT.md) et
[`SECURITY.md`](../SECURITY.md) : un texte de l'app qui change se change aussi ici.

| Fichier | Rôle |
|---|---|
| `src/pq.rs` | le chiffrement post-quantique : identité, paquet de clés, protocole v4 de Brocolis (X25519 + ML-KEM-768) |
| `src/seal.rs` | le scelleur à phrase : clé protégée par Argon2id + message v4 (mode clé partagée) |
| `src/forge.rs` | le générateur (trois des neuf modes de l'app, mêmes règles de tirage) et le testeur |
| `src/islands.rs` | les îlots : générateur, analyseur, échange post-quantique, scelleur, thème, statut PWA |
| `src/server/pages.rs` | la mise en page (navigation, menu, footer), l'accueil, son téléphone animé et la FAQ |
| `src/server/docs.rs` | les pages de contenu (sécurité, aide, nouveautés, presse, pages légales) et la 404 |
| `src/server/roadmap.rs` | la feuille de route : une ligne par sujet, avec son état (un seul champ à changer) |
| `src/server/export.rs` | l'export statique pour GitHub Pages (`keyforge-site export dist`, `BASE_PATH`, `SITE_URL`) |
| `src/server/mod.rs` | l'`App` Paquets : routes, PWA, sitemap, robots, santé |
| `src/client/` | le bundle du navigateur : hydratation, hasard (`crypto.getRandomValues`), animations |
| `src/i18n.rs`, `src/routes.rs` | les langues et les adresses (`/fr/securite/`, `/en/security/`…) |
| `public/` | la feuille de style, le logo, les icônes PWA, l'image Open Graph |
| `tests/site.rs` | chaque page dans chaque langue, redirections, 404, PWA, plan du site ; les affirmations de KeyForge 1 qui ne doivent pas revenir ; les boutons cités par l'aide, cherchés dans le code de l'app |

```sh
./build.sh --wasm && cargo run   # http://localhost:3000
./build.sh                       # production : pkg/ + target/release/keyforge-site
BASE_PATH=/KEYFORGE ./target/release/keyforge-site export dist   # GitHub Pages
```
