# Vecteurs de KeyForge 2

Une base, un fichier joint et une archive écrits une seule fois par le cœur Rust, que chaque
version à venir doit relire à l'identique (`crates/keyforge-recovery/tests/golden.rs`).

> **Tout est FACTICE** : clés maîtresses `11…11` et `22…22`, phrase publique, contenu inventé.

| Fichier | Contenu |
|---|---|
| `keyforge.redb` | une base avec un enregistrement de chaque type |
| `blobs/` | le fichier joint, chiffré |
| `archive.keyforge` | la sauvegarde complète avec historique |
| `expected.json` | ce qui doit être relu |

Une version future peut ajouter des champs, jamais en perdre ni en changer. Ces fichiers ne se
refont pas : si le test échoue, c'est le code qui est à corriger. Un nouveau format ajoute un
dossier à côté. Seule exception : jusqu'à la première version de KeyForge 2 envoyée à des
utilisateurs, aucun coffre réel n'existe et les vecteurs peuvent être refaits.
