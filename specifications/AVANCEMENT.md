# KeyForge Next-Gen : avancement

Les étapes, dans l'ordre. Une étape est cochée quand elle est terminée, testée et poussée. Le
contrat technique est dans `architecture/CONTRAT.md`.

La page publique « Feuille de route » du site (`site/src/server/roadmap.rs`) suit ce fichier : quand
une étape change d'état **pour l'utilisateur** (build TestFlight compris), y changer l'état aussi.

## Fait
- [x] 1. Contrat, modèle de menaces (`SECURITY.md`), espace de travail Cargo, politique hors ligne.
- [x] 2. `keyforge-domain`, `keyforge-crypto`, compatibilité Brocolis (`brocolis/CONTRAT.md`).
- [x] 3. Modules : storage, vault, generator, auth, identity, formats, guard, audit, privacy, files,
      recovery, developer, share. Vérifiés par tests, par vecteurs du vrai code Swift de KeyForge 1
      et par relecture contradictoire.
- [x] 4. `keyforge-core` : session ouverte, reprise de KeyForge 1, restauration, remplissage automatique,
      tableau de bord, journal. Relu en adversaire.
- [x] 5. `keyforge-ffi` : pont UniFFI, bindings Swift, essais Swift contre la vraie bibliothèque sous Linux.
- [x] 5 bis. `keyforge-sync` et son branchement dans core et ffi. Le propriétaire a demandé de **garder
      iCloud**. Rien n'a encore tourné sur un vrai trousseau iCloud.
- [x] 6. `fuzz/` : quatorze cibles, sans plantage.
- [x] 6 ter. Limites levées : mémoire bornée et mesurée à la lecture d'une sauvegarde piégée ; message reçu
      gardé jusqu'à son rangement ; sources illisibles de KeyForge 1 nommées par une valeur ; opérations
      longues suivies et annulables ; identité protégée par la corbeille ; accents composés ou non ;
      restes d'une sauvegarde interrompue ; vecteurs figés avec chaque type d'enregistrement.

- [x] 6 bis. CI : fuzzing, pont Swift et logique de l'app contre le vrai cœur sous Linux ; cœur lié dans Xcode.
- [x] 9. Cryptographie Swift en double retirée : il ne reste de CryptoKit que l'enveloppe des clés par la
      Secure Enclave (`Services/VaultEnclave.swift`).
- [x] 7 bis. Filets : coffres mis de côté (les voir, y revenir, les effacer) ; sauvegarde proposée avant
      « Remplacer » ; avancement et arrêt des opérations longues ; identifiants repris depuis l'instantané resté
      dans le trousseau (app réinstallée, coffre abîmé, base plus ancienne) ; favoris en tête dans l'extension.
      Relus en adversaire ; 270 tests de l'app sous Linux, app tuée après chaque geste.
- [x] 7. App iOS sur le cœur Rust : reprise de KeyForge 1, clés, iCloud, extension avec passkeys. Relue ; CI iOS
      entièrement verte sur Xcode 27 (iOS 27.2) au commit 05dc03f. Sur un vrai
      iPhone, le build 115 a repris le coffre de KeyForge 1 en entier (constaté par le propriétaire).
- [x] 8. Écrans des 12 modules, tableau de bord, navigation iPhone et iPad, clair et sombre, accessibilité.
      Relus, et regardés en captures : iPhone, très grand texte, vrai simulateur d'iPad.
- [x] 10. Build TestFlight 116 (version 2.0, commit 0287394) reçu par App Store Connect le 24 décembre : un
      curseur pour chaque mode du générateur, textes entiers sur iPad. Il suit le build 115 (version 1.0). Site,
      feuille de route et documentation à jour pour KeyForge 2.
- [x] 11. Build TestFlight 117 (version 2.0, commit f1cc317) envoyé le 24 décembre. Après les premiers essais du
      propriétaire : un réglage partout où un secret se forge, un texte du coffre à insérer dans n'importe quel
      champ, des phrases exactes, et tous les écrans de l'iPhone relus à la plus grande taille de texte ordinaire.
- [x] 12. Build TestFlight 118 (version 2.0, commit 576d087) envoyé le 27 décembre. Le cahier des charges repris
      point par point, iCloud gardé : échéances et rappels, profils et modèles, dossiers et étiquettes, projets
      exportés chiffrés, clé de signature d'un contact, claviers tiers refusés, remplissage automatique couvert
      pendant une capture. Relu en adversaire, et regardé en captures sur iPhone et sur iPad. Premier build livré
      avec ses empreintes attestées, dans les versions publiées sur GitHub.
- [x] 13. Build TestFlight 119 (version 2.0, commit ff515f4) envoyé le 27 décembre. L'app se pilote maintenant
      d'un bout à l'autre sur le simulateur : premier lancement, forger et ranger, verrouiller et rouvrir, et
      l'audit d'accessibilité d'Apple sur les cinq onglets, les cinq outils et une fiche. Il a fait corriger ce
      que VoiceOver dit d'une valeur du coffre. Noms de champ entiers à la plus grande taille de texte.
- [x] 14. Build TestFlight 120 (version 2.0, commit db7f7cb) envoyé le 27 décembre. Une adresse, une clé ou un
      mot de passe trop long pour sa ligne passe à la suivante sans tiret de coupure, qu'on aurait pu recopier.
- [x] 15. Build TestFlight 121 (version 2.0, commit 7c38be4) envoyé le 27 décembre. Les écrans de l'extension de
      remplissage sont capturés et relus comme ceux de l'app. Une adresse n'y prend plus de tiret, le type de
      secret à forger se lit en entier, et le site et le compte sont complets avant d'enregistrer.

Au commit 7c38be4 : 944 tests passent dans l'espace de travail, plus 83 de compatibilité avec Brocolis, et 368
sont lancés dans l'app sur le simulateur, dont deux sautés et aucun en échec. Les 4 tests d'interface passent au
commit db7f7cb ; ils sont en cours à celui-ci.

## À faire
Rien d'autre que ce qui revient au propriétaire.

## Revient au propriétaire
- Suite des essais sur un vrai iPhone (Face ID, remplissage automatique, passkeys, iCloud) et sur un vrai iPad :
  étapes et tableau des résultats dans `ESSAIS-APPAREIL.md`.
- Protéger `master` par une règle de GitHub (*Settings → Rules*) : TestFlight refuse déjà un commit sans
  vérifications vertes, mais rien n'empêche encore d'y pousser.
- Audit de sécurité externe.
- Licence de Brocolis, réponses de conformité à l'export, publication sur l'App Store.

## Limites connues
- Une sauvegarde piégée dont on connaît la phrase fait encore prendre 515 Mio au processus, 950 avec l'aperçu
  de sa restauration (mesuré) : un iPhone de 3 Go peut fermer l'app. Rien n'est alors écrit.
- Une archive ne peut pas dépasser 512 Mio d'enregistrements en mémoire : 50 000 entrées et six versions
  passées de chacune environ. Au-delà, elle est refusée à l'écriture, et le message propose la
  sauvegarde complète, sans l'historique, qui passe.
- Un message en attente n'entre pas dans une sauvegarde ; le rapport en donne le nombre.
- La reprise depuis l'instantané ne rend ni notes, ni dossiers, ni champs libres, ni archives.
- Une version passée d'une entrée peut renvoyer à une identité effacée depuis.
