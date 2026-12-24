import Foundation

/// Un secret de développement, valeur comprise : à oublier dès que l'écran se ferme.
struct DeveloperSecret: Equatable, Sendable {
    var id: UUID
    var secret: ApiSecret
    var rotation: RotationState
    /// L'échéance choisie pour cette valeur.
    var expiresAt: Date?
    var projectName: String?
}

/// Où ranger une clé d'API : un environnement d'un projet.
struct SecretPlace: Hashable, Sendable {
    var project: UUID
    var environment: String
}

/// Une clé d'API du coffre que l'on peut rattacher à un environnement. Sans sa valeur.
struct AttachableSecret: Identifiable, Equatable, Sendable {
    var item: ItemSummary
    /// Où elle est maintenant : « Boutique · test ». `nil` : dans aucun projet.
    var place: String?
    var id: UUID { item.id }
}

/// Ce que l'accueil du module montre.
struct DeveloperOverview: Equatable, Sendable {
    var projects: [ProjectSummary]
    var due: [DueSecret]

    /// « Boutique · production ».
    func place(of secret: DueSecret) -> String {
        let project = projects.first { $0.id == secret.project }?.name
        return [project, secret.environment].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

extension KeyForgeSession {
    func developerOverview() throws -> DeveloperOverview {
        DeveloperOverview(projects: try projects(), due: try dueSecrets())
    }

    func project(_ id: UUID) throws -> ProjectSummary {
        guard let project = try projects().first(where: { $0.id == id }) else {
            throw KeyForgeError.Core(code: .notFound, message: "Ce projet n'existe plus.")
        }
        return project
    }

    /// Les clés d'API en usage qui ne sont pas dans cet environnement, celles sans projet d'abord. Aucune
    /// valeur n'est lue.
    func attachableSecrets(to destination: SecretPlace) throws -> [AttachableSecret] {
        var places: [UUID: SecretPlace] = [:], names: [UUID: String] = [:]
        for project in try projects() {
            names[project.id] = project.name
            for environment in project.environments where environment.secrets > 0 {
                for secret in try environmentSecrets(project: project.id, environment: environment.name) {
                    places[secret.item.id] = SecretPlace(project: project.id, environment: environment.name)
                }
            }
        }
        let query = ItemQuery(filter: ItemFilter(state: .active, kinds: [.apiSecret]), sort: .title)
        let others = try items(query: query).filter { places[$0.id] != destination }.map { item in
            AttachableSecret(item: item, place: places[item.id].map { "\(names[$0.project] ?? "") · \($0.environment)" })
        }
        return others.filter { $0.place == nil } + others.filter { $0.place != nil }
    }

    /// Rattache une clé à un environnement, ou l'en détache. Ni sa valeur ni son historique ne changent.
    func attach(_ id: UUID, to place: SecretPlace?) throws {
        _ = try assignSecret(id: id, project: place?.project, environment: place?.environment ?? "")
    }

    func developerSecret(_ id: UUID, now: Date = Date()) throws -> DeveloperSecret {
        let item = try item(id: id)
        guard item.trashedAt == nil, case .apiSecret(let secret) = item.payload else {
            throw KeyForgeError.Core(code: .notFound, message: "Ce secret n'est plus en usage.")
        }
        let project = try secret.project.flatMap { id in try projects().first { $0.id == id } }
        return DeveloperSecret(
            id: id, secret: secret, rotation: try rotation(of: id, now: now), expiresAt: item.expiresAt,
            projectName: project?.name
        )
    }

    /// Le cœur ne nomme l'état d'un secret que s'il presse ; sinon, le résumé porte l'échéance.
    private func rotation(of id: UUID, now: Date) throws -> RotationState {
        if let due = try dueSecrets().first(where: { $0.item == id }) { return due.rotation }
        let query = ItemQuery(filter: ItemFilter(state: .all, kinds: [.apiSecret]), sort: .title)
        guard let due = try items(query: query).first(where: { $0.id == id })?.expiresAt else { return .unscheduled }
        return due > now ? .upToDate(due: due) : .overdue(due: due)
    }
}
