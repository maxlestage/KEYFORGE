# Sécurité de KeyForge

KeyForge garde des secrets sur un iPhone ou un iPad, sans compte KeyForge, sans serveur et sans
client réseau. Ce
document dit contre quoi il protège, comment, et ce qu'il ne peut pas promettre.

## Signaler une faille

Utilisez *Security → Report a vulnerability* sur le dépôt GitHub : le signalement reste privé.
N'ouvrez pas d'issue publique et n'envoyez pas de vrais secrets. Indiquez la version (Réglages → À
propos), les étapes et l'effet constaté. Merci de laisser le temps de publier un correctif avant
d'en parler ; votre nom est cité si vous le souhaitez.

## Vérifier une version

Chaque build envoyé sur TestFlight a son étiquette et sa release sur GitHub, à partir du build 118 :
`v<version>-build.<numéro>`. Le numéro se lit dans l'app, *Réglages → À propos → Version*. La release
contient `EMPREINTES.txt` : le commit, les versions de Xcode et de Rust, et l'empreinte SHA-256 de la source,
de `Cargo.lock`, du cœur compilé et de l'archive.

```sh
# Ce fichier vient bien du workflow de livraison de ce dépôt.
gh attestation verify EMPREINTES.txt --repo maxlestage/KEYFORGE \
  --signer-workflow maxlestage/KEYFORGE/.github/workflows/testflight.yml
# La source que vous lisez est celle du build.
git archive --format=tar <commit> | shasum -a 256
git show <commit>:Cargo.lock | shasum -a 256
```

**Ce que cela ne prouve pas** : que l'app installée sur votre téléphone est faite de ces octets. Apple signe de
nouveau l'app, puis la chiffre avant de la livrer ; aucune empreinte publiée ici ne se compare au
binaire livré. Ces empreintes disent quelle source et quelle machine ont produit le build. L'archive n'est pas
publiée, car elle porte le profil de signature : son empreinte ne sert qu'à qui l'aurait. Celle du cœur ne se
retrouve qu'avec le même compilateur et les mêmes chemins ; la construction à l'identique n'est pas garantie.

## Ce qui est protégé

Les entrées de tous les coffres (secrets **et** titres, sites, étiquettes), les fichiers, les clés
privées, les sessions de partage, les contacts, le journal et les sauvegardes.

## Modèle de menace

| Menace | Réponse | Limite |
|---|---|---|
| iPhone perdu ou volé, verrouillé | Protection des données d'iOS ; base chiffrée ; clés maîtresses enveloppées par la Secure Enclave, libérées après Face ID, Touch ID ou le code | Quelqu'un qui connaît le code de l'appareil peut ouvrir le coffre. Verrouillage biométrique coupé, ou appareil sans code : les clés sont dans le trousseau sans cette enveloppe |
| Copie des fichiers de l'app | XChaCha20-Poly1305 par enregistrement ; aucun titre ni site en clair | Le nombre d'enregistrements, leur taille arrondie, leur répartition entre les coffres et la taille des fichiers se voient |
| Base modifiée, enregistrement retiré ou remplacé | Contexte authentifié, manifeste scellé, génération gardée dans le trousseau | Restaurer un appareil entier restaure aussi le trousseau |
| Coupure pendant une écriture | Transactions atomiques ; état en mémoire changé seulement après l'écriture | |
| Sauvegarde volée | Clé aléatoire protégée par votre phrase (Argon2id) ; contenu et noms illisibles | Une phrase faible se devine : KeyForge en propose une |
| Sauvegarde ou import piégé | Tailles bornées, versions inconnues refusées, lecture complète et vérifiée avant toute écriture, aperçu ; mémoire d'une sauvegarde bornée par un budget, et mesurée | Un fichier piégé dont vous connaissez la phrase peut faire fermer l'app par iOS sur un appareil peu doté ; rien n'est écrit |
| Message rejoué, altéré, mal adressé | Protocole Brocolis v4 : rejeu refusé, en-têtes chiffrés, identité de l'expéditeur vérifiée. Un message ne s'ouvre qu'une fois : son contenu est gardé, scellé, jusqu'à ce que vous le rangiez ou le refusiez ; après 90 jours sans réponse il s'efface, et le journal le dit | L'empreinte d'un contact doit être comparée par un autre canal |
| Copie iCloud, si l'utilisateur active la synchronisation (coupée par défaut) | Trousseau iCloud, chiffré de bout en bout par Apple ; éléments scellés par KeyForge sous une clé distincte de celle du coffre | Cette clé est elle aussi dans le trousseau iCloud : qui entre dans le compte Apple et ses appareils de confiance peut lire la copie, comme pour l'app Mots de passe |
| Futur ordinateur quantique | Échange hybride X25519 **et** ML-KEM-768 | La Secure Enclave et les signatures (P-256, Ed25519) ne sont pas post-quantiques ; elles protègent l'appareil et l'instant présent, pas un message intercepté |
| Autre app sur l'appareil | Bac à sable d'iOS, groupe de trousseau privé, presse-papiers local et expirant | Une copie reste lisible tant qu'elle n'a pas expiré |
| Clavier tiers, qui lit et peut envoyer ce qui se tape | L'app les refuse : seul le clavier d'iOS s'y affiche. Le réglage est actif par défaut, et le couper demande de s'authentifier | Il se coupe, pour qui dépend d'un clavier ajouté (langue, accessibilité). L'extension de remplissage suit iOS, qui n'impose son clavier que dans un champ masqué |
| Suggestions au-dessus du clavier, une fois KeyForge activé dans le remplissage automatique | iOS reçoit le site et le nom d'utilisateur de chaque identifiant, code et passkey, et la référence des passkeys ; jamais un mot de passe, un code ni une clé privée | iOS garde cette liste de son côté, hors du chiffrement de KeyForge et coffre verrouillé compris. Elle se vide quand vous effacez le coffre |
| Rappels d'échéance, si l'utilisateur les active (coupés par défaut) | iOS reçoit, pour chaque rappel, un jour, une heure, la même pour tous, et une phrase neutre : une échéance dans un mois, dans une semaine ou aujourd'hui, un renouvellement, une sauvegarde à refaire. Ni titre, ni site, ni nom, ni nombre, ni identifiant du coffre | iOS garde ces jours hors du chiffrement de KeyForge, coffre verrouillé compris, et montre la phrase sur l'écran verrouillé : elle dit que KeyForge sert ici, et quand une échéance tombe. Couper les rappels ou effacer le coffre les retire tous |
| Extension de remplissage compromise | Elle ne possède ni la clé du coffre ni celle des identités, seulement un instantané des identifiants, codes et passkeys. Ses dépôts, ou un instantané que vous reprenez, passent par les règles du coffre : tailles bornées, et rien n'est remplacé sans garder la version d'avant | Cet instantané contient des mots de passe |
| Regard par-dessus l'épaule, sélecteur d'apps, écran enregistré ou recopié | Secrets masqués, écran couvert, verrouillage automatique. L'extension de remplissage se couvre toujours, quel que soit le réglage de l'app | Une photo de l'écran, ou une capture faite à l'instant où un secret est montré |
| Fuite par un journal | Le journal ne contient ni titre, ni site, ni secret ; il est chiffré | |

**Ce que KeyForge ne peut pas empêcher** : un iOS compromis au niveau système (jailbreak, logiciel
espion), un utilisateur trompé ou contraint, un secret divulgué par le site lui-même. Sans réseau, il
ne peut pas non plus savoir si un mot de passe a fuité : il le dit au lieu de l'inventer.

Sans synchronisation, perdre l'appareil, c'est perdre le coffre, sauf sauvegarde. Faites-en une, ailleurs que sur
l'appareil, et vérifiez-la (KeyForge sait la relire sans rien écrire).

## Exigences et vérification

| ID | Exigence | Où | Vérifié par |
|---|---|---|---|
| SEC-001 | Aucun secret en clair sur le disque, sauf la copie de ce que vous ouvrez ou exportez, effacée au verrouillage ou, si l'app a été tuée, à l'ouverture suivante du coffre | `keyforge-vault`, `keyforge-files` | tests qui cherchent les clairs dans les fichiers |
| SEC-002 | Chiffrement authentifié | `keyforge-crypto` | altération de chaque octet |
| SEC-003 | Clés dans le trousseau | `ios/…/Services/KeyRing.swift` | tests XCTest, trousseau simulé et simulateur |
| SEC-004 | Secure Enclave si possible | `ios/…/Services/VaultEnclave.swift` | tests XCTest ; sur un vrai appareil, à la main : étapes 3 à 6 de [`ESSAIS-APPAREIL.md`](specifications/ESSAIS-APPAREIL.md) |
| SEC-005 | Effacement mémoire | l'allocateur du pont (`keyforge-ffi`) efface toute mémoire que le cœur libère ; types `SecretString`, `SecretBytes`, `Zeroizing` | un allocateur témoin (`keyforge-memwatch`), posé sous celui de l'app dans les tests du pont : une seule zone rendue sans être à zéro les fait échouer ; voir la limite ci-dessous |
| SEC-006 | Sauvegardes protégées | `keyforge-recovery` | corruption, mauvaise phrase, troncature, fichiers piégés à la mémoire mesurée |
| SEC-007 | Imports vérifiés | `keyforge-formats`, `keyforge-recovery` | tests de propriétés, fuzzing |
| SEC-008 | Anti-rejeu | `keyforge-share` | scénarios à deux appareils |
| SEC-009 | Versions cryptographiques | chaque format commence par sa version | versions inconnues refusées |
| SEC-010 à SEC-012, SEC-014 | Biométrie, masquage, presse-papiers, verrouillage | app, `keyforge-privacy` | tests des décisions |
| SEC-013 | Journal local | `keyforge-audit` | tests |
| SEC-015 | Extension limitée | instantané de remplissage | contrat §7 |
| Rappels | Seuls des jours et des natures neutres sortent du coffre vers les notifications d'iOS | `keyforge-guard` (`reminders.rs`), `ios/…/Session/Reminders.swift` | tests du cœur et `ReminderTests` |
| Réseau | Aucun client réseau dans le cœur ni dans l'app | `scripts/verifier-hors-ligne.sh` | CI, à chaque changement |

**Limite de SEC-005** : dans l'app et l'extension, l'allocateur du cœur (`zeroizing-alloc`) met à zéro chaque
zone qu'il rend, tampons du pont et des bibliothèques compris, y compris l'ancienne quand un tampon grandit.
Restent hors de sa portée la pile et les registres, une app tuée avant d'avoir libéré, et ce que Swift garde :
dès qu'un secret est affiché ou rempli, il devient une `String` Swift, qu'iOS ne permet pas d'effacer de façon
garantie. KeyForge n'en demande une qu'au moment de l'usage, et l'oublie au verrouillage. Une exception : une saisie
commencée. Elle attend en mémoire, cachée, que vous rouvriez le coffre et autorisiez de nouveau sa lecture ;
si l'app est fermée pour de bon, elle est perdue.
Les trois clés maîtresses (coffre, identités, remplissage) passent elles aussi par Swift, du trousseau et de la
Secure Enclave jusqu'au cœur. L'app remet à zéro les copies de travail qu'elle fait elle-même, au mieux ; celles du
trousseau, de CryptoKit et du pont, et la série gardée en mémoire le temps d'ouvrir ou de renouveler, ne sont pas
effacées de façon garantie. Un iOS compromis qui lit la mémoire de l'app pendant qu'elle s'ouvre peut les y trouver.

## Cryptographie

Aucun algorithme n'est écrit dans KeyForge. Brocolis 🥦 (`brocolis-proto`) apporte Argon2id,
AES-256-GCM, X25519, Ed25519, ML-KEM-768, HKDF et le triple cliquet ; RustCrypto apporte
XChaCha20-Poly1305, SHA-2, HMAC, P-256, SSH et X.509 ; Apple apporte la Secure Enclave et CryptoKit.
KeyForge les assemble, sans rien inventer : chaque enregistrement et chaque clé enveloppée est scellé par
XChaCha20-Poly1305, nonce tiré au hasard, lié à sa base et à sa place (`seal.rs`) ; les fichiers et les
sauvegardes, bloc par bloc, par la construction STREAM (`stream.rs`) ; les clés, pour la Secure Enclave, par
une enveloppe ECIES (P-256, HKDF-SHA-256, AES-256-GCM, `VaultEnclave.swift`). Cet assemblage fait partie de
ce qu'un audit doit relire. Détails des formats :
[`specifications/architecture/CONTRAT.md`](specifications/architecture/CONTRAT.md).

**Aucun audit indépendant n'a encore eu lieu**, ni sur KeyForge ni sur Brocolis. C'est une condition de
la version finale (ACC-012), pas une formalité.
