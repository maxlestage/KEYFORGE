import Foundation

/// Une note dont les champs ont déjà un nom : une pièce d'identité, des coordonnées, un compte bancaire. Ce
/// n'est pas un type d'entrée : une fois rangée, rien ne la distingue d'une autre note. Les mêmes champs, au
/// même nom, que l'import d'une identité de Bitwarden.
enum ItemTemplate: CaseIterable, Hashable, Sendable {
    case identityDocument, contactDetails, bankAccount

    var label: String {
        switch self {
        case .identityDocument: "Pièce d'identité"
        case .contactDetails: "Coordonnées"
        case .bankAccount: "Compte bancaire"
        }
    }

    /// Pour la barre de titre de l'éditeur, entre ses deux boutons.
    var shortLabel: String {
        switch self {
        case .identityDocument: "Pièce"
        case .contactDetails: "Contact"
        case .bankAccount: "Compte"
        }
    }

    var symbol: String {
        switch self {
        case .identityDocument: "person.crop.rectangle.fill"
        case .contactDetails: "person.crop.circle.fill"
        case .bankAccount: "building.columns.fill"
        }
    }

    /// Les champs proposés, et s'ils sont masqués.
    private var fields: [(label: String, isHidden: Bool)] {
        switch self {
        case .identityDocument:
            [
                ("Prénom", false), ("Nom", false), ("Date de naissance", false), ("Numéro de la pièce", true),
                ("Délivrée le", false), ("Pays", false), ("Numéro de sécurité sociale", true),
            ]
        case .contactDetails:
            [
                ("Prénom", false), ("Nom", false), ("Société", false), ("Adresse e-mail", false), ("Téléphone", false),
                ("Adresse", false), ("Code postal", false), ("Ville", false), ("Pays", false),
            ]
        case .bankAccount:
            [("Titulaire", false), ("IBAN", true), ("BIC", false), ("Banque", false)]
        }
    }

    /// Ce que l'échéance de l'entrée peut rappeler. `nil` : rien n'expire.
    var expiryHint: String? {
        switch self {
        case .identityDocument: "Activez l'échéance et choisissez la date d'expiration\u{A0}: KeyForge la signalera trente jours avant."
        case .contactDetails, .bankAccount: nil
        }
    }

    var drafts: [FieldDraft] {
        fields.map { FieldDraft(CustomField(label: $0.label, value: "", hidden: $0.isHidden)) }
    }
}
