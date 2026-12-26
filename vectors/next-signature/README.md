# La clé de signature d'un contact

Le champ `signing_key` d'un contact, ajouté au domaine après `vectors/next-2/`, dans une petite base sous les
mêmes clés factices. Mêmes règles : relu à chaque version par `crates/keyforge-recovery/tests/golden.rs`,
jamais refait.

| Fichier | Contenu |
|---|---|
| `keyforge.redb` | un contact, avec la clé publique Ed25519 de la graine publique `07…07` |
| `expected.json` | ce qui doit être relu |

Un contact écrit avant n'a pas ce champ (`vectors/next/`) : il se relit sans clé.
