import Foundation

/// Un identifiant à transférer vers un autre gestionnaire.
struct ExportedLogin: Equatable, Sendable {
    var id: UUID
    var title: String
    var username: String
    var password: SecretString
    var site: URL?
    var isFavorite: Bool
    var createdAt: Date
    var updatedAt: Date
}

extension KeyForgeSession {
    /// Les identifiants en service qui ont un mot de passe, archives et corbeille exceptées.
    func loginsToExport() throws -> [ExportedLogin] {
        let query = ItemQuery(filter: ItemFilter(state: .active, kinds: [.login]), sort: .title)
        return try items(query: query).compactMap { summary in
            let item = try item(id: summary.id)
            guard case .login(let login) = item.payload, !login.password.isEmpty else { return nil }
            return ExportedLogin(
                id: item.id, title: item.title, username: login.username, password: login.password,
                site: login.urls.lazy.compactMap(ExportedLogin.address).first, isFavorite: item.favorite,
                createdAt: item.createdAt, updatedAt: item.updatedAt
            )
        }
    }
}

extension ExportedLogin {
    /// L'adresse d'un site, avec `https://` quand le champ n'a pas de schéma.
    static func address(_ text: String) -> URL? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return nil }
        return URL(string: text.contains("://") ? text : "https://" + text)
    }
}
