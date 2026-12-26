use crate::Score;
use keyforge_domain::Id;
use serde::{Deserialize, Serialize};

/// La gravité d'un constat, de la plus légère à la plus lourde.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Un conseil : ne retire aucun point.
    Advice,
    /// À faire à l'occasion.
    Low,
    /// À corriger.
    Medium,
    /// À corriger vite.
    High,
    /// À corriger maintenant.
    Critical,
}

/// Ce que l'audit a trouvé.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    /// Un mot de passe facile à deviner.
    WeakPassword,
    /// Le même mot de passe sur plusieurs entrées.
    ReusedPassword,
    /// Des mots de passe qui ne diffèrent que par la casse ou les chiffres et la
    /// ponctuation de la fin.
    SimilarPassword,
    /// Un mot de passe qui n'a pas changé depuis longtemps.
    OldPassword,
    /// Une entrée expirée.
    Expired,
    /// Une entrée, un certificat ou une identité qui expire bientôt.
    ExpiringSoon,
    /// Un certificat expiré.
    CertificateExpired,
    /// Une identité encore en service, mais expirée.
    IdentityExpired,
    /// Une clé dont l'échéance de renouvellement est passée.
    RotationDue,
    /// Un compte sans code de validation ni passkey dans le coffre.
    MissingSecondFactor,
    /// Un site ouvert en `http://`.
    InsecureSite,
    /// Un contact dont l'empreinte n'a jamais été comparée.
    UnverifiedContact,
    /// Aucune sauvegarde complète.
    BackupMissing,
    /// La dernière sauvegarde complète est ancienne.
    BackupStale,
    /// La dernière sauvegarde complète n'a pas été relue depuis son écriture.
    BackupUnverified,
    /// Des éléments ont changé depuis la dernière sauvegarde complète.
    BackupOutdated,
    /// Un secret de développement facile à deviner.
    WeakSecret,
    /// Le même secret dans plusieurs environnements d'un projet.
    SharedSecret,
    /// Une clé ou un certificat dont l'algorithme, la taille ou la signature ne protège plus.
    WeakKey,
    /// Un certificat dont la validité n'a pas commencé.
    NotYetValid,
    /// Des codes de secours presque tous utilisés, ou tous.
    RecoveryCodesLow,
}

impl FindingKind {
    /// Le constat, en une phrase.
    pub fn title(self) -> &'static str {
        match self {
            FindingKind::WeakPassword => "Mot de passe facile à deviner",
            FindingKind::ReusedPassword => "Mot de passe réutilisé",
            FindingKind::SimilarPassword => "Mots de passe presque identiques",
            FindingKind::OldPassword => "Mot de passe ancien",
            FindingKind::Expired => "Entrée expirée",
            FindingKind::ExpiringSoon => "Expire bientôt",
            FindingKind::CertificateExpired => "Certificat expiré",
            FindingKind::IdentityExpired => "Identité expirée",
            FindingKind::RotationDue => "Clé à renouveler",
            FindingKind::MissingSecondFactor => "Pas de second facteur enregistré",
            FindingKind::InsecureSite => "Site sans connexion chiffrée",
            FindingKind::UnverifiedContact => "Contact jamais vérifié",
            FindingKind::BackupMissing => "Aucune sauvegarde complète",
            FindingKind::BackupStale => "Sauvegarde ancienne",
            FindingKind::BackupUnverified => "Sauvegarde à vérifier",
            FindingKind::BackupOutdated => "Changements non sauvegardés",
            FindingKind::WeakSecret => "Secret facile à deviner",
            FindingKind::SharedSecret => "Même secret dans plusieurs environnements",
            FindingKind::WeakKey => "Clé ou certificat trop faible",
            FindingKind::NotYetValid => "Certificat pas encore valable",
            FindingKind::RecoveryCodesLow => "Codes de secours presque épuisés",
        }
    }

    /// Pourquoi c'est un problème, et quoi faire.
    pub fn advice(self) -> &'static str {
        match self {
            FindingKind::WeakPassword => {
                "Un programme le trouverait vite. Remplacez-le par un mot de passe généré."
            }
            FindingKind::ReusedPassword => {
                "Si un de ces sites le laisse fuir, tous les autres comptes s'ouvrent avec. Donnez-en un différent à chacun."
            }
            FindingKind::SimilarPassword => {
                "Qui connaît l'un devine les autres : changer la fin ou une majuscule ne protège pas. Remplacez-les par des mots de passe générés."
            }
            FindingKind::OldPassword => {
                "Il n'a pas changé depuis plus d'un an. S'il est fort et unique, rien ne presse."
            }
            FindingKind::Expired => "Son échéance est passée. Renouvelez cette entrée ou archivez-la.",
            FindingKind::ExpiringSoon => "Son échéance tombe dans les 30 jours. Préparez son remplacement.",
            FindingKind::CertificateExpired => "Les logiciels le refusent. Demandez-en un nouveau.",
            FindingKind::IdentityExpired => {
                "Son échéance est passée. Donnez-lui-en une autre, ou remplacez-la."
            }
            FindingKind::RotationDue => "Le délai de renouvellement que vous avez choisi est dépassé.",
            FindingKind::MissingSecondFactor => {
                "Si ce site propose la validation en deux étapes ou une passkey, activez-la. KeyForge ne peut pas le savoir hors ligne."
            }
            FindingKind::InsecureSite => {
                "Un mot de passe envoyé en http:// se lit sur le réseau. Vérifiez si le site existe en https://."
            }
            FindingKind::UnverifiedContact => {
                "Comparez son empreinte de vive voix : sans cela, rien ne prouve que cette clé est la sienne."
            }
            FindingKind::BackupMissing => {
                "Sans elle, ce qui n'est que sur cet appareil serait perdu avec lui."
            }
            FindingKind::BackupStale => "La dernière date de plus de 30 jours. Faites-en une nouvelle.",
            FindingKind::BackupUnverified => {
                "Elle était bonne à l'écriture. Vérifiez que le fichier que vous avez gardé l'est encore."
            }
            FindingKind::BackupOutdated => "Ces éléments ne sont pas dans la dernière sauvegarde.",
            FindingKind::WeakSecret => {
                "Un programme le trouverait vite. Remplacez-le par une valeur générée, ici et dans le service qui s'en sert."
            }
            FindingKind::SharedSecret => {
                "Qui lit celui de test ouvre aussi la production. Donnez une valeur différente à chaque environnement."
            }
            FindingKind::WeakKey => {
                "Clé RSA de moins de 2048 bits, clé SSH DSA, ou signature MD5, SHA-1 ou fausse : elle peut se contrefaire. Remplacez-la."
            }
            FindingKind::NotYetValid => {
                "Les logiciels le refuseront jusqu'à sa date de début. S'il devrait déjà servir, vérifiez cette date auprès de qui l'a émis."
            }
            FindingKind::RecoveryCodesLow => {
                "Il en reste deux au plus, ou plus aucun. Demandez-en de nouveaux au site pendant que vous pouvez encore y entrer, puis rangez-les ici."
            }
        }
    }
}

/// Ce que désigne un constat. Un identifiant seulement : le rapport ne nomme rien.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
pub enum Subject {
    /// Une entrée.
    Item(Id),
    /// Une identité.
    Identity(Id),
    /// Un contact.
    Contact(Id),
    /// Une sauvegarde.
    Backup(Id),
}

/// Un constat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Quoi.
    pub kind: FindingKind,
    /// Sa gravité.
    pub severity: Severity,
    /// Ce qu'il concerne. Vide pour une sauvegarde absente. Plusieurs éléments quand ils
    /// vont ensemble : les entrées d'un même mot de passe, tout ce qui a changé depuis la
    /// sauvegarde, tous les comptes sans second facteur.
    pub subjects: Vec<Subject>,
}

/// Ce que KeyForge sait des fuites en ligne : rien, et il le dit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeakStatus {
    /// Vérifier une fuite demande le réseau, que KeyForge n'utilise jamais.
    #[default]
    NotCheckableOffline,
}

impl LeakStatus {
    /// L'explication à montrer.
    pub fn message(self) -> &'static str {
        match self {
            LeakStatus::NotCheckableOffline => {
                "Fuites non vérifiables hors ligne : KeyForge ne se connecte à aucun service. Vous pouvez comparer vos mots de passe à une liste d'empreintes que vous avez téléchargée vous-même."
            }
        }
    }
}

/// Le résultat d'un audit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Les constats, du plus grave au plus léger.
    pub findings: Vec<Finding>,
    /// Le score. `None` : coffre vide, il n'y a rien à noter.
    pub score: Option<Score>,
    /// L'état de la vérification des fuites.
    pub leaks: LeakStatus,
    /// Le nombre d'entrées examinées (ni archivées, ni dans la corbeille).
    pub items: usize,
    /// Le nombre de mots de passe examinés.
    pub passwords: usize,
}

impl Report {
    /// Les constats d'un type.
    pub fn of_kind(&self, kind: FindingKind) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(move |f| f.kind == kind)
    }

    /// Les constats qui concernent un élément.
    pub fn about(&self, subject: Subject) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(move |f| f.subjects.contains(&subject))
    }
}
