# Fuzzing des entrées hostiles

Tout ce que KeyForge lit et que quelqu'un d'autre a pu écrire : fichiers importés, sauvegardes,
messages, QR codes, clés, certificats, base modifiée sur le disque. Une entrée hostile donne une
erreur typée, jamais une panique, une mémoire sans borne ou une attente sans fin.

Cette crate est hors de l'espace de travail : elle demande la chaîne nightly, et rien d'ici n'entre
dans l'app.

## Lancer

    rustup toolchain install nightly
    cargo install cargo-fuzz --locked

    # Depuis la racine du dépôt ; Ctrl-C pour arrêter.
    mkdir -p fuzz/corpus/backup
    cargo +nightly fuzz run backup fuzz/corpus/backup fuzz/seeds/backup

`cargo +nightly fuzz list` donne les cibles. La CI fait tourner chacune 45 secondes (tâche « Fuzzing
court » de `.github/workflows/core.yml`) ; c'est un filet, pas une campagne. Avant une livraison ou
après un changement de format, compter une heure par cible.

## Cibles

| Cible | Ce qu'elle explore |
|---|---|
| `seal` | sceaux, clés enveloppées, flux de fichiers, textes scellés et clés protégées de Brocolis |
| `record` | une base `redb` modifiée sans les clés ; puis des enregistrements de chaque type au contenu quelconque, écrits, relus, cherchés, audités |
| `backup` | le conteneur `.keyforge` ; puis un flux bien chiffré au contenu quelconque, son aperçu, ses plans de restauration, sa réécriture |
| `share` | jetons et paquets Brocolis collés ; contenu quelconque d'un message authentique, premier ou suivant ; fichier joint |
| `autofill` | instantané et dépôts, abîmés ou bien scellés par une extension compromise : recherche, remplissage, passkeys, versement et reprise dans un vrai coffre |
| `sync` | éléments du trousseau iCloud, abîmés ou bien scellés par un autre appareil ; fusion refaite et deux appareils qui convergent ; état rangé dans la base |
| `import` | CSV et JSON d'autres apps, CSV aux colonnes devinées, réexport |
| `legacy` | coffre, sauvegarde et identité de KeyForge 1 |
| `otp` | `otpauth://`, `otpauth-migration://` et son protobuf, secrets nus, codes de secours |
| `ssh_key` | clés OpenSSH privées, chiffrées ou non, et publiques |
| `certificate` | certificats X.509 en DER et PEM, chaînes, clés privées |
| `dotenv` | lecture, réécriture à l'octet près, modification, import et export |
| `passkey` | options reçues d'un site ; passkey rangée venue d'une sauvegarde |
| `leaks` | liste d'empreintes téléchargée ; analyse d'un mot de passe quelconque |

Une cible ne cherche pas que des paniques : elle vérifie ce que le module promet (une base modifiée
est refusée, ce qui est lu se réécrit et se relit à l'identique, une signature se vérifie avec la clé
publiée…).

Le premier caractère de la plupart des entrées choisit le chemin (`0`, `1`…). Il y en a un pour les
octets bruts, et un pour un contenu **bien** scellé ou bien encodé par la cible : sans lui, une
étiquette d'authentification arrêterait tout, et le décodage ne serait jamais exploré.

## Dérivations lentes

`Cargo.toml` remplace `argon2` et `bcrypt-pbkdf` par les fausses versions de `stubs/`, de simples
empreintes : à 100 ms par essai, rien de ce qui suit une phrase ne serait exploré. Elles échouent si
une entrée obtient un calcul au-delà des bornes de KeyForge (256 Mio et 8 passes, 1 024 tours). En
conséquence, une clé chiffrée par le vrai Argon2id ou le vrai bcrypt ne s'ouvre pas ici.

## Graines

`seeds/` est versionné : petites, tirées des vecteurs de `vectors/`, des fichiers d'exemple des
crates et d'enregistrements construits. Tout y est FACTICE. Pour les réécrire après un changement de
format :

    cd fuzz && cargo +nightly run --example seeds

Les graines scellées changent à chaque fois (nonces aléatoires) : ne valider que les utiles.
`corpus/` et `artifacts/` sont ignorés par git.

## Quand une cible échoue

1. Rejouer : `cargo +nightly fuzz run <cible> fuzz/artifacts/<cible>/crash-…`.
2. Réduire : `cargo +nightly fuzz tmin <cible> fuzz/artifacts/<cible>/crash-…`.
3. Corriger dans la crate concernée, avec l'entrée réduite en test de non-régression **dans cette
   crate** : c'est `cargo test` qui protège, pas le hasard d'un prochain fuzzing.

## Dépendances

`Cargo.lock` est versionné. Il doit suivre celui de la racine, sinon on explore autre chose que ce
qui est livré ; après une mise à jour de Brocolis :

    cd fuzz && cargo update -p brocolis-proto --precise <révision>
