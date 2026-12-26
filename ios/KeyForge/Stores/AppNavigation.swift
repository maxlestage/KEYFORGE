import Foundation
import Observation

// Où l'on va dans l'app, sans rien dessiner.

/// Les outils : une page qui les liste sur iPhone, une ligne chacun dans la barre latérale de l'iPad.
enum AppTool: CaseIterable, Identifiable, Hashable, Sendable {
    case identities, sharing, developer, recovery, journal

    var id: Self { self }

    var title: String {
        switch self {
        case .identities: "Identités"
        case .sharing: "Partage"
        case .developer: "Développeur"
        case .recovery: "Récupération"
        case .journal: "Journal"
        }
    }

    var symbol: String {
        switch self {
        case .identities: "person.text.rectangle.fill"
        case .sharing: "person.2.fill"
        case .developer: "curlybraces"
        case .recovery: "lifepreserver.fill"
        case .journal: "list.bullet.rectangle.fill"
        }
    }

    /// Ce qu'on y fait, en une phrase.
    var detail: String {
        switch self {
        case .identities: "Clés SSH, signatures, certificats et passkeys."
        case .sharing: "Envoyer un secret chiffré, en recevoir, vérifier ses contacts."
        case .developer: "Projets, fichiers .env, secrets à renouveler."
        case .recovery: "Sauvegarder, vérifier, restaurer, importer et exporter."
        case .journal: "Ce qui s'est passé dans ce coffre, sur cet appareil."
        }
    }
}

/// Les destinations de l'app. Les onglets de l'iPhone et la barre latérale de l'iPad en viennent tous deux.
enum AppDestination: Identifiable, Hashable, Sendable {
    case home, vault, generator, tools, settings
    /// Un outil déplié, sur iPad.
    case tool(AppTool)

    static let tabs: [AppDestination] = [.home, .vault, .generator, .tools, .settings]
    /// Celles de l'iPad, dans l'ordre de la barre latérale. Neuf : une par chiffre du clavier.
    static let sidebar = [.home, .vault, .generator] + AppTool.allCases.map(AppDestination.tool) + [.settings]

    var id: Self { self }

    var title: String {
        switch self {
        case .home: "Accueil"
        case .vault: "Coffre"
        case .generator: "Générer"
        case .tools: "Outils"
        case .settings: "Réglages"
        case .tool(let tool): tool.title
        }
    }

    /// Vrai si l'écran garde une saisie qui ne vient pas du coffre.
    var worksWhileLocked: Bool { self == .generator || self == .settings }

    var symbol: String {
        switch self {
        case .home: "house.fill"
        case .vault: "lock.shield.fill"
        case .generator: "wand.and.stars"
        case .tools: "wrench.and.screwdriver.fill"
        case .settings: "gearshape.fill"
        case .tool(let tool): tool.symbol
        }
    }
}

/// Où mène un écran du coffre, dans sa pile de navigation.
enum VaultRoute: Hashable, Sendable {
    case item(UUID)
    /// Les archives, ou la corbeille.
    case list(ItemState)
    case codes
    case vaults
    /// Les dossiers et les étiquettes.
    case labels
}

/// Une feuille ouverte au-dessus de l'app, d'où qu'on soit. Le verrouillage referme les écrans du coffre et
/// leurs feuilles ; celle-ci reste, avec sa saisie. Ce qu'elle montre du coffre, elle le cache elle-même.
enum AppSheet: Identifiable, Hashable, Sendable {
    /// `in` : le coffre à proposer ; nul, le premier.
    case newItem(ItemKind, ItemTemplate? = nil, in: UUID? = nil)
    /// Une entrée à modifier, secrets compris : `authorize(.reveal)` d'abord.
    case editItem(Item)
    /// Un secret de développeur à ajouter, ou dont la valeur change.
    case newSecret(project: UUID, environment: String)
    case renewSecret(UUID, name: String)
    case send
    case backUp
    case verifyBackup
    case restore

    var id: Self { self }
}

/// La navigation d'une fenêtre : la destination affichée, la pile du coffre et la feuille du moment. Chaque
/// écran garde le reste, tant que l'app est ouverte.
@MainActor
@Observable
final class AppNavigation {
    var destination = AppDestination.generator
    var vaultPath: [VaultRoute] = []
    /// L'outil ouvert depuis la page Outils, sur iPhone.
    var tool: AppTool?
    /// L'iPad montre les outils dépliés dans sa barre latérale : il n'a pas de page Outils.
    @ObservationIgnored var hasSidebar = false
    var sheet: AppSheet?
    /// L'entrée qui vient d'être ajoutée, à montrer dans le coffre dès que sa liste est là.
    var arriving: UUID?

    /// Le premier écran. Le générateur sert sans ouvrir le coffre ; un coffre à créer, à mettre à jour ou en
    /// panne se règle à l'accueil, où mène aussi un rappel touché.
    func start(_ state: StartupState?, fromReminder: Bool = false) {
        if fromReminder { return destination = .home }
        guard let state else { return destination = .generator }
        destination = state.isPlainlyClosed ? .generator : .home
    }

    /// Va où un écran le demande, quand ce n'est pas une page de sa propre pile.
    func open(_ route: ControlRoute) {
        switch route {
        case .vault: showVault([])
        case .trash: showVault([.list(.trashed)])
        case .codes: showVault([.codes])
        case .generator: destination = .generator
        case .tool(let tool):
            if hasSidebar { return destination = .tool(tool) }
            self.tool = tool
            destination = .tools
        case .newItem(let kind, let template): sheet = .newItem(kind, template)
        case .share: sheet = .send
        case .backUp: sheet = .backUp
        case .verifyBackup: sheet = .verifyBackup
        case .restore: sheet = .restore
        case .security, .leaks, .journal, .privacy, .crypto, .sync, .autofill, .licences, .asideVaults, .item, .identity, .contact:
            assertionFailure("Une page s'ouvre dans la pile qui la demande\u{A0}: ControlStack")
        }
    }

    /// Montre la fiche de ce qui vient d'être ajouté. Plusieurs entrées à la fois : rien ne bouge, le message
    /// dit leur nombre. Un code ajouté depuis la liste des codes s'y voit déjà. À n'appeler que coffre ouvert :
    /// ajouter ne demande pas de le déverrouiller.
    func showAdded(_ ids: [UUID], as kind: ItemKind? = nil) {
        guard ids.count == 1, let id = ids.first else { return }
        if kind == .otp, destination == .vault, vaultPath.last == .codes { return }
        showVault([])
        arriving = id
    }

    private func showVault(_ path: [VaultRoute]) {
        vaultPath = path
        destination = .vault
    }
}
