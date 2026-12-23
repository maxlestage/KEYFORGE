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
- [x] 6. `fuzz/` : douze cibles, sans plantage.

814 tests passent dans l'espace de travail le 23 décembre.

## À faire
- [ ] 6 bis. CI : tâches « fuzz » et « iOS » de `core.yml`, liaison du cœur dans Xcode. Prêtes, à pousser.
- [ ] 7. App iOS sur le cœur Rust : xcframework dans Xcode, migration sans perte, extension sur
      l'instantané, passkeys, synchronisation iCloud gardée (`architecture/CONTRAT.md` § 11).
- [ ] 8. Écrans des 12 modules, tableau de bord, navigation iPhone et iPad, clair et sombre,
      accessibilité, tests d'interface.
- [ ] 9. Retrait de la cryptographie Swift en double.
- [ ] 10. Documentation, `APP_STORE.md`, textes du site ; CI entièrement verte ; build TestFlight.

## Revient au propriétaire
- Essais sur un vrai iPhone et un vrai iPad (Secure Enclave, Face ID, remplissage automatique).
- Audit de sécurité externe.
- Licence de Brocolis, réponses de conformité à l'export, publication sur l'App Store.

## À décider
- Une horloge avancée d'un mois vide la corbeille à l'ouverture, même pour une entrée jetée la veille.
- Une identité peut être effacée si la seule entrée qui y renvoie est à la corbeille.

## Limites connues
- Une sauvegarde hostile dont on connaît la phrase peut consommer beaucoup de mémoire à la lecture.
- L'analyse d'un mot de passe ne rapproche pas é composé et é décomposé.
