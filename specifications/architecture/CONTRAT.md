# KeyForge 2 : contrat d'architecture

Ce document fait foi pour les crates de `crates/`, le pont Swift et l'app iOS. Une
divergence entre le code et ce contrat est un défaut de l'un ou de l'autre : corriger les deux.

## 1. Principes

1. **Local** : aucun réseau, aucun compte KeyForge, aucune télémétrie. La seule sortie possible est
   la synchronisation par le trousseau iCloud (§ 11), faite par iOS, coupée tant que l'utilisateur
   ne l'active pas ; tout marche sans elle, en mode avion. Aucune crate du cœur ne dépend
   d'un client réseau (`scripts/verifier-hors-ligne.sh` le vérifie en CI).
2. **Une seule cryptographie** : `keyforge-crypto`. Les autres crates n'appellent aucun
   algorithme de chiffrement elles-mêmes. Exceptions nommées : HMAC des codes OTP
   (`keyforge-auth`) ; clés SSH, certificats, P-256, Ed25519, empreintes SHA-1 d'affichage et
   appareils Brocolis (`keyforge-identity`) ; sessions Brocolis (`keyforge-share`) ; SHA-1 pour lire
   les listes locales de mots de passe divulgués (`keyforge-guard`).
3. **Brocolis garde ses formats** : `brocolis-proto` est appelée, jamais copiée ni modifiée.
4. **Rien d'hostile ne fait paniquer** : `unwrap`, `expect`, `panic!` sont interdits hors tests ;
   toute entrée a une taille bornée ; une version inconnue est refusée.
5. **Aucun secret dans** : les erreurs, `Debug`, les journaux, les noms de fichiers.
6. **Rien n'est écrasé avant d'avoir été vérifié.**
7. L'heure (`Millis`) est un argument. Le hasard vient de `keyforge_crypto::system_random()`,
   ou d'un argument quand un test doit le rejouer.
8. Commentaires, documentation, messages d'erreur : en français. Identifiants : en anglais.

## 2. Couches

```text
domain → crypto → storage → vault ─┐
               ├→ generator → developer
               ├→ auth, identity, formats, guard, files → recovery
               └→ share                                    │
audit, privacy (domain seulement)                          │
                         core (session ouverte) ←──────────┘
                           └→ ffi (UniFFI) → Swift
```

Une crate ne dépend que de celles de son `Cargo.toml`. En particulier, `recovery`, `guard`,
`share`, `developer` et `formats` reçoivent des enregistrements de `keyforge-domain` et en
rendent : elles ne connaissent ni la base ni le coffre. `core` assemble. `formats` dépend aussi
d'`auth` : une seule définition d'un code de validation lisible.

## 3. Hiérarchie de clés

```text
Secure Enclave (P-256, non exportable, Face ID / Touch ID / code)
 ├── enveloppe ─ clé maîtresse du coffre   (256 bits)  ── jamais lisible par l'extension
 │                 ├── enveloppe ─ clé de données « system »
 │                 └── enveloppe ─ clé de données de chaque coffre
 ├── enveloppe ─ clé maîtresse des identités (256 bits, distincte)
 │                 └── enveloppe ─ clé de données « identity »
 └── enveloppe ─ clé de remplissage automatique (256 bits, groupe partagé avec l'extension)
                   └── instantané et boîte de dépôt du remplissage automatique
```

Les clés de données sont aléatoires et rangées dans la base, enveloppées. Renouveler une clé
maîtresse ne rescelle que les clés de données ; renouveler les clés de données rescelle tout, en
une transaction. La Secure Enclave ne connaît que P-256 : les clés Brocolis (X25519, Ed25519,
ML-KEM-768) sont **enveloppées**, pas hébergées par elle.

## 4. Base locale (`keyforge.redb`, dans le conteneur de l'app, exclue des sauvegardes iCloud)

| Table | Clé | Valeur |
|---|---|---|
| `meta` | texte | `schema` (u32 BE), `database` (UUID de la base), `manifest` (scellé) |
| `keys` | octets du compartiment | clé de données enveloppée |
| `records` | UUID (16) | scellé d'un `Envelope` |

- Compartiment en octets : `00` system, `01` identity, `02 ‖ UUID` coffre.
- Une valeur de `records` : `octets du compartiment (1 ou 17) ‖ sceau`. Le compartiment choisit
  la clé ; il est aussi dans le contexte du sceau, donc authentifié.
- Clair du sceau : `type (u8, RecordKind) ‖ JSON de l'enregistrement`.
- Contexte : `Context::new("record").with(database).with(compartiment).with(uuid)` : un
  enregistrement déplacé, renommé ou venu d'une autre base ne s'ouvre pas.
- **Manifeste** : `{generation: u64, count: u64, digest: SHA-256 de la suite triée des
  (uuid ‖ SHA-256(valeur))}` scellé par la clé « system ». Écrit dans la même transaction que
  chaque changement. À l'ouverture, un écart (enregistrement retiré, ajouté, remplacé par une
  ancienne version) est une erreur `Integrity`. `generation` est rendue à l'appelant, qui la garde
  dans le trousseau : une base plus ancienne remise en place se voit (`Rollback`).
- Le manifeste porte aussi `keys` (empreinte des clés de données enveloppées : une ancienne clé
  remise en place se voit) et `dates` (derniers renouvellements).
- Un enregistrement d'un type ou d'un `schema` inconnu est refusé, jamais effacé.
- Un titre, un site, une étiquette ne sont jamais en clair sur le disque. La recherche se fait en
  mémoire, coffre ouvert.

## 5. Fichiers confidentiels (`blobs/<uuid>.kfb`)

Magie `KFB1`, puis un flux `keyforge_crypto::stream` de contexte
`Context::new("file").with(uuid du fichier)`, sous une clé propre au fichier (dans son
`FileRecord`). Écriture dans un fichier temporaire du même dossier, `fsync`, renommage, `fsync` du
dossier. Les blobs orphelins sont effacés à l'ouverture.

## 6. Sauvegarde (`.keyforge`)

Un fichier unique, binaire :

```text
"KEYFORGE-BACKUP\n"  (16)
version              u16 BE = 1
longueur de l'en-tête u32 BE (≤ 64 Kio)
en-tête              JSON : {"key": "[[BROCOLIS-CLE:v2:…]]"}
flux                 keyforge_crypto::stream, contexte Context::new("backup").with(SHA-256 de tout ce qui précède)
```

La clé de sauvegarde est aléatoire, protégée par la phrase (Argon2id, format Brocolis), et ne sert
qu'à ce fichier. Le clair du flux est une suite de sections `nom (u8 longueur ‖ UTF-8) ‖ longueur
u64 BE ‖ octets`, dans cet ordre : `manifest`, `vaults`, `items`, `revisions`, `identities`, `keys`,
`contacts`, `projects`, `settings`, `files`, puis pour chaque fichier `file/<uuid>`, et `end`. Le
manifeste donne l'identifiant, la date, le mode, le schéma, et pour chaque section son nombre
d'éléments et son SHA-256. Aucun nom, aucun compte, aucune date n'est lisible sans la phrase.

Restaurer : lire **tout** le flux jusqu'au dernier bloc, vérifier chaque empreinte, valider chaque
enregistrement, montrer un aperçu, demander confirmation, écrire en une transaction, relire.
L'ordre est imposé : balayer les blobs inconnus, **recalculer** le plan, `install_files`,
`transaction(write_records)`, relire, balayer. `rollback_files` ne sert que si la transaction a été
annulée avant sa validation ; après une erreur de stockage, rouvrir la base puis balayer. Les
réglages restaurés repassent par `keyforge-privacy`. L'historique n'est écrit qu'en mode Archive.

## 7. Remplissage automatique

L'extension ne reçoit que le nécessaire : un **instantané** scellé par la clé de remplissage,
dans le trousseau partagé, contenant pour chaque entrée active son identifiant, titre, sites, nom
d'utilisateur, mot de passe, lien OTP et passkeys. Ni notes, ni documents, ni clés, ni identités, ni
coffres. Ce qu'elle enregistre (nouvel identifiant, passkey, compteur) va dans une **boîte de
dépôt** scellée par la même clé, que l'app verse dans le coffre à l'ouverture suivante.

## 8. API des crates

Les signatures sont le minimum attendu ; en ajouter est permis, en changer le sens ne l'est pas.
Chaque crate a son `enum …Error` (`thiserror`, messages en français, sans secret).

### `keyforge-storage`
`Store::create(path)` (premier lancement seulement), `Store::open(path)` (un fichier absent est
`NotFound`, jamais une base neuve), `Store::in_memory()`, `read(|tx| …)`, `write(|tx| …)` atomique (une erreur
dans la fermeture annule tout), `get/put/delete/iter` sur `meta`, `keys`, `records`,
`check_integrity()`, `compact()`, `StorageError::{Corrupted, NewerSchema, Io, …}`. Durabilité
immédiate. Ne voit que des octets.

### `keyforge-vault`
`VaultEngine::create(store, &MasterKeys, now)`, `open(store, &MasterKeys, expected_generation:
Option<u64>)`, `generation()`. `MasterKeys { vault, identity }`. Coffres : créer, renommer,
supprimer (avec son contenu, sur confirmation de l'appelant). Entrées : `items(filter)`, `item(id)`,
`save_item(item, now)` (garde l'ancienne version, `HISTORY_MAX` = 20), `trash`, `restore`,
`purge`, `purge_expired_trash(now)` (30 jours), `archive`, `duplicate`, `move_to`, `revisions(id)`,
`restore_revision`. `search(query, filter)` (sans casse ni accents, titre, sites, identifiant,
étiquettes, dossier ; jamais dans les secrets). Accès typé générique aux autres
enregistrements : `all::<T: Record>()`, `get::<T>(id)`, `put::<T>(record)`, `remove::<T>(id)`,
et `transaction(|tx| …)` pour plusieurs à la fois. `rotate_master(&new, now)`,
`rotate_data_keys(now)`. `verify()` relit et authentifie tout.

### `keyforge-generator`
Voir la crate : modes mot de passe, phrase, PIN, charabia (**mêmes règles que
`ios/KeyForge/Core/Generator.swift`**), clé d'API (préfixe, alphabet, longueur), jeton
(hex, base64url, base32), codes de secours, UUID v4/v7, octets, profils prêts à l'emploi, modèle
personnalisé. Chaque résultat porte son entropie en bits. Analyse de robustesse et temps de
craquage (**mêmes règles que `PasswordAnalyzer.swift`, `Entropy.swift`, `CrackTime.swift`**).

### `keyforge-auth`
`Otp::parse(texte)` (lien `otpauth://` TOTP ou HOTP, ou secret base32), `uri()`, `code_at(now)`,
`next_hotp()` (rend le code et l'état au compteur suivant), `verify` à fenêtre, `seconds_remaining`.
Mêmes tolérances que `TOTP.swift`. Codes de secours : consommer, compter. Lecture des exports
`otpauth-migration://` de Google Authenticator.

### `keyforge-identity`
Clés SSH Ed25519 et P-256 (génération, import OpenSSH avec phrase, export public, empreinte),
certificats X.509 (lecture PEM/DER : sujet, émetteur, validité, empreintes, noms ; jamais de
validation de chaîne prétendue), identités de signature Ed25519 (signer, vérifier, contexte
séparé), identités Brocolis (créer, paquet public, rotation des clés pré-signées), rotation et
révocation, passkeys WebAuthn (création ES256 avec attestation `none`, assertion ; drapeau BE
toujours à 1, car une passkey entre dans les sauvegardes et se restaure ailleurs).

### `keyforge-files`
`BlobStore::new(dossier)` : `import(lecteur, …) -> FileRecord`, `export(record, écrivain)`,
`read(record)`, `delete(id)`, `verify(record)`, `sweep(ids connus)`. Flux : la mémoire ne dépend
pas de la taille.

### `keyforge-recovery`
`Backup` (toutes les sections), `write_backup(backup, fichiers, phrase, cost, écrivain) ->
BackupRecord`, `read_backup(lecteur, phrase) -> VerifiedBackup`, `VerifiedBackup::preview()`,
`plan_restore(existant, stratégie)`. Lit aussi les anciennes sauvegardes texte de KeyForge 1.

### `keyforge-formats`
Imports : CSV (Mots de passe d'Apple, Chrome, Firefox, Bitwarden, 1Password), JSON Bitwarden
non chiffré, coffre et sauvegarde de KeyForge 1. Exports CSV et JSON KeyForge, explicitement en
clair. Un import rend des `Item` et un rapport (importées, ignorées, raison), jamais de panique.

### `keyforge-guard`
`audit(items, identities, contacts, backups, now, strength) -> Report` (`strength` : la mesure de
robustesse, fournie par l'appelant) : constats typés (faible, réutilisé,
presque réutilisé, ancien, expiré, expire bientôt, sans second facteur, site en `http`, sauvegarde
absente ou ancienne ou jamais vérifiée, identité ou certificat expiré, clé à renouveler), chacun
avec sa gravité et les entrées concernées, et un score dont **chaque point perdu est expliqué**.
Les fuites en ligne sont annoncées « non vérifiables hors ligne ».

### `keyforge-audit`, `keyforge-privacy`
Journal : ajouter, borner (2 000 événements, 1 an), filtrer, résumer. Confidentialité :
`Policy` (délais de verrouillage et de presse-papiers, masquage, authentification exigée par
action), décisions pures (`must_lock(now, …)`), bornes et valeurs par défaut.

### `keyforge-developer`
Projets et environnements, `.env` (lecture et écriture fidèles : guillemets, échappements,
commentaires, `export`), génération de secrets de test, secrets à renouveler, renouvellement.

### `keyforge-share`
Contacts (ajout depuis un paquet, empreinte, vérifier, révoquer), envoyer (session v4 vers un
contact, reprise de session), recevoir (premier message, suite, rejeu, contact révoqué ou
inconnu), partage d'une entrée et d'un fichier (clé de fichier dans le message, fichier chiffré
à part), rotation. Une réception refusée ne change aucun état. L'appelant écrit la clé et la session
rendues par `receive` dans la même transaction, **avant** d'afficher le message. La mémoire des
messages déjà lus est tenue par `keyforge_crypto::replay`, aussi longtemps que les clés visées.

## 9. `keyforge-core` : la session ouverte

`Session` est la seule porte de l'app vers les données. Elle possède le `VaultEngine` et le
`BlobStore`, et rien d'elle ne survit au verrouillage (`close`, ou `Drop`).

- **Dossier** : `keyforge.redb`, `blobs/`, `staging/` (restaurations et exports en cours, vidé à
  l'ouverture). Le chemin vient de l'appelant.
- **Clés** : `SessionKeys { vault, identity, autofill }`, trois clés de 256 bits distinctes, tirées
  par `SessionKeys::generate()`. Le cœur ne les écrit nulle part : l'appelant les range (Secure
  Enclave) **avant** `create` et avant une rotation, et garde les anciennes jusqu'au `Ok`.
- **Ouverture** : `create` seulement si l'appelant n'a jamais eu de coffre ; `open` rend une erreur
  distincte pour : fichier disparu, mauvaise clé, base altérée, base plus ancienne que la
  génération connue (`Rollback`), schéma plus récent. Aucune n'efface ni ne recrée quoi que ce soit.
  `open` balaie les blobs orphelins et purge la corbeille échue.
- **Chaque changement** est une transaction qui contient aussi l'événement du journal. Après elle,
  l'appelant range `generation()`.
- **Erreurs** : `CoreError { code, message }`, `code` étant une énumération stable que l'app
  traduit en action ; le message est en français, sans secret.

### Reprise de KeyForge 1
`migrate_v1(&V1Sources, now) -> MigrationReport`. Les sources : le coffre scellé local et sa clé, le
coffre iCloud et la sienne, l'identité (JSON), les réglages. Règles :
1. Local et iCloud sont fusionnés comme `VaultMerge` (la modification la plus récente l'emporte,
   suppressions comprises).
2. Identifiants, dates, favoris et codes de validation sont gardés. Rejouer la reprise n'ajoute rien
   et n'écrase rien de plus récent.
3. Une source illisible arrête la reprise **avant toute écriture** et le dit ; elle n'est jamais
   comptée comme vide.
4. Après l'écriture, tout est relu et comparé à la source ; le rapport le dit (`verified`).
5. Le cœur n'efface jamais l'ancien coffre. L'app le garde tant que le nouveau n'a pas été rouvert
   avec succès lors d'un **autre** lancement.

### Remplissage automatique
`autofill_snapshot() -> octets scellés` (§ 7), à refaire après chaque changement d'une entrée.
`Autofill::open(clé, instantané, dépôts)`, utilisé par l'extension sans jamais voir la base :
recherche par site, code de validation, passkeys (créer, signer), dépôts à écrire.
**Un dépôt = un élément du trousseau**, d'identifiant propre, lié à son contexte : l'app et
l'extension n'écrivent jamais le même élément. `ingest(dépôts, now)` les verse en une transaction et
rend les identifiants traités, que l'app efface ensuite. Reverser un dépôt déjà versé ne change rien.
Un mot de passe remplacé par l'extension passe par l'historique de l'entrée.

### Modules
La session expose, par module : coffres et entrées, fichiers (documents), générateur vers coffre,
identités et passkeys, partage, projets, sauvegarde et restauration, import et export, constats de
Guard, tableau de bord, journal, confidentialité. Les listes rendent des **résumés sans secret** ;
un secret n'est rendu que par un appel qui le nomme.

## 10. `keyforge-ffi` : le pont Swift

- UniFFI, macros seulement (pas d'UDL). `crate-type = ["lib", "staticlib", "cdylib"]`, feature
  `bindgen` et binaire `uniffi-bindgen` derrière elle. Seule crate où UniFFI apparaît ;
  `unsafe` n'y est permis que dans le code produit par les macros.
- Le pont ne contient **aucune règle métier** : il convertit des types et prend un verrou. Il lit
  l'heure du système et la passe au cœur.
- Objets : `KeyForgeSession` (`Mutex<Option<Session>>` ; après `lock()`, tout appel rend
  `Locked`), `AutofillReader`, et des fonctions libres pour ce qui ne touche pas au coffre
  (générateur, analyse, codes de validation, lecture d'un import, clés).
- Aucune panique ne traverse le pont ; un verrou empoisonné rend une erreur.
- Les identifiants sont des `String` (UUID), les heures des `u64` en millisecondes, les octets des
  `Vec<u8>`. Les énumérations de l'app se font sans correspondance de texte.
- Les fichiers passent par des **chemins**, jamais par des octets en mémoire.
- Tout appel est synchrone ; l'app appelle hors du fil principal.

## 11. Synchronisation par le trousseau iCloud (décision du propriétaire, 23 décembre 2026)

La synchronisation de KeyForge 1 est **gardée** : en option, coupée par défaut, active pour tout le
compte Apple dès qu'un appareil l'active. Qui l'avait activée la garde après la mise à jour, sans
rien refaire.

- **Transport** : des éléments synchronisables du trousseau, écrits et lus par l'app seule. iOS les
  transporte, chiffrés de bout en bout par Apple. Le cœur n'y accède pas : `keyforge-sync` reçoit et
  rend des couples (nom, octets).
- **Un élément par enregistrement**, et non un bloc unique : deux appareils qui modifient deux
  entrées différentes ne s'écrasent jamais. Nom : HMAC de l'identifiant sous une clé dérivée, donc
  opaque. Valeur : scellée par `keyforge-crypto`, liée à son nom, à la taille masquée.
- **Clé de synchronisation** : 256 bits, propre à cet usage, dans le trousseau iCloud. Ce n'est
  **pas** la clé maîtresse : le coffre de l'appareil reste protégé par la Secure Enclave, même
  synchronisé (KeyForge 1 devait y renoncer). Les réglages disent ce que cela implique : la copie
  iCloud a la protection du trousseau iCloud, comme l'app Mots de passe.
  Un compte qui synchronisait déjà avec KeyForge 1 la **dérive** de son ancienne clé iCloud : deux
  appareils mis à jour hors ligne obtiennent la même. Des éléments présents sans leur clé (`keyPending`)
  veulent dire « attendre », jamais « en créer une autre ».
- **Rangement** : services `com.maxlestage.KeyForge.sync` (éléments) et
  `com.maxlestage.KeyForge.sync-key` (compte `icloud`), dans le groupe propre à l'app.
- **Voyagent** : coffres, entrées (codes, passkeys et corbeille compris), projets, réglages partagés,
  suppressions. **Restent sur l'appareil** : fichiers joints et entrées Document, identités et clés
  privées, contacts, sessions, historique, journal, sauvegardes, verrouillage biométrique.
- **Fusion** : par enregistrement, la modification la plus récente l'emporte ; à égalité, un ordre
  fixe, le même sur tous les appareils. Une suppression l'emporte sur ce qui la précède, jamais sur ce
  qui la suit, et sa trace vit un an. Le contenu local remplacé va dans l'historique de l'entrée : rien
  n'est perdu sans recours. Fusionner deux fois ne change rien, dans n'importe quel ordre.
- **Élément** : `version (1) ‖ numéro de clé (8) ‖ sceau`, clair complété à une puissance de deux d'au
  moins 1 Kio ; 512 Kio au plus, au-delà l'enregistrement reste local et c'est signalé. Le trousseau
  laisse voir le nombre d'éléments, le moment des changements et leur taille arrondie.
- **Traces** : oubliées un an après avoir été vues dans iCloud ; leur âge avance de 30 jours au plus par
  fusion, pour qu'une horloge fausse un instant ne les efface pas.
- **Coffres homonymes** nés sur deux appareils : réunis, le plus ancien garde son identité. Une entrée
  qui ne fait que renvoyer vers une identité locale ne voyage pas.
- **Suppression apprise de KeyForge 1** : elle met à la corbeille, jamais d'effacement direct.
- **Appareil neuf** : synchroniser d'abord, restaurer une sauvegarde ensuite.
- **Un élément illisible ou d'une version plus récente** est ignoré, signalé, jamais effacé ni
  remplacé.
- **Un trousseau vide n'est pas une suppression** : seule une trace de suppression supprime.
- **Couper** : efface les éléments iCloud pour le compte ; chaque appareil garde tout son coffre.
- **KeyForge 1** : tant que l'ancien élément iCloud existe, il est relu et fusionné à chaque ouverture
  (un autre appareil peut ne pas être à jour), jamais réécrit. L'utilisateur l'efface par un bouton
  quand tous ses appareils sont à jour.
- Une passkey annonce `BS = 1` quand la synchronisation est active.

## 12. L'app iOS

### Clés (`Services/KeyRing.swift`)
Éléments du trousseau, `WhenUnlockedThisDeviceOnly`, jamais synchronisés, service
`com.maxlestage.KeyForge.core` :

| Compte | Contenu | Groupe |
|---|---|---|
| `vault`, `identity` | clés maîtresses | privé à l'app |
| `autofill` | clé de remplissage | partagé avec l'extension |
| `generation` | dernière génération connue de la base | privé à l'app |

- Une clé est rangée **enveloppée par la Secure Enclave** (verrouillage biométrique actif) ou telle
  quelle (coupé, appareil sans code, simulateur). Une seule authentification ouvre les trois.
- Renouvellement : les clés neuves sont rangées à part et relues **avant** l'appel au cœur, promues
  après son `Ok`. Au lancement, s'il reste des clés neuves, essayer les actuelles puis les neuves.
- Premier octet d'une clé rangée : `1` telle quelle, `2` enveloppe de l'enclave. Comptes temporaires :
  `<clé>.new` (renouvellement), `<clé>.copy` (changement de forme).
- Renouvellement coupé : l'extension a pu sceller des dépôts sous l'ancienne clé de remplissage. Le
  cœur accepte aussi cette ancienne clé à l'ouverture des dépôts ; l'app les verse et réécrit
  l'instantané **avant** de promouvoir les clés neuves.
- Les clés survivent à une désinstallation, la base non : un repère dans le conteneur distingue une
  installation neuve d'une base disparue. Une base disparue n'est jamais recréée en silence.

### Extension
Elle lit `autofill`, l'instantané et les dépôts (service `com.maxlestage.KeyForge.autofill`, groupe
partagé), et n'écrit que des dépôts, un par élément.

### Base et fichiers
Dans `Application Support/KeyForge`, exclus des sauvegardes d'iOS, protection `complete`. La session
est fermée dès que l'app passe en arrière-plan.

### Interface
- Clair, sombre, ou réglage du système (défaut). Aucune couleur fixe dans une vue : tout vient de
  `Theme`. Contraste d'au moins 4,5:1 pour le texte.
- iPhone : onglets. iPad : barre latérale et colonnes. Mêmes écrans, aucune logique en double.
- Dynamic Type jusqu'aux tailles d'accessibilité, VoiceOver, « Réduire les animations ».
- Le cœur est appelé hors du fil principal ; aucun secret ne reste dans l'état d'une vue fermée.
