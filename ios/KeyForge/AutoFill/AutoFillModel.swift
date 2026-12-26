import Foundation
import Observation

/// À qui iOS destine ce qui est demandé.
struct AutofillPlace: Equatable, Sendable {
    /// Les domaines et adresses transmis par iOS, jamais l'identifiant d'une app.
    var sites: [String] = []
    /// L'app qui demande, si iOS n'a nommé qu'elle.
    var app: String?

    /// Le site qui demande : `exemple.fr`. `nil` : iOS n'en a pas nommé.
    var site: String? { sites.lazy.compactMap(Self.host).first }

    /// Ce qui s'affiche.
    var name: String? { site ?? app }

    static func host(of site: String) -> String? {
        let host = site.contains("://") ? URLComponents(string: site)?.host : site
        guard var host = host?.lowercased(), !host.isEmpty else { return nil }
        if host.hasPrefix("www.") { host.removeFirst(4) }
        return host
    }
}

/// Un site demande à se connecter avec une passkey.
struct PasskeyDemand: Equatable, Sendable {
    var relyingParty: String
    var clientDataHash: Data
    /// Les passkeys que le site accepte. Vide : toutes.
    var allowed: [Data] = []
    var requiresVerification = false
}

/// Un site demande de créer une passkey.
struct PasskeyCreation: Equatable, Sendable {
    var request: PasskeyRequest
    var clientDataHash: Data
    var requiresVerification = false
}

/// Ce que l'extension rend à iOS. Une seule réponse par demande.
enum AutofillAnswer: Equatable, Sendable {
    case password(AutofillCredential)
    case code(SecretString)
    case text(SecretString)
    case signedIn(PasskeyAssertion, PasskeyDemand)
    case created(CreatedPasskey, PasskeyCreation)
    case saved
    case configured
    case cancelled
    /// KeyForge a déjà une passkey que le site exclut.
    case alreadyKnown
    case passkeyGone
}

/// Ce qu'une entrée du coffre peut mettre dans un champ quelconque.
enum VaultText: CaseIterable {
    case username
    case password
    case code

    var title: String {
        switch self {
        case .username: "Insérer l'identifiant"
        case .password: "Insérer le mot de passe"
        case .code: "Insérer le code"
        }
    }
}

/// Les réglages des secrets forgés dans l'extension. Elle ne voit pas ceux de l'app, et garde les siens
/// chez elle, d'une fois à l'autre : des options seulement, jamais un secret.
struct ForgeOptions: Codable, Equatable, Sendable {
    private static let key = "forge.options"

    var mode = GeneratorMode.password
    var password = PasswordOptions()
    var passphrase = PassphraseOptions()
    var pin = PinOptions()
    var gibberish = GibberishOptions()

    var recipe: SecretRecipe {
        switch mode {
        case .password: password.recipe
        case .passphrase: passphrase.recipe
        case .pin: pin.recipe
        case .gibberish: gibberish.recipe
        }
    }

    static func load(from defaults: UserDefaults = .standard) -> ForgeOptions {
        defaults.data(forKey: key).flatMap { try? JSONDecoder().decode(ForgeOptions.self, from: $0) } ?? ForgeOptions()
    }

    func store(in defaults: UserDefaults = .standard) {
        defaults.set(try? JSONEncoder().encode(self), forKey: Self.key)
    }
}

/// L'état de l'extension : ce qu'iOS a demandé, le verrou, ce qu'il y a à proposer.
@MainActor
@Observable
final class AutoFillModel {
    enum Request: Equatable {
        /// Choisir un identifiant, ou une passkey si le site en accepte.
        case list(AutofillPlace, PasskeyDemand?)
        /// Une entrée précise (son `recordIdentifier`), depuis la barre au-dessus du clavier.
        case single(String?, AutofillPlace)
        /// Choisir un code de validation.
        case codes(AutofillPlace)
        /// Le code d'une entrée précise, depuis la barre au-dessus du clavier.
        case singleCode(String?, AutofillPlace)
        /// Se connecter avec une passkey déjà choisie dans la feuille d'iOS.
        case signIn(Data, PasskeyDemand)
        case create(PasskeyCreation)
        /// Enregistrer un identifiant saisi dans Safari ou une app (iOS 26.2).
        case save(SaveRequest, AutofillPlace)
        /// Insérer un secret forgé dans le champ (iOS 18).
        case insertText
        /// Du même champ, l'utilisateur est passé au coffre : y prendre un identifiant, un mot de passe ou
        /// un code.
        case insertFromVault
        /// KeyForge vient d'être activé comme fournisseur de remplissage automatique.
        case configuration
    }

    enum Phase: Equatable {
        case locked
        case unlocking
        case ready
        case failed(title: String, message: String)
        case answered
    }

    /// L'app qui demande : devant, un instant de côté (sélecteur d'apps, centre de notifications), ou quittée.
    enum Host { case active, inactive, background }

    private(set) var host = Host.active
    private(set) var request: Request = .list(AutofillPlace(), nil)
    private(set) var phase = Phase.locked
    private(set) var list = AutofillList(suggested: [], others: [])
    private(set) var passkeys: [PasskeyChoice] = []
    /// Ce que l'enregistrement demandé changera.
    private(set) var savePlan = SavePlan.unchanged
    /// Une entrée d'un autre site, que l'utilisateur vient de choisir : à confirmer.
    var chosenElsewhere: AutofillEntry?
    /// L'app n'a pas encore été ouverte depuis la mise à jour.
    private(set) var isKeyForge1 = false
    private(set) var hasUnreadableDeposits = false
    var search = ""

    @ObservationIgnored var onAnswer: (@MainActor (AutofillAnswer) -> Void)?
    @ObservationIgnored private let desk: AutofillDesk
    @ObservationIgnored private var isVerified = false
    /// Les entrées de la liste qui ont un mot de passe, et celles qui ont un code.
    @ObservationIgnored private var withPassword: Set<UUID> = []
    @ObservationIgnored private var withCode: Set<UUID> = []

    init(desk: AutofillDesk = AutofillDesk()) {
        self.desk = desk
    }

    // MARK: Ce qui s'affiche

    /// Vrai quand iOS demande un code de validation plutôt qu'un identifiant.
    var wantsCode: Bool {
        switch request {
        case .codes, .singleCode: true
        default: false
        }
    }

    var place: AutofillPlace {
        switch request {
        case .list(let place, _), .single(_, let place), .codes(let place), .singleCode(_, let place),
             .save(_, let place): place
        case .signIn(_, let demand): AutofillPlace(sites: [demand.relyingParty])
        case .create(let creation): AutofillPlace(sites: [creation.request.relyingParty])
        case .insertText, .insertFromVault, .configuration: AutofillPlace()
        }
    }

    /// Vrai si l'écran se couvre : il a de quoi montrer un secret, un code ou un compte, et il est enregistré,
    /// recopié ou diffusé, ou l'app qui demande n'est plus devant. Toujours : l'extension ne voit pas les
    /// réglages de l'app. L'écran verrouillé, lui, dit pourquoi Face ID se présente, et ne montre rien, sauf le
    /// compte d'une passkey à créer : enregistré, il se couvre aussi.
    func isCovered(isCaptured: Bool) -> Bool {
        if case .create = request, isCaptured { return phase != .answered }
        return phase == .ready && request != .configuration && (isCaptured || host != .active)
    }

    /// Les passkeys du site, filtrées par la recherche.
    var visiblePasskeys: [PasskeyChoice] {
        let text = search.trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty else { return passkeys }
        return passkeys.filter {
            $0.title.localizedStandardContains(text) || $0.username.localizedStandardContains(text)
        }
    }

    /// Ce que cette entrée peut mettre dans le champ, au choix de l'utilisateur.
    func texts(of entry: AutofillEntry) -> [VaultText] {
        VaultText.allCases.filter {
            switch $0 {
            case .username: !entry.username.isEmpty
            case .password: withPassword.contains(entry.id)
            case .code: withCode.contains(entry.id)
            }
        }
    }

    /// Sans site d'un côté ou de l'autre, KeyForge ne sait pas si l'entrée est au bon endroit : il ne dit
    /// pas qu'elle n'y est pas.
    var warningTitle: String {
        place.site == nil || chosenElsewhere?.site == nil
            ? "Vérifiez la destination" : "Ce n'est pas le site de cette entrée"
    }

    /// Pourquoi une entrée d'un autre site ne part pas sans confirmation.
    func warning(for entry: AutofillEntry) -> String {
        let title = entry.title.isEmpty ? "Cette entrée" : "«\u{A0}\(entry.title)\u{A0}»"
        guard let asked = place.name else {
            return "iOS n'a pas dit quel site ou quelle app le demande. Vérifiez que \(title) est bien destiné à ce que vous avez sous les yeux."
        }
        guard let site = entry.site else {
            return "\(title) n'a pas de site dans KeyForge. Ne continuez que si \(asked) est bien le bon endroit."
        }
        guard place.site != nil else {
            return "\(title) est enregistré pour \(site). KeyForge ne peut pas vérifier que \(asked) est le bon endroit."
        }
        return "\(title) est enregistré pour \(site), pas pour \(asked). Un site qui en imite un autre s'y prend ainsi\u{A0}: vérifiez l'adresse avant de continuer."
    }

    // MARK: Demandes

    func start(_ request: Request) {
        self.request = request
        switch request {
        case .insertText: phase = .ready
        case .configuration: Task { await configure() }
        case .insertFromVault:
            // Le générateur était affiché : sa place est à l'écran verrouillé dès maintenant.
            phase = .locked
            Task { await unlock() }
        default: Task { await unlock() }
        }
    }

    /// Face ID, Touch ID ou le code, puis l'instantané. Toujours demandé : l'extension ne donne jamais
    /// un secret sans que le propriétaire soit là, même si le verrouillage de l'app est coupé.
    func unlock() async {
        guard phase != .unlocking, phase != .answered else { return }
        phase = .unlocking
        let owner = await desk.authenticate(reason)
        // Annulée pendant la demande : ne plus rien ouvrir, ni créer.
        guard phase == .unlocking else { return }
        guard let owner else {
            phase = .locked
            return
        }
        isVerified = owner.isVerified
        await attempt {
            try await desk.open(with: owner)
            isKeyForge1 = await desk.isKeyForge1
            hasUnreadableDeposits = try await desk.hasUnreadableDeposits()
            try await serve()
        }
    }

    private var reason: String {
        switch request {
        case .create: "Créer une passkey pour \(place.name ?? "ce site")"
        case .signIn: "Se connecter à \(place.name ?? "ce site") avec votre passkey"
        case .save: "Enregistrer un identifiant dans votre coffre KeyForge"
        case .configuration: "Proposer vos identifiants KeyForge au-dessus du clavier"
        default: "Remplir avec un identifiant de votre coffre KeyForge"
        }
    }

    /// Le coffre est ouvert : répondre aussitôt si iOS a demandé une chose précise.
    private func serve() async throws {
        switch request {
        case .single(let record, let place):
            if let id = record.flatMap(UUID.init(uuidString:)),
               let credential = try? await desk.credential(id, for: .services(place.sites)) {
                return answer(.password(credential))
            }
            // L'entrée a disparu, ou n'est plus celle de ce site : la liste à la place.
            request = .list(place, nil)
        case .singleCode(let record, let place):
            if let id = record.flatMap(UUID.init(uuidString:)),
               let code = try? await desk.code(id, for: .services(place.sites)) {
                return answer(.code(code))
            }
            request = .codes(place)
        case .signIn(let credential, let demand):
            return try await signIn(credential, demand)
        case .create(let creation):
            return try await create(creation)
        case .save(let draft, _):
            savePlan = try await desk.plan(draft)
            // Déjà dans KeyForge avec ce mot de passe : rien à confirmer.
            if savePlan == .unchanged { return answer(.saved) }
        case .list, .codes, .insertText, .insertFromVault, .configuration:
            break
        }
        try await loadList()
        // Annulée pendant la lecture : la demande a déjà sa réponse.
        guard phase == .unlocking else { return }
        phase = .ready
    }

    private func loadList() async throws {
        switch request {
        case .list(let place, let demand):
            passkeys = if let demand { try await desk.passkeys(for: demand) } else { [] }
            list = try await desk.list(.password, for: place.sites, matching: search)
        case .codes(let place):
            list = try await desk.list(.code, for: place.sites, matching: search)
        case .insertFromVault:
            let text = search
            let passwords = try await desk.list(.password, for: [], matching: text).others
            let codes = try await desk.list(.code, for: [], matching: text).others
            // Revenu au générateur, ou parti, pendant la lecture : la liste ne revient pas.
            guard request == .insertFromVault, phase == .ready || phase == .unlocking else { return }
            withPassword = Set(passwords.map(\.id))
            withCode = Set(codes.map(\.id))
            // Les favorites d'abord, puis par titre, qu'une entrée ait un mot de passe ou seulement un code.
            let entries = passwords + codes.filter { !withPassword.contains($0.id) }
            list = AutofillList(suggested: [], others: entries.sorted {
                $0.favorite == $1.favorite
                    ? $0.title.localizedStandardCompare($1.title) == .orderedAscending : $0.favorite
            })
        default:
            break
        }
    }

    /// La recherche a changé.
    func refresh() async {
        guard phase == .ready else { return }
        let asked = request
        await attempt {
            do {
                try await loadList()
            } catch {
                // Le coffre s'est fermé parce que l'écran a changé : ce n'est pas une panne.
                if phase == .ready, request == asked { throw error }
            }
        }
    }

    // MARK: Choisir

    /// Une entrée de la liste. Celle d'un autre site attend une confirmation.
    func choose(_ entry: AutofillEntry) async {
        guard list.suggested.contains(entry) else {
            chosenElsewhere = entry
            return
        }
        await give(entry, to: .services(place.sites))
    }

    /// L'utilisateur, averti, confirme une entrée d'un autre site.
    func giveElsewhere(_ entry: AutofillEntry) async {
        chosenElsewhere = nil
        await give(entry, to: .chosenByUser)
    }

    private func give(_ entry: AutofillEntry, to destination: AutofillDestination) async {
        await attempt {
            if wantsCode {
                answer(.code(try await desk.code(entry.id, for: destination)))
            } else {
                answer(.password(try await desk.credential(entry.id, for: destination)))
            }
        }
    }

    /// L'utilisateur, averti, choisit ce que cette entrée met dans le champ.
    func insert(_ text: VaultText, of entry: AutofillEntry) async {
        chosenElsewhere = nil
        guard phase == .ready, request == .insertFromVault else { return }
        await attempt {
            switch text {
            case .username:
                // Sans les espaces autour, comme le remplissage.
                answer(.text(SecretString(entry.username.trimmingCharacters(in: .whitespacesAndNewlines))))
            case .password:
                answer(.text(try await desk.credential(entry.id, for: .chosenByUser).password))
            case .code:
                answer(.text(try await desk.code(entry.id, for: .chosenByUser)))
            }
        }
    }

    /// Du coffre au générateur, qui n'en a pas besoin : rien n'en reste ouvert.
    func backToForge() {
        guard request == .insertFromVault, phase != .unlocking, phase != .answered else { return }
        (request, phase) = (.insertText, .ready)
        close()
    }

    func choose(_ passkey: PasskeyChoice) async {
        guard case .list(_, let demand?) = request else { return }
        await attempt { try await signIn(passkey.credentialId, demand) }
    }

    /// Le code du moment d'une entrée du site demandé, et les secondes qui lui restent. `nil` : un code
    /// à compteur, qui ne se montre pas avant d'être choisi.
    func liveCode(of entry: AutofillEntry) async -> (code: SecretString, seconds: UInt32)? {
        guard case .timed(let code, let seconds, _)? =
            try? await desk.currentCode(entry.id, for: .services(place.sites))
        else { return nil }
        return (code, seconds)
    }

    // MARK: Passkeys

    private func signIn(_ credential: Data, _ demand: PasskeyDemand) async throws {
        answer(.signedIn(try await desk.signIn(with: credential, to: demand, verified: isVerified), demand))
    }

    private func create(_ creation: PasskeyCreation) async throws {
        do {
            let passkey = try await desk.createPasskey(
                creation.request, requiresVerification: creation.requiresVerification, verified: isVerified
            )
            await desk.publishSuggestions()
            answer(.created(passkey, creation))
        } catch let error as KeyForgeError where error.code == .alreadyExists {
            answer(.alreadyKnown)
        }
    }

    // MARK: Enregistrer

    /// L'utilisateur a confirmé.
    func confirmSave() async {
        guard phase == .ready, case .save(let draft, _) = request else { return }
        phase = .unlocking
        await attempt {
            try await desk.save(draft)
            await desk.publishSuggestions()
            answer(.saved)
        }
    }

    /// Enregistre sans rien afficher quand c'est possible. Faux : il faut l'écran.
    func saveSilently(_ draft: SaveRequest, mayReplace: Bool) async -> Bool {
        guard await desk.saveSilently(draft, mayReplace: mayReplace) else {
            await desk.close()
            return false
        }
        await desk.publishSuggestions()
        await desk.close()
        return true
    }

    // MARK: Configurer

    /// À l'activation dans les réglages d'iOS : les sites et les noms, jamais un secret, sont proposés
    /// au-dessus du clavier.
    func configure() async {
        phase = .unlocking
        var owner: AutofillOwner?
        if await desk.needsAuthentication() {
            owner = await desk.authenticate(reason)
            // Refusé : l'app publiera les suggestions à sa prochaine ouverture.
            if owner == nil { phase = .ready; return }
        }
        await attempt {
            try await desk.open(with: owner)
            await desk.publishSuggestions()
            await desk.close()
            phase = .ready
        }
    }

    // MARK: Répondre

    func cancel() {
        guard phase != .answered else { return }
        if case .failed = phase, case .signIn = request {
            answer(.passkeyGone)
        } else {
            answer(.cancelled)
        }
    }

    func insert(_ secret: SecretString) {
        answer(.text(secret))
    }

    func finishConfiguration() {
        answer(.configured)
    }

    /// L'app qui demande passe derrière, ou revient. Quittée, elle ferme le coffre, sans attendre que l'écran parte.
    func hostBecame(_ host: Host) {
        self.host = host
        if host == .background { close() }
    }

    /// L'écran est parti : plus rien ne reste en mémoire.
    func close() {
        (list, passkeys, chosenElsewhere, search) = (AutofillList(suggested: [], others: []), [], nil, "")
        (withPassword, withCode) = ([], [])
        if phase == .ready, request != .insertText, request != .configuration { phase = .locked }
        Task { await desk.close() }
    }

    private func answer(_ answer: AutofillAnswer) {
        // Annulée pendant que la réponse se préparait : iOS n'en attend plus.
        guard phase != .answered else { return }
        phase = .answered
        onAnswer?(answer)
        close()
    }

    private func attempt(_ work: () async throws -> Void) async {
        do {
            try await work()
        } catch {
            guard phase != .answered else { return }
            let title = (error as? AutofillTrouble)?.title ?? "Une erreur s'est produite"
            phase = .failed(title: title, message: error.localizedDescription)
        }
    }
}
