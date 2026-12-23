import Foundation

// Les coffres mis de côté : gardés entiers, dossier et clés, quand l'utilisateur est reparti d'un coffre
// neuf ou restauré. Les lister, regarder dedans, y revenir, ou les effacer pour de bon.
//
// Revenir à l'un met l'autre de côté à son tour. À aucun instant un coffre n'est ailleurs que dans son
// dossier, en place ou de côté, avec ses clés dans le trousseau. Une note à côté de la base
// (`KeyForge.return`) dit qu'un retour a commencé : coupé, il se termine à l'ouverture suivante.

/// Un coffre mis de côté, tel qu'on le connaît sans l'ouvrir.
struct AsideVault: Identifiable, Equatable, Sendable {
    var id: UUID
    /// Quand il l'a été. `nil` : KeyForge ne l'a pas noté.
    var setAsideAt: Date?
    /// Sa dernière écriture.
    var changedAt: Date?
    var size: UInt64
    /// Vrai s'il s'ouvrait alors ; faux s'il était en panne.
    var wasReadable = false
    /// Faux : sa base avait disparu. Il n'en reste que ce qui servait au remplissage automatique.
    var hasDatabase = true
}

/// Ce qu'un coffre mis de côté contient, sans aucun secret.
struct AsideContents: Identifiable, Equatable, Sendable {
    var id: UUID
    var vaults: [VaultSummary]
    /// Archives comprises, corbeille non, par titre.
    var items: [ItemSummary]
    var trashed: Int
    var identities: Int
    var contacts: Int
    var projects: Int
}

struct AsideShelf {
    let ring: KeyRing
    let folder: VaultFolder
    let exchange: AutoFillExchange
    /// Appelée avant chaque geste sur le disque ou dans le cœur : les tests y coupent l'app.
    let gate: () throws -> Void

    private func step<T>(_ body: () throws -> T) throws -> T {
        try gate()
        return try body()
    }

    // MARK: Lister

    func list() throws -> [AsideVault] {
        let folders = try step(folder.asideIDs)
        let vaults = folders.map { id in
            let note = folder.asideNote(id), (size, date) = VaultFolder.measure(folder.aside(id))
            let hasDatabase = FileManager.default.fileExists(
                atPath: folder.aside(id).appendingPathComponent(VaultFolder.databaseName).path
            )
            return AsideVault(
                id: id, setAsideAt: note?.date, changedAt: date, size: size, wasReadable: note?.wasReadable ?? false,
                hasDatabase: hasDatabase
            )
        }
        let copies = try exchange.asideIDs().subtracting(folders).map { AsideVault(id: $0, size: 0, hasDatabase: false) }
        return vaults.sorted { ($0.setAsideAt ?? $0.changedAt ?? .distantPast) > ($1.setAsideAt ?? $1.changedAt ?? .distantPast) }
            + copies.sorted { $0.id.uuidString < $1.id.uuidString }
    }

    func isEmpty() throws -> Bool { try step(folder.asideIDs).isEmpty && !exchange.hasAside() }

    // MARK: Mettre de côté

    /// Met de côté le coffre en place, ses clés et la copie du remplissage automatique, sous un même nom.
    func setAside(wasReadable: Bool) throws {
        let new = UUID()
        let note = VaultFolder.AsideNote(date: Date(), wasReadable: wasReadable)
        var id = new
        if try !step({ try folder.setAside(as: new, note) }) {
            // Le dossier est déjà parti lors d'un essai interrompu : ses clés le rejoignent.
            let kept = try ring.asideIDs().union(exchange.asideIDs())
            id = try folder.asideIDs().first { !kept.contains($0) } ?? new
        }
        try ring.keepAside(as: id)
        try exchange.keepAside(as: id)
    }

    // MARK: Ouvrir

    /// Les clés qui ouvrent ce coffre, prouvées sur une copie de sa base : rien n'est changé, ni lui, ni le
    /// coffre en place. Échoue en disant pourquoi.
    func keys(for id: UUID, with grant: OwnerGrant) throws -> KeyRing.Keys {
        try open(id, with: grant) { _, keys in keys }
    }

    /// Ce qu'il contient. Il se referme aussitôt.
    func contents(of id: UUID, with grant: OwnerGrant) throws -> AsideContents {
        try open(id, with: grant) { session, _ in
            let items = try session.items(query: ItemQuery(filter: ItemFilter(state: .all), sort: .title))
            return AsideContents(
                id: id, vaults: try session.vaults(), items: items.filter { $0.trashedAt == nil },
                trashed: items.count { $0.trashedAt != nil }, identities: try session.identities().count,
                contacts: try session.contacts().count, projects: try session.projects().count
            )
        }
    }

    private func open<T>(
        _ id: UUID, with grant: OwnerGrant, _ body: (KeyForgeSession, KeyRing.Keys) throws -> T
    ) throws -> T {
        guard try step(folder.asideIDs).contains(id) else {
            throw StartupError(trouble: .databaseMissing, message: "Ce coffre n'est plus sur cet appareil.")
        }
        var series: [KeyRing.Keys] = []
        do {
            series = try ring.asideKeys(for: id, with: grant.protector)
        } catch let error where error is VaultEnclaveError || error as? KeyRingError == .damaged {
            throw StartupError(trouble: Startup.trouble(for: error), message: error.localizedDescription)
        }
        guard !series.isEmpty else {
            throw StartupError(trouble: .keysLost, message: "Le trousseau de cet appareil n'a plus les clés de ce coffre.")
        }
        for keys in series {
            // Une copie neuve à chaque essai : la précédente a pu être touchée.
            let result: T? = try step {
                try folder.withCopy(of: id) { copy in
                    let session: KeyForgeSession
                    do {
                        session = try KeyForgeSession.open(directory: copy, keys: keys.forCore, expectedGeneration: nil)
                    } catch let error as KeyForgeError where error.code == .wrongKey {
                        return nil
                    } catch let error as KeyForgeError {
                        throw Self.refusal(error)
                    }
                    defer { _ = try? session.lock() }
                    return try body(session, keys)
                }
            }
            if let result { return result }
        }
        throw StartupError(trouble: .wrongKeys, message: "Les clés gardées sur cet appareil n'ouvrent pas ce coffre.")
    }

    private static func refusal(_ error: KeyForgeError) -> StartupError {
        if error.code == .notCreated {
            return StartupError(trouble: .databaseDamaged, message: "Ce coffre n'avait pas fini d'être créé\u{A0}: il est vide.")
        }
        if case .stop(let trouble) = Startup.remedy(for: error.code, keys: .ready, triedRenewed: false) {
            return StartupError(trouble: trouble, message: error.message)
        }
        return StartupError(trouble: .unavailable, message: error.message)
    }

    // MARK: Revenir

    private struct Return: Codable, Equatable {
        /// Le coffre à remettre en place.
        var target: UUID
        /// Le nom que prendra le coffre en place.
        var replaced: UUID
        var wasReadable: Bool
    }

    private var returnFile: URL {
        folder.url.deletingLastPathComponent()
            .appendingPathComponent(folder.url.lastPathComponent + ".return", isDirectory: false)
    }

    /// Vrai si un retour a commencé sans se terminer.
    func isReturning() throws -> Bool { try step { try pendingReturn() } != nil }

    /// Une note abîmée ne dit plus rien : les deux coffres sont dans leurs dossiers, à choisir. Une lecture
    /// impossible à cet instant est une erreur : le retour serait oublié en route.
    private func pendingReturn() throws -> Return? {
        guard FileManager.default.fileExists(atPath: returnFile.path) else { return nil }
        let data = try Data(contentsOf: returnFile)
        return try? JSONDecoder().decode(Return.self, from: data)
    }

    /// Note le retour à faire, une fois prouvé que ce coffre s'ouvre (`keys(for:with:)`).
    func beginReturn(to id: UUID, wasReadable: Bool) throws {
        var note = Return(target: id, replaced: UUID(), wasReadable: wasReadable)
        // Un autre retour, coupé après avoir mis de côté le coffre en place : ses clés, pas encore gardées
        // peut-être, le rejoignent sous son nom.
        if let pending = try step({ try pendingReturn() }), pending.replaced != id,
           try step(folder.status) != .present, try step(folder.asideIDs).contains(pending.replaced) {
            note.replaced = pending.replaced
        }
        try step {
            try JSONEncoder().encode(note).write(to: returnFile, options: .atomic)
            try folder.secure(returnFile)
        }
    }

    /// Fait le retour noté, ou le termine : le coffre en place est mis de côté avec ses clés, puis l'autre
    /// prend sa place avec les siennes. Rend le coffre remis en place, `nil` s'il n'y avait rien à faire.
    /// La note reste jusqu'à `endReturn`, une fois ce coffre rouvert.
    ///
    /// Si ce coffre ne s'ouvre plus alors que celui en place n'a pas encore bougé, le retour est oublié :
    /// l'erreur le dit, et le coffre en place s'ouvre comme avant.
    func finishReturn(with grant: OwnerGrant) throws -> UUID? {
        guard let note = try step({ try pendingReturn() }) else {
            try dropReturn()
            return nil
        }
        guard try step(folder.asideIDs).contains(note.target) else {
            if try step(folder.status) == .present { return note.target }
            // Disparu : le coffre qu'il remplaçait est de côté, à reprendre.
            try dropReturn()
            return nil
        }
        let keys: KeyRing.Keys
        do {
            keys = try self.keys(for: note.target, with: grant)
        } catch {
            if try step(folder.status) == .present { try dropReturn() }
            throw error
        }
        try step {
            _ = try folder.setAside(as: note.replaced, .init(date: Date(), wasReadable: note.wasReadable))
        }
        if (try? ring.current(with: grant.protector)) == keys {
            // Le même jeu de clés pour les deux : il suffit d'en garder une copie.
            try ring.keepAside(as: note.replaced)
            try exchange.keepAside(as: note.replaced)
            try ring.forgetGeneration()
        } else {
            try exchange.keepAside(as: note.replaced)
            try ring.keepAside(as: note.replaced)
            try ring.replace(with: keys, protector: grant.wrapper)
        }
        try step { try folder.bringBack(note.target) }
        return note.target
    }

    /// Oublie un retour commencé. Aucun des deux coffres n'est touché.
    func dropReturn() throws {
        guard FileManager.default.fileExists(atPath: returnFile.path) else { return }
        try step { try FileManager.default.removeItem(at: returnFile) }
    }

    /// Ce coffre est de nouveau en place, et rouvert : la copie de ses clés mise de côté ne sert plus.
    func endReturn(to id: UUID) throws {
        guard try !step(folder.asideIDs).contains(id) else { return }
        try exchange.eraseAside(id)
        try eraseKeys(of: id)
        try dropReturn()
    }

    // MARK: Effacer

    /// Efface ce coffre mis de côté pour de bon : dossier, copie du remplissage automatique, clés.
    func erase(_ id: UUID) throws {
        try step { try folder.eraseAside(id) }
        try exchange.eraseAside(id)
        try eraseKeys(of: id)
    }

    /// Des clés ont pu être rangées sous un autre nom que leur coffre, après une interruption : elles ne
    /// s'effacent que si chaque coffre encore de côté a les siennes. Le dernier parti emporte tout.
    private func eraseKeys(of id: UUID) throws {
        let left = Set(try step(folder.asideIDs))
        if try left.isEmpty && exchange.asideIDs().isEmpty { return try ring.eraseAside() }
        if left.isSubset(of: try ring.asideIDs().subtracting([id])) { try ring.eraseAside(id) }
    }

    /// Tous.
    func eraseAll() throws {
        try step(folder.eraseAside)
        try exchange.eraseAside()
        try ring.eraseAside()
        try step(folder.sweepCopies)
    }
}
