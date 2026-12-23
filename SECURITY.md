# Sécurité de KeyForge

KeyForge garde des secrets sur un iPhone ou un iPad, sans compte KeyForge, sans serveur et sans
client réseau. Ce
document dit contre quoi il protège, comment, et ce qu'il ne peut pas promettre.

## Signaler une faille

Utilisez *Security → Report a vulnerability* sur le dépôt GitHub : le signalement reste privé.
N'ouvrez pas d'issue publique et n'envoyez pas de vrais secrets. Indiquez la version (Réglages → À
propos), les étapes et l'effet constaté. Merci de laisser le temps de publier un correctif avant
d'en parler ; votre nom est cité si vous le souhaitez.

## Ce qui est protégé

Les entrées de tous les coffres (secrets **et** titres, sites, étiquettes), les fichiers, les clés
privées, les sessions de partage, les contacts, le journal et les sauvegardes.

## Modèle de menace

| Menace | Réponse | Limite |
|---|---|---|
| iPhone perdu ou volé, verrouillé | Protection des données d'iOS ; base chiffrée ; clés maîtresses enveloppées par la Secure Enclave, libérées après Face ID, Touch ID ou le code | Quelqu'un qui connaît le code de l'appareil peut ouvrir le coffre |
| Copie des fichiers de l'app | XChaCha20-Poly1305 par enregistrement ; aucun titre ni site en clair | Le nombre d'enregistrements et leur taille arrondie se voient |
| Base modifiée, enregistrement retiré ou remplacé | Contexte authentifié, manifeste scellé, génération gardée dans le trousseau | Restaurer un appareil entier restaure aussi le trousseau |
| Coupure pendant une écriture | Transactions atomiques ; état en mémoire changé seulement après l'écriture | |
| Sauvegarde volée | Clé aléatoire protégée par votre phrase (Argon2id) ; contenu et noms illisibles | Une phrase faible se devine : KeyForge en propose une |
| Sauvegarde ou import piégé | Tailles bornées, versions inconnues refusées, lecture complète et vérifiée avant toute écriture, aperçu | |
| Message rejoué, altéré, mal adressé | Protocole Brocolis v4 : rejeu refusé, en-têtes chiffrés, identité de l'expéditeur vérifiée | L'empreinte d'un contact doit être comparée par un autre canal |
| Copie iCloud, si l'utilisateur active la synchronisation (coupée par défaut) | Trousseau iCloud, chiffré de bout en bout par Apple ; éléments scellés par KeyForge sous une clé distincte de celle du coffre | Cette clé est elle aussi dans le trousseau iCloud : qui entre dans le compte Apple et ses appareils de confiance peut lire la copie, comme pour l'app Mots de passe |
| Futur ordinateur quantique | Échange hybride X25519 **et** ML-KEM-768 | La Secure Enclave et les signatures (P-256, Ed25519) ne sont pas post-quantiques ; elles protègent l'appareil et l'instant présent, pas un message intercepté |
| Autre app sur l'appareil | Bac à sable d'iOS, groupe de trousseau privé, presse-papiers local et expirant | Une copie reste lisible tant qu'elle n'a pas expiré |
| Extension de remplissage compromise | Elle ne possède ni la clé du coffre ni celle des identités, seulement un instantané des identifiants, codes et passkeys | Cet instantané contient des mots de passe |
| Regard par-dessus l'épaule, sélecteur d'apps | Secrets masqués, écran couvert, verrouillage automatique | |
| Fuite par un journal | Le journal ne contient ni titre, ni site, ni secret ; il est chiffré | |

**Ce que KeyForge ne peut pas empêcher** : un iOS compromis au niveau système (jailbreak, logiciel
espion), un utilisateur trompé ou contraint, un secret divulgué par le site lui-même. Sans réseau, il
ne peut pas non plus savoir si un mot de passe a fuité : il le dit au lieu de l'inventer.

Sans synchronisation, perdre l'appareil, c'est perdre le coffre, sauf sauvegarde. Faites-en une, ailleurs que sur
l'appareil, et vérifiez-la (KeyForge sait la relire sans rien écrire).

## Exigences et vérification

| ID | Exigence | Où | Vérifié par |
|---|---|---|---|
| SEC-001 | Aucun secret en clair sur le disque | `keyforge-vault`, `keyforge-files` | tests qui cherchent les clairs dans les fichiers |
| SEC-002 | Chiffrement authentifié | `keyforge-crypto` | altération de chaque octet |
| SEC-003 | Clés dans le trousseau | `ios/…/Services/KeychainStore.swift` | tests XCTest sur appareil |
| SEC-004 | Secure Enclave si possible | `ios/…/Services/VaultEnclave.swift` | tests XCTest |
| SEC-005 | Effacement mémoire | types `SecretString`, `SecretBytes`, `Zeroizing` | relecture ; voir la limite ci-dessous |
| SEC-006 | Sauvegardes protégées | `keyforge-recovery` | corruption, mauvaise phrase, troncature |
| SEC-007 | Imports vérifiés | `keyforge-formats`, `keyforge-recovery` | tests de propriétés, fuzzing |
| SEC-008 | Anti-rejeu | `keyforge-share` | scénarios à deux appareils |
| SEC-009 | Versions cryptographiques | chaque format commence par sa version | versions inconnues refusées |
| SEC-010 à SEC-012, SEC-014 | Biométrie, masquage, presse-papiers, verrouillage | app, `keyforge-privacy` | tests des décisions |
| SEC-013 | Journal local | `keyforge-audit` | tests |
| SEC-015 | Extension limitée | instantané de remplissage | contrat §7 |
| Réseau | Aucun client réseau dans le cœur ni dans l'app | `scripts/verifier-hors-ligne.sh` | CI, à chaque changement |

**Limite de SEC-005** : Rust efface ses secrets. Dès qu'un secret est affiché ou rempli, il devient une
`String` Swift, qu'iOS ne permet pas d'effacer de façon garantie. KeyForge n'en demande une qu'au
moment de l'usage, et l'oublie au verrouillage.

## Cryptographie

Aucun algorithme n'est écrit dans KeyForge. Brocolis 🥦 (`brocolis-proto`) apporte Argon2id,
AES-256-GCM, X25519, Ed25519, ML-KEM-768, HKDF et le triple cliquet ; RustCrypto apporte
XChaCha20-Poly1305, SHA-2, P-256, SSH et X.509 ; Apple apporte la Secure Enclave. Détails des formats :
[`specifications/architecture/CONTRAT.md`](specifications/architecture/CONTRAT.md).

**Aucun audit indépendant n'a encore eu lieu**, ni sur KeyForge ni sur Brocolis. C'est une condition de
la version finale (ACC-012), pas une formalité.
