import Foundation
import Observation

/// Le coffre, pour les vues : son état, et chaque geste.
///
/// Les vues ne parlent qu'à cet objet et à `AppSettings`. Le cœur est appelé dans `SessionQueue`,
/// par `VaultKeeper`. Les listes sont des résumés sans secret ; une entrée entière ne se lit
/// (`item(_:)`) qu'au moment de la montrer, et la vue l'oublie en se fermant.
///
/// Recharger une liste : `.task(id: Demande(query, store.revision)) { … try await store.items(query) }`.
@MainActor
@Observable
final class VaultStore {
    enum Phase: Equatable {
        /// Au lancement, le temps de regarder ce que l'appareil contient.
        case starting
        /// Fermé. `status` dit ce qu'il faut proposer.
        case closed
        case working(Work)
        /// En arrière-plan, dans le délai accordé par la politique. Le cœur est fermé ; garder la
        /// saisie en cours, masquée. Suivent `open` ou `closed`.
        case suspended
        case open
    }

    enum Work: Equatable {
        case authenticating
        case opening
        /// La reprise de KeyForge 1.
        case upgrading
    }

    private(set) var phase = Phase.starting
    /// Ce que l'app sait du coffre sans l'ouvrir : état, choix à proposer, clés, synchronisation.
    /// `nil` au lancement seulement.
    private(set) var status: VaultStatus?
    /// Les coffres et leurs nombres d'entrées. Vide quand le coffre est fermé.
    private(set) var vaults: [VaultSummary] = []
    /// Augmente dès que le contenu a pu changer, ici ou par un autre appareil.
    private(set) var revision = 0

    /// Le compte rendu de la reprise de KeyForge 1, à montrer une fois (`dismissUpgradeReport`).
    private(set) var upgradeReport: MigrationReport?
    /// Pourquoi le remplissage automatique n'est pas à jour. Réessayé au prochain changement.
    private(set) var autofillProblem: String?
    /// Pourquoi les clés ne sont pas dans la Secure Enclave, alors que le verrouillage est actif.
    private(set) var protectionProblem: String?
    /// Compte les choix faits sur le verrouillage biométrique : le compte rendu d'une ouverture commencée
    /// avant le dernier ne parle plus du réglage en cours.
    @ObservationIgnored private var protectionChoices = 0
    /// Les enregistrements de l'extension que le coffre n'a pas su lire. Ils sont gardés.
    private(set) var unreadableDeposits = 0

    /// Comment a fini une restauration que la fermeture du coffre a cachée : son écran n'était plus là pour
    /// le dire.
    private(set) var unseenRestore: String?

    /// Des identifiants retrouvés sans leur coffre, à proposer : `importCopy`, `postponeCopy` ou `eraseCopy`.
    private(set) var leftCopy: LeftCopy?
    /// Le compte rendu de leur reprise, à montrer une fois (`dismissCopyReport`). Il ne nomme rien : il reste
    /// quand le coffre se ferme.
    private(set) var copyReport: CopyReport?

    var isOpen: Bool { phase == .open }
    /// Vrai tant que ce qui vient du coffre reste à l'écran : ouvert, ou un instant en arrière-plan.
    var showsContent: Bool { phase == .open || phase == .suspended }

    private let settings: AppSettings
    private let owner: any OwnerAuthentication
    private let queue = SessionQueue()
    private let keeper: VaultKeeper
    private let reminders: ReminderPlanner
    /// Le temps de regrouper plusieurs changements avant d'écrire l'instantané et de fusionner.
    private let groupingDelay: Duration

    @ObservationIgnored private var grant = OwnerGrant.none
    @ObservationIgnored private var times: SessionTimes?
    @ObservationIgnored private var lastAuthenticatedAt: Date?
    /// Change à chaque fermeture, et chaque fois que l'app est quittée : ce qui a été lu avant n'est plus rendu.
    @ObservationIgnored private var epoch = 0
    @ObservationIgnored private var isInBackground = false
    @ObservationIgnored private var catchUpTask: Task<Void, Never>?
    @ObservationIgnored private var lockTask: Task<Void, Never>?

    init(
        settings: AppSettings, services: VaultKeeper.Services = VaultKeeper.Services(),
        owner: any OwnerAuthentication = DeviceOwner(), reminders: any ReminderCenter = NoReminders(),
        groupingDelay: Duration = .seconds(2)
    ) {
        self.settings = settings
        self.owner = owner
        self.groupingDelay = groupingDelay
        keeper = VaultKeeper(services)
        self.reminders = ReminderPlanner(settings: settings, center: reminders)
        // Avant toute ouverture : une copie en clair ne survit pas à une app tuée.
        queue.submit { [keeper] in keeper.sweepExports() }
        settings.onSharedChange = { [weak self] in self?.scheduleCatchUp() }
    }

    // MARK: Regarder

    /// Relit l'état sans rien ouvrir : au lancement, et au retour dans l'app.
    func refresh() async {
        let keeper = keeper
        let (status, deposits) = await queue.value { (keeper.status(), keeper.refusedDeposits.count) }
        // Une valeur inchangée ne redessine rien.
        if status != self.status { self.status = status }
        if deposits != unreadableDeposits { unreadableDeposits = deposits }
        if phase == .starting { phase = .closed }
    }

    /// Un texte à partager pour demander de l'aide : ni titre, ni nom, ni secret.
    func diagnosis() async -> String {
        let keeper = keeper
        return await queue.value { keeper.diagnosis() }
    }

    func dismissUpgradeReport() { upgradeReport = nil }

    // MARK: Ouvrir

    /// Ouvre le coffre, après Face ID, Touch ID ou le code si le réglage ou les clés le demandent.
    /// Reprend KeyForge 1 et répare ce qui avait été interrompu, sous la même authentification.
    ///
    /// Faux : refusé par l'utilisateur, installation neuve (`proceed(with: .start)` la commence), ou
    /// échec ; `status` dit alors quoi proposer. Sans effet si le coffre est déjà ouvert.
    @discardableResult
    func unlock() async -> Bool {
        if phase == .open { return true }
        // Relu à chaque fois : juste après un verrouillage, l'état affiché est encore celui d'avant l'ouverture.
        await refresh()
        if phase == .open { return true }
        if case .fresh = status?.state { return false }
        return await open(.unlock)
    }

    /// Fait ce que `choice` annonce. `acceptOlder`, et tout choix qui `replacesVault`, se confirment
    /// d'abord. Vrai si le coffre est ouvert : après `restoreBackup`, montrer la restauration.
    @discardableResult
    func proceed(with choice: StartupChoice) async -> Bool {
        await refresh()
        var isFresh = false
        if case .fresh = status?.state { isFresh = true }
        switch choice {
        case .unlock, .retry:
            return await unlock()
        case .start:
            return await open(.create)
        case .resumeFromCloud, .restoreBackup, .resumeFromKeyForge1, .startOver:
            return await open(isFresh ? .create : .replace)
        case .acceptOlder:
            return await open(.acceptOlder)
        case .continueWithout(let parts):
            return await open(.skipping(parts))
        case .showAside, .updateApp, .exportReport:
            return false
        }
    }

    private func open(_ request: OpeningRequest) async -> Bool {
        guard phase == .closed, let status else { return false }
        guard let grant = await authorizeOpening(
            status, asks: settings.biometricLock, reason: "Déverrouillez votre coffre KeyForge"
        ) else { return false }
        return await open(request, with: grant, status)
    }

    /// `nil` : l'utilisateur a refusé. La phase est alors revenue à `closed`.
    private func authorizeOpening(_ status: VaultStatus, asks: Bool, reason: String) async -> OwnerGrant? {
        guard asks || status.needsAuthentication else { return OwnerGrant.none }
        phase = .working(.authenticating)
        guard let protector = await owner.authenticate(reason: reason) else {
            settings.unlockRefusals += 1
            phase = .closed
            return nil
        }
        lastAuthenticatedAt = Date()
        return OwnerGrant(protector: protector, wrapsKeys: settings.biometricLock && owner.canProtectKeys)
    }

    /// `status` nul : une réouverture au retour d'arrière-plan. La phase reste `suspended`.
    private func open(_ request: OpeningRequest, with grant: OwnerGrant, _ status: VaultStatus?) async -> Bool {
        if let status { phase = .working(Self.isUpgrade(status) ? .upgrading : .opening) }
        let keeper = keeper, refusals = settings.unlockRefusals, isReopening = status == nil
        do {
            let (opening, isLogged, vaults) = try await queue.runToTheEnd {
                let opening = try keeper.open(request, with: grant)
                let isLogged = refusals > 0
                    && (try? keeper.use(.none) { try $0.logUnlockFailures(count: refusals) }) != nil
                return (opening, isLogged, try keeper.use(.none) { try $0.vaults() })
            }
            // Pas encore inscrites, elles attendent l'ouverture suivante. Aucune ne s'ajoute pendant celle-ci.
            if isLogged { settings.unlockRefusals = 0 }
            // Verrouillé pendant qu'il se rouvrait : il ne se montre pas. `lock` a mis sa fermeture en file
            // après l'ouverture ; une ouverture demandée depuis, elle, passe après la fermeture.
            guard !isReopening || showsContent else { return false }
            if let report = opening.upgrade { upgradeReport = report }
            self.vaults = vaults
            self.grant = grant
        } catch {
            guard !isReopening || showsContent else { return false }
            phase = .closed
            // Au retour d'arrière-plan, l'authentification gardée a pu expirer : le coffre est verrouillé,
            // pas en panne. S'il l'est, le déverrouiller le dira.
            queue.submit {
                keeper.close()
                if isReopening { keeper.forgetTrouble() }
            }
            await refresh()
            return false
        }
        epoch += 1
        revision += 1
        phase = .open
        let now = Date()
        times = SessionTimes(unlockedAt: times?.unlockedAt ?? now, lastActivityAt: now)
        // L'app a été quittée pendant l'ouverture.
        if isInBackground {
            enterBackground()
            return false
        }
        watchDelays()
        // Compté ici : la suite peut ne commencer qu'après un nouveau choix.
        let choices = protectionChoices
        Task { await settle(choices) }
        return true
    }

    private static func isUpgrade(_ status: VaultStatus) -> Bool {
        switch status.state {
        case .upgrade, .closed(.upgrade), .blocked(.oldDataUnreadable): true
        default: false
        }
    }

    // MARK: Fermer

    /// Verrouille tout de suite. Une opération longue s'arrête sans rien laisser ; ce qui était demandé
    /// d'autre s'achève, puis le cœur efface clés et secrets de la mémoire.
    func lock() {
        guard phase == .open || phase == .suspended else { return }
        leave()
        phase = .closed
        vaults = []
        grant = .none
        times = nil
        lastAuthenticatedAt = nil
        // En arrière-plan aussi : le coffre était peut-être en train de se rouvrir.
        closeKeeper()
        Task { await refresh() }
    }

    private func leave() {
        epoch += 1
        leftCopy = nil
        catchUpTask?.cancel()
        catchUpTask = nil
        lockTask?.cancel()
        lockTask = nil
    }

    /// À la suite de ce qui est en file. L'opération longue qui la tient s'arrête, au lieu de faire attendre.
    private func closeKeeper() {
        let keeper = keeper
        keeper.prepareToClose()
        queue.submit { keeper.close() }
    }

    /// À appeler quand la scène passe en arrière-plan. Le cœur se ferme toujours ; si la politique
    /// accorde un délai, revenir à temps rouvre le coffre sans rien redemander.
    func enterBackground() {
        isInBackground = true
        // Coffre fermé aussi : on regardait peut-être dans un coffre mis de côté.
        epoch += 1
        // Repartie avant la fin de la réouverture : le délai court depuis ce départ-ci.
        if phase == .suspended, times?.backgroundSince == nil { times?.backgroundSince = Date() }
        guard phase == .open else { return }
        guard settings.policy.backgroundLock > 0 else { return lock() }
        times?.backgroundSince = Date()
        leave()
        phase = .suspended
        closeKeeper()
    }

    /// À appeler quand la scène redevient active, avant de montrer quoi que ce soit.
    func enterForeground() async {
        isInBackground = false
        guard phase == .suspended, let times else { return await refresh() }
        guard mustLock(policy: settings.policy, times: times) == nil else { return lock() }
        self.times?.backgroundSince = nil
        let grant = grant
        if await !open(.unlock, with: grant, nil), phase == .closed {
            vaults = []
            self.grant = .none
            self.times = nil
        }
    }

    /// À appeler à chaque geste de l'utilisateur : repousse le verrouillage par inactivité.
    func noteActivity() {
        times?.lastActivityAt = Date()
    }

    /// Un long travail n'est pas de l'inactivité : une sauvegarde de plusieurs minutes laisse le coffre
    /// ouvert jusqu'à sa fin.
    func keepingOpen<T>(_ work: @MainActor () async throws -> T) async rethrows -> T {
        let beat = Task {
            while !Task.isCancelled {
                noteActivity()
                try? await Task.sleep(for: .seconds(5))
            }
        }
        defer { beat.cancel() }
        return try await work()
    }

    /// Verrouille à l'échéance de la politique : inactivité, ou durée maximale.
    private func watchDelays() {
        lockTask?.cancel()
        lockTask = Task { [weak self] in
            while let self, let times = self.times, !Task.isCancelled {
                if mustLock(policy: self.settings.policy, times: times) != nil { return self.lock() }
                let wait = lockDeadline(policy: self.settings.policy, times: times).timeIntervalSinceNow
                try? await Task.sleep(for: .seconds(min(max(wait, 1), 60)))
            }
        }
    }

    // MARK: Appeler le cœur

    /// Lit dans le coffre ouvert. Verrouillé entre-temps, le résultat n'est pas rendu.
    ///
    /// Tout module y a accès : `try await store.read { try $0.identities() }`.
    func read<T: Sendable>(_ body: @escaping @Sendable (KeyForgeSession) throws -> T) async throws -> T {
        let epoch = epoch
        let value = try await perform(.none, body)
        guard epoch == self.epoch else { throw KeyForgeError.locked }
        return value
    }

    /// Change le coffre. La génération est rangée aussitôt ; l'instantané de l'extension et iCloud
    /// suivent un instant après, regroupés. `effect` : ce que le changement touche.
    @discardableResult
    func change<T: Sendable>(
        _ effect: VaultKeeper.Effect = .entries, _ body: @escaping @Sendable (KeyForgeSession) throws -> T
    ) async throws -> T {
        let value = try await perform(effect, body)
        await contentChanged()
        scheduleCatchUp()
        return value
    }

    /// Écrit une copie en clair (un document, un `.env`, un export) pour cet écran, et la rend. `nil` :
    /// l'écran s'est fermé pendant le travail, et la copie vient d'être effacée. Verrouillé entre-temps,
    /// le cœur l'a effacée lui-même.
    func writeCopy<T: Sendable>(
        for screen: ScreenPresence, _ body: @escaping @Sendable (KeyForgeSession) throws -> T
    ) async throws -> T? {
        let copy = try await keepingOpen { try await read(body) }
        guard !screen.isGone else {
            try? await read { try $0.clearExports() }
            return nil
        }
        // Le journal a une ligne de plus.
        Task { await contentChanged() }
        return copy
    }

    private func perform<T: Sendable>(
        _ effect: VaultKeeper.Effect, _ body: @escaping @Sendable (KeyForgeSession) throws -> T
    ) async throws -> T {
        guard phase == .open else { throw KeyForgeError.locked }
        let epoch = epoch, keeper = keeper
        do {
            return try await queue.run { try keeper.use(effect, body) }
        } catch let error as KeyForgeError where [.needsReopen, .locked, .internal].contains(error.code) {
            // Le cœur a fermé la session de lui-même : il n'y a plus qu'à la rouvrir.
            if epoch == self.epoch { lock() }
            throw error
        }
    }

    private func contentChanged() async {
        let epoch = epoch
        let vaults = try? await perform(.none) { try $0.vaults() }
        guard epoch == self.epoch else { return }
        if let vaults { self.vaults = vaults }
        revision += 1
    }

    // MARK: Après un changement

    private func scheduleCatchUp() {
        guard phase == .open, catchUpTask == nil else { return }
        catchUpTask = Task { [weak self, groupingDelay] in
            try? await Task.sleep(for: groupingDelay)
            guard !Task.isCancelled, let self else { return }
            self.catchUpTask = nil
            await self.catchUp()
        }
    }

    /// Verse les préférences, fusionne avec iCloud et refait l'instantané, tout de suite.
    private func catchUp() async {
        _ = await savePreferences(settings.unsaved)
        guard phase == .open else { return }
        let keeper = keeper
        await apply(await queue.value { keeper.catchUp() })
        await planReminders()
    }

    private func settle(_ choices: Int) async {
        let keeper = keeper
        let changes = await queue.value { keeper.settle() }
        guard phase == .open else { return }
        if choices == protectionChoices { protectionProblem = changes.protectionProblem }
        await apply(changes)
        // Après la fusion : ce que le compte a déjà l'emporte sur ce qu'un appareil neuf y verserait.
        await adoptSettings()
        await lookForCopies()
        await planReminders()
    }

    private func apply(_ changes: VaultKeeper.Changes) async {
        autofillProblem = changes.autofillProblem
        if changes.entries { await contentChanged() }
        if changes.settings { await adoptSettings() }
        await refresh()
    }

    /// Synchronise maintenant, à la demande de l'utilisateur.
    func syncNow() async {
        guard phase == .open else { return }
        let keeper = keeper
        await queue.value { keeper.requestSync() }
        await catchUp()
    }

    // MARK: Réglages

    private func adoptSettings() async {
        let stored = try? await read { session in
            var values: [SharedPreference: String] = [:]
            for preference in SharedPreference.allCases {
                values[preference] = try session.preference(preference: preference)
            }
            return (try session.policy(), values)
        }
        guard let (policy, values) = stored else { return }
        settings.adopt(policy)
        if await savePreferences(settings.reconcile(values)) { scheduleCatchUp() }
    }

    /// Vrai si le coffre a changé. En cas d'échec, elles restent notées comme non versées, et le
    /// seront à la prochaine ouverture.
    private func savePreferences(_ values: [SharedPreference: String]) async -> Bool {
        guard !values.isEmpty else { return false }
        do {
            try await perform(.shared) { session in
                for (preference, value) in values {
                    try session.setPreference(preference: preference, value: value)
                }
            }
            settings.markSaved(values)
            return true
        } catch {
            return false
        }
    }

    /// Change la politique de confidentialité, coffre ouvert. Demande de s'authentifier si elle
    /// s'affaiblit, ou si elle l'exige.
    func setPolicy(_ policy: PrivacyPolicy) async throws {
        if policyChangeRequiresAuthentication(
            current: settings.policy, new: policy, lastAuthenticatedAt: lastAuthenticatedAt
        ) {
            try await authenticate(reason: "Changez la protection de votre coffre")
        }
        try await change(.shared) { try $0.setPolicy(policy: policy) }
        settings.adopt(policy)
    }

    /// Change la politique que le coffre contient, relue à l'instant : la copie d'ici a pu vieillir, et
    /// l'enregistrer entière relâcherait ce qu'un autre appareil a durci.
    func changePolicy(_ change: (inout PrivacyPolicy) -> Void) async throws {
        let stored = try await read { try $0.policy() }
        settings.adopt(stored)
        var policy = stored
        change(&policy)
        guard policy != stored else { return }
        try await setPolicy(policy)
    }

    /// Vrai si ce geste est permis, après une authentification quand la politique l'exige. À appeler
    /// avant de montrer, copier, exporter, envoyer ou effacer définitivement.
    func authorize(_ action: PrivacyAction, reason: String) async -> Bool {
        guard requiresAuthentication(
            policy: settings.policy, action: action, lastAuthenticatedAt: lastAuthenticatedAt
        ) else { return true }
        return (try? await authenticate(reason: reason)) != nil
    }

    @discardableResult
    private func authenticate(reason: String) async throws -> any KeyProtector {
        guard let protector = await owner.authenticate(reason: reason) else {
            throw VaultStoreError.authenticationRefused
        }
        lastAuthenticatedAt = Date()
        return protector
    }

    // MARK: Verrouillage biométrique

    /// Active ou coupe le verrouillage biométrique, coffre ouvert ou fermé : les clés rejoignent la
    /// Secure Enclave, ou reviennent dans le trousseau. Faux : refusé, le réglage n'a pas changé.
    ///
    /// Activé sur un appareil sans code, il attend : `status.protection` dit où sont les clés, et
    /// `protectionProblem` pourquoi.
    func setBiometricLock(_ isOn: Bool) async -> Bool {
        if status == nil { await refresh() }
        guard isOn != settings.biometricLock, let status else { return true }
        protectionProblem = nil
        protectionChoices += 1
        // Couper le verrouillage affaiblit toujours, même si les clés n'ont pas encore rejoint l'enclave.
        if !isOn || owner.canProtectKeys && status.protection == .keychain {
            // Les clés déjà dans le trousseau y restent : seul le réglage change.
            let movesKeys = isOn || status.needsAuthentication
            let reason = isOn
                ? "Confiez les clés de votre coffre à la Secure Enclave"
                : "Autorisez l'ouverture du coffre sans authentification"
            guard let protector = try? await authenticate(reason: reason) else { return false }
            let grant = OwnerGrant(protector: protector, wrapsKeys: isOn)
            do {
                let keeper = keeper
                if movesKeys { try await queue.run { try keeper.setProtection(isOn, with: grant) } }
                if phase == .open { self.grant = grant }
            } catch {
                protectionProblem = error.localizedDescription
                await refresh()
                return false
            }
        } else if isOn, !owner.canProtectKeys {
            protectionProblem = "Définissez un code sur cet appareil pour confier les clés du coffre à la Secure Enclave."
        }
        settings.biometricLock = isOn
        await refresh()
        return true
    }

    /// Accepte de nouveau les claviers tiers dans KeyForge, toujours après authentification, ou les refuse.
    /// Faux : refusé, le réglage n'a pas changé.
    func setKeyboardRefusal(_ isOn: Bool) async -> Bool {
        guard isOn != settings.refusesKeyboards else { return true }
        if !isOn, (try? await authenticate(reason: "Autorisez les claviers tiers dans KeyForge")) == nil { return false }
        settings.refusesKeyboards = isOn
        return true
    }

    /// Remplace les clés du coffre, ouvert. Un échec ferme le coffre ; le rouvrir termine ou annule.
    func renewKeys() async throws {
        guard phase == .open else { throw KeyForgeError.locked }
        var asked = OwnerGrant.none
        if status?.protection == .secureEnclave {
            asked.protector = try await authenticate(reason: "Renouvelez les clés de votre coffre")
        }
        let keeper = keeper, grant = asked
        do {
            try await queue.runToTheEnd { try keeper.renewKeys(with: grant.protector) }
        } catch {
            lock()
            throw error
        }
        await refresh()
    }

    // MARK: Rappels

    /// Active ou coupe les rappels, coffre ouvert ou fermé ; fermé, ils se programment à l'ouverture suivante.
    /// Faux : iOS refuse les notifications, et le réglage reste coupé.
    func setReminders(_ isOn: Bool) async -> Bool {
        guard isOn else {
            await reminders.turnOff()
            return true
        }
        guard await reminders.turnOn() else { return false }
        await planReminders()
        return true
    }

    func reminderPermission() async -> ReminderPermission { await reminders.permission() }

    private func planReminders() async {
        await reminders.replan { try await read { try $0.reminders(zone: TimeZone.current.reminderShifts()) } }
    }

    // MARK: Synchronisation

    /// Active ou coupe la synchronisation pour tout le compte Apple, après authentification, coffre
    /// ouvert ou fermé. Activée, `status.sync.mode` dit ensuite `on`, ou `waiting` si iCloud n'a pas
    /// encore apporté la clé du compte.
    ///
    /// `erasingOldCopy` : en la coupant, efface aussi la copie de KeyForge 1. Laissée en place, elle
    /// est relue à chaque ouverture, et un appareil mis à jour plus tard réactiverait la
    /// synchronisation. `evenUnread` : couper même si une partie de la copie d'iCloud ne se lit pas ici
    /// (`CloudSyncError.unread`).
    func setSync(_ isOn: Bool, erasingOldCopy: Bool = false, evenUnread: Bool = false) async throws {
        try await operate(
            reason: isOn ? "Synchronisez votre coffre avec iCloud" : "Coupez la synchronisation iCloud du coffre"
        ) { keeper in
            if isOn { return try keeper.enableSync() }
            try keeper.disableSync(erasingOldCopy: erasingOldCopy, evenUnread: evenUnread)
        }
    }

    /// Efface la copie que KeyForge 1 partageait par iCloud, une fois tous les appareils à jour.
    /// Son contenu est d'abord fusionné ici. `evenUnread` : l'effacer même si elle ne se lit pas.
    func eraseKeyForge1CloudCopy(evenUnread: Bool = false) async throws {
        try await operate(reason: "Effacez l'ancienne copie d'iCloud") { keeper in
            try keeper.eraseOldCopy(evenUnread: evenUnread)
        }
    }

    /// Avant de restaurer une sauvegarde : synchronise d'abord cet appareil si le compte le fait.
    /// Échoue si ce n'est pas possible ; le message le dit.
    func prepareToRestore() async throws {
        let keeper = keeper
        let check: @Sendable () throws -> Void = {
            let key = try keeper.syncKey()
            try keeper.use(.none) { try $0.checkReadyToRestore(syncKey: key) }
        }
        do {
            try await queue.run(check)
        } catch let error as KeyForgeError where error.code == .refused {
            await syncNow()
            try await queue.run(check)
        }
    }

    /// Restaure une sauvegarde ouverte et montrée (`previewRestore`). Elle peut apporter une politique de
    /// confidentialité plus faible : si `changesSettings`, il faut toujours s'authentifier avant.
    func restore(
        _ backup: OpenedBackup, _ strategy: RestoreStrategy, changesSettings: Bool, tracker: OperationTracker? = nil
    ) async throws -> RestoreReport {
        if changesSettings {
            try await authenticate(reason: "Restaurez votre sauvegarde et ses réglages")
        }
        let epoch = epoch
        unseenRestore = nil
        do {
            let report = try await change {
                try $0.restoreBackup(backup: backup, strategy: strategy, tracker: tracker)
            }
            if epoch != self.epoch {
                unseenRestore = "Le coffre s'est fermé pendant la dernière restauration. "
                    + report.conclusion(isInterrupted: true).text
            }
            await adoptSettings()
            return report
        } catch {
            if epoch != self.epoch {
                // Une panne, elle, ne dit pas si l'écriture avait eu lieu.
                unseenRestore = OperationHalt(error) != nil
                    ? "La dernière restauration s'est arrêtée quand le coffre s'est fermé. Rien n'a changé."
                    : "La dernière restauration a échoué, et le coffre s'est fermé. \(error.localizedDescription) Regardez ce qu'il contient avant de recommencer."
            }
            throw error
        }
    }

    func forgetUnseenRestore() { unseenRestore = nil }

    /// Un geste authentifié, coffre ouvert ou fermé.
    private func operate(reason: String, _ body: @escaping @Sendable (VaultKeeper) throws -> Void) async throws {
        let keeper = keeper
        guard phase == .open else {
            return try await whileClosed(reason: reason, asks: true) { try body(keeper) }
        }
        try await authenticate(reason: reason)
        do {
            try await queue.run { try body(keeper) }
        } catch {
            await refresh()
            throw error
        }
        await catchUp()
    }

    // MARK: Coffre fermé

    /// Ouvre le coffre le temps d'un geste, sans le montrer. S'il n'existe pas encore, il est créé ;
    /// s'il est à reprendre de KeyForge 1, il l'est. `asks` : s'authentifier même si les clés sont
    /// dans le trousseau.
    private func whileClosed<T: Sendable>(
        reason: String, asks: Bool, _ body: @escaping @Sendable () throws -> T
    ) async throws -> T {
        await refresh()
        guard phase == .closed, let status else { throw VaultStoreError.busy }
        var request = OpeningRequest.unlock
        // Des clés neuves, à confier à la Secure Enclave si le verrouillage est actif.
        var createsKeys = false
        switch status.state {
        case .fresh: (request, createsKeys) = (.create, true)
        case .upgrade: createsKeys = true
        case .closed: break
        case .blocked(let trouble):
            throw StartupError(trouble: trouble, message: status.message ?? trouble.explanation)
        }
        guard let grant = await authorizeOpening(
            status, asks: asks || createsKeys && settings.biometricLock, reason: reason
        ) else { throw VaultStoreError.authenticationRefused }
        phase = .working(Self.isUpgrade(status) ? .upgrading : .opening)
        let keeper = keeper, opened = request
        do {
            let (value, opening) = try await queue.runToTheEnd {
                let opening = try keeper.open(opened, with: grant)
                defer { keeper.close() }
                return (try body(), opening)
            }
            if let report = opening.upgrade { upgradeReport = report }
            phase = .closed
            lastAuthenticatedAt = nil
            await refresh()
            return value
        } catch {
            phase = .closed
            lastAuthenticatedAt = nil
            await refresh()
            throw error
        }
    }

    /// Ajoute une entrée, coffre ouvert ou fermé (depuis le générateur) ; rend son identifiant.
    /// `vault` nul, ou disparu depuis : le premier coffre.
    @discardableResult
    func add(
        title: String, payload: Payload, notes: SecretString = "", isFavorite: Bool = false, to vault: UUID? = nil
    ) async throws -> UUID {
        let id = UUID()
        try await add(to: vault) { home in
            var item = newItem(vault: home, title: title, payload: payload)
            (item.id, item.notes, item.favorite) = (id, notes, isFavorite)
            return [item]
        }
        return id
    }

    /// Ajoute les entrées que `make` rend pour ce coffre, toutes ou aucune ; rend leurs identifiants. Fermé, le coffre le reste : seules des clés gardées par la Secure Enclave demandent de
    /// s'authentifier.
    @discardableResult
    func add(to vault: UUID? = nil, _ make: @escaping @Sendable (UUID) throws -> [Item]) async throws -> [UUID] {
        let body: @Sendable (KeyForgeSession) throws -> [UUID] = { session in
            let vaults = try session.vaults()
            guard let home = vaults.first(where: { $0.id == vault }) ?? vaults.first else { throw KeyForgeError.locked }
            let items = try make(home.id)
            _ = try session.saveItems(items: items)
            return items.map(\.id)
        }
        if phase == .open { return try await change(.entries, body) }
        let keeper = keeper
        return try await whileClosed(reason: "Ajoutez cette clé à votre coffre KeyForge", asks: false) {
            try keeper.use(.entries, body)
        }
    }

    // MARK: Entrées

    func items(_ query: ItemQuery) async throws -> [ItemSummary] {
        try await read { try $0.items(query: query) }
    }

    /// Une entrée entière, secrets compris. À oublier dès qu'elle n'est plus montrée.
    func item(_ id: UUID) async throws -> Item {
        try await read { try $0.item(id: id) }
    }

    /// Enregistre une entrée neuve (`newItem`) ou relue juste avant. L'ancien contenu devient une
    /// version.
    @discardableResult
    func save(_ item: Item) async throws -> SaveOutcome {
        try await change { try $0.saveItem(item: item) }
    }

    /// À la corbeille pour trente jours, sans confirmation.
    func trash(_ ids: [UUID]) async throws {
        try await change { _ = try $0.trash(ids: ids) }
    }

    func restore(_ ids: [UUID]) async throws {
        try await change { _ = try $0.restore(ids: ids) }
    }

    /// Efface pour de bon, après confirmation et `authorize(.delete)`.
    func purge(_ ids: [UUID]) async throws {
        try await change { _ = try $0.purge(ids: ids) }
    }

    /// Vide la corbeille d'un coffre, ou de tous, après confirmation et `authorize(.delete)`.
    func emptyTrash(of vault: UUID? = nil) async throws {
        try await change { _ = try $0.emptyTrash(vault: vault) }
    }

    func setFavorite(_ ids: [UUID], _ isFavorite: Bool) async throws {
        try await change { _ = try $0.setFavorite(ids: ids, favorite: isFavorite) }
    }

    func setArchived(_ ids: [UUID], _ isArchived: Bool) async throws {
        try await change { _ = try $0.setArchived(ids: ids, archived: isArchived) }
    }

    func move(_ ids: [UUID], to vault: UUID) async throws {
        try await change { _ = try $0.moveItems(ids: ids, vault: vault) }
    }

    /// Inscrit au journal qu'un secret de cette entrée a été montré ou copié.
    func noteSecretAccess(_ id: UUID) async {
        try? await perform(.none) { try $0.logSecretAccess(id: id) }
    }

    /// Le code de validation du moment et les secondes qui lui restent. Le redemander ensuite.
    func code(_ id: UUID) async throws -> ValidationCode {
        try await read { try $0.code(id: id) }
    }

    /// Le code à compteur suivant. Le compteur est déjà rangé quand le code est rendu.
    func nextCode(_ id: UUID) async throws -> SecretString {
        try await change { try $0.nextCode(id: id) }
    }

    // MARK: Historique

    func revisions(of id: UUID) async throws -> [RevisionSummary] {
        try await read { try $0.revisions(id: id) }
    }

    /// Une version passée, secrets compris.
    func revision(_ id: UUID) async throws -> Item {
        try await read { try $0.revision(id: id) }
    }

    @discardableResult
    func restoreRevision(_ id: UUID) async throws -> SaveOutcome {
        try await change { try $0.restoreRevision(id: id) }
    }

    // MARK: Coffres

    @discardableResult
    func createVault(_ details: VaultDetails) async throws -> UUID {
        try await change { try $0.createVault(details: details) }
    }

    func updateVault(_ id: UUID, _ details: VaultDetails) async throws {
        try await change { try $0.updateVault(id: id, details: details) }
    }

    /// Supprime un coffre et tout son contenu, après confirmation et `authorize(.delete)`.
    func deleteVault(_ id: UUID) async throws {
        try await change { _ = try $0.deleteVault(id: id) }
    }

    // MARK: Remplissage automatique

    /// Refait l'instantané et les suggestions : KeyForge vient d'être activé dans les réglages d'iOS.
    func republishAutofill() async {
        guard phase == .open else { return }
        let keeper = keeper
        do {
            try await queue.run { try keeper.republishAutofill() }
            autofillProblem = nil
        } catch {
            autofillProblem = error.localizedDescription
        }
    }

    // MARK: KeyForge 1

    /// Reprend ce qui avait été écarté de KeyForge 1 (`status.leftBehind`), coffre ouvert, après
    /// authentification. Échoue si cela ne se lit toujours pas : rien n'a alors changé.
    func resumeKeyForge1() async throws {
        guard phase == .open else { throw KeyForgeError.locked }
        let grant = OwnerGrant(protector: try await authenticate(reason: "Reprenez les données de KeyForge 1"))
        let keeper = keeper
        if let report = try await queue.runToTheEnd({ try keeper.resumeSkipped(with: grant) }) { upgradeReport = report }
        await contentChanged()
        await catchUp()
    }

    // MARK: Coffres mis de côté

    /// Les coffres gardés quand l'utilisateur est reparti d'un autre, coffre ouvert ou fermé.
    func asideVaults() async throws -> [AsideVault] {
        let keeper = keeper
        return try await queue.run { try keeper.asideVaults() }
    }

    /// Ce que contient un coffre mis de côté, sans secret, toujours après authentification. Il se referme
    /// aussitôt, inchangé, et le coffre en place ne bouge pas. Verrouillé ou quitté entre-temps, le résultat
    /// n'est pas rendu.
    func asideContents(_ id: UUID) async throws -> AsideContents {
        let epoch = epoch
        let grant = try await asideGrant(reason: "Ouvrez ce coffre mis de côté")
        let keeper = keeper
        let contents = try await queue.run { try keeper.asideContents(id, with: grant) }
        guard epoch == self.epoch else { throw KeyForgeError.locked }
        return contents
    }

    /// Revient à un coffre mis de côté, toujours après authentification. Celui qui est en place est mis de
    /// côté à son tour, avec ses clés. Si l'autre ne s'ouvre pas, une erreur le dit, et rien n'a bougé.
    /// Verrouillé ou quitté avant de commencer : rien n'a bougé non plus.
    /// Faux : le retour a commencé et s'est arrêté ; `status` le dit, et l'ouverture suivante le termine.
    /// Vrai : il est fait, et le coffre ouvert, sauf si l'app a été quittée depuis.
    @discardableResult
    func returnTo(_ id: UUID) async throws -> Bool {
        let epoch = epoch
        let grant = try await asideGrant(reason: "Revenez à ce coffre")
        let keeper = keeper
        try await queue.runToTheEnd { try keeper.checkAside(id, with: grant) }
        guard epoch == self.epoch else { throw KeyForgeError.locked }
        lock()
        guard phase == .closed, let status else { throw VaultStoreError.busy }
        lastAuthenticatedAt = Date()
        if await open(.returnTo(id), with: grant, status) { return true }
        await refresh()
        guard case .closed(let left) = self.status?.state else { return false }
        return left != .returning
    }

    // MARK: Identifiants retrouvés

    /// Une seule proposition à la fois : les autres attendent l'ouverture suivante, et « Coffres mis de côté ».
    private func lookForCopies() async {
        guard phase == .open, copyReport == nil else { return }
        let keeper = keeper, seen = settings.seenCopies, epoch = epoch
        let found = try? await queue.run { try keeper.leftCopy(except: seen) }
        // Reprise ou effacée pendant cette recherche, elle n'est plus à proposer.
        guard phase == .open, epoch == self.epoch, let found, copyReport == nil,
              !settings.seenCopies.contains(found.id)
        else { return }
        if found != leftCopy { leftCopy = found }
    }

    /// Reprend ces identifiants dans le coffre ouvert, toujours après authentification, et après la première
    /// fusion avec iCloud. Rien n'est effacé. En cas d'échec, l'erreur le dit et rien n'a changé.
    @discardableResult
    func importCopy(_ id: UUID, into vault: UUID? = nil) async throws -> CopyReport {
        guard phase == .open else { throw KeyForgeError.locked }
        let grant = try await asideGrant(reason: "Reprenez vos identifiants")
        try await prepareToRestore()
        guard phase == .open else { throw KeyForgeError.locked }
        let epoch = epoch, keeper = keeper
        do {
            let report = try await keepingOpen {
                try await queue.runToTheEnd { try keeper.importCopy(id, into: vault, with: grant) }
            }
            (copyReport, leftCopy) = (report, nil)
            settings.seenCopies.insert(id)
            await contentChanged()
            scheduleCatchUp()
            return report
        } catch let error as KeyForgeError where [.needsReopen, .locked, .internal].contains(error.code) {
            if epoch == self.epoch { lock() }
            throw error
        }
    }

    /// Plus tard : la proposition ne revient pas d'elle-même. « Coffres mis de côté » la garde.
    func postponeCopy() {
        guard let copy = leftCopy else { return }
        settings.seenCopies.insert(copy.id)
        leftCopy = nil
    }

    /// Efface pour de bon ces identifiants retrouvés, leurs dépôts et leur clé, après confirmation et
    /// `authorize(.delete)`. Refusé pour un coffre qui a encore sa base : il s'efface en entier, depuis
    /// « Coffres mis de côté ».
    func eraseCopy(_ id: UUID) async throws {
        guard try await asideVaults().contains(where: { $0.id == id && !$0.hasDatabase }) else { throw CopyTrouble.gone }
        try await eraseAside(id)
    }

    func dismissCopyReport() { copyReport = nil }

    private func asideGrant(reason: String) async throws -> OwnerGrant {
        guard phase == .open || phase == .closed else { throw VaultStoreError.busy }
        let protector = try await authenticate(reason: reason)
        return OwnerGrant(protector: protector, wrapsKeys: settings.biometricLock && owner.canProtectKeys)
    }

    // MARK: Effacer

    /// Efface ce coffre mis de côté, dossier et clés, après confirmation et `authorize(.delete)`.
    func eraseAside(_ id: UUID) async throws {
        let keeper = keeper
        defer { Task { await refresh() } }
        try await queue.run { try keeper.eraseAside(id) }
        // Ce qui la cherchait encore ne la propose pas.
        settings.seenCopies.insert(id)
        if leftCopy?.id == id { leftCopy = nil }
        if copyReport?.id == id { copyReport = nil }
    }

    /// Efface le coffre, ses clés et les restes de KeyForge 1 de cet appareil, après confirmation et
    /// `authorize(.delete)`. `includingCloud` : la copie d'iCloud aussi, pour tout le compte ; les
    /// autres appareils gardent leur coffre. Sans lui, un coffre recréé ici la retrouvera.
    func eraseEverything(includingCloud: Bool) async throws {
        if case .working = phase { throw VaultStoreError.busy }
        leave()
        phase = .working(.opening)
        vaults = []
        grant = .none
        times = nil
        lastAuthenticatedAt = nil
        (upgradeReport, copyReport) = (nil, nil)
        let keeper = keeper
        keeper.prepareToClose()
        defer { phase = .closed }
        // Même si l'effacement échoue : l'ouverture suivante les refera.
        await reminders.clear()
        do {
            try await queue.runToTheEnd { try keeper.eraseEverything(includingCloud: includingCloud) }
        } catch {
            await refresh()
            throw error
        }
        await refresh()
    }
}

enum VaultStoreError: LocalizedError, Equatable {
    /// L'utilisateur a refusé de s'authentifier : ne rien afficher de plus.
    case authenticationRefused
    case busy

    var errorDescription: String? {
        switch self {
        case .authenticationRefused: "Authentification annulée."
        case .busy: "Le coffre est occupé. Réessayez dans un instant."
        }
    }
}
