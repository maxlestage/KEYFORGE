import Foundation

// Le coffre ouvert, et tout ce que l'app range autour : clés, génération, repère, échange avec
// l'extension, copie d'iCloud, reprise de KeyForge 1.
//
// Tout est synchrone et s'appelle depuis `SessionQueue`, jamais depuis le fil principal. L'app
// peut être tuée entre deux appels, n'importe où : chaque suite d'étapes se rejoue sans rien
// perdre, et `StartupTests` la coupe après chacune.

/// L'emploi à venir du coffre, qui dit ce que l'ouverture a le droit de faire.
enum OpeningRequest: Equatable, Sendable {
    /// Ouvrir le coffre, ou reprendre celui de KeyForge 1. Ne crée jamais de coffre vide.
    case unlock
    /// Le même, sans ces parties de KeyForge 1 : l'utilisateur l'a accepté.
    case skipping(OldParts)
    /// Une installation neuve : créer le coffre.
    case create
    /// Accepter une base plus ancienne que la dernière connue.
    case acceptOlder
    /// Mettre de côté un coffre qui ne s'ouvre pas, et en créer un autre.
    case replace
    /// Revenir à un coffre mis de côté. Celui qui est en place l'est à son tour.
    case returnTo(UUID)
}

/// L'état de la synchronisation, pour les réglages.
struct SyncStatus: Equatable, Sendable {
    enum Mode: Equatable, Sendable {
        case off
        case on
        /// iCloud n'a pas encore apporté la clé du compte. Réessayé à chaque ouverture.
        case waiting
    }

    var mode = Mode.off
    /// La dernière fusion réussie de ce lancement.
    var mergedAt: Date?
    /// Ce qui a été laissé de côté, et pourquoi. Ces éléments restent dans iCloud.
    var ignored: [SyncIgnored] = []
    /// Pourquoi la dernière tentative a échoué. Réessayé au prochain changement.
    var problem: String?
    /// La copie iCloud de KeyForge 1 est encore là.
    var hasOldCopy = false
    /// Pourquoi elle n'a pas pu être lue.
    var oldCopyProblem: String?
}

/// Où sont les clés du coffre.
enum KeyProtection: Equatable, Sendable {
    case none
    case keychain
    case secureEnclave
}

/// Tout ce que l'app sait de son coffre sans l'ouvrir.
struct VaultStatus: Equatable, Sendable {
    var state: StartupState
    var choices: [StartupChoice]
    var protection: KeyProtection
    /// Vrai si ouvrir le coffre demande de s'authentifier, quel que soit le réglage.
    var needsAuthentication: Bool
    var sync: SyncStatus
    /// Des coffres mis de côté occupent encore de la place.
    var hasAside: Bool
    /// Le message de l'erreur qui a arrêté l'ouverture.
    var message: String?
    /// Ce que l'utilisateur a écarté de KeyForge 1, encore là (`VaultStore.resumeKeyForge1`).
    var leftBehind: OldParts = []
}

final class VaultKeeper: @unchecked Sendable {
    struct Services: Sendable {
        var ring = KeyRing()
        var folder: @Sendable () throws -> VaultFolder = { try VaultFolder.standard() }
        var exchange = AutoFillExchange()
        var cloud = CloudSync()
        var old = KeyForge1Store()
        var suggestions: any SuggestionList = SystemSuggestions()
        /// Un par lancement de l'app.
        var launch = VaultKeeper.launch
        /// Appelée avant chaque geste sur le disque ou dans le cœur : les tests y coupent l'app.
        var gate: @Sendable () throws -> Void = {}
    }

    static let launch = UUID()

    /// Ce que l'ouverture a fait.
    struct Opening: Sendable {
        /// Le compte rendu de la reprise, si elle a eu lieu à l'instant.
        var upgrade: MigrationReport?
    }

    private let services: Services
    private var session: KeyForgeSession? {
        didSet { interruption.follow(session) }
    }
    private let interruption = Interruption()
    /// L'authentification qui a ouvert le coffre, oubliée à la fermeture.
    private var grant = OwnerGrant.none
    private var trouble: StartupError?
    /// Les parties de KeyForge 1 que l'utilisateur a voulu écarter, sans que cela suffise à ouvrir.
    private var declined: OldParts = []
    private var sync = SyncStatus()

    /// L'instantané de l'extension ne reflète plus le coffre.
    private(set) var needsSnapshot = false
    /// Des changements attendent d'être fusionnés avec iCloud.
    private(set) var needsSync = false
    /// Un renouvellement à terminer, une fois l'instantané refait.
    private var renewal: Renewal?
    /// Les dépôts que le cœur n'a pas su lire. Gardés dans le trousseau.
    private(set) var refusedDeposits: [UUID] = []

    private enum Renewal {
        /// La base a adopté les clés neuves ; l'extension a pu sceller sous l'ancienne.
        case promote(previousAutofill: [UInt8])
        /// La base a gardé les clés actuelles.
        case abandon
    }

    /// La session ouverte, pour l'arrêter sans passer par la file.
    private final class Interruption: @unchecked Sendable {
        private let lock = NSLock()
        private var current: KeyForgeSession?

        func follow(_ session: KeyForgeSession?) {
            lock.withLock { current = session }
        }

        /// Sous le verrou : la file, qui oublie la session, attend cet instant, et rien ne la retient ensuite.
        func prepareToLock() {
            lock.withLock { current?.prepareToLock() }
        }
    }

    init(_ services: Services) {
        self.services = services
    }

    private var ring: KeyRing { services.ring }
    private var exchange: AutoFillExchange { services.exchange }
    private var cloud: CloudSync { services.cloud }
    private var old: KeyForge1Store { services.old }

    private func shelf() throws -> AsideShelf {
        AsideShelf(ring: ring, folder: try services.folder(), exchange: exchange, gate: services.gate)
    }

    /// Un geste sur le disque ou dans le cœur.
    private func step<T>(_ body: () throws -> T) throws -> T {
        try services.gate()
        return try body()
    }

    // MARK: État

    var isOpen: Bool { session != nil }

    func facts() throws -> StartupFacts {
        let folder = try services.folder()
        let old = try self.old.parts()
        let copy: CloudCopy = switch try cloud.state() {
        case .on: .ready
        case .keyPending: old.contains(.cloud) ? .keyForge1 : .keyPending
        case .off: old.contains(.cloud) ? .keyForge1 : .none
        }
        return StartupFacts(
            folder: try step(folder.status), keys: try ring.state(), old: old,
            progress: try step { try progress(in: folder) }, cloud: copy, hasAside: try !shelf().isEmpty(),
            isReturning: try shelf().isReturning()
        )
    }

    /// L'état à montrer. Une lecture impossible est un état comme un autre, jamais une absence.
    func status() -> VaultStatus {
        do {
            let facts = try self.facts()
            var state = Startup.state(facts)
            // Ce que seule la tentative d'ouverture a pu dire. Une installation neuve le reste.
            if let trouble {
                switch state {
                case .closed, .upgrade: state = .blocked(trouble.trouble)
                case .fresh, .blocked: break
                }
            }
            var sync = sync
            let wish = facts.progress?.sync ?? .undecided
            let isExpected = wish == .wanted || wish == .undecided && facts.cloud == .keyForge1
            sync.mode = facts.cloud == .ready ? .on : isExpected || facts.cloud == .keyPending ? .waiting : .off
            sync.hasOldCopy = facts.old.contains(.cloud)
            return VaultStatus(
                state: state, choices: Startup.choices(state, facts), protection: try protection(facts.keys),
                needsAuthentication: try needsAuthentication(facts), sync: sync,
                hasAside: facts.hasAside, message: trouble?.message,
                leftBehind: facts.old.intersection(facts.progress?.skipped ?? [])
            )
        } catch {
            let state = StartupState.blocked(.unavailable)
            return VaultStatus(
                state: state, choices: [.retry, .exportReport], protection: .none,
                needsAuthentication: false, sync: sync, hasAside: false, message: error.localizedDescription
            )
        }
    }

    private func protection(_ keys: KeyRing.State) throws -> KeyProtection {
        if keys == .absent { return .none }
        return try ring.needsAuthentication() ? .secureEnclave : .keychain
    }

    private func needsAuthentication(_ facts: StartupFacts) throws -> Bool {
        if facts.folder != .new, try ring.needsAuthentication() { return true }
        // Les clés du coffre à remettre en place sont encore de côté.
        if facts.isReturning, try ring.asideNeedsAuthentication() { return true }
        // L'ancienne clé sert à la reprise, puis à la dernière vérification avant de l'effacer.
        let isLeft = (facts.awaitsUpgrade || facts.progress?.isRetired == false)
            && facts.progress?.skipped.contains(.vault) != true
        return try isLeft && old.needsAuthentication()
    }

    /// Ce qu'on peut envoyer pour demander de l'aide : ni titre, ni nom, ni secret.
    func diagnosis() -> String {
        var lines = ["KeyForge, état du coffre"]
        if let trouble {
            lines.append("Arrêt\u{A0}: \(trouble.trouble)")
            lines.append("Message\u{A0}: \(trouble.message)")
        }
        do {
            let facts = try self.facts()
            lines.append("Base\u{A0}: \(facts.folder)")
            lines.append("Clés\u{A0}: \(facts.keys)")
            lines.append("Clés gardées par la Secure Enclave\u{A0}: \(try ring.needsAuthentication())")
            lines.append("KeyForge 1\u{A0}: \(facts.old.each.map(\.label))")
            lines.append("Reprise vérifiée\u{A0}: \(facts.progress?.verifiedIn != nil)")
            lines.append("iCloud\u{A0}: \(facts.cloud)")
            lines.append("Coffres mis de côté\u{A0}: \(try services.folder().aside().count)")
        } catch {
            lines.append("Lecture impossible\u{A0}: \(error.localizedDescription)")
        }
        return lines.joined(separator: "\n")
    }

    // MARK: Au lancement

    /// Efface les copies de travail en clair d'une app tuée, sans rien ouvrir ni demander. Au mieux : le cœur
    /// les efface aussi à l'ouverture.
    func sweepExports() {
        guard session == nil, (try? services.gate()) != nil else { return }
        try? services.folder().sweepExports()
    }

    // MARK: Ouvrir

    /// Ouvre le coffre, et termine ce qui avait été interrompu. En cas d'échec, rien n'est effacé,
    /// et `StartupError` dit ce qui se passe.
    @discardableResult
    func open(_ request: OpeningRequest, with grant: OwnerGrant) throws -> Opening {
        close()
        do {
            let opening = try attempt(request, with: grant)
            (trouble, declined) = (nil, [])
            return opening
        } catch {
            // Lâchée sans rien y écrire de plus : la base se rouvrira.
            forget()
            let stopped = error as? StartupError
                ?? StartupError(trouble: Startup.trouble(for: error), message: error.localizedDescription)
            trouble = stopped
            throw stopped
        }
    }

    private func attempt(_ request: OpeningRequest, with grant: OwnerGrant) throws -> Opening {
        self.grant = grant
        switch request {
        case .returnTo(let id):
            // Un retour coupé se finit d'abord : chaque coffre a alors son nom et ses clés. Au mieux, sinon
            // `beginReturn` prend la suite.
            if try shelf().isReturning() {
                if let opening = try? open(.unlock) {
                    // C'était celui-là.
                    if try !folderHolds(aside: id) { return opening }
                    close()
                } else {
                    forget()
                }
                self.grant = grant
            }
            // La preuve qu'il s'ouvre a été faite avant de fermer l'autre (`checkAside`).
            let wasReadable = if case .closed = Startup.state(try facts()) { trouble == nil } else { false }
            try shelf().beginReturn(to: id, wasReadable: wasReadable)
            trouble = nil
            return try open(.unlock, isReturning: true)
        case .replace where canReplace(Startup.state(try facts())):
            // La panne était peut-être passagère : un coffre qui s'ouvre n'est pas remplacé.
            do {
                return try open(.unlock)
            } catch {
                guard Self.isLasting(Startup.trouble(for: error)) else { throw error }
                forget()
                self.grant = grant
                return try open(.replace)
            }
        case .skipping(let parts):
            // Une autre partie est peut-être illisible aussi, déjà écartée en vain : au plus court, pour
            // reprendre tout ce qui se lit.
            let others = declined.subtracting(parts)
            let tries = (0...others.rawValue).map(OldParts.init).filter(others.isSuperset)
                .sorted { $0.rawValue.nonzeroBitCount < $1.rawValue.nonzeroBitCount }
            var failure: (any Error)?
            for more in tries {
                do {
                    return try open(.skipping(parts.union(more)))
                } catch {
                    guard case .oldDataUnreadable = Startup.trouble(for: error) else { throw error }
                    failure = failure ?? error
                    forget()
                    self.grant = grant
                }
            }
            declined.formUnion(parts)
            throw failure ?? KeyForgeError.locked
        default:
            return try open(request)
        }
    }

    private func folderHolds(aside id: UUID) throws -> Bool { try step(services.folder().asideIDs).contains(id) }

    /// Oublie la dernière panne : elle tenait à une authentification qui ne vaut plus.
    func forgetTrouble() {
        trouble = nil
    }

    /// `isReturning` : l'utilisateur vient de demander ce retour ; s'il ne se fait pas, une erreur le dit.
    private func open(_ request: OpeningRequest, isReturning: Bool = false) throws -> Opening {
        let folder = try services.folder()
        // Un retour interrompu se termine d'abord, sauf si l'utilisateur vient de choisir autre chose.
        var returned: UUID?
        if request == .replace {
            try shelf().dropReturn()
        } else {
            do {
                returned = try finishReturn(in: folder)
            } catch {
                // Le retour vient d'être oublié : le coffre en place, qui n'a pas bougé, s'ouvre.
                guard !isReturning, try !shelf().isReturning() else { throw error }
            }
        }
        var facts = try self.facts()
        // Chaque coffre est à sa place : les règles ordinaires valent de nouveau.
        facts.isReturning = false
        let state = Startup.state(facts)
        var progress = facts.progress ?? UpgradeProgress()
        if request == .replace { progress = UpgradeProgress(sync: progress.sync) }
        if case .skipping(let parts) = request { progress.skipped.formUnion(parts) }

        // 1. La base. Dans une installation neuve, toutes les sources de KeyForge 1 se lisent avant la
        //    moindre écriture. Ailleurs, la base d'abord : une panne de l'ancien coffre ne cache pas la
        //    sienne, et n'empêche pas de la remplacer.
        var sources: KeyForge1Sources?
        switch (request, state) {
        case (.create, .fresh), (.unlock, .upgrade), (.skipping, .upgrade):
            sources = try readOldData(facts.old, progress)
            // L'app a été réinstallée : ce que le remplissage automatique gardait est mis à l'abri d'abord,
            // clé comprise. C'est peut-être tout ce qui reste de l'ancien coffre.
            try shelf().keepLeftovers()
            // Des clés sans base : celles de l'installation précédente, ou d'une création coupée avant la base.
            if facts.keys != .absent { try ring.erase() }
            try create(in: folder, with: try ring.create(with: grant.wrapper))
        case (.replace, _) where canReplace(state):
            try replace(folder, progress)
        case (.unlock, .closed), (.skipping, .closed), (.acceptOlder, .closed):
            if request == .acceptOlder { try shelf().keepNewerLogins() }
            try openExisting(folder, facts, acceptingOlder: request == .acceptOlder)
        case (_, .blocked(let trouble)):
            throw StartupError(trouble: trouble, message: trouble.explanation)
        default:
            throw StartupError(
                trouble: .unavailable, message: "Le coffre de cet appareil n'est pas dans l'état attendu."
            )
        }
        // Absent, le repère se remet à la prochaine ouverture.
        try? step(folder.markInstalled)
        saveGeneration()

        // 2. La reprise, puis les dépôts de l'extension. Une base neuve, ou plus ancienne, n'a peut-être
        //    pas ce qui avait été repris.
        if sources == nil, facts.awaitsUpgrade || request == .replace || request == .acceptOlder {
            sources = try readOldData(facts.old, progress)
        }
        var opening = Opening()
        if let sources {
            opening.upgrade = try upgrade(sources, progress, in: folder)
            saveGeneration()
        }
        if let returned {
            // Ses dépôts ont pu être scellés sous une clé gardée avec lui seulement : elle ne s'efface qu'une
            // fois qu'ils sont versés. Sinon, le retour se termine à la prochaine ouverture.
            if let keys = try? ring.asideAutofillKeys(for: returned, with: grant.protector, onlyItsOwn: true).keys,
               (try? ingestDeposits(alsoUnder: keys)) != nil {
                // Remise à la place d'une plus récente, cette base n'a peut-être pas tout ce que son instantané
                // remplissait encore. Dans le doute, il reste.
                try? shelf().endReturn(to: returned, keepingCopy: (try? isCovered(returned)) != true)
            }
        } else {
            _ = try? ingestDeposits()
        }
        needsSnapshot = true
        needsSync = true
        return opening
    }

    private func isCovered(_ id: UUID) throws -> Bool {
        let snapshot = try step(requireOpen().autofillSnapshot)
        return try shelf().isCovered(id, by: snapshot, key: ring.current(with: grant.protector).autofill, with: grant)
    }

    /// La reprise de KeyForge 1 est à rejouer dans le coffre remis en place : il n'a peut-être pas ce que
    /// l'autre avait repris. Noté avant qu'il ne le soit : l'ancien coffre ne s'efface pas d'ici là.
    private func finishReturn(in folder: VaultFolder) throws -> UUID? {
        guard try shelf().isReturning() else { return nil }
        if var progress = try progress(in: folder), progress.verifiedIn != nil || progress.isRetired {
            (progress.verifiedIn, progress.isRetired) = (nil, false)
            try step { try save(progress, in: folder) }
        }
        return try shelf().finishReturn(with: grant)
    }

    /// Une base neuve ne remplace qu'un coffre que l'on sait illisible.
    private func canReplace(_ state: StartupState) -> Bool {
        let trouble: StartupTrouble
        if case .blocked(let known) = state { trouble = known } else if let known = self.trouble?.trouble {
            trouble = known
        } else {
            return false
        }
        return Self.isLasting(trouble)
    }

    /// Faux si réessayer, ou mettre l'app à jour, suffira.
    private static func isLasting(_ trouble: StartupTrouble) -> Bool {
        switch trouble {
        case .databaseMissing, .databaseDamaged, .databaseOlder, .keysLost, .wrongKeys, .keysRefused: true
        case .databaseNewer, .oldDataUnreadable, .unavailable: false
        }
    }

    private func create(in folder: VaultFolder, with keys: KeyRing.Keys) throws {
        try step(folder.prepare)
        session = try step { try keys.lend { try KeyForgeSession.create(directory: folder.url, keys: $0) } }
        try? step(folder.prepare)
    }

    private func openExisting(_ folder: VaultFolder, _ facts: StartupFacts, acceptingOlder: Bool) throws {
        if facts.keys == .incomplete(missing: [.autofill]) { try ring.replaceAutofill(with: grant.protector) }
        try? step(folder.prepare)
        let known = try knownGeneration()
        let current = try ring.current(with: grant.protector)
        // `current` a pu terminer une promotion commencée.
        let keys = try ring.state()

        func open(_ keys: KeyRing.Keys) throws -> KeyForgeSession {
            try step {
                try keys.lend { keys in
                    if acceptingOlder, let known {
                        return try KeyForgeSession.openAcceptingOlder(
                            directory: folder.url, keys: keys, expectedGeneration: known
                        )
                    }
                    return try KeyForgeSession.open(directory: folder.url, keys: keys, expectedGeneration: known)
                }
            }
        }

        var tried = current
        var triedRenewed = false
        while session == nil {
            do {
                session = try open(tried)
            } catch let error as KeyForgeError {
                switch Startup.remedy(for: error.code, keys: keys, triedRenewed: triedRenewed) {
                case .finishCreation:
                    session = try step { try tried.lend { try KeyForgeSession.create(directory: folder.url, keys: $0) } }
                case .tryRenewedKeys:
                    guard let renewed = try ring.renewed(with: grant.protector) else { throw KeyRingError.incomplete }
                    (tried, triedRenewed) = (renewed, true)
                case .stop(let trouble):
                    throw StartupError(trouble: trouble, message: error.message)
                }
            }
        }
        if keys == .renewalInterrupted {
            renewal = triedRenewed ? .promote(previousAutofill: current.autofill) : .abandon
        }
    }

    /// Un numéro abîmé ne dit plus rien, et n'est pas une clé perdue : la base ouverte en donnera un autre.
    private func knownGeneration() throws -> UInt64? {
        do {
            return try ring.generation()
        } catch KeyRingError.damaged {
            try ring.forgetGeneration()
            return nil
        }
    }

    private func replace(_ folder: VaultFolder, _ progress: UpgradeProgress) throws {
        // Avec lui, de quoi l'ouvrir un jour, et la dernière copie lisible de ses mots de passe.
        let aside = try shelf().setAside(wasReadable: false)
        // Au mieux : sans la clé, ces dépôts ne se liraient pas non plus.
        try? shelf().holdCounters(of: aside, with: grant)
        var keys: KeyRing.Keys
        do {
            keys = try ring.current(with: grant.protector)
            try ring.abandonRenewal()
            try ring.forgetGeneration()
        } catch let error where error is KeyRingError || error is VaultEnclaveError {
            guard error as? KeyRingError != .authenticationRequired else { throw error }
            // Une copie vient d'en être gardée avec le coffre.
            try ring.makeRoom()
            keys = try ring.create(with: grant.wrapper)
        }
        // La reprise de KeyForge 1 est à refaire dans la base neuve.
        try step { try save(progress, in: folder) }
        try create(in: folder, with: keys)
    }

    // MARK: Fermer

    /// Annonce une fermeture, **hors de la file**, et revient aussitôt : une sauvegarde, une vérification,
    /// une restauration ou une relecture des documents en cours s'arrête sans rien laisser, au lieu de faire
    /// attendre `close`. Toujours suivi de `close`, mis en file aussitôt : cette session ne fait plus aucune
    /// opération longue.
    func prepareToClose() {
        interruption.prepareToLock()
    }

    /// Verrouille : le cœur efface clés et secrets de la mémoire. L'instantané et la fusion en
    /// attente sont faits d'abord, au mieux ; sinon la prochaine ouverture s'en charge.
    func close() {
        guard let session else { return forget() }
        _ = catchUp()
        if let generation = try? step(session.lock) { try? ring.saveGeneration(generation) }
        forget()
    }

    private func forget() {
        session = nil
        grant = .none
        renewal = nil
        needsSnapshot = false
        needsSync = false
    }

    // MARK: Se servir du coffre

    /// Ce qu'un appel change, et donc ce qu'il faut refaire ensuite.
    enum Effect: Sendable {
        /// Ni l'extension ni les autres appareils n'ont à le savoir.
        case none
        /// Réglages, projets : à synchroniser.
        case shared
        /// Entrées et coffres : à synchroniser, et l'instantané est à refaire.
        case entries
    }

    /// Un appel au cœur. La génération est rangée si la base a changé, même quand l'appel échoue
    /// après avoir écrit.
    func use<T>(_ effect: Effect, _ body: (KeyForgeSession) throws -> T) throws -> T {
        let session = try requireOpen()
        let before = try session.generation()
        defer {
            if let after = try? session.generation(), after != before {
                saveGeneration()
                if effect != .none { needsSync = true }
                if effect == .entries { needsSnapshot = true }
            }
        }
        return try step { try body(session) }
    }

    private func requireOpen() throws -> KeyForgeSession {
        guard let session else { throw KeyForgeError.locked }
        return session
    }

    /// Un numéro qui n'a pas pu être rangé ne fait qu'affaiblir la détection d'une vieille base,
    /// jusqu'au prochain changement.
    private func saveGeneration() {
        guard let generation = try? session?.generation() else { return }
        try? ring.saveGeneration(generation)
    }

    // MARK: Après l'ouverture, et peu après un changement

    /// Ce que l'interface doit relire.
    struct Changes: Equatable, Sendable {
        var entries = false
        var settings = false
        /// Pourquoi l'extension n'a pas pu être mise à jour.
        var autofillProblem: String?
        /// Pourquoi les clés n'ont pas rejoint la Secure Enclave.
        var protectionProblem: String?
    }

    /// Tout ce qui attend : fusion avec iCloud, instantané et suggestions, fin d'un renouvellement,
    /// clés à confier à la Secure Enclave. Chaque partie est indépendante ; ce qui échoue sera
    /// réessayé.
    func catchUp() -> Changes {
        var changes = Changes()
        guard session != nil else { return changes }
        if needsSync {
            do {
                let merged = try merge()
                (changes.entries, changes.settings) = (merged.entries, merged.settings)
                sync.problem = nil
                needsSync = false
            } catch {
                sync.problem = error.localizedDescription
            }
        }
        if needsSnapshot || renewal != nil {
            do {
                changes.entries = try refreshAutofill() || changes.entries
            } catch {
                changes.autofillProblem = error.localizedDescription
            }
        }
        return changes
    }

    /// Le même, à l'ouverture : l'ancien coffre s'efface s'il le peut, les clés sont protégées.
    func settle() -> Changes {
        var changes = catchUp()
        try? retireOldData()
        try? services.folder().sweepCopies()
        if grant.wrapsKeys, renewal == nil {
            do {
                if let protector = grant.protector { try? ring.protectAside(with: protector) }
                try protectKeys()
            } catch {
                changes.protectionProblem = error.localizedDescription
            }
        }
        return changes
    }

    // MARK: Remplissage automatique

    /// Verse les dépôts de l'extension. Rend ceux qui le sont, maintenant ou auparavant. `keys` : d'autres clés
    /// à essayer.
    private func ingestDeposits(alsoUnder keys: [[UInt8]] = []) throws -> [UUID] {
        let session = try requireOpen()
        let deposits = try exchange.deposits()
        guard !deposits.isEmpty else {
            refusedDeposits = []
            return []
        }
        // Sous la clé actuelle, celle que remplace un renouvellement à terminer, ou celle d'avant.
        var previous: [[UInt8]?] = []
        if case .promote(let key) = renewal { previous.append(key) }
        previous.append(try? ring.previousAutofill(with: grant.protector))
        previous += keys
        var ingested = IngestedDeposits(done: [], refused: [])
        for key in previous {
            ingested = try step {
                try session.ingest(
                    deposits: deposits.map { Deposit(id: $0.id, data: $0.data) },
                    previousKey: key.map { SecretBytes(Data($0)) }
                )
            }
            if ingested.refused.isEmpty { break }
        }
        saveGeneration()
        refusedDeposits = ingested.refused
        needsSnapshot = true
        return ingested.done
    }

    /// Verse les dépôts, réécrit l'instantané, puis efface les dépôts versés et termine un
    /// renouvellement : dans cet ordre, l'extension ne perd jamais de vue ce qu'elle a enregistré.
    private func refreshAutofill() throws -> Bool {
        let session = try requireOpen()
        let before = try session.generation()
        let done = try ingestDeposits()
        let hasChanged = try session.generation() != before
        if hasChanged { needsSync = true }
        let snapshot = try step(session.autofillSnapshot)
        try exchange.writeSnapshot(snapshot)
        try exchange.remove(done)
        switch renewal {
        case .promote:
            try ring.keepPreviousAutofill()
            try ring.promoteRenewal()
        case .abandon: try ring.abandonRenewal()
        case nil: break
        }
        renewal = nil
        needsSnapshot = false
        services.suggestions.replace(with: try step(session.autofillIdentities))
        return hasChanged
    }

    /// Un retour dans l'app, ou une demande de l'utilisateur : d'autres appareils ont pu écrire.
    func requestSync() {
        needsSync = isOpen
    }

    /// Refait l'instantané et les suggestions, même si rien n'a changé : KeyForge vient d'être
    /// activé dans les réglages d'iOS.
    func republishAutofill() throws {
        _ = try refreshAutofill()
    }

    // MARK: Clés

    /// Confie les clés à la Secure Enclave. Sans effet si elles y sont déjà.
    private func protectKeys() throws {
        guard let protector = grant.protector, try !ring.needsAuthentication() else { return }
        try ring.protect(with: protector)
    }

    /// Suit le réglage « Verrouillage biométrique », coffre ouvert ou non.
    func setProtection(_ isProtected: Bool, with grant: OwnerGrant) throws {
        guard try ring.state() != .absent, let protector = grant.protector else { return }
        if isProtected {
            try ring.protect(with: protector)
            // Au mieux : la prochaine ouverture réessaie.
            try? ring.protectAside(with: protector)
        } else {
            try ring.unprotect(with: protector)
        }
        if session != nil { self.grant = grant }
    }

    /// Remplace les trois clés. Coupé n'importe où, l'une des deux séries ouvre la base, et la
    /// prochaine ouverture termine.
    func renewKeys(with protector: (any KeyProtector)?) throws {
        let session = try requireOpen()
        // D'abord ce que l'extension a scellé sous la clé actuelle.
        _ = try refreshAutofill()
        let current = try ring.current(with: protector)
        let new = try ring.prepareRenewal(with: protector)
        try step { try new.lend { try session.rotateKeys(keys: $0) } }
        saveGeneration()
        renewal = .promote(previousAutofill: current.autofill)
        needsSnapshot = true
        // En cas d'échec ici, `catchUp` réessaie : les deux séries sont encore là.
        _ = try refreshAutofill()
    }

    // MARK: Reprise de KeyForge 1

    private func readOldData(_ present: OldParts, _ progress: UpgradeProgress) throws -> KeyForge1Sources {
        do {
            return try old.read(present.union(.settings).subtracting(progress.skipped), with: grant.protector)
        } catch let error as VaultEnclaveError {
            throw StartupError(trouble: .oldDataUnreadable(.vault), message: error.localizedDescription)
        }
    }

    /// Les parties que le cœur ne sait pas lire, toutes, et elles seules.
    private func unreadable(in sources: KeyForge1Sources) -> OldParts {
        let named = (try? step { try unreadableKeyforge1Sources(sources: sources) }) ?? []
        let parts = named.reduce(into: OldParts()) { $0.formUnion($1.source.part) }
        guard parts.isEmpty else { return parts }
        // Le cœur a refusé sans pouvoir dire quoi : tout ce qui lui a été donné est en cause.
        var given: OldParts = []
        if sources.vault != nil { given.insert(.vault) }
        if sources.identity != nil { given.insert(.identity) }
        if sources.cloudVault != nil { given.insert(.cloud) }
        return given.isEmpty ? .settings : given
    }

    /// Verse les données de KeyForge 1 dans le coffre ouvert, et note où en est la reprise.
    private func upgrade(
        _ sources: KeyForge1Sources, _ progress: UpgradeProgress, in folder: VaultFolder
    ) throws -> MigrationReport? {
        let session = try requireOpen()
        var progress = progress
        var report: MigrationReport?
        if sources != KeyForge1Sources() {
            do {
                report = try step { try session.migrateKeyforge1(sources: sources) }
            } catch let error as KeyForgeError where Startup.isUnreadable(error.code) {
                throw StartupError(trouble: .oldDataUnreadable(unreadable(in: sources)), message: error.message)
            }
        }
        // Incomplète, la reprise se rejouera à la prochaine ouverture, et rien n'est effacé.
        progress.verifiedIn = report?.verified ?? true ? services.launch : nil
        progress.isRetired = sources.vault == nil && sources.identity == nil
            && progress.skipped.isDisjoint(with: .local)
        try? step { try save(progress, in: folder) }
        return sources.vault == nil && sources.identity == nil && sources.cloudVault == nil ? nil : report
    }

    /// Reprend ce que l'utilisateur avait écarté : la panne était peut-être passagère. Illisible encore,
    /// cela reste écarté, et en place.
    func resumeSkipped(with grant: OwnerGrant) throws -> MigrationReport? {
        _ = try requireOpen()
        let folder = try services.folder()
        guard var progress = try progress(in: folder), !progress.skipped.isEmpty else { return nil }
        let sources = try old.read(progress.skipped, with: grant.protector)
        progress.skipped = []
        let report = try upgrade(sources, progress, in: folder)
        saveGeneration()
        (needsSnapshot, needsSync) = (true, true)
        return report
    }

    /// Efface l'ancien coffre de cet appareil, sa clé et l'ancienne identité, une fois le nouveau
    /// rouvert lors d'un autre lancement. La reprise est rejouée juste avant : le cœur relit la base
    /// depuis le disque et y retrouve chaque entrée, sinon rien n'est effacé.
    private func retireOldData() throws {
        let session = try requireOpen()
        let folder = try services.folder()
        guard var progress = try progress(in: folder), let launch = progress.verifiedIn,
              launch != services.launch, !progress.isRetired
        else { return }
        let parts = OldParts.local.subtracting(progress.skipped)
        let sources = try old.read(parts, with: grant.protector)
        if sources != KeyForge1Sources() {
            let report = try step { try session.migrateKeyforge1(sources: sources) }
            saveGeneration()
            guard report.verified else { return }
            if report.created + report.updated + report.trashed + report.history > 0 {
                // Quelque chose manquait encore : il attend, à son tour, un autre lancement.
                progress.verifiedIn = services.launch
                needsSnapshot = true
                needsSync = true
                return try step { try save(progress, in: folder) }
            }
        }
        // Même sans coffre, une clé a pu rester d'un effacement interrompu.
        try old.eraseLocal(parts)
        progress.isRetired = progress.skipped.isDisjoint(with: .local)
        try step { try save(progress, in: folder) }
    }

    private func progressFile(_ folder: VaultFolder) -> URL {
        folder.url.deletingLastPathComponent()
            .appendingPathComponent(folder.url.lastPathComponent + ".upgrade", isDirectory: false)
    }

    /// Absent ou abîmé, la reprise est à rejouer : elle n'ajoute rien deux fois. Une lecture
    /// impossible est une erreur : ce que l'utilisateur a choisi serait oublié.
    private func progress(in folder: VaultFolder) throws -> UpgradeProgress? {
        let file = progressFile(folder)
        guard FileManager.default.fileExists(atPath: file.path) else { return nil }
        let data = try Data(contentsOf: file)
        return try? JSONDecoder().decode(UpgradeProgress.self, from: data)
    }

    private func save(_ progress: UpgradeProgress, in folder: VaultFolder) throws {
        let file = progressFile(folder)
        try JSONEncoder().encode(progress).write(to: file, options: .atomic)
        try folder.secure(file)
    }

    private func removeProgress(in folder: VaultFolder) throws {
        let file = progressFile(folder)
        if FileManager.default.fileExists(atPath: file.path) { try FileManager.default.removeItem(at: file) }
    }

    // MARK: Synchronisation

    /// Fusionne avec le trousseau iCloud si le compte synchronise. Dit ce qui a changé ici.
    private func merge() throws -> (entries: Bool, settings: Bool) {
        let session = try requireOpen()
        let known = try cloud.key()
        if known != nil { try updateProgress { $0.sync = .settled } }
        guard let key = try known ?? adoptKey() else {
            sync.ignored = []
            guard try session.isSyncing() else { return try mergeOldCopy() }
            // La clé a disparu : la synchronisation a été coupée depuis un autre appareil.
            try step(session.leaveSync)
            saveGeneration()
            needsSnapshot = true
            return (false, false)
        }
        let report = try absorb(key)
        try publish(report)
        sync.mergedAt = Date()
        return (report.received + report.deleted > 0, report.settings)
    }

    /// Reçoit tout ce que le compte contient, sans rien y écrire.
    private func absorb(_ key: [UInt8]) throws -> SyncReport {
        let session = try requireOpen()
        let elements = try cloud.all().map { SyncElement(name: $0.name, value: $0.data) }
        let shared = try old.cloud.sources()
        var sources = KeyForge1Sources()
        if let key = shared.key, key.count == CloudSync.keyLength {
            sources.cloudKey = SecretBytes(Data(key))
            sources.cloudVault = shared.vault.map { SecretBytes($0) }
        }
        let report = try step { try session.sync(key: SecretBytes(Data(key)), elements: elements, sources: sources) }
        saveGeneration()
        if report.autofill { needsSnapshot = true }
        sync.ignored = report.ignored
        sync.oldCopyProblem = report.keyforge1?.message
        return report
    }

    /// Écrit ce que la fusion publie, puis efface ce qu'elle retire. Un élément refusé par le
    /// trousseau n'empêche pas les autres de partir ; rien n'est retiré s'il en manque un.
    private func publish(_ report: SyncReport) throws {
        var failure: (any Error)?
        for element in report.publish {
            do {
                try cloud.write([CloudSync.Item(name: element.name, data: element.value)])
            } catch {
                failure = failure ?? error
            }
        }
        if let failure { throw failure }
        try cloud.remove(report.unpublish)
    }

    /// La clé à employer quand le trousseau n'en a pas et que la synchronisation est voulue, par
    /// l'utilisateur ou parce que KeyForge 1 synchronisait déjà ce compte. `nil` : elle ne l'est pas,
    /// ou il faut attendre celle du compte.
    private func adoptKey() throws -> [UInt8]? {
        let oldKey = try old.cloud.sources().key.map { SecretBytes(Data($0)) }
        switch try progress(in: services.folder())?.sync ?? .undecided {
        case .wanted: break
        case .undecided where oldKey != nil: break
        default: return nil
        }
        let elements = try cloud.all().map { SyncElement(name: $0.name, value: $0.data) }
        guard let proposed = try step({ try proposeSyncKey(keyforge1CloudKey: oldKey, elements: elements) }) else {
            return nil
        }
        let common: [UInt8]
        do {
            common = try cloud.enable(proposing: [UInt8](proposed.value), matchesItems: !elements.isEmpty)
        } catch CloudSyncError.keyPending {
            return nil
        }
        try updateProgress { $0.sync = .settled }
        return common
    }

    /// Synchronisation coupée, KeyForge 1 encore en service sur un autre appareil : sa copie d'iCloud
    /// est relue à chaque ouverture, tant qu'elle existe.
    private func mergeOldCopy() throws -> (entries: Bool, settings: Bool) {
        let session = try requireOpen()
        sync.oldCopyProblem = nil
        let skipped = try progress(in: services.folder())?.skipped ?? []
        guard !skipped.contains(.cloud), try old.cloud.sources().isComplete else { return (false, false) }
        let sources = try old.read(.cloud, with: nil)
        do {
            let report = try step { try session.migrateKeyforge1(sources: sources) }
            saveGeneration()
            let hasChanged = report.created + report.updated + report.trashed > 0
            if hasChanged { needsSnapshot = true }
            return (hasChanged, false)
        } catch let error as KeyForgeError where Startup.isUnreadable(error.code) {
            sync.oldCopyProblem = error.message
            return (false, false)
        }
    }

    /// Active la synchronisation pour le compte. L'état dit ensuite si elle l'est, ou s'il faut
    /// attendre la clé d'un autre appareil.
    func enableSync() throws {
        _ = try requireOpen()
        try updateProgress { $0.sync = .wanted }
        needsSync = true
    }

    /// Coupe la synchronisation pour tout le compte et efface la copie d'iCloud. Chaque appareil
    /// garde son coffre. Ce qu'elle contient est d'abord reçu ici : un appareil perdu depuis a pu y
    /// laisser ce que lui seul avait. Si tout ne se lit pas, `CloudSyncError.unread` le dit et rien
    /// n'est effacé, à moins que l'utilisateur ne l'accepte (`evenUnread`).
    func disableSync(erasingOldCopy: Bool, evenUnread: Bool = false) throws {
        let session = try requireOpen()
        if !evenUnread { try receiveAll(includingOldCopy: erasingOldCopy) }
        try updateProgress { $0.sync = .settled }
        try cloud.eraseAll()
        if erasingOldCopy { try old.eraseCloud() }
        try step(session.leaveSync)
        saveGeneration()
        needsSnapshot = true
        needsSync = false
        sync = SyncStatus()
    }

    private func receiveAll(includingOldCopy: Bool) throws {
        do {
            if let key = try cloud.key() {
                // Ce qui est trop grand, ou ne s'encode pas, n'est que sur cet appareil.
                let unread = try absorb(key).ignored.map(\.reason).filter { $0 != .tooLarge && $0 != .unfaithful }
                guard unread.isEmpty else {
                    let reasons = Set(unread.map(\.label)).sorted().joined(separator: ", ")
                    throw CloudSyncError.unread("Une partie de la copie d'iCloud ne se lit pas ici\u{A0}: \(reasons).")
                }
            } else if try cloud.state() != .off {
                throw CloudSyncError.unread("iCloud n'a pas encore apporté la clé de ce qu'il contient.")
            }
            if includingOldCopy { try receiveOldCopy() }
        } catch CloudSyncError.damagedKey {
            throw CloudSyncError.unread(CloudSyncError.damagedKey.localizedDescription)
        } catch let error as StartupError {
            throw CloudSyncError.unread(error.message)
        } catch let error as KeyForgeError where Startup.isUnreadable(error.code) {
            throw CloudSyncError.unread(error.message)
        }
    }

    /// Efface la copie que KeyForge 1 partageait par iCloud. Ce qu'elle contient est d'abord
    /// fusionné dans ce coffre ; si ce n'est pas possible, rien n'est effacé, à moins que
    /// l'utilisateur n'accepte de la perdre sans qu'elle ait été lue (`evenUnread`).
    func eraseOldCopy(evenUnread: Bool) throws {
        if !evenUnread { try receiveOldCopy() }
        try old.eraseCloud()
    }

    /// Verse l'ancienne copie d'iCloud dans ce coffre, et s'assure qu'elle y est tout entière.
    private func receiveOldCopy() throws {
        func refuse(_ message: String) -> StartupError {
            StartupError(trouble: .oldDataUnreadable(.cloud), message: message)
        }
        let copy = try old.cloud.sources()
        if copy.isAbsent { return }
        // La clé partie, un coffre qui arriverait ensuite serait illisible.
        guard copy.isComplete else { throw refuse("La copie d'iCloud n'est pas encore arrivée en entier sur cet appareil.") }
        let sources = try old.read(.cloud, with: nil)
        do {
            let report = try use(.entries) { try $0.migrateKeyforge1(sources: sources) }
            guard report.verified, try old.cloud.sources() == copy else {
                throw refuse("La copie d'iCloud n'a pas été relue en entier dans ce coffre\u{A0}: elle n'a pas été effacée.")
            }
        } catch let error as KeyForgeError where Startup.isUnreadable(error.code) {
            throw refuse(error.message)
        }
    }

    private func updateProgress(_ change: (inout UpgradeProgress) -> Void) throws {
        let folder = try services.folder()
        let known = try progress(in: folder) ?? UpgradeProgress()
        var progress = known
        change(&progress)
        if progress != known { try step { try save(progress, in: folder) } }
    }

    /// La clé du compte, pour `checkReadyToRestore`.
    func syncKey() throws -> SecretBytes? {
        try cloud.key().map { SecretBytes(Data($0)) }
    }

    // MARK: Coffres mis de côté

    func asideVaults() throws -> [AsideVault] { try shelf().list() }

    /// Prouve que ce coffre s'ouvre, sans rien changer : à faire avant `OpeningRequest.returnTo`.
    /// Le coffre ouvert reçoit au passage ce que l'extension a enregistré : ce serait versé dans l'autre.
    func checkAside(_ id: UUID, with grant: OwnerGrant) throws {
        _ = try shelf().keys(for: id, with: grant)
        if isOpen { _ = try? refreshAutofill() }
    }

    func asideContents(_ id: UUID, with grant: OwnerGrant) throws -> AsideContents {
        try shelf().contents(of: id, with: grant)
    }

    /// Efface un coffre mis de côté, avec ses clés, à la demande de l'utilisateur. Refusé tant qu'aucun
    /// autre n'est en place, ou que celui-là est en panne : c'est peut-être le seul.
    func eraseAside(_ id: UUID) throws {
        guard case .closed(let interruption) = status().state, interruption != .returning else {
            throw StartupError(
                trouble: .unavailable, message: "Aucun autre coffre en état n'est en place\u{A0}: celui-ci n'a pas été effacé."
            )
        }
        try shelf().erase(id)
    }

    // MARK: Identifiants retrouvés

    /// Les instantanés gardés dont les identifiants ne peuvent que se reprendre, celui de l'installation
    /// précédente d'abord, sauf ceux que l'utilisateur a déjà vus. Coffre ouvert, donc après
    /// authentification s'il en fallait une ; aucun nom n'est rendu.
    func leftCopy(except seen: Set<UUID>) throws -> LeftCopy? {
        _ = try requireOpen()
        let copies = try shelf().list().filter { $0.needsImport && !seen.contains($0.id) }
        for copy in copies.filter(\.isReinstall) + copies.filter({ !$0.isReinstall }) {
            let count = try? countLogins(copy.id)
            // Un coffre vide avait aussi un instantané : il n'y a rien à proposer.
            if count != 0 { return LeftCopy(id: copy.id, count: count, isReinstall: copy.isReinstall, hasDatabase: copy.hasDatabase) }
        }
        return nil
    }

    private func countLogins(_ id: UUID) throws -> Int {
        let copy = try shelf().copy(id, with: grant)
        for key in copy.keys {
            guard let reader = try? step({
                try AutofillReader.open(key: SecretBytes(Data(key)), snapshot: copy.snapshot, deposits: copy.deposits)
            }) else { continue }
            var found = Set(try reader.identities().map(\.item))
            for wanted in AutofillWanted.allCases {
                let list = try reader.list(wanted: wanted, services: [], text: "")
                found.formUnion((list.suggested + list.others).map(\.id))
            }
            return found.count
        }
        throw copy.refusal
    }

    /// Reprend dans le coffre ouvert les identifiants d'un instantané gardé, et ses dépôts. `home` reçoit ce
    /// qui est neuf ; `nil`, ou disparu depuis : le premier coffre. Avant : `checkReadyToRestore`.
    ///
    /// La refaire ne change rien. L'instantané repris reste : l'effacer est un choix (`eraseAside`).
    func importCopy(_ id: UUID, into home: UUID?, with grant: OwnerGrant) throws -> CopyReport {
        let copy = try shelf().copy(id, with: grant)
        let isLast = try !step(services.folder().asideIDs).contains(id)
        // Un dépôt scellé sous l'ancienne clé a pu arriver après la mise de côté : l'extension était ouverte.
        let own = Set(copy.deposits.map(\.id))
        let late = try exchange.deposits().filter { !own.contains($0.id) }.map { Deposit(id: $0.id, data: $0.data) }
        var result: AutofillImport?
        for key in copy.keys where result == nil {
            do {
                result = try use(.entries) { session in
                    let vaults = try session.vaults()
                    guard let vault = vaults.first(where: { $0.id == home }) ?? vaults.first else { throw KeyForgeError.locked }
                    return try session.importAutofill(
                        key: SecretBytes(Data(key)), snapshot: copy.snapshot, deposits: copy.deposits + late, vault: vault.id
                    )
                }
            } catch let error as KeyForgeError where error.code == .wrongKey {
                continue
            } catch let error as KeyForgeError {
                throw CopyTrouble(error) ?? error
            }
        }
        guard var found = result else { throw copy.refusal }
        // Scellés sous une autre clé que l'instantané : celle d'avant un renouvellement.
        for key in copy.keys where !found.deposits.refused.isEmpty {
            let refused = Set(found.deposits.refused)
            let rest = try use(.entries) {
                try $0.ingest(
                    deposits: (copy.deposits + late).filter { refused.contains($0.id) }, previousKey: SecretBytes(Data(key))
                )
            }
            found.deposits.done += rest.done
            found.deposits.refused = rest.refused
        }
        // La génération est rangée (`use`). Le nouvel instantané ensuite, et les dépôts versés s'effacent en
        // dernier. En cas d'échec ici, rien n'est perdu : ils restent, et l'instantané sera refait.
        needsSnapshot = true
        let isPublished = (try? refreshAutofill()) != nil
        if isPublished, found.verified {
            try? exchange.remove(found.deposits.done)
            // Son coffre est encore là, en panne : si l'on y revient, il attend toujours les siens.
            if isLast { try? exchange.removeAside(found.deposits.done, of: id) }
        }
        return CopyReport(
            id: id, found: found, unreadableDeposits: found.deposits.refused.count { own.contains($0) }, isLast: isLast
        )
    }

    // MARK: Effacer

    /// Efface tous les coffres mis de côté, puis les clés gardées avec eux.
    func eraseAside() throws { try shelf().eraseAll() }

    /// Efface tout de cet appareil : coffre, clés, échange avec l'extension, restes de KeyForge 1.
    /// `includingCloud` : la copie d'iCloud aussi, pour tout le compte ; sinon, un coffre recréé ici
    /// la retrouvera.
    ///
    /// La base part après tout ce qui porte encore un mot de passe : coupé avant, l'app a toujours un coffre
    /// à montrer, et ne se dit pas neuve en gardant quelque chose. Les clés, sans base, n'ouvrent rien.
    func eraseEverything(includingCloud: Bool) throws {
        if let session { _ = try? session.lock() }
        forget()
        let folder = try services.folder()
        if includingCloud {
            try cloud.eraseAll()
            try old.eraseCloud()
        }
        try old.eraseLocal()
        // Un retour commencé n'a plus d'objet, et ne doit pas survivre à ce qui suit.
        try shelf().dropReturn()
        try shelf().eraseAll()
        try exchange.erase()
        services.suggestions.clear()
        try step(folder.erase)
        try ring.erase()
        try step { try removeProgress(in: folder) }
        trouble = nil
        refusedDeposits = []
        sync = SyncStatus()
    }
}

extension KeyForge1Source {
    /// La partie à écarter pour s'en passer. Une clé ne sert qu'à son coffre.
    var part: OldParts {
        switch self {
        case .vault, .key: .vault
        case .cloudVault, .cloudKey: .cloud
        case .identity: .identity
        case .settings: .settings
        }
    }
}

extension KeyRing.Keys {
    /// La même série, telle que le cœur la reçoit.
    var forCore: SessionKeys {
        SessionKeys(
            vault: SecretBytes(Data(vault)), identity: SecretBytes(Data(identity)),
            autofill: SecretBytes(Data(autofill))
        )
    }

    /// La prête au cœur le temps d'un appel, où il en prend sa copie, puis efface celle-ci.
    func lend<T>(_ body: (SessionKeys) throws -> T) rethrows -> T {
        var keys = forCore
        defer { keys.wipe() }
        return try body(keys)
    }
}

extension KeyForgeError {
    static let locked = KeyForgeError.Core(code: .locked, message: "Le coffre est verrouillé.")
}
