# Vecteurs de KeyForge 1

Des coffres, des sauvegardes et une identité écrits par le **vrai code Swift** de KeyForge 1
(`ios/KeyForge/Core`), pour prouver que le cœur Rust les relit à l'identique. La migration des
utilisateurs en dépend.

> **Tout est FACTICE.** Les clés, la phrase et les mots de passe de ce dossier sont publics et
> tirés d'un hasard reproductible. Ne jamais s'en servir pour autre chose que des tests.

## Fichiers

| Fichier | Contenu |
|---|---|
| `secrets.json` | la clé des coffres scellés, celle de `merge-cloud`, et la phrase des sauvegardes |
| `vault-v2.sealed.txt` | le coffre actuel (`VaultSeal.seal`) : tous les cas particuliers, et deux suppressions (`vault-v2.deleted.json`) |
| `vault-50.sealed.txt` | le même format, cinquante entrées |
| `vault-array.plain.json` | le coffre des toutes premières versions : une liste d'entrées, en clair |
| `vault-array.sealed.txt` | la même liste, scellée |
| `backup-v4.txt` | la sauvegarde actuelle (`VaultBackup.export`), avec du texte autour |
| `backup-v1.txt` | la première sauvegarde : clé `v1` (PBKDF2) et jeton `v1` |
| `backup-array.txt` | une sauvegarde qui contient la simple liste des entrées |
| `device.json` | une identité post-quantique (`BrocolisDevice`), qui a déjà ouvert `device-message-already-read.txt` |
| `device-message.txt` | un message v4 chiffré pour elle, pas encore lu |
| `merge-local.sealed.txt`, `merge-cloud.sealed.txt` | les coffres de deux appareils : 256 combinaisons de versions et de suppressions. `merge.expected.json` est ce que `VaultMerge.merge` en fait |
| `*.expected.json` | ce que Swift relit lui-même, dates en millisecondes Unix ; `code` est le code de validation le 1er janvier 2027 à minuit UTC |

Le coffre varié contient des accents, des emoji, des caractères de contrôle, des notes sur
plusieurs lignes, des codes de validation (lien, secret nu, illisible, vide), des entrées sans mot
de passe, sans site ou entièrement vides, et des dates avant 2001, avant 1970 et très lointaines.

## Fabrication

    scripts/vecteurs-legacy.sh

Le script compile le code de l'app sur Linux, sans le modifier, à une ligne près : l'`import
CryptoKit` de `TOTP.swift`. Ce que CryptoKit et CommonCrypto fournissent (AES-GCM, X25519, Ed25519,
PBKDF2, HMAC) vient d'une petite bibliothèque C faite avec RustCrypto, écrite et compilée hors du
dépôt. Le hasard du système est remplacé par le générateur déterministe de Brocolis : relancer le
script redonne les mêmes fichiers, à l'octet près.

Une seule pièce ne vient pas de Swift : la clé protégée `v1` de `backup-v1.txt`, que KeyForge 1 sait
lire mais n'écrit plus. Elle est écrite par `brocolis-proto`, puis relue par Swift.

Le script vérifie ensuite les deux sens : Rust relit ces fichiers
(`cargo test -p keyforge-formats --test legacy`), puis Swift relit une sauvegarde écrite par Rust.

Quand l'app Swift ne sera plus KeyForge 1, donner la dernière révision qui l'était :

    KEYFORGE_1=<révision git> scripts/vecteurs-legacy.sh
