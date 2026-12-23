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

## À faire
- [ ] 4. `keyforge-core` : écrit et poussé (750 tests dans l'espace de travail, dont 203 pour core et
      sync). Reste la relecture contradictoire.
- [ ] 5. `keyforge-ffi` : pont UniFFI, bindings Swift, `scripts/tester-pont-swift.sh`, essai du pont
      sous Linux, tâche CI « Compilation iOS et pont Swift ».
- [ ] 5 bis. `keyforge-sync` : écrite et poussée ; restent sa relecture et son branchement dans core et ffi : synchronisation par le trousseau
      iCloud, un élément par enregistrement. Le propriétaire a demandé de **garder iCloud**.
- [ ] 6. `fuzz/` : cibles des entrées hostiles, tâche CI de fuzzing court.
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

## Limites connues
- Une sauvegarde hostile dont on connaît la phrase peut consommer beaucoup de mémoire à la lecture.
- L'analyse d'un mot de passe ne rapproche pas é composé et é décomposé.
