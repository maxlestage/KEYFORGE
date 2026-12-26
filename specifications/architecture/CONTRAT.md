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
sync (domain, crypto : pure)                               │
                         core (session ouverte) ←──────────┘
                           └→ ffi (UniFFI) → Swift
```

Une crate ne dépend que de celles de son `Cargo.toml`. En particulier, `recovery`, `guard`,
`share`, `developer` et `formats` reçoivent des enregistrements de `keyforge-domain` et en
rendent : elles ne connaissent ni la base ni le coffre. `core` assemble. `formats` et `vault` dépendent
aussi d'`auth` : une seule définition d'un code de validation lisible. `testkit` (jeux de données) et
`memwatch` (allocateur témoin, § 10) ne servent qu'aux tests ; `unsafe` n'est permis que dans `memwatch`.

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
- L'état de la synchronisation (§ 11) est dans `records`, en 65 morceaux au plus (type `Sync`,
  compartiment « system »), écrits dans la transaction de ce qu'ils décrivent. Ni sauvegardé, ni exporté.
- Un message reçu et pas encore rangé est dans `records` (type `Message`, compartiment « identity »), écrit
  dans la transaction qui le marque comme lu. Ni sauvegardé, ni synchronisé (§ 9).
- `vectors/next/` fige un enregistrement de **chaque** type et chaque valeur des énumérations du domaine :
  une valeur ajoutée ou renommée fait échouer `keyforge-recovery/tests/golden.rs` tant qu'elle n'a pas ses
  vecteurs, dans un dossier à côté (`vectors/next-2/`…). De même pour un champ ajouté, toujours facultatif à la
  lecture : un contact d'avant n'a pas de `signing_key` (`vectors/next-signature/`), et une version d'avant
  ignore ce champ.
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

**Mémoire** : une section d'enregistrements se lit élément par élément, sous un budget commun de 512 Mio qui
compte ce que chaque élément prendra **avant** de le garder (`records.rs`) ; un enregistrement fait 64 Mio
au plus, comme dans la base, et porte un nombre borné de listes et de nombres. L'écriture applique le même budget : on n'écrit pas ce qu'on ne saurait pas
relire. Mesuré sur le processus (`tests/memory.rs`) : 515 Mio au pire pour un fichier piégé, 950 avec le
calcul de sa restauration ; 175 pour 50 000 entrées et 150 000 versions passées, qui n'usent que la moitié
du budget ; 22 pour un document de 500 Mio, qui ne passe jamais par la mémoire.

Restaurer : lire **tout** le flux jusqu'au dernier bloc, vérifier chaque empreinte, valider chaque
enregistrement, montrer un aperçu, demander confirmation, écrire en une transaction, relire.
L'ordre est imposé : balayer les blobs inconnus, **recalculer** le plan, `install_files`,
`transaction(write_records)`, relire, balayer. `rollback_files` ne sert que si la transaction a été
annulée avant sa validation ; après une erreur de stockage, rouvrir la base puis balayer. Un
fichier `.<uuid>.tmp` laissé par une app tuée part à la sauvegarde suivante dans le même dossier, s'il
commence comme une sauvegarde et que personne n'y a touché depuis une heure. Les
réglages restaurés repassent par `keyforge-privacy`. L'historique n'est écrit qu'en mode Archive.

## 7. Remplissage automatique

L'extension ne reçoit que le nécessaire : un **instantané** scellé par la clé de remplissage,
dans le trousseau partagé, contenant pour chaque entrée active son identifiant, titre, sites, nom
d'utilisateur, mot de passe et sa date (un dépôt plus ancien ne le cache pas), lien OTP et passkeys,
si elle est favorite (l'extension la met en tête, à site égal), la date de sa dernière modification (pour
reprendre l'instantané, § 9), et si la synchronisation est active (pour le drapeau BS des passkeys). Ni
notes, ni documents, ni clés, ni identités, ni coffres. `vectors/autofill/` fige l'instantané et les dépôts :
un champ ajouté est facultatif à la lecture, sinon le format change de version. Ce qu'elle enregistre
(nouvel identifiant, passkey, compteur) va dans une **boîte de dépôt** scellée par la même clé, que l'app
verse dans le coffre à l'ouverture suivante.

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
`restore_revision`. `search(query, filter)` (sans casse ni accents : titre, sites, identifiant, noms
techniques, service et compte d'un code de validation, algorithme et empreinte d'une clé SSH, sujet et
émetteur d'un certificat, titulaire d'une carte, étiquettes, dossier ; jamais dans les secrets, ni dans le
lien d'un code). Accès typé générique aux autres enregistrements : `all::<T: Record>()`, `get::<T>(id)`,
`put::<T>(record)`, `remove::<T>(id)`, et `transaction(|tx| …)` pour plusieurs à la fois. `rotate_master(&new, now)`,
`rotate_data_keys(now)`. `verify()` relit et authentifie tout.

### `keyforge-generator`
Voir la crate : modes mot de passe, phrase, PIN, charabia (**mêmes règles que
KeyForge 1**), clé d'API (préfixe, alphabet, longueur), jeton
(hex, base64url, base32), codes de secours, UUID v4/v7, octets, profils prêts à l'emploi, modèle
personnalisé. Chaque résultat porte son entropie en bits. Analyse de robustesse et temps de
craquage (**mêmes règles que KeyForge 1**, à une près : un accent composé ou décomposé compte pareil).

### `keyforge-auth`
`Otp::parse(texte)` (lien `otpauth://` TOTP ou HOTP, ou secret base32), `Otp::from_key` (secret base32 et
ses paramètres, donnés à côté par le site), `uri()`, `code_at(now)`,
`next_hotp()` (rend le code et l'état au compteur suivant), `verify` à fenêtre, `seconds_remaining`.
Mêmes tolérances que `TOTP.swift`. Codes de secours : consommer, compter. Lecture des exports
`otpauth-migration://` de Google Authenticator.

### `keyforge-identity`
Clés SSH Ed25519 et P-256 (génération, import OpenSSH avec phrase, export public, empreinte),
certificats X.509 (lecture PEM/DER : sujet, émetteur, validité, empreintes, noms, algorithme de
signature annoncé, et `is_weak` ; jamais de validation de chaîne prétendue), identités de signature
Ed25519 (signer, vérifier, contexte séparé, reprise d'une graine exportée), identités Brocolis (créer,
paquet public, rotation des clés pré-signées), rotation et révocation, passkeys WebAuthn (création ES256
avec attestation `none`, assertion ; drapeau BE toujours à 1, car une passkey entre dans les sauvegardes
et se restaure ailleurs).

### `keyforge-files`
`BlobStore::new(dossier)` : `import(lecteur, …) -> FileRecord`, `export(record, écrivain)`,
`read(record)`, `delete(id)`, `verify(record)`, `sweep(ids connus)`. Flux : la mémoire ne dépend
pas de la taille.

### `keyforge-recovery`
`Backup` (toutes les sections), `write_backup(backup, fichiers, phrase, cost, écrivain) ->
BackupRecord`, `read_backup(lecteur, phrase) -> VerifiedBackup`, `VerifiedBackup::preview()`,
`plan_restore(existant, stratégie)`. Lit aussi les anciennes sauvegardes texte de KeyForge 1.
`Backup::select` complète un choix de ce qu'il lui faut pour être restauré seul ; un projet choisi vient avec
tous ses secrets, corbeille et archives comprises, mais un secret choisi n'amène pas les autres.

### `keyforge-formats`
Imports : CSV (Mots de passe d'Apple, Chrome, Firefox, Bitwarden, 1Password), JSON Bitwarden
non chiffré, coffre et sauvegarde de KeyForge 1. Exports CSV et JSON KeyForge, explicitement en
clair. Un import rend des `Item` et un rapport (importées, ignorées, raison), jamais de panique.

### `keyforge-guard`
`audit(items, identities, contacts, backups, now, strength, flaws) -> Report` (`strength` : la mesure de
robustesse, `flaws` : ce qu'on reproche à une clé ou à un certificat, fournis par l'appelant) : constats
typés (faible, réutilisé, presque réutilisé, ancien, expiré, expire bientôt, sans second facteur, site en
`http`, sauvegarde absente ou ancienne ou jamais vérifiée, identité ou certificat expiré, clé à renouveler,
secret faible, même secret dans plusieurs environnements, clé ou certificat trop faible ou pas encore valable,
codes de secours presque épuisés), chacun avec sa gravité et les entrées concernées, et un score dont **chaque
point perdu est expliqué**. Les fuites en ligne sont annoncées « non vérifiables hors ligne ».
- **Secrets de développement** : seule une valeur que son nom annonce (`PASSWORD`, `SECRET`, `TOKEN`, `KEY`…) est
  examinée, et jamais un nombre, un oui ou un non, un renvoi à une variable, un chemin, une clé publique ou une
  adresse sans mot de passe. Les champs libres et les notes ne le sont pas : l'app doit le dire. « Plusieurs
  environnements » s'entend dans un même projet.
- **Trop faible** : RSA de moins de 2048 bits, `ssh-dss`, signature MD5 ou SHA-1 (celle d'une racine par
  elle-même ne prouve rien et ne compte pas), signature par sa propre clé qui est fausse. D'une chaîne, seul le
  premier certificat est jugé.
- **Codes de secours** : deux au plus encore valables, et au moins un utilisé. Un conseil, sans point perdu.
- `reminders(…, zone) -> Vec<ReminderDay>` : ce qu'il faut rappeler coffre fermé (§ 9).

### `keyforge-audit`, `keyforge-privacy`
Journal : ajouter, borner (2 000 événements, 1 an), filtrer, résumer. Confidentialité :
`Policy` (délais de verrouillage et de presse-papiers, masquage, authentification exigée par
action), décisions pures (`must_lock(now, …)`), bornes et valeurs par défaut.

### `keyforge-developer`
Projets et environnements, `.env` (lecture et écriture fidèles : guillemets, échappements,
commentaires, `export`), génération de secrets de test, secrets à renouveler, renouvellement. Un secret
neuf peut porter son échéance et son rythme ; une échéance passée est refusée.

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
  l'ouverture, même refusée, sauf si la base est déjà ouverte). Le chemin vient de l'appelant.
- **Clés** : `SessionKeys { vault, identity, autofill }`, trois clés de 256 bits distinctes, tirées
  par `SessionKeys::generate()`. Le cœur ne les écrit nulle part : l'appelant les range (Secure
  Enclave) **avant** `create` et avant une rotation, et garde les anciennes jusqu'au `Ok`.
- **Ouverture** : `create` seulement si l'appelant n'a jamais eu de coffre ; `open` rend une erreur
  distincte pour : fichier disparu, mauvaise clé, base altérée, base plus ancienne que la
  génération connue (`Rollback`), schéma plus récent. Aucune n'efface ni ne recrée quoi que ce soit.
  `open` balaie les blobs orphelins et purge la corbeille échue. Après plus de trente jours
  sans ouverture au journal, la purge attend l'ouverture suivante : l'horloge a pu sauter. Un état de synchronisation illisible
  ou plus récent n'empêche pas d'ouvrir ni de lire : la corbeille attend, et effacer, restaurer,
  importer ou synchroniser est refusé, puisque la trace n'en serait pas gardée.
  `open` renouvelle aussi les clés pré-signées des identités Brocolis en service qui ont sept jours, et
  fait le ménage des conversations. Une ligne de journal impossible à écrire (disque plein) n'empêche
  pas d'ouvrir une base lisible.
- **Création interrompue** : `create` la mène à son terme ; d'ici là, `open` rend `NotCreated`. Si l'app a
  été tuée avant de noter que la création avait réussi, `create` rend `AlreadyExists` : appeler `open`
  sans génération.
- **Base plus ancienne** : après `Rollback` **et** l'accord de l'utilisateur, `open_accepting_older`
  l'ouvre, et inscrit une alerte d'intégrité.
- **Fermeture** : `close(now)` rend la dernière génération, à ranger, car le verrouillage est inscrit au
  journal. Fermer, ou détruire la session, efface aussi les copies de travail en clair (`staging/`).
- **Chaque changement** est une transaction qui contient aussi l'événement du journal, et la trace
  de tout ce qu'elle a fait disparaître, trouvée en comparant l'avant et l'après : aucune opération
  n'a à y penser. Après elle, l'appelant range `generation()`.
  Une action sur plusieurs entrées est entière ou nulle, avec une seule ligne de journal ; `save_items`
  en a une pour les entrées créées et une pour les modifiées.
- **Sans version** : l'historique est borné, donc ce qui ne remplace aucun contenu n'y prend pas de place :
  un état (favori, archive, corbeille), un code consommé (`use_recovery_code`) ou rendu
  (`release_recovery_code`), un compteur, le projet et l'environnement d'un secret (`assign_secret`), le
  nom d'un dossier ou d'une étiquette, changé ou retiré partout (`rename_folder`, `rename_tag`…).
- **Dossiers et étiquettes** : ce ne sont que des noms portés par les entrées. Les renommer ou les supprimer
  vaut pour tous les coffres, archives et corbeille comprises, sans casse ni accents, sous-dossiers
  compris ; `Travaux` n'est pas dans `Travail`. Les entrées gardent leur date : iCloud porte le nouveau nom,
  mais un vrai changement fait ailleurs l'emporte sur lui. Un nom déjà pris réunit les deux. Supprimer un
  dossier remonte son contenu d'un cran. `folder_summaries` et `tag_summaries` les comptent. L'app n'y
  montre pas son dossier « Messages reçus » : renommé, ses messages en attente ne se retrouveraient plus.
- **Dupliquer** un secret de développement en sort la copie du projet : deux fois le même nom dans un
  environnement, et l'export `.env` n'en garderait qu'un.
- **Panne à la validation** : la session rouvre la base elle-même et rend l'issue réelle, `Ok` si le
  changement est sur le disque. Si elle ne peut pas la rouvrir, tout appel rend `NeedsReopen` :
  verrouiller et rouvrir.
- **Renouveler les clés** : verser d'abord les dépôts du remplissage automatique, `rotate_keys`, puis
  refaire l'instantané. En erreur, garder les deux séries ; l'une des deux ouvre, jamais un mélange.
  `rotate_keys` ne change pas les clés de données : une ancienne clé maîtresse et une ancienne copie de la
  base les livrent encore ; si l'une a pu fuiter, `rotate_data_keys` aussi. Finir dans les deux cas par
  `compact`, à la charge de l'app : la base garde un temps, dans sa place libre, ce qui vient d'être remplacé.
- **Erreurs** : `CoreError { code, message }`, `code` étant une énumération stable que l'app
  traduit en action ; le message est en français, sans secret.

### Reprise de KeyForge 1
`migrate_v1(&V1Sources, now) -> MigrationReport`. Les sources : le coffre scellé local et sa clé, le
coffre iCloud et la sienne, l'identité (JSON), les réglages. Règles :
1. Local et iCloud sont fusionnés comme `VaultMerge` (la modification la plus récente l'emporte,
   suppressions comprises ; à dates égales, celle de l'appareil). La version perdante va dans
   l'historique de l'entrée.
2. Identifiants, dates, favoris et codes de validation sont gardés. Rejouer la reprise n'ajoute rien
   et n'écrase rien de plus récent.
   Une entrée dont l'état de la synchronisation connaît la suppression ne revient que si KeyForge 1
   l'a modifiée depuis ; une suppression faite dans KeyForge 1 met à la corbeille.
   Les versions déjà reprises sont retenues (réglage `v1_seen`, lié à cette base) : une entrée effacée
   ici ne revient que si KeyForge 1 l'a modifiée depuis. Cette mémoire n'entre dans aucune sauvegarde,
   et une restauration la garde.
3. Une source illisible arrête la reprise **avant toute écriture** et le dit ; elle n'est jamais
   comptée comme vide. `unreadable_v1_sources` les nomme toutes, par une valeur (`V1Source` : coffre, clé,
   coffre iCloud, clé iCloud, identité, réglages), sans rien écrire. Une clé qui n'ouvre pas son coffre est
   nommée elle-même.
4. Après l'écriture, tout est relu et comparé à la source ; le rapport le dit (`verified`).
5. Le cœur n'efface jamais l'ancien coffre. L'app le garde tant que le nouveau n'a pas été rouvert
   avec succès lors d'un **autre** lancement.

### Remplissage automatique
`autofill_snapshot() -> octets scellés` (§ 7), à refaire après chaque changement d'une entrée.
`Autofill::open(clé, instantané, dépôts)`, utilisé par l'extension sans jamais voir la base :
recherche par site, code de validation, passkeys (créer, signer), dépôts à écrire.
L'instantané nomme aussi les dépôts déjà versés : l'extension ne les compte pas deux fois.
**Un secret ne va qu'à son site** : l'extension dit à qui elle le donne (`Destination`), et le cœur
refuse si l'entrée n'est pas la sienne. `ChosenByUser` ne vaut qu'après un choix explicite et averti ;
rien ne contourne ce refus pour une passkey. Seule une adresse `http(s)://` ou sans schéma est un site :
`android://…@com.banque.app` n'en est pas un. L'extension ne transmet que les identifiants de service qui
sont un domaine ou une adresse, jamais l'identifiant d'une app. Un domaine public (`co.uk`, `github.io`) n'apparente pas
ses sous-domaines.
Un dépôt se range **avant** de répondre à iOS ou de montrer un code à compteur.
**Un dépôt = un élément du trousseau**, d'identifiant propre, lié à son contexte : l'app et
l'extension n'écrivent jamais le même élément. `ingest(dépôts, autre clé, now)` les verse en une transaction et
rend les identifiants traités, que l'app efface ensuite. Reverser un dépôt déjà versé ne change rien.
Un mot de passe remplacé par l'extension passe par l'historique de l'entrée.

**Reprendre un instantané** (app réinstallée, coffre abîmé ou mis de côté) :
`import_autofill(clé, instantané, dépôts, coffre, now) -> AutofillImport`, à la demande de l'utilisateur et
après la première fusion iCloud, comme une restauration. Identifiants, codes, passkeys et dépôts non rangés,
en une transaction ; la refaire ne change rien. Altéré, d'un autre format ou trop gros (64 Mio, 100 000
entrées), l'instantané est refusé en entier ; une entrée contraire aux règles du coffre, elle seule (`refused`),
comme celle qu'un faux instantané répéterait jusqu'à chasser les vraies versions de l'historique.
- Même identifiant : la version la plus récente est en place, l'autre dans l'historique. Un champ vide ne
  remplace rien, un code qui manquait s'ajoute, un compteur ne recule jamais, la corbeille rend l'entrée. Ce
  que l'instantané ignore (notes, champs, dossier) reste. Plus récent, il remet en place même un contenu que
  l'historique avait déjà : l'utilisateur y était revenu.
- Deux passkeys différentes sous un même identifiant deviennent deux entrées : dans un historique, une
  passkey ne servirait pas. L'identifiant de la seconde se déduit des deux : deux appareils qui reprennent le
  même instantané n'en font qu'une. Seul le nom affiché diffère : c'est la même passkey.
- Autre identifiant, même compte (nom d'utilisateur, mot de passe, site et code ; ou passkey ; ou générateur) :
  pas de doublon, et un compteur déposé avance celui du coffre. Mais si un dépôt change l'une des
  deux, elles restent deux : chacune garde son contenu.
- Une entrée créée porte la date de sa version, moins une milliseconde : la version entière qu'iCloud ou une
  sauvegarde ramènerait ensuite l'emporte. Un instantané d'une version d'avant ne date que le mot de passe ;
  sans même cette date, l'entrée est datée de 1970, sauf si elle a un compteur, qui ne doit pas reculer : à l'app
  de taire une modification antérieure à la création. Aucune suppression d'avant ne la reprend.
- `verified` : tout a été relu sur le disque et retrouvé. L'app n'efface l'ancien instantané qu'à la demande de
  l'utilisateur, si `verified` est vrai et `refused` nul.

### Synchronisation
`sync(clé, éléments, sources KeyForge 1, now) -> SyncReport` fusionne (§ 11) et applique tout en une
transaction ; le rapport dit quoi publier et effacer dans le trousseau, ce qui a été ignoré, et si
l'instantané est à refaire. `leave_sync(now)` quand la clé a disparu du trousseau.
`check_ready_to_restore(clé)` refuse de restaurer avant la première synchronisation d'un appareil.
`SyncKey::propose(ancienne clé iCloud, éléments)` rend la clé à ranger, ou « attendre ».

### Sauvegarde, partage, journal
- `create_backup` écrit à côté, relit tout, puis donne son nom au fichier. Une trace impossible à
  inscrire n'annule pas une sauvegarde bonne (`recorded`). Un fichier joint endommagé la fait échouer,
  sauf accord de l'utilisateur ; il est alors nommé dans le rapport.
- **Réunir** (`Merge`) garde les deux versions d'une entrée : la plus récente en place, l'autre dans
  l'historique, d'où qu'elle vienne. Un simple changement d'état (favori, corbeille) n'est pas une version.
- Revenir à une version passée rend le contenu, pas la place : coffre, favori, archivage, projet et
  environnement restent ceux d'aujourd'hui.
- Une sauvegarde de KeyForge 1 s'ouvre par `open_backup` et se vérifie par `verify_backup`, jamais « connue »
  ici ; `import` la lit aussi, sans jamais rien remplacer. Le calcul demandé par la phrase est borné par
  l'appelant ; `inspect_backup` le donne avant.
- `tracked(suivi, |session| …)` suit une sauvegarde, une vérification, une ouverture de sauvegarde, un
  aperçu, une restauration, une relecture des documents, l'ajout, le remplacement ou la copie d'un document,
  une recherche de fuites, et l'arrête depuis un autre fil, au bloc près
  (le calcul d'une phrase et la transaction vont à leur terme). Arrêtée, elle rend `Cancelled` et ne laisse
  rien : ni fichier partiel, ni restauration à moitié faite. Une restauration déjà validée est entière ;
  seule sa relecture s'arrête, et `verified` est faux.
- `receive` rend un résultat par message collé. Un message ouvert est déjà consommé, et la **même
  transaction** en garde le contenu, scellé : `waiting_messages` (sans secret), `waiting_message(id)`, puis
  `settle_message(id)` une fois qu'il est rangé **ou** refusé, dans cet ordre : entre les deux il est deux
  fois dans la base, jamais zéro. Au plus 200 : le suivant est refusé **avant** d'être ouvert, donc sans être
  perdu. 90 jours, annoncés par `expires_at` : l'effacement s'inscrit au journal (`MessageExpired`).
  L'échéance doit s'être vérifiée à une ouverture d'il y a une semaine, et se compte depuis la dernière date du
  journal si l'horloge retarde sur lui : une horloge fausse n'emporte rien. Un fichier partagé attend de même par sa
  description ; son exemplaire chiffré reste à la charge de l'app. Un message en attente n'entre **pas** dans
  une sauvegarde : c'est du courrier en transit, dont le fichier manquerait. `BackupReport.waiting_messages`
  le dit, pour ranger d'abord ; une restauration n'y touche pas.
- `accept_item` range une entrée reçue ; `accept_item_archived`, directement dans les archives, donc hors du
  remplissage automatique (au pont : `acceptItem(…, archived:)`). `ContactSummary.exchange_fingerprint` est
  celle que portent les messages d'un contact.
- `rename_identity` ne change que le nom : ni clé, ni empreinte (`IdentityUpdated`).
- `set_identity_expiry(id, date ou rien)` pose, déplace ou retire l'échéance d'une identité en service
  (`IdentityUpdated`). Refusée pour un certificat, dont la date est la sienne, pour une identité remplacée ou
  révoquée, et pour une date passée. Échue, une clé de signature ne signe plus et une identité Brocolis n'envoie
  plus, mais lit encore. Celle qui la remplace n'a pas d'échéance.
- `import_signing_identity` relit la graine que rend `export_identity_private_key` : même clé, même empreinte.
- `set_contact_signing_key(id, clé, empreinte comparée)` garde la clé de signature d'un contact (`ContactUpdated`) ;
  `VerifiedSignature.contact` le nomme ensuite, à défaut d'une identité d'ici. Une clé n'a qu'un titulaire. Elle
  est indépendante du paquet de clés : vérifier l'un ne vérifie pas l'autre, et changer de paquet la garde.
- `reminders(zone, now)` rend des jours du calendrier et des natures (échéance à 30 jours, 7 jours, le jour même ;
  renouvellement ; sauvegarde de plus de 30 jours, puis tous les 30 jours), **sans titre, site, identifiant ni
  nombre** : c'est tout ce qui peut sortir du coffre vers les notifications d'iOS. Groupés par jour, du plus proche
  au plus lointain, 64 au plus. L'app choisit l'heure, écrit un texte aussi neutre, et reprogramme tout après
  chaque ouverture et chaque changement. `zone` donne les décalages de l'heure locale à venir : avec un seul, une
  date choisie en hiver pour l'été tomberait la veille.
- `Overview.waiting_messages` compte les messages à ranger sans les ouvrir.
- Une identité ne s'efface pas tant qu'une entrée y renvoie, corbeille comprise ; le message dit laquelle des
  deux effacer. La clé privée d'une identité Brocolis ne s'exporte pas : elle ne voyage que dans
  une sauvegarde.
- `reorder_environments` veut chaque environnement une seule fois : une liste périmée est refusée, et n'en
  supprime aucun. `assign_secret` rattache une clé d'API à un environnement, ou l'en détache.
- Effacer le journal y laisse une ligne, avec le nombre de lignes effacées.
- La politique de confidentialité est dans les réglages. Le cœur ne vérifie aucune authentification :
  l'app la demande quand `requires_authentication` ou `change_requires_authentication` le dit.

### Modules
La session expose, par module : coffres et entrées, fichiers (documents), générateur vers coffre,
identités et passkeys, partage, projets, sauvegarde et restauration, import et export, constats de
Guard, tableau de bord, journal, confidentialité. Les listes rendent des **résumés sans secret** ;
un secret n'est rendu que par un appel qui le nomme.

## 10. `keyforge-ffi` : le pont Swift

- UniFFI, macros seulement (pas d'UDL). Seule crate où UniFFI apparaît ; aucun `unsafe` écrit à la main.
  L'outil `uniffi-bindgen` est derrière la feature `bindgen`, jamais dans l'app.
- `crate-type = ["lib"]` : la bibliothèque statique se demande par `cargo rustc --crate-type staticlib`
  (`scripts/build-ios.sh`, `generer-bindings.sh`, `tester-pont-swift.sh`). Aucune bibliothèque
  dynamique n'est jamais liée, ni pour iOS, ni ailleurs. L'app et l'extension lient la même.
- Le pont ne contient **aucune règle métier** : il convertit des types et prend un verrou. Il lit
  l'heure du système et la passe au cœur.

### Objets
- `KeyForgeSession` : une par ouverture (`create`, `open`, `openAcceptingOlder`). Utilisable depuis
  plusieurs tâches, un appel à la fois. `lock()` rend la dernière génération ; il attend l'appel en
  cours, fait échouer ceux qui attendaient et arrête une recherche de fuites. Ensuite, tout appel rend
  `locked` : pour rouvrir, créer un autre objet. `prepareToLock()`, avant lui, revient aussitôt et arrête
  l'opération longue en cours au lieu de l'attendre.
- `OperationTracker`, le suivi d'**une** opération longue : `progress()`, `cancel()`, depuis n'importe quelle
  tâche. Passé en option (`tracker:`), il ne ressert pas.
- `OpenedBackup` et `PendingImport` contiennent des secrets du coffre ou d'un fichier : `lock()` les
  ferme aussi.
- `AutofillReader`, pour l'extension. `Dotenv`, un fichier `.env` lu.
- Fonctions libres pour ce qui ne touche pas au coffre : clés, générateur, analyse, codes de validation,
  décisions de confidentialité, lecture d'un en-tête de sauvegarde ou d'un CSV. `readCertificate` et
  `readSshKey` remplissent une entrée d'après ce que l'utilisateur colle ; `otpLink` fait le lien d'une clé
  de validation dont les paramètres sont donnés à côté ; `writePolicy` et `readPolicy`
  gardent la politique hors du coffre, pour l'app verrouillée.

### Types en Swift
| Cœur | Swift | |
|---|---|---|
| `Id` | `UUID` | |
| `Millis` | `Date` | bornée entre 1970 et 2⁵³ ms |
| `usize` | `Int` | |
| chemin | `URL` | un fichier passe par son adresse, jamais par ses octets |
| octets | `Data` | |
| `SecretString`, `SecretBytes` | types du même nom | masqués par `print`, l'interpolation et `dump` ; la valeur se lit par `.value` ; comparés octet par octet |

- Les deux types secrets, `error.code`, `error.message` et `Identifiable` sont écrits à la main dans
  `ios/KeyForge/Core/CoreTypes.swift`, que l'app **et** l'extension compilent avec l'API produite.
- Un type du cœur est décrit par `#[uniffi::remote]` : un champ ajouté et oublié empêche de compiler.
- Les libellés (événements, constats, niveaux, modes) arrivent avec les valeurs ; l'app décide d'après
  l'énumération, jamais d'après le texte.

### Sûreté
- **Une seule erreur**, `KeyForgeError`, de code et de message ceux de `CoreError`.
- **Aucune panique ne traverse le pont** : elle devient `internal`, sans son message, qui pourrait citer
  un secret. L'objet en cause est fermé, et la session avec lui si elle s'en servait : leur état n'est
  plus sûr. C'est pourquoi `panic = "abort"` est interdit.
- **La mémoire que le cœur libère est effacée**, tampons d'UniFFI compris (allocateur
  `zeroizing-alloc`). Les tests du pont posent dessous un témoin (`keyforge-memwatch`) : une seule zone
  rendue sans être à zéro les fait échouer. Les copies que Swift garde ne peuvent pas être effacées : ne lire
  une entrée entière qu'au moment de la montrer.
- Tout appel est synchrone ; l'app appelle hors du fil principal.

### Fichiers produits
`scripts/generer-bindings.sh` écrit `bindings/generated/` et
`ios/KeyForge/Core/Generated/keyforge_ffi.swift`, versionnés ; la CI refuse qu'ils soient périmés.
`scripts/tester-pont-swift.sh` les compile en Swift 5 (le projet Xcode) et en Swift 6, puis lance
`bindings/tests/` contre le vrai cœur. Il refuse aussi qu'un type de l'API porte le nom d'un type de
l'app.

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
- **Projets et secrets d'accord** : après la fusion, un projet a tous les environnements que citent ses secrets
  hors de la corbeille (ceux qui manquent reviennent à la fin de sa liste), et un secret d'un projet supprimé
  en est détaché. Renommer, retirer ou supprimer d'un côté pendant qu'un secret y arrive de l'autre ne le
  cache donc jamais. Un projet supprimé ici mais dont l'élément est illisible n'est pas tenu pour supprimé. Le
  nom, la description et l'ordre sont ceux de la dernière version du projet.
- **Élément** : `version (1) ‖ numéro de clé (8) ‖ sceau`, clair complété à une puissance de deux d'au
  moins 1 Kio ; 512 Kio au plus, au-delà l'enregistrement reste local et c'est signalé. Le trousseau
  laisse voir le nombre d'éléments, le moment des changements et leur taille arrondie.
- **Traces** : oubliées un an après avoir été vues dans iCloud ; leur âge avance de 30 jours au plus par
  fusion, pour qu'une horloge fausse un instant ne les efface pas.
- **Coffres homonymes** nés sur deux appareils : réunis, le plus ancien garde son identité. Une entrée
  qui ne fait que renvoyer vers une identité locale ne voyage pas.
- **Suppression apprise de KeyForge 1** : elle met à la corbeille, partout, jamais d'effacement
  direct. Si l'entrée n'est pas encore arrivée, l'état s'en souvient.
- **Appareil neuf** : synchroniser d'abord, restaurer une sauvegarde ensuite. Une entrée restaurée ou
  réimportée l'emporte sur toute suppression d'avant la restauration, même apprise après elle, et même
  venue de KeyForge 1 ; un contenu plus récent du compte l'emporte sur elle. L'appareil s'en souvient
  60 jours, comptés à partir de sa première synchronisation.
- **Réglages partagés** : ceux de KeyForge 1, soit le délai du presse-papiers, les vibrations, le mode
  et les options du générateur. Le reste de la politique de confidentialité ne voyage pas : relâcher
  un appareil ne doit pas affaiblir les autres à leur insu. L'accueil, l'apparence et les
  rappels non plus.
- **Un élément illisible ou d'une version plus récente** est ignoré, signalé, jamais effacé ni
  remplacé.
- **Un trousseau vide n'est pas une suppression** : seule une trace de suppression supprime.
- **Couper** : efface les éléments iCloud pour le compte ; chaque appareil garde tout son coffre. Leur
  contenu est d'abord reçu ici, car un appareil perdu a pu y laisser ce que lui seul avait ; si tout ne se
  lit pas, il faut un second accord.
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
- `autofill.previous` (privé à l'app) : la clé de remplissage d'avant le dernier renouvellement. Un dépôt
  scellé sous elle et arrivé après se verse encore.
- `<clé>.aside-<uuid>` : les clés d'un coffre mis de côté, copiées avec lui, celles d'un renouvellement
  interrompu comprises. L'instantané du remplissage est gardé aussi (`snapshot.aside-<uuid>`) : c'est
  peut-être la dernière copie lisible des mots de passe. Le dossier, les clés et l'instantané d'un même
  coffre portent le même identifiant. La copie du remplissage a sa clé (`autofill.aside-<uuid>`,
  `autofill.previous.aside-<uuid>`), ses dépôts (`deposit.aside-<uuid>.<id>`) et sa note
  (`note.aside-<uuid>`). Avec le verrouillage biométrique, ces clés rejoignent elles aussi la
  Secure Enclave.
- Renouvellement coupé : l'extension a pu sceller des dépôts sous l'ancienne clé de remplissage. Le
  cœur accepte aussi cette ancienne clé à l'ouverture des dépôts ; l'app les verse et réécrit
  l'instantané **avant** de promouvoir les clés neuves.
- Les copies de travail des clés que l'app fait elle-même (ouvrir l'enveloppe, ranger, prêter au cœur par
  `Keys.lend`) sont remises à zéro (`Data.wipe`). Un tampon partagé est recopié avant : jamais une clé en usage
  n'est touchée. C'est au mieux : `SECURITY.md` dit ce qui reste (SEC-005).
- Les clés survivent à une désinstallation, la base non : un repère dans le conteneur distingue une
  installation neuve d'une base disparue. Une base disparue n'est jamais recréée en silence.

### Session (`Session/`)
- **Les vues ne parlent qu'à `VaultStore`** et à `AppSettings`. `VaultStore` appelle `VaultKeeper` dans
  une file à part, jamais sur le fil principal ; `VaultKeeper` seul touche au cœur, aux clés, au dossier,
  à l'échange avec l'extension et à iCloud.
- **Ordre de la file** : une demande y entre avant que l'appelant ne reprenne la main. Une fermeture demandée
  après une ouverture passe donc toujours après elle ; sans cette règle, le coffre resterait ouvert.
- L'état affiché peut dater d'avant la dernière ouverture : ouvrir, créer ou remplacer le relit d'abord.
- **Démarrage** (`Startup`, règles pures) : installation neuve, mise à jour depuis KeyForge 1, coffre
  fermé, ou coffre qui ne s'ouvre pas ; chaque état dit ce qu'il faut proposer. Déverrouiller ne crée
  jamais de coffre dans une installation neuve : c'est un choix. Un coffre illisible n'est remplacé qu'à
  la demande, et sa base est **mise de côté** (`KeyForge.aside-<uuid>`), jamais effacée. Avant de le
  remplacer, l'app essaie encore de l'ouvrir : une panne passagère ne coûte pas un coffre sain.
- **Coffres mis de côté** (`AsideShelf`) : les lister, regarder dedans (noms et nombres, sur une copie jetable
  `KeyForge.apercu-<uuid>`), y revenir, ou les effacer pour de bon. Chacun garde une note
  (`mis-de-cote.json` : la date, et s'il s'ouvrait alors).
  - Revenir à l'un met l'autre de côté : à aucun instant un coffre n'est sans dossier ou sans clés.
    `KeyForge.return` note un retour commencé ; coupé, il se termine à l'ouverture suivante. Devenu
    impossible avant que rien n'ait bougé, il s'oublie, et le coffre en place s'ouvre.
  - Une note illisible à l'instant n'est pas une note absente : c'est une panne passagère.
  - Aucun ne s'efface tant que le coffre en place est en panne.
- **Identifiants d'une installation précédente** (`LeftCopy`) : une app réinstallée retrouve dans le trousseau
  l'instantané du remplissage, ses dépôts et leur clé. Ils sont copiés de côté et relus **avant** que le
  coffre neuf ne prenne leur place ; de même quand on remplace un coffre abîmé, disparu ou sans clés.
  - L'app dit combien d'identifiants elle a retrouvés, sans rien nommer, et propose de les reprendre, plus
    tard, ou de les effacer. Reprendre s'authentifie toujours, et suit l'ordre d'`importAutofill` (§ 9) :
    première fusion iCloud, génération, instantané, dépôts.
  - L'ancienne copie ne s'efface qu'à la demande, et n'est proposée à l'effacement après une reprise que si
    tout a été repris et relu.
  - Elle ne contient ni notes, ni dossiers, ni champs, ni archives : le compte rendu le dit.
  - Accepter une base plus ancienne met aussi l'instantané de côté : il est seul à garder ce qui a été
    enregistré depuis. Revenir à un coffre de côté n'efface sa copie que si la base rouverte contient tout ce
    que la copie remplit ; dans le doute, elle reste et se propose.
- **Remplacer** un coffre par une sauvegarde propose d'abord une archive complète. L'app ne la dit suffisante
  que si elle contient tout ce que le coffre contient encore.
- **Effacer le coffre** : d'abord les coffres de côté, l'instantané et les suggestions, puis la base, puis les
  clés. Coupée en route, l'app ne se dit pas neuve tant qu'il reste de quoi lire un mot de passe.
- **Reprise de KeyForge 1** : `KeyForge.upgrade`, à côté de la base, dit où elle en est. L'ancien coffre
  local et l'ancienne identité ne sont effacés que lors d'un autre lancement, après une nouvelle
  vérification par le cœur (`migrate_v1` rejouée, `verified`). Ce que l'utilisateur a accepté de ne pas
  reprendre n'est jamais effacé. Les réglages proposent de le reprendre plus tard.
- Après une ouverture ou un changement, regroupés : fusion avec iCloud, dépôts versés, instantané, dépôts
  effacés, fin d'un renouvellement, suggestions d'iOS. Fermer le fait d'abord. Chaque suite se rejoue.
- **Arrière-plan** : le cœur se ferme toujours. Dans le délai de la politique (`background_lock`), revenir
  rouvre avec l'authentification déjà faite ; au-delà, il faut s'authentifier.
- **Ouvertures refusées** : leur nombre est gardé dans `UserDefaults` et n'en part qu'une fois inscrit au
  journal, à l'ouverture suivante : fermer l'app après des essais refusés n'efface pas la trace.
- **Claviers tiers** : refusés dans l'app (`AppDelegate`), un réglage propre à l'appareil, actif par défaut, hors de
  la politique et de ses niveaux ; le couper demande de s'authentifier. L'extension n'a pas ce délégué.
- Un coffre mis de côté en bon état, puis abîmé, ne s'ouvre plus : après cet échec durable, ses identifiants se
  reprennent comme ceux d'un coffre mis de côté en panne.
- Les réglages partagés sont copiés dans `UserDefaults`, pour servir coffre fermé. Une préférence changée
  coffre fermé y est notée, et versée à l'ouverture suivante, après la fusion.
- Les mêmes tests tournent dans Xcode et sous Linux (`scripts/tester-session-swift.sh`), app coupée après
  chaque geste sur le trousseau, le disque ou le cœur.

### Messages reçus (`Session/Inbox.swift`)
Le cœur marque un message lu en rendant son contenu. L'app range donc ce contenu dans le même travail de sa
file, avant de rien montrer : une entrée **archivée**, dossier « Messages reçus », avec un champ masqué qui
dit d'où elle vient (clé d'échange, contact et son empreinte, description d'un fichier).
- Archivée, elle reste hors du remplissage automatique tant que l'utilisateur ne l'a pas rangée : un inconnu
  ne doit pas pouvoir y glisser un identifiant.
- Le champ est retiré de ce que l'expéditeur envoie : il ne parle pas à la place de KeyForge.
- L'état de l'expéditeur (vérifié, révoqué) se relit à chaque affichage ; un contact qui a changé d'identité
  depuis n'est plus l'auteur du message.
- Entre l'ouverture et le rangement, il y a deux transactions : le cœur garde le contenu entre les deux
  (§ 9). L'app appelle `settleMessage(waiting)` une fois l'entrée rangée, jamais avant, et reprend ce que
  `waitingMessages()` rend encore : une app tuée à cet instant ne perd rien.

### Extension
Elle lit `autofill`, l'instantané et les dépôts (service `com.maxlestage.KeyForge.autofill`, groupe
partagé), et n'écrit que des dépôts, un par élément.

Elle ne transmet au cœur que les identifiants de service qui sont un domaine ou une adresse, jamais
celui d'une app. Quand le secret est destiné à une app et non à un site, elle le dit et ne propose rien :
l'utilisateur cherche lui-même, et confirme.

- `KeyForgeAutoFill/` ne contient que le contrôleur, qui traduit les demandes d'iOS, et les vues. Ce
  qu'elle fait est dans `KeyForge/AutoFill/` (`AutofillDesk`, `AutoFillModel`), que l'app compile aussi
  pour ses tests ; mêmes tests dans Xcode et sous Linux.
- **Toujours une authentification** avant de donner un secret ou d'utiliser une passkey, même si le
  verrouillage de l'app est coupé. Sur un appareil sans code, une passkey n'annonce pas de vérification
  (drapeau UV), et se refuse au site qui l'exige.
- **Insérer un texte** dans un champ quelconque : le générateur, sans authentification ni coffre, avec des
  réglages propres à l'extension (des options, jamais un secret). Un secret du coffre demande une
  authentification, puis l'avertissement (`ChosenByUser`) ; seuls l'identifiant, le mot de passe et le code
  peuvent s'insérer.
- Le coffre se ferme et la liste s'efface quand l'écran part ou que l'app qui demande passe en arrière-plan. Un
  secret forgé et pas encore inséré est alors oublié : au retour, un autre est tiré.
- **L'écran se couvre**, « Annuler » restant accessible, dès qu'il a de quoi montrer un compte, un code ou un secret
  et qu'il est enregistré, recopié ou diffusé, ou que l'app qui demande n'est plus devant. C'est fixe : l'extension
  ne voit pas les réglages de l'app. Remplir une entrée précise, sans rien afficher, marche quand même.
- Un secret n'y est jamais sélectionnable : le menu Copier d'iOS échapperait à la politique du presse-papiers.
- Lire les dépôts **avant** l'instantané : l'app n'efface un dépôt qu'après avoir écrit l'instantané qui
  le contient.
- Une passkey n'est rendue au site, un code à compteur n'est montré, qu'une fois le dépôt rangé et relu.
- Un mot de passe est enregistré sans écran seulement si la clé se lit sans authentification et si aucun
  mot de passe n'est remplacé sans accord.
- **Pas d'instantané** (app jamais ouverte depuis la mise à jour) : l'ancien coffre de KeyForge 1 est lu
  par le cœur, dans une base jetable sous des clés tirées au hasard, aussitôt effacée. Lecture seule :
  aucune clé de remplissage n'existe encore pour sceller un dépôt. Clé absente ou instantané illisible :
  dire d'ouvrir l'app, qui les refait ; ne rien effacer.

### Base et fichiers
Dans `Application Support/KeyForge`, exclus des sauvegardes d'iOS, protection `complete`. La session
est fermée dès que l'app passe en arrière-plan.

Au lancement, avant toute authentification, l'app efface `staging/export-*` : une copie en clair ne
survit pas à une app tuée. `lock()` attend la fin d'une sauvegarde ou d'une restauration en cours : le
passage en arrière-plan demande du temps à iOS au lieu de couper. L'app peut aussi l'arrêter proprement :
`prepareToLock()`, hors de sa file, puis `lock()`. Si `RestoreChanges.settings` n'est pas
vide, la politique de confidentialité restaurée ne s'applique qu'après authentification.

### Interface
- Clair, sombre, ou réglage du système (défaut). Aucune couleur fixe dans une vue : tout vient de
  `Theme`. Contraste d'au moins 4,5:1 pour le texte.
- iPhone : onglets. iPad : barre latérale et colonnes. Mêmes écrans, aucune logique en double.
- Au clavier, avec Commande : 1 à 9 (destinations), N (ajouter), F (chercher dans le Coffre), L (verrouiller), S
  (enregistrer). Un raccourci ne répond que sur l'écran visible, et rien ne change sous une feuille ouverte.
- `AppNavigation` (une par fenêtre) tient la destination, la pile du coffre et la feuille du moment. Un écran
  demande un `ControlRoute` : une page s'ouvre dans sa pile (`ControlStack`), le reste revient à
  `AppNavigation.open`. Un écran quitté garde son état ; le verrouillage emporte ce qui vient du coffre.
- Les mentions de licence viennent de Cargo (`scripts/generer-licences.sh`) ; la CI refuse qu'elles soient périmées.
- `VaultGate` ouvre le coffre, le crée ou explique la panne pour chaque écran qui en a besoin, et retire
  l'écran et son état au verrouillage. Une saisie à garder s'ouvre donc par `AppNavigation.sheet`, au-dessus de
  lui ; si elle montre ce qui vient du coffre, la feuille a son propre `VaultGate`. `SceneGuard` masque la
  fenêtre entière, feuilles comprises.
- La fiche montre tous les types d'entrées ; un éditeur n'ouvre que ceux qu'il connaît, et ne reporte que
  les champs changés sur l'entrée **relue à l'instant**.
- Dynamic Type jusqu'aux tailles d'accessibilité, VoiceOver, « Réduire les animations ».
- Un texte porte ses espaces insécables (`\u{A0}`, `\u{202F}`) ; un message passager se montre par `showsToasts()`
  sur la feuille du dessus, et un échec (`ErrorLine`) se dit à VoiceOver.
- Le cœur est appelé hors du fil principal ; aucun secret ne reste dans l'état d'une vue fermée.
