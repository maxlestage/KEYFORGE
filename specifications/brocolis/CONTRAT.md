# Contrat KeyForge ↔ Brocolis

KeyForge **utilise** Brocolis, il ne le réimplémente pas. La référence est la crate
`brocolis-proto` du dépôt [brocolis](https://github.com/maxlestage/brocolis), dont `Cargo.lock` épingle
la révision exacte.

## Matrice de compatibilité

Relevée dans le code de `brocolis-proto` 0.1.0 (révision `fcdaef8`, protocole identique à `8c7585e`,
celle du site) :

| Format | Ce que c'est | KeyForge écrit | KeyForge lit |
|---|---|---|---|
| `[[BROCOLIS-CLE:v2:…]]` | clé protégée par une phrase (Argon2id) | oui | oui |
| `[[BROCOLIS-CLE:v1:…]]` | idem, PBKDF2 600 000 tours | non | oui |
| `[[BROCOLIS:v4:…]]` type 0x01 | premier message vers un paquet de clés | oui | oui |
| `[[BROCOLIS:v4:…]]` type 0x02 | suite d'une session, ou session à clé partagée | oui | oui |
| `[[BROCOLIS:v3:…]]` | sessions v3 (double cliquet) | non | non : « message d'un ancien format » |
| `[[BROCOLIS:v2:…]]` | jeton à plusieurs clés | non | non : de même |
| `[[BROCOLIS:v1:…]]` | premières sauvegardes de KeyForge | non | oui, sauvegardes seulement ; comme message, de même |
| `[[BROCOLIS:v5:…]]` et suivants | formats à venir | non | non : « message d'un format plus récent » |
| Paquet de clés (1 418 octets, version `0x01`) | X25519, Ed25519, ML-KEM-768 | oui | oui |
| Paquet classique (166 octets) | sans ML-KEM | non | refusé : pas de repli non post-quantique |

Le README de `brocolis-proto` illustre encore la v3 : elle reste dans la crate pour les autres apps.
**Période de migration** : les formats v1 et les sauvegardes de KeyForge 1 restent lisibles pendant toute la vie
de KeyForge 2. Les messages v2 et v3 ne l'ont jamais été : KeyForge le dit, et demande de les renvoyer.

Les signatures des clés pré-signées gardent leur contexte `Brocolis_v3_…` **dans** la v4 : ce n'est pas un
oubli, le paquet de clés est commun aux deux.

## Ce que KeyForge attend de Brocolis

- **Transactionnel** : une réception refusée ne change pas l'état. Vérifié dans `Session4::decrypt`.
- **Rejeu** : `Device::accept4` retient les clés éphémères vues, à persister avec l'appareil.
- **Pas de panique** sur une entrée hostile ; tailles bornées (200 Kio de texte par message, donc
  les gros contenus passent par un fichier chiffré à part).
- **Hasard et heure fournis** par l'appelant.
- Un changement de format change de version. KeyForge refuse une version inconnue, et dit si elle est plus
  ancienne (`unsupported`) ou plus récente (`newerVersion`) que la sienne. Un message v4 coupé reste « aucun
  message » (`invalid`).

## Mise à jour de la dépendance

`cargo update -p brocolis-proto`, puis `scripts/tester-tout.sh` : les vecteurs de `brocolis-proto`, ceux de
`vectors/` et les fixtures de KeyForge 1 doivent passer sans être modifiés.

## Droits

`brocolis-proto` est déclarée `UNLICENSED` et son dépôt porte une licence propriétaire de Maxime
Nathan Lestage, qui est aussi l'auteur de KeyForge. Il n'y a donc pas de conflit entre deux
titulaires, mais **rien ne l'écrit** : avant une publication sur l'App Store, l'auteur doit consigner
l'autorisation de distribuer Brocolis, compilé, dans KeyForge. Ce texte est une décision juridique de
l'auteur ; ce dépôt ne la rédige pas à sa place.
