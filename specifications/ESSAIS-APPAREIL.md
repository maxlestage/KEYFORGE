# Essais sur un vrai appareil

Ce qu'aucun simulateur ne prouve : Face ID, la Secure Enclave, le trousseau iCloud, le clavier de Safari.
À faire par le propriétaire, sur un iPhone puis sur un iPad (ACC-014). Les étapes sont indépendantes, sauf
indication ; dans l'ordre, compter une petite heure, plus l'attente d'iCloud.

**Avant de commencer.** Dans l'app : *Outils → Récupération → Sauvegarder maintenant*, et ranger le fichier
et sa phrase ailleurs que sur l'appareil. Essayer avec des identifiants inventés. Relever la version dans
*Réglages → À propos → Version* : `2.0 (120)`, par exemple.

**Après chaque étape**, une ligne dans le tableau du bas : réussi, ou ce qui s'est passé à la place. Une étape
qui échoue vaut une capture d'écran ; aucun vrai secret dessus.

## Ouvrir et fermer

1. **Premier lancement** (ACC-002). Installer sur un appareil sans KeyForge, ouvrir, toucher *Commencer*.
   → Un coffre vide, sans compte ni adresse demandés.
2. **Face ID** (SEC-010). Fermer avec le cadenas, puis *Déverrouiller avec Face ID*.
   → Une seule demande, puis le coffre.
3. **Clés dans la puce** (SEC-003, SEC-004). *Réglages → Protections*, coffre ouvert.
   → Sous « Clés du coffre » : « Gardées par la Secure Enclave ».
4. **Le code à la place du visage** (SEC-010). Cacher la caméra, laisser Face ID échouer, saisir le code de
   l'appareil. → Le coffre s'ouvre. Recommencer en annulant : il reste fermé, sans message de panne.
5. **Redémarrage** (SEC-004). Éteindre l'appareil, le rallumer, ouvrir KeyForge.
   → Face ID ou le code, puis le coffre entier : la puce a rendu les clés.
6. **Un autre visage** (SEC-004, SEC-010). *Réglages d'iOS → Face ID et code → Configurer une autre
   apparence*, puis ouvrir KeyForge. → Le coffre s'ouvre toujours, avec Face ID ou le code. Ses clés sont liées
   à l'accord du propriétaire, pas à un visage précis. Ne pas désactiver le code de l'appareil.
7. **Verrouillage seul** (SEC-014). Coffre ouvert, quitter l'app plus d'une minute, revenir.
   → Il est fermé. Le refaire en revenant après dix secondes : il est resté ouvert.
8. **Rien dans le sélecteur d'apps** (SEC-011). Montrer un mot de passe, ouvrir le sélecteur d'apps.
   → Une page opaque, aucun secret. Lancer un enregistrement d'écran : même chose dans l'app.
9. **Presse-papiers** (SEC-012). Copier un mot de passe, attendre plus de trente secondes, coller dans Notes.
   → Plus rien à coller. Un autre appareil du même compte n'a jamais pu le coller.

## Remplir

10. **Activer** (ACC-007). *Réglages → Remplissage automatique → Activer le remplissage automatique*, et choisir
    KeyForge dans les réglages d'iOS. → De retour dans l'app : « KeyForge remplit vos mots de passe ».
11. **Mot de passe dans Safari** (ACC-007, SEC-015). Enregistrer un identifiant avec l'adresse d'un vrai site,
    ouvrir sa page de connexion. → Il est proposé au-dessus du clavier ; Face ID, puis les deux champs remplis.
12. **Code de validation** (ACC-007 ; iOS 18). Ajouter à cette entrée un code, par le QR code du site.
    → Dans le champ du code, KeyForge le propose, et le site l'accepte.
13. **Passkey** (ACC-007). Sur `webauthn.io`, créer une passkey dans KeyForge, puis se reconnecter avec elle.
    → Les deux réussissent. La passkey est dans *Outils → Identités → Passkeys* à l'ouverture suivante.
14. **Dans une app** (ACC-007). Même essai que le 11, dans une app installée. → Proposé, ou retrouvé dans la liste.

## Garder et retrouver

15. **Mode avion** (ACC-001). Couper tout réseau, relancer l'app : créer une entrée, forger un secret, sauvegarder,
    vérifier la sauvegarde. → Tout marche, sans message de connexion.
16. **Restaurer ailleurs** (ACC-005, SEC-006). Sauvegarde complète d'un coffre avec au moins un document, envoyée à
    un second appareil par AirDrop. Là : *Restaurer une sauvegarde*, la phrase, l'aperçu, *Restaurer*.
    → Le même nombre d'entrées, et le document s'ouvre. Avec une mauvaise phrase : refus, et rien ne change.
17. **iCloud, deux appareils** (iCloud). Même compte Apple, « Mots de passe et trousseau » activé dans les réglages
    iCloud. Sur le premier : *Réglages → iCloud → Synchroniser avec iCloud*. Sur le second, neuf : *Reprendre
    depuis iCloud*. → En quelques minutes, le même coffre. Modifier une entrée d'un côté, une autre de l'autre :
    les deux changements se retrouvent partout.
18. **iCloud, couper** (iCloud ; après le 17). Couper la synchronisation sur un appareil.
    → Chacun garde son coffre entier, et un nouveau changement ne passe plus.
19. **KeyForge 1** (ACC-010). Sur un appareil qui a encore le coffre de KeyForge 1, installer cette version par-dessus,
    ouvrir. → Une demande d'authentification, un compte rendu, et toutes les entrées.

20. **Rappels**. *Réglages → Rappeler les échéances*, accepter la demande d'iOS. Donner à une entrée une échéance
    dans sept jours, fermer le coffre, verrouiller l'appareil avant 9 h, attendre. → À 9 h, « Une échéance tombe
    dans une semaine. », sans titre ni nom ; un toucher ouvre l'Accueil. Refuser ensuite les notifications dans les
    réglages d'iOS : la page de KeyForge le dit, et y mène.

## Sur iPad

21. **Les écrans** (ACC-014). En paysage, en portrait, puis à côté d'une autre app. Ouvrir chaque ligne de la barre
    latérale. → Rien de coupé ; la barre se replie quand la place manque, sans perdre une saisie en cours.
22. **Les gestes** (ACC-014). Refaire sur l'iPad les étapes 2, 5, 11 et 16.

## Résultats

Une ligne par essai et par appareil. « Non noté » vaut mieux qu'un souvenir.

| Date | Étape | Appareil | iOS | Version (build) | Résultat |
|---|---|---|---|---|---|
| 24 décembre 2026 | 19 | iPhone, modèle non noté | non noté | 1.0 (115) | Réussi : le coffre de KeyForge 1 repris en entier |
