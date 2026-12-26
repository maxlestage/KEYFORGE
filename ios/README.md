# KeyForge pour iOS

**Forgez des clés incassables.** KeyForge génère des mots de passe, des phrases de passe et des
codes PIN, les range dans un coffre chiffré sur l'appareil, les partage **chiffrés en
post-quantique** (protocole Brocolis 🥦 v4 : X25519 + ML-KEM-768) et vérifie la robustesse de vos
mots de passe, sans jamais rien envoyer sur le réseau par elle-même.

Application SwiftUI pour iPhone et iPad, iOS 17 ou plus récent. Tout le métier (coffre, générateur,
codes, sauvegarde, partage, synchronisation) est dans le cœur Rust de `crates/`, relié par
`KeyForgeCore.xcframework` et l'API Swift produite (`Core/Generated/keyforge_ffi.swift`).
`specifications/architecture/CONTRAT.md` fait foi.

## Fonctionnalités

Le plan des écrans est `specifications/interface/ECRANS.md`. Sur iPhone, cinq onglets ; sur iPad, une barre
latérale où les outils sont dépliés. Changer d'écran garde celui qu'on quitte : recherche, saisie, page ouverte.

| Où | Ce qu'on y fait |
|---|---|
| **Démarrage** | L'écran de lancement d'iOS montre le logo sur le fond d'encre (`UILaunchScreen` : `LaunchBackground`, `LaunchLogo`) ; `BootView` le reprend au même endroit, l'allume et annonce ce que l'app vient de vérifier : hasard, liste de mots, coffre, emplacement des clés. Environ une seconde, abrégé d'un toucher, réduit à un fondu avec « Réduire les animations ». |
| **Accueil** | Score de sécurité et première chose à corriger, état de la sauvegarde, échéances, Brocolis (identité, messages à ranger, contacts à vérifier), iCloud, activité récente. Un constat, une échéance ou une ligne du journal ouvre l'élément qu'il cite. Coffre fermé, rien de son contenu n'est dit, pas même un nombre. |
| **Coffre** | Identifiants, cartes, notes, codes, codes de secours, secrets d'API, clés SSH, certificats, passkeys et documents, dans un ou plusieurs coffres. Recherche, filtres, favoris, archives, corbeille de trente jours, actions en lot, liste des codes en direct, éditeur pour chaque type, historique et comparaison des versions. Un secret reste masqué, se masque de nouveau après le délai choisi, et ne se montre ni ne se copie sans ce que la politique de confidentialité exige. |
| **Générer** | Neuf modes (mot de passe, phrase, PIN, Charabia, clé d'API, jeton, codes de secours, UUID, modèle), chacun réglé par ses curseurs, six profils, historique de séance, et l'**analyse** d'un mot de passe tapé. Tirage, entropie et analyse : `keyforge-generator`. Copie, enregistrement même coffre fermé, envoi chiffré. |
| **Outils → Identités** | Clés SSH, de signature et Brocolis, certificats : créer, importer, donner une échéance, signer, vérifier, renouveler, révoquer, prévenir ses contacts ; historique de chacune ; passkeys en lecture. La clé de signature d'un contact se garde après comparaison de l'empreinte. |
| **Outils → Partage** | Contacts et comparaison d'empreintes, envoyer un texte, une entrée ou un fichier chiffrés pour un seul destinataire (`[[BROCOLIS:v4:…]]`), recevoir, conversations. Un message ne s'ouvre qu'une fois : il entre aussitôt dans le coffre. |
| **Outils → Développeur** | Projets, environnements, comparaison, import et export `.env`, secrets à renouveler. |
| **Outils → Récupération** | Sauvegarder (complète, choisie, archive), vérifier, restaurer avec aperçu, fichiers joints abîmés, import d'autres gestionnaires, export en clair. |
| **Outils → Journal** | Ce qui s'est passé dans le coffre, filtré et effaçable. |
| **Réglages** | **Confidentialité** (trois niveaux, délais, masquage, authentification par action, verrouillage biométrique), **Protections** (où sont les clés, algorithmes, vérification, renouvellement), **iCloud**, **remplissage automatique**, **rappels** d'échéance (notifications locales, coupées par défaut), apparence, effacement du coffre, à propos et licences. |
| **Remplissage automatique** | L'extension *KeyForgeAutoFill* fait de KeyForge un fournisseur d'identifiants d'iOS. Dans Safari et les apps, la barre au-dessus du clavier propose les identifiants du coffre pour le site ; toucher l'un d'eux demande Face ID / Touch ID / le code, puis remplit identifiant et mot de passe. Sinon, une liste (le site en tête, recherche dans tout le coffre). Sur iOS 18 et plus récent, *Remplir → Mots de passe* dans n'importe quel champ insère un secret forgé par le même moteur que l'app et réglé sur place, ou, après authentification et confirmation, un identifiant, un mot de passe ou un code du coffre. À activer dans *Réglages → Général → Remplissage automatique et mots de passe* (raccourci dans les réglages de KeyForge). |
| **Vers Mots de passe** | Sur iOS 26 et plus récent, *Réglages → Remplissage automatique → Transférer vers l'app Mots de passe* copie les identifiants qui ont un mot de passe (titre, identifiant, mot de passe, site) dans l'app Mots de passe d'Apple ou un autre gestionnaire, par l'échange d'identifiants d'iOS (format CXF de la FIDO Alliance), après Face ID. |
| **Codes de validation** | Chaque entrée peut porter un **code de validation (2FA)** : KeyForge calcule le code TOTP (RFC 6238 : SHA-1, SHA-256 ou SHA-512, 6 à 8 chiffres, période de 5 à 300 s) sur l'appareil. Ajout par le scanner de QR code, une clé secrète collée ou un lien `otpauth://` ; la fiche affiche le code du moment et son compte à rebours. KeyForge déclare le schéma `otpauth` : il peut être choisi dans *Réglages → Général → Remplissage automatique et mots de passe → Configurer les codes dans*, et les liens et QR codes de configuration s'y ouvrent alors. Sur iOS 18 et plus récent, l'extension propose le code au-dessus du clavier dans les champs de code de validation, après Face ID ; iOS ne reçoit que le site et un libellé, jamais le secret. |
| **Enregistrer** | Sur iOS 26.2 et plus récent, après une inscription ou un changement de mot de passe dans Safari ou une app, iOS propose d'enregistrer l'identifiant **dans KeyForge** (capacité `SupportsSavePasswordCredentials`, `ASSavePasswordRequest`). Le cœur décide (`AutofillReader.savePlan`) : même site et même identifiant, le mot de passe est mis à jour ; sinon une nouvelle entrée ; déjà à jour, rien. Avec la clé du coffre dans la Secure Enclave, l'extension affiche une confirmation après Face ID ; avec le verrouillage biométrique coupé, un nouvel identifiant est enregistré sans rien afficher, et un remplacement n'a lieu sans écran que si vous l'avez vous-même demandé à iOS. Rien ne s'enregistre avant la première ouverture de l'app. |
| **Synchronisation** | *Réglages → iCloud* : coffres, entrées, corbeille, projets et réglages partagés passent par le **trousseau iCloud**, chiffré de bout en bout par Apple, chaque élément scellé par KeyForge. Activée sur un appareil, elle l'est sur tous ; coupée, chacun garde son coffre. Identités, fichiers joints, historique et journal ne partent pas. |

Niveaux de robustesse selon l'entropie : moins de 28 bits *Très faible*, moins de 36 *Faible*,
moins de 60 *Correcte*, moins de 128 *Forte*, 128 et plus *Excellente*.

Avant tout coffre, l'app propose de commencer, de restaurer une sauvegarde ou de reprendre depuis
iCloud. Un coffre de KeyForge 1 est repris sous une seule authentification, avec un compte rendu. Un
coffre qui ne s'ouvre pas a son écran, dit pourquoi, et n'est jamais remplacé en silence
(`Views/VaultGate.swift`, règles dans `Session/Startup.swift`).

Une présentation animée en trois écrans (Forgez, Protégez, Vérifiez) accueille le premier lancement.
L'interface est animée en 2D uniquement (ressorts, effets de symboles SF, `phaseAnimator`,
`keyframeAnimator`, `matchedGeometryEffect`, étincelles dessinées dans un `Canvas`) et s'apaise quand
*Réduire les animations* est activé. Dynamic Type et VoiceOver sont pris en charge.

## Prérequis

- Xcode 16 ou plus récent (le projet utilise les dossiers synchronisés d'Xcode 16 : un fichier
  ajouté dans `KeyForge/` ou `KeyForgeTests/` fait automatiquement partie de la cible) ;
- iOS 17.0 minimum (insertion d'un secret forgé : iOS 18 ; transfert vers Mots de passe : iOS 26).

Pour un appareil réel, activez dans *Signing & Capabilities*, pour la cible **KeyForge** comme
pour **KeyForgeAutoFill** : *AutoFill Credential Provider* et *Keychain Sharing* (groupe
`com.maxlestage.KeyForge.shared`). Les fichiers `KeyForge.entitlements` et
`KeyForgeAutoFill.entitlements` les déclarent déjà ; la CI compile sans signature.

## Lancer l'application

```sh
scripts/build-ios.sh
open ios/KeyForge.xcodeproj
```

Le cœur Rust d'abord, et après chaque changement de `crates/` (il faut `rustup`) : sans
`ios/Frameworks/KeyForgeCore.xcframework`, qui n'est pas dans le dépôt, Xcode ne compile rien.

Choisissez le schéma **KeyForge** et un simulateur, puis ⌘R. Pour un appareil réel, sélectionnez
votre équipe dans *Signing & Capabilities* (aucune équipe n'est enregistrée dans le projet).

En ligne de commande :

```sh
scripts/build-ios.sh simulator
cd ios
xcodebuild -project KeyForge.xcodeproj -scheme KeyForge \
  -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO build
```

## Architecture

```text
ios/
├── KeyForge.xcodeproj           projet Xcode 16 (dossiers synchronisés) et schéma partagé
├── KeyForge/
│   ├── KeyForgeApp.swift        point d'entrée, injection des modèles
│   ├── Core/                    l'API du cœur : produite (Generated/), et ses types secrets (CoreTypes)
│   ├── Services/                trousseau, clés et Secure Enclave, Face ID, trousseau iCloud, dossier du
│   │                            coffre, échange avec l'extension, notifications, presse-papiers, retours haptiques
│   ├── AutoFill/                ce que fait l'extension : instantané, dépôts, passkeys
│   ├── Session/                 VaultStore (@Observable, pour les vues), VaultKeeper (cœur, clés, iCloud),
│   │                            Startup (règles du démarrage), Reminders (ce qu'un rappel dit, et quand), reprise
│   │                            de KeyForge 1
│   ├── Stores/                  AppSettings, GeneratorModel, AppNavigation (@Observable), et ce que les écrans
│   │                            décident sans dessiner : saisie d'une entrée, lignes d'une fiche, libellés
│   ├── Theme/                   palette « forge », dégradés, cartes, apparitions
│   ├── Views/                   écrans ; VaultGate ouvre le coffre, le crée ou explique la panne pour tous
│   │   │                        ceux qui en ont besoin, SceneGuard masque la fenêtre entière
│   │   ├── Shell/               onglets de l'iPhone, barre latérale de l'iPad, page Outils
│   │   ├── Home/                accueil, et la pile dont les pages s'ouvrent entre elles (ControlStack)
│   │   ├── Vault/               liste, fiche, éditeurs, codes, documents, historique, gestion des coffres
│   │   ├── Generator/           modes, profils et réglages du générateur
│   │   ├── Identities/          clés SSH, de signature, Brocolis, certificats, passkeys ; signer et vérifier
│   │   ├── Sharing/             contacts, empreintes, envoyer, recevoir, conversations
│   │   ├── Developer/           projets, environnements, secrets, comparaison, fichiers .env, renouvellement
│   │   ├── Recovery/            sauvegarder, vérifier, restaurer, importer, exporter en clair
│   │   ├── Guard/               sécurité, liste locale de fuites, journal
│   │   ├── Privacy/             confidentialité, protections et entretien du coffre
│   │   ├── Settings/            réglages, iCloud, remplissage automatique, rappels, licences
│   │   └── Components/          logo, boutons, cartes, lignes, champs secrets, fond, toasts
│   ├── Resources/               licences.json, écrit par scripts/generer-licences.sh
│   ├── Assets.xcassets          icône 1024 × 1024 et couleur d'accent
│   └── PrivacyInfo.xcprivacy    manifeste de confidentialité
├── KeyForgeAutoFill/            extension de remplissage automatique (ASCredentialProviderViewController) :
│                                mots de passe, codes, passkeys, enregistrement, secret forgé. Le contrôleur
│                                et les vues ; sa logique est dans KeyForge/AutoFill, testée avec l'app
├── KeyForge.entitlements        remplissage automatique, trousseau partagé (app)
├── KeyForgeAutoFill.entitlements remplissage automatique, trousseau partagé (extension)
├── KeyForgeAutoFill-Info.plist  point d'extension et capacités du fournisseur d'identifiants
├── KeyForgeTests/               tests XCTest, et les captures des écrans (ScreenshotTests)
├── KeyForgeUITests/             quelques parcours touchés dans la vraie app, et l'audit d'accessibilité
└── Design/icon.svg              source de l'icône
```

## Modèle de sécurité

- **Coffre** : une base chiffrée enregistrement par enregistrement (`keyforge.redb`, XChaCha20-Poly1305),
  dans `Application Support/KeyForge`, exclue des sauvegardes d'iOS, protection `complete`.
- **Clés** : trois clés de 256 bits dans le trousseau, `WhenUnlockedThisDeviceOnly`, jamais
  synchronisées. Avec le verrouillage biométrique (actif par défaut), elles sont enveloppées pour une
  clé P-256 née dans la **Secure Enclave** et utilisable seulement après Face ID, Touch ID ou le code.
  Sans code sur l'appareil, elles restent dans le trousseau. Supprimer l'app supprime le coffre :
  gardez une sauvegarde.
- **Mémoire** : les listes n'ont pas de secret ; une entrée entière n'est lue que pour être montrée. Le
  cœur se ferme en arrière-plan et efface la mémoire qu'il libère.
- **Remplissage automatique** : iOS ne connaît que le site et le nom d'utilisateur de chaque
  entrée (pour la barre QuickType) ; le mot de passe ne sort du coffre qu'après Face ID /
  Touch ID / le code, à chaque remplissage, même si le verrouillage biométrique de l'app est
  désactivé.
- **L'extension ne voit pas le coffre** : elle lit un instantané scellé (titres, sites, noms, mots de
  passe, codes, passkeys) et n'écrit que des dépôts, que l'app verse dans le coffre à l'ouverture
  suivante. Un secret ne va qu'à son site ; le donner ailleurs demande une confirmation.
- **Passkeys** (iOS 17) : créées et gardées dans KeyForge. Le site ne reçoit une passkey qu'une fois
  son dépôt rangé dans le trousseau et relu.
- **Transfert vers Mots de passe** : seulement à votre demande, après Face ID, par la feuille
  système d'iOS ; ensuite, les identifiants transférés suivent les règles du trousseau iCloud.
- **Verrouillage** : Face ID, Touch ID ou le code de l'appareil à chaque ouverture ; par inactivité, en
  arrière-plan et au bout de quatre heures, selon la politique de confidentialité gardée dans le coffre.
- **Rappels** : des notifications locales, sans serveur ni capacité à déclarer. Un jour et une phrase neutre, rien
  d'autre ; refaites en entier à l'ouverture et après chaque changement, retirées avec le réglage ou le coffre.
- **Presse-papiers** : copies `localOnly`, avec une date d'expiration.
- **Écran** : une fenêtre opaque couvre tout, feuilles comprises, dans le sélecteur d'apps et pendant une
  capture ou une recopie d'écran.
- **Confidentialité** : aucun code réseau, aucun compte, aucun traceur.

## Synchronisation, sauvegarde, partage

Ces règles sont dans le cœur, et décrites dans `specifications/architecture/CONTRAT.md` : § 6 pour le
fichier `.keyforge`, § 9 pour le partage et la reprise de KeyForge 1, § 11 pour le trousseau iCloud,
§ 12 pour les clés et la session de l'app. `specifications/brocolis/CONTRAT.md` décrit la compatibilité
avec [Brocolis 🥦](https://github.com/maxlestage/brocolis). Les sauvegardes texte de KeyForge 1
(`[[BROCOLIS-CLE:…]]` suivi de `[[BROCOLIS:v4:…]]` ou `[[BROCOLIS:v1:…]]`) se restaurent toujours, dans
*Outils → Récupération → Restaurer* : fichier choisi ou texte collé.

## Tests

Dans Xcode : ⌘U. `ScreenshotTests` dessine chaque écran et chaque état de panne, en clair et en sombre,
les principaux en très grand texte et sur iPad, sur un vrai coffre d'exemple (`SampleVault`) ; la CI publie
les images.

Le schéma **KeyForgeUITests** touche l'app comme quelqu'un : premier lancement, identifiant ajouté et retrouvé,
verrouillage, relance, secret forgé et rangé, puis chaque écran relu par l'audit d'accessibilité d'Apple. Chaque
test a son coffre vide, par un argument de lancement qui ne se compile qu'en Debug (`InterfaceTest`, dans
`KeyForgeApp.swift`). Il faut un simulateur, et une app signée pour lui : pas de `CODE_SIGNING_ALLOWED=NO`.

Sans Mac, `scripts/tester-session-swift.sh` compile `Session/`, `Stores/`, `AutoFill/` et leurs services
sous Linux et lance les mêmes tests XCTest contre le vrai cœur, avec un trousseau simulé.

Les règles que l'ancien code Swift testait ici le sont maintenant en Rust :

| Règle | Où |
|---|---|
| Générateur, liste de mots, entropie, niveaux, analyse, temps de craquage | `crates/keyforge-generator/src/*.rs`, dont `memes_resultats_que_keyforge_1` |
| Codes TOTP, HOTP, base32, liens `otpauth://` (vecteurs des RFC) | `crates/keyforge-auth/src/{code,base32,uri}.rs` |
| Formats Brocolis, ML-KEM-768, Argon2id (vecteurs officiels) | `scripts/verifier-vecteurs.sh`, `crates/keyforge-crypto`, `crates/keyforge-share` |
| Coffres, sauvegardes et identité écrits par KeyForge 1 | `crates/keyforge-formats/tests/legacy.rs`, `crates/keyforge-core/src/migration/tests.rs` |
| Correspondance des sites, enregistrement depuis Safari, suggestions d'iOS | `crates/keyforge-core/src/autofill/{host,tests}.rs` |
| Fusion entre appareils, suppressions | `crates/keyforge-sync`, `crates/keyforge-core/src/tests/sync*.rs` |

Le code Swift de KeyForge 1 qui a écrit `vectors/legacy` est gardé dans `scripts/legacy-vectors/keyforge-1`.

## TestFlight

[`.github/workflows/testflight.yml`](../.github/workflows/testflight.yml) archive, signe et
envoie l'app et son extension sur TestFlight, à la demande (*Actions → TestFlight → Run
workflow*, avec une version et un commit facultatifs). Le numéro de build augmente à chaque envoi.

Il refuse un commit qui n'est pas dans `master`, ou dont une tâche de `core.yml` ou les tests de `ios.yml` ne
sont pas verts (`scripts/verifier-ci.sh <commit>` le dit d'avance). Un commit qui ne touche ni au code ni au
projet n'a pas d'exécution : lancez les deux workflows à la main dessus. Avant l'envoi,
`scripts/valider-archive.sh` relit l'archive. Après, une release GitHub garde les empreintes du build
([`SECURITY.md`](../SECURITY.md#vérifier-une-version)).

Une fois pour toutes :

1. Dans App Store Connect, créez l'app (*Apps → +*), identifiant de bundle
   `com.maxlestage.KeyForge`.
2. *Utilisateurs et accès → Intégrations → API App Store Connect → Clés d'équipe → +* :
   rôle **Admin** (nécessaire pour que Xcode crée certificats et profils). Notez le
   **Key ID**, l'**Issuer ID** (en haut de la page) et téléchargez le fichier
   `AuthKey_XXXXXXXXXX.p8` (téléchargeable une seule fois).
3. Votre **Team ID** : developer.apple.com → *Account → Membership details*.
4. Dans GitHub, *Settings → Secrets and variables → Actions → New repository secret* :
   `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_KEY_P8` (tout le texte du fichier `.p8`, lignes
   `BEGIN`/`END` comprises) et `APPLE_TEAM_ID`.

La signature est automatique : Xcode enregistre les identifiants
`com.maxlestage.KeyForge` et `com.maxlestage.KeyForge.AutoFill` et active les capacités
des entitlements (remplissage automatique, partage de trousseau).

## Intégration continue

[`.github/workflows/ios.yml`](../.github/workflows/ios.yml) compile le cœur Rust, puis l'application
pour le simulateur, et lance les tests sur un iPhone simulé (machine `xcode-27`, le Xcode le plus récent
installé) à chaque push qui touche `ios/` ou `crates/`. Les captures des écrans sont publiées ; en cas
d'échec, le `.xcresult` aussi. Les tests d'interface suivent, dans une tâche à part.
[`core.yml`](../.github/workflows/core.yml) lance sous Linux les tests qui n'ont pas besoin d'Apple.
[`dependances.yml`](../.github/workflows/dependances.yml) relit chaque semaine les
dépendances du cœur et du site. Le compilateur Rust est celui de `rust-toolchain.toml`, partout.
