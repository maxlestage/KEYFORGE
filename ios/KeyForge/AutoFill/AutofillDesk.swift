import Foundation

// Ce que l'extension KeyForgeAutoFill fait, écran mis à part. L'app compile aussi ce dossier, pour
// que ses tests le couvrent ; elle ne s'en sert pas.
//
// L'extension lit la clé de remplissage, l'instantané et les dépôts, et n'écrit que des dépôts
// (contrat, § 7 et 12). Elle ne connaît ni la base ni les clés maîtresses.

/// Pourquoi rien ne peut être rempli ou enregistré, et ce qui le débloque.
enum AutofillTrouble: LocalizedError, Equatable {
    /// L'app n'a pas encore laissé d'instantané, et KeyForge 1 n'a rien laissé non plus.
    case neverOpened
    /// Seul le coffre de KeyForge 1 est là : il se lit, il ne se change pas.
    case upgradePending
    case keyMissing
    case snapshotUnreadable
    case newerVersion
    /// Fermé, ou un dépôt n'a pas pu être rangé : à rouvrir.
    case closed
    case passkeyGone
    /// Le site veut une vérification que cet appareil, sans code, ne peut pas faire.
    case verificationImpossible

    var title: String {
        switch self {
        case .neverOpened, .upgradePending, .keyMissing, .snapshotUnreadable: "Ouvrez KeyForge"
        case .newerVersion: "Mettez KeyForge à jour"
        case .closed: "Coffre fermé"
        case .passkeyGone: "Passkey introuvable"
        case .verificationImpossible: "Code de l'appareil nécessaire"
        }
    }

    var errorDescription: String? {
        switch self {
        case .neverOpened:
            "Le remplissage automatique n'est pas encore prêt. Ouvrez l'app KeyForge et déverrouillez votre coffre une fois, puis revenez ici."
        case .upgradePending:
            "KeyForge a été mis à jour. Ouvrez l'app une fois pour terminer, puis recommencez\u{A0}: rien ne peut être enregistré d'ici là."
        case .keyMissing:
            "Il manque la clé du remplissage automatique sur cet appareil. Votre coffre n'est pas en cause\u{A0}: ouvrez l'app KeyForge et déverrouillez-le, elle en refera une."
        case .snapshotUnreadable:
            "La copie de vos identifiants réservée au remplissage automatique est illisible. Votre coffre n'est pas en cause\u{A0}: ouvrez l'app KeyForge et déverrouillez-le, elle la refera."
        case .newerVersion:
            "Vos identifiants ont été préparés par une version plus récente de KeyForge. Mettez l'app à jour."
        case .closed:
            "Déverrouillez à nouveau KeyForge."
        case .passkeyGone:
            "Cette passkey n'est plus dans KeyForge, ou ce site ne l'accepte pas."
        case .verificationImpossible:
            "Ce site demande de vérifier votre identité. Définissez un code dans les réglages de l'appareil."
        }
    }
}

/// Ce que vaut une authentification réussie.
struct AutofillOwner: @unchecked Sendable {
    /// Ouvre la clé de remplissage gardée par la Secure Enclave.
    var protector: (any KeyProtector)?
    /// Faux sur un appareil sans code : la demande est passée, mais personne n'a été vérifié. Le dire
    /// aux sites qui le demandent.
    var isVerified: Bool

    /// Face ID, Touch ID ou le code. `nil` : refusé.
    @Sendable
    static func ask(_ reason: String) async -> AutofillOwner? {
        let canVerify = BiometricAuth.kind != .none
        guard let protector = await EnclaveProtector.authenticate(reason: reason) else { return nil }
        return AutofillOwner(protector: protector, isVerified: canVerify)
    }
}

/// Le remplissage automatique, hors du fil principal.
actor AutofillDesk {
    struct Services: @unchecked Sendable {
        /// Les clés du groupe partagé : l'extension n'y trouve que celle de remplissage.
        var keys: any KeychainAccess = KeychainItems(service: KeyRing.service)
        var exchange = AutoFillExchange()
        var keyForge1 = KeyForge1Reader()
        var authenticate: @Sendable (String) async -> AutofillOwner? = AutofillOwner.ask
        /// Donne à iOS les suggestions à proposer au-dessus du clavier.
        var publish: @Sendable ([AutofillIdentity]) async -> Void = SystemSuggestions().replaceAndWait
    }

    private let services: Services
    private var reader: AutofillReader?
    /// Vrai si ce qui est ouvert est encore le coffre de KeyForge 1.
    private(set) var isKeyForge1 = false

    init(_ services: Services = Services()) {
        self.services = services
    }

    // MARK: Ouvrir

    func authenticate(_ reason: String) async -> AutofillOwner? {
        await services.authenticate(reason)
    }

    /// Vrai s'il faut une authentification pour ouvrir. Dans le doute, oui.
    func needsAuthentication() -> Bool {
        do {
            if try services.exchange.snapshot() == nil { return try services.keyForge1.needsAuthentication() }
            return try KeyRing.autofillNeedsAuthentication(in: services.keys)
        } catch {
            return true
        }
    }

    func open(with owner: AutofillOwner?) throws {
        close()
        do {
            try openSnapshot(with: owner?.protector)
        } catch AutofillTrouble.snapshotUnreadable {
            // L'app renouvelle peut-être ses clés en ce moment : la clé lue n'était déjà plus la bonne.
            try openSnapshot(with: owner?.protector)
        } catch AutofillTrouble.neverOpened {
            guard let old = try services.keyForge1.open(with: owner?.protector) else { throw AutofillTrouble.neverOpened }
            (reader, isKeyForge1) = (old, true)
        }
    }

    private func openSnapshot(with protector: (any KeyProtector)?) throws {
        // Les dépôts d'abord : l'app n'efface un dépôt qu'après avoir écrit l'instantané qui le contient.
        // Lu dans l'autre ordre, un identifiant tout juste enregistré pourrait manquer.
        let deposits = try services.exchange.deposits().map { Deposit(id: $0.id, data: $0.data) }
        guard let snapshot = try services.exchange.snapshot() else { throw AutofillTrouble.neverOpened }
        let keys: [[UInt8]]
        do {
            keys = try KeyRing.autofillKeys(in: services.keys, with: protector)
        } catch KeyRingError.absent {
            throw AutofillTrouble.keyMissing
        }
        for key in keys {
            do {
                reader = try AutofillReader.open(key: SecretBytes(Data(key)), snapshot: snapshot, deposits: deposits)
                return
            } catch let error as KeyForgeError where error.code == .newerVersion {
                throw AutofillTrouble.newerVersion
            } catch is KeyForgeError {
                continue
            }
        }
        throw AutofillTrouble.snapshotUnreadable
    }

    /// Oublie tout : la réponse est donnée, ou l'écran est parti.
    func close() {
        (reader, isKeyForge1) = (nil, false)
    }

    private func opened() throws -> AutofillReader {
        guard let reader else { throw AutofillTrouble.closed }
        return reader
    }

    // MARK: Lire

    func list(_ wanted: AutofillWanted, for sites: [String], matching text: String) throws -> AutofillList {
        try opened().list(wanted: wanted, services: sites, text: text)
    }

    func passkeys(for demand: PasskeyDemand) throws -> [PasskeyChoice] {
        try opened().passkeys(relyingParty: demand.relyingParty, allowed: demand.allowed)
    }

    /// Des dépôts que l'extension ne sait pas relire. Ils sont gardés : l'app saura peut-être.
    func hasUnreadableDeposits() throws -> Bool {
        try !opened().unreadable().isEmpty
    }

    func credential(_ id: UUID, for destination: AutofillDestination) throws -> AutofillCredential {
        try opened().credential(id: id, destination: destination)
    }

    /// Le code du moment, sans rien consommer. `onDemand` : un code à compteur.
    func currentCode(_ id: UUID, for destination: AutofillDestination) throws -> ValidationCode {
        try opened().code(id: id, destination: destination)
    }

    /// Le code à remplir. Un code à compteur ne sort qu'une fois son dépôt rangé.
    func code(_ id: UUID, for destination: AutofillDestination) throws -> SecretString {
        switch try currentCode(id, for: destination) {
        case .timed(let code, _, _):
            return code
        case .onDemand:
            let next = try writable().nextCode(id: id, destination: destination)
            try keep(next.deposit)
            return next.code
        }
    }

    func signIn(
        with credential: Data, to demand: PasskeyDemand, verified: Bool
    ) throws -> PasskeyAssertion {
        guard verified || !demand.requiresVerification else { throw AutofillTrouble.verificationImpossible }
        do {
            return try opened().signIn(
                credentialId: credential, relyingParty: demand.relyingParty, allowed: demand.allowed,
                clientDataHash: demand.clientDataHash, flags: PasskeyFlags(userPresent: true, userVerified: verified)
            )
        } catch let error as KeyForgeError where error.code == .notFound {
            throw AutofillTrouble.passkeyGone
        }
    }

    // MARK: Enregistrer

    /// Ce que l'enregistrement changerait, à faire confirmer.
    func plan(_ request: SaveRequest) throws -> SavePlan {
        let reader = try writable()
        let plan = try reader.savePlan(request: request)
        // Demandé par une app sans site, le même identifiant reviendrait à chaque connexion : iOS le
        // propose sans savoir que KeyForge l'a déjà.
        if case .add(let title) = plan, request.service.isEmpty {
            let user = request.username.trimmingCharacters(in: .whitespacesAndNewlines)
            let twins = try reader.list(wanted: .password, services: [], text: title).others
                .filter { $0.title == title && $0.username == user }
            for twin in twins
            where try reader.credential(id: twin.id, destination: .chosenByUser).password == request.password {
                return .unchanged
            }
        }
        return plan
    }

    /// Une fois l'enregistrement confirmé. Au retour, le dépôt est rangé et relu.
    func save(_ request: SaveRequest) throws {
        guard try plan(request) != .unchanged, let deposit = try writable().save(request: request) else { return }
        try keep(deposit)
    }

    /// Enregistre sans rien afficher, si c'est possible : la clé se lit sans s'authentifier, et aucun
    /// mot de passe n'est remplacé sans accord. Faux : il faut l'écran.
    func saveSilently(_ request: SaveRequest, mayReplace: Bool) -> Bool {
        do {
            guard try services.exchange.snapshot() != nil, !needsAuthentication() else { return false }
            try open(with: nil)
            if case .update = try plan(request), !mayReplace { return false }
            try save(request)
            return true
        } catch {
            return false
        }
    }

    /// Crée une passkey. Elle n'est rendue qu'une fois son dépôt rangé et relu : le site ne connaît
    /// jamais une passkey que KeyForge n'aurait pas gardée.
    func createPasskey(
        _ request: PasskeyRequest, requiresVerification: Bool, verified: Bool
    ) throws -> CreatedPasskey {
        guard verified || !requiresVerification else { throw AutofillTrouble.verificationImpossible }
        let created = try writable().createPasskey(
            request: request, flags: PasskeyFlags(userPresent: true, userVerified: verified)
        )
        try keep(created.deposit)
        return created.passkey
    }

    /// Met à jour ce qu'iOS propose au-dessus du clavier. Deux secondes au plus : l'app le refera à sa
    /// prochaine ouverture, et le site attend la réponse.
    func publishSuggestions(within limit: Duration = .seconds(2)) async {
        guard let identities = try? opened().identities() else { return }
        let publish = services.publish
        let (ended, end) = AsyncStream<Void>.makeStream()
        Task { await publish(identities); end.finish() }
        Task { try? await Task.sleep(for: limit); end.finish() }
        for await _ in ended {}
    }

    /// Le coffre de KeyForge 1 ne reçoit rien : ses dépôts n'auraient pas de clé que l'app connaisse.
    private func writable() throws -> AutofillReader {
        guard !isKeyForge1 else { throw AutofillTrouble.upgradePending }
        return try opened()
    }

    private func keep(_ deposit: Deposit) throws {
        do {
            try services.exchange.add(AutoFillDeposit(id: deposit.id, data: deposit.data))
        } catch {
            // Le lecteur le croit enregistré : ce qu'il dirait ensuite serait faux.
            close()
            throw error
        }
    }
}
