import Foundation
import LocalAuthentication

// Les clés du coffre dans le trousseau de cet appareil (contrat, § 12).
//
// Trois clés de 256 bits, service `com.maxlestage.KeyForge.core` : `vault` et `identity`, les
// clés maîtresses, dans le groupe propre à l'app ; `autofill`, dans le groupe partagé avec
// l'extension. Chacune est rangée sous l'une de ces formes, dite par son premier octet :
//
// - 1 ‖ la clé telle quelle (verrouillage biométrique coupé, appareil sans code, simulateur) ;
// - 2 ‖ la clé enveloppée par la Secure Enclave (`VaultEnclaveRecord`).
//
// Dans le groupe de l'app aussi : `autofill.previous`, la clé de remplissage d'avant le dernier
// renouvellement, et `….aside-<uuid>`, les clés d'un coffre mis de côté, ou la seule clé de remplissage
// d'une installation précédente, avec son instantané (`AsideShelf.keepLeftovers`).
//
// Deux noms de plus par clé, le temps d'un changement : `….new`, la clé neuve d'un
// renouvellement, et `….copy`, la même clé sous l'autre forme. Une clé n'est remplacée
// qu'après que sa remplaçante a été rangée, relue et ouverte.
//
// Renouveler les clés :
//
//     let new = try ring.prepareRenewal(with: protector)
//     // le cœur renouvelle, puis refait l'instantané du remplissage automatique
//     try ring.promoteRenewal()
//
// Au lancement : ouvrir le coffre avec `current`. Si le cœur répond « mauvaise clé », essayer
// `renewed`. Selon celle qui ouvre, `abandonRenewal` ou `promoteRenewal`.

enum KeyRingError: LocalizedError, Equatable {
    case absent
    case incomplete
    case alreadyPresent
    case damaged
    case invalid
    case authenticationRequired
    case renewalPending
    case noRenewal
    case verification

    var errorDescription: String? {
        switch self {
        case .absent:
            "Aucune clé de coffre sur cet appareil."
        case .incomplete:
            "Il manque une des clés du coffre dans le trousseau de cet appareil."
        case .alreadyPresent:
            "Cet appareil a déjà les clés d'un coffre\u{A0}: elles n'ont pas été remplacées."
        case .damaged:
            "Une clé du coffre est abîmée ou vient d'une version plus récente de KeyForge."
        case .invalid:
            "Les clés du coffre doivent être trois clés distinctes de 256\u{A0}bits."
        case .authenticationRequired:
            "Les clés du coffre sont gardées par la Secure Enclave\u{A0}: authentifiez-vous avec Face ID, Touch ID ou le code de l'iPhone."
        case .renewalPending:
            "Un renouvellement des clés n'est pas terminé\u{A0}: ouvrez d'abord le coffre."
        case .noRenewal:
            "Aucun renouvellement des clés n'est en cours."
        case .verification:
            "La clé rangée n'a pas été relue à l'identique\u{A0}: l'ancienne a été gardée."
        }
    }
}

/// Ce qui enveloppe une clé avant de la ranger. Les tests en fournissent un autre.
protocol KeyProtector {
    func wrap(_ key: [UInt8]) throws -> Data
    func unwrap(_ data: Data) throws -> [UInt8]
}

/// La Secure Enclave, avec un contexte déjà authentifié : une seule demande de Face ID, Touch ID
/// ou du code ouvre les trois clés.
struct EnclaveProtector: KeyProtector {
    let context: LAContext
    /// Faux dans les tests seulement : une clé d'enclave utilisable sans authentification.
    var userPresence = true

    /// Demande au propriétaire de s'authentifier. `nil` : refusé.
    static func authenticate(reason: String) async -> EnclaveProtector? {
        let context = LAContext()
        guard await BiometricAuth.authenticate(context: context, reason: reason) else { return nil }
        return EnclaveProtector(context: context)
    }

    func wrap(_ key: [UInt8]) throws -> Data {
        try JSONEncoder().encode(VaultEnclave.protect(key, context: context, userPresence: userPresence))
    }

    func unwrap(_ data: Data) throws -> [UInt8] {
        guard let record = try? JSONDecoder().decode(VaultEnclaveRecord.self, from: data) else {
            throw VaultEnclaveError.format
        }
        return try VaultEnclave.reveal(record, context: context)
    }
}

extension SessionKeys {
    mutating func wipe() {
        vault.value.wipe()
        identity.value.wipe()
        autofill.value.wipe()
    }
}

struct KeyRing: Sendable {
    enum Role: String, CaseIterable, Sendable {
        case vault, identity, autofill
    }

    enum State: Equatable, Sendable {
        /// Aucune clé : jamais de coffre sur cet appareil, ou tout a été effacé.
        case absent
        case ready
        /// Les clés neuves d'un renouvellement sont encore là. Seul le cœur sait si la base les
        /// a adoptées.
        case renewalInterrupted
        /// Une création interrompue (il n'y a alors pas de base), ou une clé perdue.
        case incomplete(missing: [Role])
    }

    /// Les trois clés, en mémoire seulement. Masquées dans un journal ou un message de test.
    struct Keys: Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
        var vault: [UInt8]
        var identity: [UInt8]
        var autofill: [UInt8]

        static let length = 32

        /// Tirées par le cœur.
        static func random() -> Keys {
            var keys = generateSessionKeys()
            defer { keys.wipe() }
            return Keys(
                vault: [UInt8](keys.vault.value), identity: [UInt8](keys.identity.value),
                autofill: [UInt8](keys.autofill.value)
            )
        }

        subscript(role: Role) -> [UInt8] {
            switch role {
            case .vault: vault
            case .identity: identity
            case .autofill: autofill
            }
        }

        /// L'extension connaît `autofill` : égale à une autre, elle ouvrirait le coffre.
        fileprivate func check() throws {
            guard Role.allCases.allSatisfy({ self[$0].count == Self.length }),
                  vault != identity, vault != autofill, identity != autofill
            else { throw KeyRingError.invalid }
        }

        var description: String { "Keys(masquées)" }
        var debugDescription: String { description }
        var customMirror: Mirror { Mirror(self, children: []) }
    }

    static let service = "com.maxlestage.KeyForge.core"
    static let generationAccount = "generation"
    static let previousAutofillAccount = "autofill.previous"

    var own: any KeychainAccess = KeychainItems(service: service, group: .own)
    var shared: any KeychainAccess = KeychainItems(service: service)

    // MARK: État

    /// Ce que le trousseau contient, sans rien ouvrir ni demander.
    func state() throws -> State {
        let accounts = try self.accounts()
        let current = Role.allCases.filter { accounts[$0]?.contains(Slot.current.account($0)) == true }
        let renewed = Role.allCases.filter { accounts[$0]?.contains(Slot.renewed.account($0)) == true }
        if current.isEmpty, renewed.isEmpty { return .absent }
        guard current.count == Role.allCases.count else {
            return .incomplete(missing: Role.allCases.filter { !current.contains($0) })
        }
        // Des clés neuves incomplètes ne servent à rien : ou bien le cœur n'a pas encore été
        // appelé, ou bien les clés actuelles sont déjà les bonnes.
        return renewed.count == Role.allCases.count ? .renewalInterrupted : .ready
    }

    /// Vrai s'il faut s'authentifier pour lire les clés.
    func needsAuthentication() throws -> Bool {
        for role in Role.allCases {
            for slot in [Slot.current, .renewed] {
                // Une clé abîmée ne demande rien : `current` dira qu'elle l'est.
                if let data = try read(role, slot), (try? Self.form(of: data)) == .wrapped { return true }
            }
        }
        return false
    }

    // MARK: Lire

    /// Les clés actuelles. `protector` : nécessaire si `needsAuthentication()`.
    func current(with protector: (any KeyProtector)?) throws -> Keys {
        switch try state() {
        case .absent: throw KeyRingError.absent
        case .incomplete: throw KeyRingError.incomplete
        case .ready: break
        case .renewalInterrupted:
            // Une promotion n'a lieu qu'après l'accord du cœur : interrompue, elle se termine.
            if try promotedRoles().isEmpty == false { try promoteRenewal() }
        }
        let keys = try load(.current, with: protector)
        // Le reste d'un changement de forme interrompu : la clé qu'il double vient d'être lue.
        try? remove(.copy)
        return keys
    }

    /// Les clés neuves d'un renouvellement interrompu, à essayer si les actuelles n'ouvrent pas
    /// la base. `nil` s'il n'y en a pas.
    func renewed(with protector: (any KeyProtector)?) throws -> Keys? {
        guard try state() == .renewalInterrupted else { return nil }
        return try load(.renewed, with: protector)
    }

    // MARK: Créer

    /// Range des clés neuves et les relit, **avant** que le cœur ne crée la base. Refuse s'il y a
    /// déjà la moindre clé : `erase()` d'abord, si `VaultFolder` dit que l'installation est neuve.
    /// `protector` nul : les clés sont rangées telles quelles.
    @discardableResult
    func create(_ keys: Keys = .random(), with protector: (any KeyProtector)?) throws -> Keys {
        try keys.check()
        guard try state() == .absent else { throw KeyRingError.alreadyPresent }
        // La génération d'une base disparue ferait passer la neuve pour une ancienne.
        try own.delete(Self.generationAccount)
        do {
            for role in Role.allCases { try lay(keys[role], role, .current, with: protector) }
        } catch {
            try? remove(.current)
            throw error
        }
        return keys
    }

    /// Remplace la clé de remplissage disparue. Elle n'ouvre pas la base : seuls des dépôts de
    /// l'extension pas encore versés sont perdus avec elle.
    func replaceAutofill(with protector: (any KeyProtector)?) throws {
        guard try state() == .incomplete(missing: [.autofill]) else { return }
        let wrapped = try needsAuthentication()
        guard !wrapped || protector != nil else { throw KeyRingError.authenticationRequired }
        do {
            try lay(Keys.random().autofill, .autofill, .current, with: wrapped ? protector : nil)
        } catch {
            try? shared.delete(Slot.current.account(.autofill))
            throw error
        }
    }

    // MARK: Renouveler

    /// Premier temps, **avant** l'appel au cœur : les clés neuves sont rangées à part, sous la
    /// même forme que les actuelles, et relues.
    @discardableResult
    func prepareRenewal(_ keys: Keys = .random(), with protector: (any KeyProtector)?) throws -> Keys {
        try keys.check()
        try requireReady()
        let wrapped = try needsAuthentication()
        guard !wrapped || protector != nil else { throw KeyRingError.authenticationRequired }
        try remove(.renewed)
        do {
            for role in Role.allCases { try lay(keys[role], role, .renewed, with: wrapped ? protector : nil) }
            guard try state() == .renewalInterrupted else { throw KeyRingError.verification }
        } catch {
            try? remove(.renewed)
            throw error
        }
        return keys
    }

    /// Second temps, **après** l'accord du cœur : les clés neuves remplacent les actuelles. Sans
    /// authentification : ce qui a été relu est recopié tel quel. Interrompue, se rappelle.
    func promoteRenewal() throws {
        guard try state() == .renewalInterrupted else { throw KeyRingError.noRenewal }
        // La clé du coffre en dernier : tant qu'elle est ancienne, un mélange n'ouvre pas la base.
        for role in Role.allCases.reversed() {
            guard let data = try read(role, .renewed) else { throw KeyRingError.incomplete }
            try store(for: role).store(data, in: Slot.current.account(role))
        }
        // Une clé neuve qui reste est la même que l'actuelle : rien ne presse.
        try? remove(.renewed)
    }

    /// Jette les clés neuves, une fois la base **rouverte** avec les actuelles. Une erreur du cœur
    /// ne suffit pas : la base a pu adopter les clés neuves quand même.
    func abandonRenewal() throws {
        if try state() == .renewalInterrupted {
            // Une promotion commencée se termine : les clés actuelles sont alors un mélange.
            let promoted = try promotedRoles().count
            guard promoted == 0 || promoted == Role.allCases.count else { throw KeyRingError.renewalPending }
        }
        try remove(.renewed)
    }

    // MARK: Secure Enclave ou trousseau

    /// Confie les clés à la Secure Enclave (verrouillage biométrique activé).
    func protect(with protector: any KeyProtector) throws {
        try convert(to: .wrapped, with: protector)
    }

    /// Rend les clés au trousseau (verrouillage biométrique coupé).
    func unprotect(with protector: any KeyProtector) throws {
        try convert(to: .plain, with: protector)
    }

    /// La clé sous sa nouvelle forme est d'abord rangée à côté, relue et ouverte. Interrompu, le
    /// changement laisse chaque clé lisible, et le rappeler le termine.
    private func convert(to form: Form, with protector: any KeyProtector) throws {
        try requireReady()
        try remove(.renewed)
        try remove(.copy)
        for role in Role.allCases {
            guard let old = try read(role, .current) else { throw KeyRingError.incomplete }
            guard try Self.form(of: old) != form else { continue }
            let key = try Self.open(old, with: protector)
            do {
                let new = try lay(key, role, .copy, with: form == .wrapped ? protector : nil)
                do {
                    try store(for: role).store(new, in: Slot.current.account(role))
                } catch {
                    try? write(old, role, .current)
                    throw error
                }
            } catch {
                try? remove(.copy)
                throw error
            }
            try remove(.copy)
        }
        // La précédente clé de remplissage n'ouvre que d'anciens dépôts : au mieux.
        if let old = try? own.read(Self.previousAutofillAccount), let key = try? Self.open(old, with: protector),
           let new = try? Self.pack(key, with: form == .wrapped ? protector : nil),
           (try? Self.open(new, with: protector)) == key {
            try? own.store(new, in: Self.previousAutofillAccount)
        }
    }

    // MARK: Ancienne clé de remplissage

    /// Garde la clé de remplissage que la promotion va remplacer, avant `promoteRenewal`. L'extension,
    /// ouverte pendant un renouvellement, a pu sceller sous elle un dépôt qui arrive après.
    func keepPreviousAutofill() throws {
        guard let data = try read(.autofill, .current), try read(.autofill, .renewed) != data else { return }
        try own.store(data, in: Self.previousAutofillAccount)
    }

    /// La clé de remplissage d'avant le dernier renouvellement, pour lire les dépôts en retard.
    func previousAutofill(with protector: (any KeyProtector)?) throws -> [UInt8]? {
        try own.read(Self.previousAutofillAccount).map { try Self.open($0, with: protector) }
    }

    // MARK: Génération

    /// La dernière génération connue de la base, pour reconnaître une ancienne remise en place.
    func generation() throws -> UInt64? {
        guard let data = try own.read(Self.generationAccount) else { return nil }
        guard data.count == 8 else { throw KeyRingError.damaged }
        return data.reduce(0) { $0 << 8 | UInt64($1) }
    }

    /// À appeler après chaque changement de la base. Un numéro plus petit, arrivé dans le
    /// désordre, est ignoré.
    func saveGeneration(_ generation: UInt64) throws {
        if let known = try self.generation(), known >= generation { return }
        let bytes = (0..<8).map { UInt8(truncatingIfNeeded: generation >> (56 - 8 * $0)) }
        try own.write(Data(bytes), to: Self.generationAccount)
    }

    /// Oublie la génération : l'utilisateur a accepté d'ouvrir une base plus ancienne.
    func forgetGeneration() throws {
        try own.delete(Self.generationAccount)
    }

    // MARK: Mettre de côté

    /// Copie toutes les clés à côté du coffre mis de côté (`VaultFolder`), telles qu'elles sont
    /// rangées, celles d'un renouvellement interrompu comprises : les renouveler ensuite ne rend pas ce
    /// coffre illisible. `id` : le nom de ce coffre. Interrompue, se rappelle avec le même : ce qui est
    /// déjà gardé sous ce nom ne change plus.
    func keepAside(as id: UUID = UUID()) throws {
        for slot in [Slot.current, .renewed] {
            for role in Role.allCases {
                let account = slot.account(role) + Self.asideMark + id.uuidString
                guard let data = try read(role, slot), try own.read(account) == nil else { continue }
                try own.store(data, in: account)
            }
        }
        try keepPreviousAside(as: id)
    }

    /// Vrai si une des clés en place n'est pas encore gardée sous ce nom, et qu'aucune autre n'y tient sa
    /// place : la mise de côté de ce coffre a été interrompue.
    func isHalfKept(as id: UUID) throws -> Bool {
        var isMissing = false
        for slot in [Slot.current, .renewed] {
            for role in Role.allCases {
                guard let data = try read(role, slot) else { continue }
                let kept = try own.read(slot.account(role) + Self.asideMark + id.uuidString)
                if let kept, kept != data { return false }
                if kept == nil { isMissing = true }
            }
        }
        return isMissing
    }

    /// Le même, pour les seules clés de remplissage : la base est partie avec l'app, l'instantané et les
    /// dépôts sont restés. Les clés maîtresses n'ouvriraient plus rien.
    func keepAutofillAside(as id: UUID) throws {
        for slot in [Slot.current, .renewed] {
            let account = slot.account(.autofill) + Self.asideMark + id.uuidString
            guard let data = try read(.autofill, slot), try own.read(account) == nil else { continue }
            try own.store(data, in: account)
        }
        try keepPreviousAside(as: id)
    }

    /// Un dépôt pas encore versé a pu être scellé sous la clé d'avant.
    private func keepPreviousAside(as id: UUID) throws {
        let account = Self.previousAutofillAccount + Self.asideMark + id.uuidString
        guard let data = try own.read(Self.previousAutofillAccount), try own.read(account) == nil else { return }
        try own.store(data, in: account)
    }

    /// Les clés de remplissage à essayer sur l'instantané gardé sous ce nom : les siennes, puis toute autre
    /// que le trousseau garde, sauf si `onlyItsOwn`. `failure` : pourquoi aucune des siennes ne s'est ouverte.
    func asideAutofillKeys(
        for id: UUID, with protector: (any KeyProtector)?, onlyItsOwn: Bool = false
    ) throws -> (keys: [[UInt8]], failure: (any Error)?) {
        let names = [Slot.current.account(.autofill), Slot.renewed.account(.autofill), Self.previousAutofillAccount]
        var keys: [[UInt8]] = [], failure: (any Error)?
        func add(_ data: Data?, isOwn: Bool) {
            guard let data else { return }
            do {
                let key = try Self.open(data, with: protector)
                if !keys.contains(key) { keys.append(key) }
            } catch {
                if isOwn { failure = failure ?? error }
            }
        }
        for name in names { add(try own.read(name + Self.asideMark + id.uuidString), isOwn: true) }
        if !keys.isEmpty { failure = nil }
        if onlyItsOwn { return (keys, failure) }
        for other in try asideIDs().subtracting([id]).sorted(by: { $0.uuidString < $1.uuidString }) {
            for name in names { add(try own.read(name + Self.asideMark + other.uuidString), isOwn: false) }
        }
        for slot in [Slot.current, .renewed] { add(try read(.autofill, slot), isOwn: false) }
        add(try own.read(Self.previousAutofillAccount), isOwn: false)
        return (keys, failure)
    }

    /// Libère la place pour d'autres clés, une fois celles-ci gardées (`keepAside`). La clé de remplissage
    /// sert encore aux dépôts pas encore versés.
    func makeRoom() throws {
        try keepPreviousAutofill()
        try clear()
    }

    private func clear() throws {
        for slot in Slot.allCases { try remove(slot) }
        try forgetGeneration()
    }

    /// Les coffres mis de côté dont le trousseau garde au moins une clé.
    func asideIDs() throws -> Set<UUID> {
        Set(try own.accounts().compactMap(Self.asideID))
    }

    private static func asideID(_ account: String) -> UUID? {
        account.range(of: asideMark).flatMap { UUID(uuidString: String(account[$0.upperBound...])) }
    }

    /// Vrai si une clé mise de côté ne se lit qu'après authentification.
    func asideNeedsAuthentication() throws -> Bool {
        try own.accounts().contains { account in
            guard Self.asideID(account) != nil, let data = try own.read(account) else { return false }
            return (try? Self.form(of: data)) == .wrapped
        }
    }

    /// Confie à la Secure Enclave les clés mises de côté avant que le verrouillage biométrique ne soit activé,
    /// et la clé de remplissage d'avant : elle ouvre l'instantané gardé avec elles.
    /// Chacune est remplacée d'un seul geste, une fois sa nouvelle forme ouverte. Interrompu, se rappelle.
    func protectAside(with protector: any KeyProtector) throws {
        for account in try own.accounts()
        where Self.asideID(account) != nil || account == Self.previousAutofillAccount {
            // Une clé abîmée reste telle quelle.
            guard let old = try own.read(account), (try? Self.form(of: old)) == .plain,
                  let key = try? Self.open(old, with: nil)
            else { continue }
            let new = try Self.pack(key, with: protector)
            guard try Self.open(new, with: protector) == key else { throw KeyRingError.verification }
            do {
                try own.store(new, in: account)
            } catch {
                try? own.write(old, to: account)
                throw error
            }
        }
    }

    /// Les séries à essayer sur ce coffre mis de côté : les siennes, puis, si une interruption les a
    /// dispersées, toute autre paire que le trousseau garde. Vide : aucune clé n'est là. Des clés que la
    /// Secure Enclave ne rend pas sont une erreur, et non une absence.
    func asideKeys(for id: UUID, with protector: (any KeyProtector)?) throws -> [Keys] {
        var failure: (any Error)?
        var found: [Role: [[UInt8]]] = [:], series: [Keys] = []
        func open(_ data: Data?, _ role: Role) -> [UInt8]? {
            guard let data else { return nil }
            do {
                let key = try Self.open(data, with: protector)
                if found[role]?.contains(key) != true { found[role, default: []].append(key) }
                return key
            } catch {
                failure = failure ?? error
                return nil
            }
        }
        // La clé de remplissage n'ouvre pas la base : disparue, une autre la remplace.
        func add(_ vault: [UInt8], _ identity: [UInt8], _ autofill: [UInt8]?) {
            let keys = Keys(vault: vault, identity: identity, autofill: autofill ?? Keys.random().autofill)
            guard (try? keys.check()) != nil else { return }
            if !series.contains(where: { $0.vault == vault && $0.identity == identity }) { series.append(keys) }
        }
        let marks = [id] + (try asideIDs()).subtracting([id]).sorted { $0.uuidString < $1.uuidString }
        for mark in marks {
            for slot in [Slot.current, .renewed] {
                func kept(_ role: Role) throws -> [UInt8]? {
                    open(try own.read(slot.account(role) + Self.asideMark + mark.uuidString), role)
                }
                let (vault, identity, autofill) = try (kept(.vault), kept(.identity), kept(.autofill))
                if mark == id, let vault, let identity { add(vault, identity, autofill) }
            }
        }
        // Le coffre neuf a pu garder les clés de celui qu'il remplace.
        for slot in [Slot.current, .renewed] {
            for role in Role.allCases { _ = open(try read(role, slot), role) }
        }
        for vault in (found[.vault] ?? []).prefix(8) {
            for identity in (found[.identity] ?? []).prefix(8) { add(vault, identity, nil) }
        }
        if series.isEmpty, let failure { throw failure }
        return series
    }

    /// Met cette série à la place des clés actuelles, que `keepAside` a déjà gardées. Interrompue, se
    /// rappelle.
    func replace(with keys: Keys, protector: (any KeyProtector)?) throws {
        try keys.check()
        try makeRoom()
        for role in Role.allCases { try lay(keys[role], role, .current, with: protector) }
    }

    /// Efface les clés mises de côté, avec leur coffre.
    func eraseAside() throws {
        for account in try own.accounts() where account.contains(Self.asideMark) { try own.delete(account) }
    }

    /// Efface celles de ce coffre.
    func eraseAside(_ id: UUID) throws {
        for account in try own.accounts() where Self.asideID(account) == id { try own.delete(account) }
    }

    private static let asideMark = ".aside-"

    // MARK: Effacer

    /// Efface toutes les clés de cet appareil : le coffre ne s'ouvrira plus. À n'appeler que pour
    /// un effacement demandé, ou quand `VaultFolder` dit que l'installation est neuve.
    func erase() throws {
        for slot in Slot.allCases { try remove(slot) }
        try own.delete(Self.previousAutofillAccount)
        try forgetGeneration()
    }

    // MARK: Extension

    /// La clé de remplissage, seule clé que l'extension puisse lire. Le plus souvent une ; deux
    /// pendant un renouvellement, à essayer dans l'ordre sur l'instantané.
    static func autofillKeys(
        in shared: any KeychainAccess = KeychainItems(service: service), with protector: (any KeyProtector)?
    ) throws -> [[UInt8]] {
        guard let data = try shared.read(Slot.current.account(.autofill)) else { throw KeyRingError.absent }
        var keys = [try open(data, with: protector)]
        if let data = try shared.read(Slot.renewed.account(.autofill)),
           let key = try? open(data, with: protector), key != keys[0] {
            keys.append(key)
        }
        return keys
    }

    /// Vrai si l'extension doit demander une authentification pour lire la clé de remplissage.
    static func autofillNeedsAuthentication(
        in shared: any KeychainAccess = KeychainItems(service: service)
    ) throws -> Bool {
        guard let data = try shared.read(Slot.current.account(.autofill)) else { throw KeyRingError.absent }
        return try form(of: data) == .wrapped
    }

    // MARK: Rangement

    private enum Form: UInt8 {
        case plain = 1
        case wrapped = 2
    }

    private enum Slot: String, CaseIterable {
        case current = ""
        case renewed = ".new"
        case copy = ".copy"

        func account(_ role: Role) -> String { role.rawValue + rawValue }
    }

    private func store(for role: Role) -> any KeychainAccess {
        role == .autofill ? shared : own
    }

    private func accounts() throws -> [Role: Set<String>] {
        let own = Set(try self.own.accounts()), shared = Set(try self.shared.accounts())
        return [.vault: own, .identity: own, .autofill: shared]
    }

    private func read(_ role: Role, _ slot: Slot) throws -> Data? {
        try store(for: role).read(slot.account(role))
    }

    private func write(_ data: Data, _ role: Role, _ slot: Slot) throws {
        try store(for: role).write(data, to: slot.account(role))
    }

    private func remove(_ slot: Slot) throws {
        for role in Role.allCases { try store(for: role).delete(slot.account(role)) }
    }

    private func load(_ slot: Slot, with protector: (any KeyProtector)?) throws -> Keys {
        func key(_ role: Role) throws -> [UInt8] {
            guard let data = try read(role, slot) else { throw KeyRingError.incomplete }
            return try Self.open(data, with: protector)
        }
        return try Keys(vault: key(.vault), identity: key(.identity), autofill: key(.autofill))
    }

    /// Range une clé, la relit et l'ouvre. Rend ce qui est rangé.
    @discardableResult
    private func lay(_ key: [UInt8], _ role: Role, _ slot: Slot, with protector: (any KeyProtector)?) throws -> Data {
        var data = try Self.pack(key, with: protector)
        defer { data.wipe() }
        try write(data, role, slot)
        guard let stored = try read(role, slot), stored == data,
              try Self.open(stored, with: protector) == key
        else { throw KeyRingError.verification }
        return stored
    }

    private func requireReady() throws {
        switch try state() {
        case .ready: return
        case .absent: throw KeyRingError.absent
        case .incomplete: throw KeyRingError.incomplete
        case .renewalInterrupted: throw KeyRingError.renewalPending
        }
    }

    /// Les clés neuves déjà recopiées à la place des actuelles.
    private func promotedRoles() throws -> [Role] {
        try Role.allCases.filter { role in
            guard let renewed = try read(role, .renewed) else { return false }
            return try read(role, .current) == renewed
        }
    }

    private static func pack(_ key: [UInt8], with protector: (any KeyProtector)?) throws -> Data {
        if let protector { return Data([Form.wrapped.rawValue]) + (try protector.wrap(key)) }
        // À sa taille dès le départ : aucune copie de la clé ne reste derrière.
        var data = Data(capacity: 1 + key.count)
        data.append(Form.plain.rawValue)
        data.append(contentsOf: key)
        return data
    }

    private static func form(of data: Data) throws -> Form {
        guard let form = data.first.flatMap(Form.init(rawValue:)) else { throw KeyRingError.damaged }
        return form
    }

    private static func open(_ data: Data, with protector: (any KeyProtector)?) throws -> [UInt8] {
        let key: [UInt8]
        switch try form(of: data) {
        case .plain:
            key = [UInt8](data.dropFirst())
        case .wrapped:
            guard let protector else { throw KeyRingError.authenticationRequired }
            key = try protector.unwrap(Data(data.dropFirst()))
        }
        guard key.count == Keys.length else { throw KeyRingError.damaged }
        return key
    }
}
