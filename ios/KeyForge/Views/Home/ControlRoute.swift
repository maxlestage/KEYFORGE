import Foundation

/// Ce qu'un écran demande d'ouvrir. Une page s'ouvre dans la pile qui la demande, et l'on en revient ; le
/// reste (onglets, feuilles) revient à l'app, par `AppNavigation.open`.
enum ControlRoute: Hashable, Sendable {
    // Les pages.
    case security
    case leaks
    case journal
    case privacy
    case crypto
    case sync
    case autofill
    case licences
    case asideVaults
    // Un élément du coffre.
    case item(UUID)
    case identity(UUID)
    case contact(UUID)
    // Le reste de l'app.
    case vault
    case trash
    case codes
    case generator
    case tool(AppTool)
    /// Une entrée neuve de ce type, et le modèle d'une note.
    case newItem(ItemKind, ItemTemplate? = nil)
    case share
    case backUp
    case verifyBackup
    case restore

    /// Vrai pour une page que `ControlStack` montre lui-même.
    var isPage: Bool {
        switch self {
        case .security, .leaks, .journal, .privacy, .crypto, .sync, .autofill, .licences, .asideVaults, .item, .identity, .contact: true
        case .vault, .trash, .codes, .generator, .tool, .newItem, .share, .backUp, .verifyBackup, .restore: false
        }
    }

    /// Vrai si la page sert aussi coffre fermé : verrouiller ne la referme pas.
    var worksWhileLocked: Bool {
        switch self {
        case .item, .identity, .contact: false
        default: isPage
        }
    }
}

/// Un élément cité par un constat, une échéance ou le journal, qui n'en donnent que l'identifiant.
struct NamedSubject: Equatable, Sendable {
    var name: String
    /// De quoi le reconnaître : son identifiant, son site, son type.
    var detail = ""
    /// Où le voir. `nil` : il n'a pas d'écran à lui.
    var route: ControlRoute?
}

extension KeyForgeSession {
    /// Le nom des éléments encore là. Un élément effacé manque dans la réponse.
    func names(of ids: Set<UUID>) throws -> [UUID: NamedSubject] {
        guard !ids.isEmpty else { return [:] }
        var names: [UUID: NamedSubject] = [:]
        for vault in try vaults() where ids.contains(vault.id) {
            names[vault.id] = NamedSubject(name: vault.details.name, detail: "Coffre", route: .vault)
        }
        for project in try projects() where ids.contains(project.id) {
            names[project.id] = NamedSubject(name: project.name, detail: "Projet")
        }
        for identity in try identities() where ids.contains(identity.id) {
            names[identity.id] = NamedSubject(name: identity.name, detail: "Identité", route: .identity(identity.id))
        }
        for contact in try contacts() where ids.contains(contact.id) {
            names[contact.id] = NamedSubject(name: contact.name, detail: "Contact", route: .contact(contact.id))
        }
        for item in try items(query: ItemQuery(filter: ItemFilter(state: .all), sort: .title)) where ids.contains(item.id) {
            let details = [item.subtitle, item.site ?? "", item.kind.label]
            names[item.id] = NamedSubject(
                name: item.title.isEmpty ? "Sans titre" : item.title,
                detail: details.first { !$0.isEmpty } ?? "", route: .item(item.id)
            )
        }
        return names
    }
}

extension SecuritySubject {
    var id: UUID {
        switch self {
        case .item(let id), .identity(let id), .contact(let id), .backup(let id): id
        }
    }
}
