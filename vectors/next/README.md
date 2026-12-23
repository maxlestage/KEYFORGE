# Vecteurs de KeyForge 2

Une base, un fichier joint et une archive écrits une seule fois par le cœur Rust, que chaque
version à venir doit relire à l'identique (`crates/keyforge-recovery/tests/golden.rs`).

> **Tout est FACTICE** : clés maîtresses `11…11` et `22…22`, phrase publique, contenu inventé.

| Fichier | Contenu |
|---|---|
| `keyforge.redb` | une base avec au moins un enregistrement de **chaque** type du domaine (conversation, messages en attente, réglages et état de synchronisation compris) et **chaque** valeur de ses énumérations : types d'entrée, événements, états |
| `blobs/` | le fichier joint, chiffré |
| `recu.kfb` | le fichier d'un des messages, tel que l'expéditeur l'a chiffré |
| `archive.keyforge` | la sauvegarde complète avec historique |
| `expected.json` | ce qui doit être relu |

Une version future peut ajouter des champs, jamais en perdre ni en changer. Ces fichiers ne se
refont pas : si le test échoue, c'est le code qui est à corriger. Un nouveau format, un nouveau type
d'enregistrement ou une nouvelle valeur ajoute un dossier à côté.

Refaits une dernière fois le 23 décembre 2026, avant la première version de KeyForge 2 envoyée à des
utilisateurs : aucun coffre réel n'existait encore dans ce format.
