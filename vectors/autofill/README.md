# Vecteurs du remplissage automatique

Ce que l'app et l'extension s'échangent par le trousseau (contrat, § 7), écrit une seule fois. Chaque version
à venir doit le lire et le reprendre (`crates/keyforge-core/src/autofill/import_tests.rs`).

> **Tout est FACTICE** : clé `33…33`, contenu inventé.

| Fichier | Contenu |
|---|---|
| `sans-favori.bin` | un instantané scellé, écrit par la version d'avant les favoris : un identifiant avec un code à compteur, un autre, un générateur seul, une passkey |
| `avec-favori.bin` | le même, avec `favorite` et `updated` ; un lecteur d'avant y lit exactement ce qu'il lit dans l'autre |
| `depots.json` | quatre dépôts scellés, octets en hexadécimal : un mot de passe changé, un identifiant neuf, un compteur avancé, et un dépôt que l'instantané contient déjà |

Ces fichiers ne se refont pas : si le test échoue, c'est le code qui est à corriger. Un nouveau format ajoute
un fichier à côté.
