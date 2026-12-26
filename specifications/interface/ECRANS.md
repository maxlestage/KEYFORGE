# Écrans de KeyForge 2

Le plan de l'interface. Les règles communes (clair et sombre, accessibilité, iPad) sont dans
`../architecture/CONTRAT.md` § 12. Un écran n'existe que s'il fait quelque chose : ni page vide, ni
bouton sans effet, ni « bientôt ».

## Navigation

iPhone : cinq onglets. iPad : la même liste en barre latérale, avec les outils dépliés.

| Onglet | Contenu |
|---|---|
| **Accueil** | le tableau de bord (Contrôle) |
| **Coffre** | coffres, entrées, documents |
| **Générer** | générateur et analyse |
| **Outils** | Identités, Partage, Développeur, Récupération, Journal |
| **Réglages** | Sécurité et confidentialité, iCloud, apparence, remplissage automatique, à propos |

Sur iPhone, le bouton d'ajout du Coffre et des Codes est en bas à droite, à portée du pouce ; il s'efface
pendant une recherche ou une sélection. Sur iPad, il reste dans la barre du haut.

L'app s'ouvre sur l'écran de démarrage, puis sur Générer si le coffre est verrouillé et n'est pas
demandé : le générateur reste utilisable sans ouvrir le coffre, comme aujourd'hui. Un coffre à créer, à
mettre à jour ou en panne s'ouvre sur l'Accueil.

Les codes sont dans le Coffre (menu « … ») et sur l'Accueil ; la sécurité et les fuites, sur l'Accueil ;
l'analyse d'un mot de passe, dans Générer.

## Les douze modules

| Module | Écrans | Action principale |
|---|---|---|
| **Coffre** | liste (coffre, type, étiquette, dossier, favoris, archives, corbeille, recherche), fiche, éditeur par type, trois modèles de note (pièce d'identité, coordonnées, compte bancaire), historique d'une entrée, gestion des coffres, dossiers et étiquettes (renommer, réunir, supprimer partout), actions en lot, sauvegarde de la sélection | ajouter |
| **Générateur** | tous les modes, chacun avec ses curseurs près du secret, profils (prêts, et les siens, gardés sur l'appareil), chemin vers une clé SSH ou une identité, historique de séance, analyse d'un mot de passe | copier, enregistrer |
| **Identité** | liste, création (SSH, signature, Brocolis), import, fiche (empreinte, QR, export public), renouveler, révoquer ; passkeys en lecture ; clés SSH et certificats du coffre | créer |
| **Auth** | codes en direct dans la fiche et dans une liste « Codes », ajout par QR (appareil photo ou image), lien ou clé seule avec ses réglages, QR code d'un code rangé, codes de secours à cocher | copier le code |
| **Partage** | contacts, vérification d'empreinte, envoyer (texte, entrée, fichier), recevoir, sessions | envoyer |
| **Guard** | score, chaque point perdu expliqué, constats groupés, accès direct à l'entrée à corriger, liste locale de fuites | corriger |
| **Développeur** | projets, environnements, import et export `.env`, export chiffré d'un projet, échéance et rythme de chaque secret, secrets à renouveler | ajouter un secret |
| **Fichiers** | dans le coffre, type Document : ajouter (Fichiers, Photos), aperçu, exporter (en clair après confirmation, ou chiffré) | ajouter |
| **Récupération** | sauvegarder (complète, choisie, archive), vérifier, restaurer avec aperçu et stratégie, import et export d'autres gestionnaires | sauvegarder |
| **Confidentialité** | délais, presse-papiers, masquage, claviers tiers, authentification par action, accès accordés par iOS, trois niveaux prêts | choisir un niveau |
| **Crypto** | ce qui protège quoi, algorithmes, renouvellement des clés, vérification de la base, état de la Secure Enclave | vérifier |
| **Contrôle** | l'accueil : score, sauvegarde, échéances, iCloud, activité récente | la première chose à corriger |

## Moments délicats

- **Mise à jour depuis KeyForge 1** : une seule authentification, une barre de progression, un
  compte rendu (« 48 entrées reprises et vérifiées »). En cas d'échec : l'ancien coffre est intact,
  l'app le dit, propose de réessayer et d'exporter un rapport sans secret.
- **Base disparue, altérée ou plus ancienne** : écran dédié, jamais de coffre vide à la place.
  Issues proposées : réessayer, restaurer une sauvegarde, reprendre depuis iCloud.
- **Première ouverture** : trois choix, commencer, restaurer une sauvegarde, reprendre depuis iCloud.
  Dire une fois, clairement, que supprimer l'app supprime le coffre sans sauvegarde ni iCloud.
- **App réinstallée** : « KeyForge a retrouvé N identifiants de l'installation précédente ». Trois choix :
  reprendre, plus tard, effacer. Remise à plus tard, la proposition reste dans Outils → Récupération →
  Coffres mis de côté. Le compte rendu, montré par-dessus l'app, dit ce qui est repris, déjà là, différent
  (dans l'historique) ou non repris.
- **Coffres mis de côté** : regarder dedans, y revenir (l'actuel est gardé), effacer pour de bon.
- **Remplacer** : nommer les entrées qui seraient effacées et compter le reste, puis proposer une sauvegarde
  complète du coffre actuel.
- **Phrase de sauvegarde** : tapée sans se voir, elle se tape deux fois ; montrée ou tirée au sort, une seule.
- **Opération longue** : étape, avancement et « Annuler ». Une relecture arrêtée après une restauration se dit
  « faite, mais pas confirmée ».
- **iCloud** : l'activation dit ce qui part et ce qui reste. Couper efface la copie
  iCloud pour tous les appareils du compte, chacun gardant son coffre : c'est dit avant de confirmer.
- **Fermeture en arrière-plan** : une saisie en cours est gardée le temps de la réouverture, en
  mémoire, et masquée.
- **Suppression** : corbeille pendant 30 jours ; seule la suppression définitive demande confirmation.
