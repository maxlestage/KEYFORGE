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
    /// L'instantané du remplissage automatique est gardé : ses identifiants peuvent se reprendre.
    var hasCopy = false
    /// Il vient d'une installation précédente de l'app.
    var isReinstall = false

    /// Vrai si reprendre ses identifiants est la seule façon de s'en servir. À un coffre qui s'ouvrait, on
    /// revient.
    var needsImport: Bool { hasCopy && !(hasDatabase && wasReadable) }

    /// Vrai si cet échec veut dire qu'il ne s'ouvrira plus, alors que ses identifiants sont gardés à part. Une
    /// panne passagère n'est pas une perte. En bon état quand il a été mis de côté, il s'est abîmé depuis.
    func isLost(after error: any Error) -> Bool {
        guard hasCopy, let error = error as? StartupError else { return false }
        return [.databaseDamaged, .databaseMissing, .wrongKeys, .keysLost].contains(error.trouble)
    }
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
        let folders = try step(folder.asideIDs), kept = try exchange.asideIDs()
        let vaults = folders.map { id in
            let note = folder.asideNote(id), (size, date) = VaultFolder.measure(folder.aside(id))
            let hasDatabase = FileManager.default.fileExists(
                atPath: folder.aside(id).appendingPathComponent(VaultFolder.databaseName).path
            )
            return AsideVault(
                id: id, setAsideAt: note?.date, changedAt: date, size: size, wasReadable: note?.wasReadable ?? false,
                hasDatabase: hasDatabase, hasCopy: kept.contains(id)
            )
        }
        let copies = try kept.subtracting(folders).map { id in
            let note = try exchange.note(id)
            return AsideVault(
                id: id, setAsideAt: note?.date, size: 0, hasDatabase: false, hasCopy: true,
                isReinstall: note?.isReinstall ?? false
            )
        }
        func date(_ vault: AsideVault) -> Date { vault.setAsideAt ?? vault.changedAt ?? .distantPast }
        return vaults.sorted { date($0) > date($1) }
            + copies.sorted { (date($0), $0.id.uuidString) > (date($1), $1.id.uuidString) }
    }

    func isEmpty() throws -> Bool { try step(folder.asideIDs).isEmpty && !exchange.hasAside() }

    // MARK: Mettre de côté

    /// Met de côté le coffre en place, ses clés et la copie du remplissage automatique, sous un même nom, qu'il
    /// rend.
    @discardableResult
    func setAside(wasReadable: Bool) throws -> UUID {
        let new = UUID()
        let note = VaultFolder.AsideNote(date: Date(), wasReadable: wasReadable)
        var id = new
        if try !step({ try folder.setAside(as: new, note) }) {
            // Le dossier est déjà parti lors d'un essai interrompu : ses clés le rejoignent. C'est celui qui
            // n'a pas encore les siennes ; à défaut, celui qui porte déjà l'instantané. L'instantané seul ne
            // suffit pas : un coffre qui n'a pas eu le temps d'écrire le sien a gardé celui du coffre d'avant.
            let kept = try ring.asideIDs().union(exchange.asideIDs()), snapshot = try exchange.snapshot()
            id = try folder.asideIDs().first { id in
                let other = try exchange.asideSnapshot(id)
                return try (other == nil || other == snapshot) && ring.isHalfKept(as: id)
            } ?? snapshot.flatMap(exchange.asideID(holding:))
                ?? folder.asideIDs().first { !kept.contains($0) } ?? new
        }
        try exchange.keepAside(as: id, .init(date: note.date, isReinstall: false))
        try ring.keepAside(as: id)
        return id
    }

    /// Un code à compteur consommé n'a de sens qu'avec son générateur : versé dans le coffre neuf, qui ne
    /// l'a pas, il serait tenu pour reçu, et le compteur repartirait en arrière à la reprise. Ces dépôts-là
    /// n'attendent donc plus qu'avec la copie. Les autres entrent dans le coffre neuf.
    func holdCounters(of id: UUID, with grant: OwnerGrant) throws {
        let copy = try self.copy(id, with: grant)
        for key in copy.keys {
            func passwords(_ deposits: [Deposit]) throws -> [AutofillEntry: SecretString] {
                let reader = try AutofillReader.open(key: SecretBytes(Data(key)), snapshot: copy.snapshot, deposits: deposits)
                guard try reader.unreadable().isEmpty else { throw CopyTrouble.unreadable }
                let list = try reader.list(wanted: .password, services: [], text: "")
                return (list.suggested + list.others).reduce(into: [:]) {
                    $0[$1] = try? reader.credential(id: $1.id, destination: .chosenByUser).password
                }
            }
            guard let before = try? passwords([]) else { continue }
            let known = try copy.deposits.filter { deposit in
                guard let after = try? passwords([deposit]), after == before else { return false }
                let readers = try [[], [deposit]].map {
                    try AutofillReader.open(key: SecretBytes(Data(key)), snapshot: copy.snapshot, deposits: $0).identities()
                }
                return readers[0] == readers[1]
            }
            // Relu sous son nom de copie juste avant : rien ne s'efface qui ne soit gardé.
            let kept = try exchange.asideDeposits(id)
            for deposit in known where try exchange.deposit(deposit.id).map(kept.contains) == true {
                try exchange.remove([deposit.id])
            }
            return
        }
    }

    /// L'app a été réinstallée : la base est partie avec elle, l'instantané, ses dépôts et leur clé sont restés
    /// dans le trousseau. Les met à l'abri sous un même nom, avant que le coffre neuf ne prenne leur place.
    /// Rien n'est retiré avant d'avoir été relu ailleurs ; coupé, se rappelle, et retrouve le même nom.
    func keepLeftovers() throws {
        if let id = try keepSnapshot(isReinstall: true) { try exchange.removeKept(id) }
    }

    /// Une base plus ancienne va s'ouvrir, et réécrire l'instantané : ce qu'il est seul à avoir encore, les
    /// identifiants enregistrés depuis, se garde d'abord. Coupé, se rappelle.
    func keepNewerLogins() throws { try keepSnapshot(isReinstall: false) }

    @discardableResult
    private func keepSnapshot(isReinstall: Bool) throws -> UUID? {
        guard let snapshot = try exchange.snapshot() else { return nil }
        let id = try exchange.asideID(holding: snapshot) ?? UUID()
        try exchange.keepAside(as: id, .init(date: Date(), isReinstall: isReinstall))
        try ring.keepAutofillAside(as: id)
        return id
    }

    // MARK: Reprendre l'instantané

    /// De quoi reprendre les identifiants gardés sous ce nom. Les octets sont scellés ; les clés, non.
    struct Copy {
        var snapshot: Data
        var deposits: [Deposit]
        /// À essayer dans l'ordre.
        var keys: [[UInt8]]
        /// Ce que veut dire l'échec de toutes.
        var refusal: CopyTrouble
    }

    func copy(_ id: UUID, with grant: OwnerGrant) throws -> Copy {
        guard let snapshot = try exchange.asideSnapshot(id) else { throw CopyTrouble.gone }
        let (keys, failure) = try ring.asideAutofillKeys(for: id, with: grant.protector)
        let refusal = failure.map(CopyTrouble.init) ?? (keys.isEmpty ? .keyMissing : .unreadable)
        guard !keys.isEmpty else { throw refusal }
        return Copy(
            snapshot: snapshot, deposits: try exchange.asideDeposits(id).map { Deposit(id: $0.id, data: $0.data) },
            keys: keys, refusal: refusal
        )
    }

    /// Vrai si `snapshot`, scellé par `key`, a tout ce que celui qui est gardé sous ce nom sait remplir, ou s'il n'y
    /// en a pas. Faux si rien n'ouvre cette copie : on ne sait pas ce qu'elle a.
    func isCovered(_ id: UUID, by snapshot: Data, key: [UInt8], with grant: OwnerGrant) throws -> Bool {
        struct Content {
            var secrets: [UUID: [SecretString?]] = [:]
            var identities: Set<AutofillIdentity>

            init(_ reader: AutofillReader) throws {
                identities = Set(try reader.identities())
                for wanted in AutofillWanted.allCases {
                    let list = try reader.list(wanted: wanted, services: [], text: "")
                    for entry in list.suggested + list.others {
                        // Un compteur ne se compare pas : son générateur est là, ou non.
                        let code: SecretString? = switch try? reader.code(id: entry.id, destination: .chosenByUser) {
                        case .timed(let code, _, _): code
                        case .onDemand: ""
                        case nil: nil
                        }
                        secrets[entry.id] = [
                            try? reader.credential(id: entry.id, destination: .chosenByUser).password, code,
                        ]
                    }
                }
            }
        }
        func open(_ snapshot: Data, _ key: [UInt8]) throws -> Content {
            try step { try Content(AutofillReader.open(key: SecretBytes(Data(key)), snapshot: snapshot, deposits: [])) }
        }
        let copy: Copy
        do { copy = try self.copy(id, with: grant) } catch CopyTrouble.gone { return true }
        let now = try open(snapshot, key)
        for key in copy.keys {
            guard let old = try? open(copy.snapshot, key) else { continue }
            return old.identities.isSubset(of: now.identities) && old.secrets.allSatisfy { now.secrets[$0.key] == $0.value }
        }
        return false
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
                        session = try keys.lend { try KeyForgeSession.open(directory: copy, keys: $0, expectedGeneration: nil) }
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
            if try step(folder.status) == .present {
                try exchange.bringBackDeposits(note.target)
                return note.target
            }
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
        try exchange.bringBackDeposits(note.target)
        return note.target
    }

    /// Oublie un retour commencé. Aucun des deux coffres n'est touché.
    func dropReturn() throws {
        guard FileManager.default.fileExists(atPath: returnFile.path) else { return }
        try step { try FileManager.default.removeItem(at: returnFile) }
    }

    /// Ce coffre est de nouveau en place et rouvert, ses dépôts versés : la copie de ses clés mise de côté ne
    /// sert plus. `keepingCopy` : son instantané en sait plus que lui, et reste à reprendre.
    func endReturn(to id: UUID, keepingCopy: Bool) throws {
        guard try !step(folder.asideIDs).contains(id) else { return }
        if !keepingCopy {
            try exchange.eraseAside(id)
            try eraseKeys(of: id)
        }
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
    /// s'effacent que si chaque coffre et chaque copie encore de côté a les siennes. Le dernier parti emporte
    /// tout.
    private func eraseKeys(of id: UUID) throws {
        let left = try Set(step(folder.asideIDs)).union(exchange.asideIDs())
        if left.isEmpty { return try ring.eraseAside() }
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
