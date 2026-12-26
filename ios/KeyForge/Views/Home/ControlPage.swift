import SwiftUI

// Le cadre commun de l'accueil, des contrôles et des réglages : une pile dont les pages s'ouvrent entre
// elles, une page en une ou deux colonnes, et ses lignes.

/// Une pile de navigation où les pages s'ouvrent les unes les autres. `open` reçoit ce qui est ailleurs dans
/// l'app.
struct ControlStack<Root: View>: View {
    let open: (ControlRoute) -> Void
    /// Reçoit de quoi ouvrir une destination, quelle qu'elle soit.
    @ViewBuilder let root: (@escaping (ControlRoute) -> Void) -> Root
    @Environment(VaultStore.self) private var vault
    @State private var path: [ControlRoute] = []

    var body: some View {
        NavigationStack(path: $path) {
            root(follow)
                .sidebarButton()
                .navigationDestination(for: ControlRoute.self) { ControlScreen(route: $0, open: follow) }
        }
        // Verrouillé, le coffre referme ses fiches.
        .onChange(of: vault.showsContent) { _, isShown in
            if !isShown { path = Array(path.prefix { $0.worksWhileLocked }) }
        }
    }

    private func follow(_ route: ControlRoute) {
        Haptics.tap()
        if route.isPage { path.append(route) } else { open(route) }
    }
}

/// La page d'une destination, à montrer dans une pile de navigation.
struct ControlScreen: View {
    let route: ControlRoute
    let open: (ControlRoute) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        switch route {
        case .security: GuardView(open: open)
        case .leaks: LeakCheckView(open: open)
        case .journal: JournalView(open: open)
        case .privacy: PrivacyView(open: open)
        case .crypto: CryptoView(open: open)
        case .sync: SyncSettingsView()
        case .autofill: AutoFillSettingsView()
        case .licences: LicencesView()
        case .asideVaults: AsideVaultsView()
        case .item(let id): VaultDetailView(id: id)
        case .identity(let id):
            IdentityDetailView(id: id, follow: { open(.identity($0)) }, close: { dismiss() }).toolScreen("Identité")
        case .contact(let id): ContactDetailView(id: id, close: { dismiss() }).toolScreen("Contact")
        // Onglets et feuilles : `ControlStack` les a déjà confiés à l'app.
        case .vault, .trash, .codes, .generator, .tool, .newItem, .share, .backUp, .verifyBackup, .restore: EmptyView()
        }
    }
}

/// Une page de cartes : deux colonnes quand la largeur le permet, une seule sinon.
struct ControlPage<Main: View, Side: View>: View {
    @ViewBuilder let main: Main
    @ViewBuilder let side: Side
    @State private var width: CGFloat = 0
    @Environment(\.dynamicTypeSize) private var typeSize

    /// Assez large pour deux colonnes lisibles.
    private var isWide: Bool { width >= 820 && !typeSize.isAccessibilitySize && Side.self != EmptyView.self }

    var body: some View {
        let layout = isWide
            ? AnyLayout(HStackLayout(alignment: .top, spacing: 18))
            : AnyLayout(VStackLayout(spacing: 18))
        ScrollView {
            layout {
                // Chaque colonne garde sa hauteur : côte à côte, un texte y perdrait sinon sa dernière ligne.
                VStack(spacing: 18) { main }.frame(maxWidth: .infinity).fixedSize(horizontal: false, vertical: true)
                VStack(spacing: 18) { side }.frame(maxWidth: .infinity).fixedSize(horizontal: false, vertical: true)
            }
            .padding(20)
            .frame(maxWidth: isWide ? 1_160 : Theme.columnWidth)
            .frame(maxWidth: .infinity)
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
    }
}

/// Une ligne qui ouvre quelque chose : une icône, un titre, un détail.
struct ControlRow: View {
    let title: String
    var detail: String?
    let symbol: String
    var color = Color.ember
    /// `nil` : la ligne se lit seulement.
    let action: (() -> Void)?

    var body: some View {
        if let action {
            Button(action: action) { label }.buttonStyle(.plain)
        } else {
            label.accessibilityElement(children: .combine)
        }
    }

    private var label: some View {
        ControlLabel(title: title, detail: detail, symbol: symbol, color: color, opens: action != nil)
    }
}

/// `AdaptiveRow`, alignée au bord : ce qui passe à la ligne aux tailles d'accessibilité reste à gauche.
struct LeadingRow<Content: View>: View {
    var alignment = VerticalAlignment.center
    @ViewBuilder let content: Content
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
            : AnyLayout(HStackLayout(alignment: alignment, spacing: 12))
        layout { content }.frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// L'icône, le titre et le détail. L'icône passe au-dessus aux tailles d'accessibilité, pour laisser la
/// largeur au texte.
struct ControlLabel: View {
    let title: String
    var detail: String?
    let symbol: String
    var color = Color.ember
    var opens = false
    @Environment(\.dynamicTypeSize) private var typeSize
    /// Grandit avec l'icône : d'une ligne à l'autre, les titres restent alignés.
    @ScaledMetric(relativeTo: .body) private var symbolWidth: CGFloat = 26

    var body: some View {
        let isLarge = typeSize.isAccessibilitySize
        let layout = isLarge
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
            : AnyLayout(HStackLayout(alignment: .center, spacing: 12))
        layout {
            Image(systemName: symbol)
                .font(.body.weight(.semibold))
                .foregroundStyle(color)
                .frame(minWidth: isLarge ? nil : symbolWidth)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Color.textPrimary)
                if let detail, !detail.isEmpty {
                    Text(detail)
                        .font(.footnote)
                        .foregroundStyle(Color.textSecondary)
                }
            }
            .multilineTextAlignment(.leading)
            .frame(maxWidth: .infinity, alignment: .leading)
            if opens, !isLarge {
                Image(systemName: "chevron.right")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(Color.textSecondary)
                    .accessibilityHidden(true)
            }
        }
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
        .contentShape(Rectangle())
    }
}

/// Où en est la sauvegarde : le même mot sur l'accueil et dans Récupération.
struct BackupStandingLabel: View {
    let standing: BackupStanding

    var body: some View {
        ControlLabel(
            title: standing.title(), detail: standing.detail,
            symbol: standing.need == .none ? "checkmark.seal.fill" : "exclamationmark.triangle.fill",
            color: standing.need == .none ? .success : standing.need == .missing ? .danger : .warning
        )
        .accessibilityElement(children: .combine)
    }
}

/// Le trait entre deux lignes d'une carte.
struct ControlDivider: View {
    var body: some View { Divider().overlay(Color.line) }
}

/// Une lecture qui a échoué, et de quoi la refaire.
struct ControlProblem: View {
    let message: String
    let retry: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ErrorLine(message: message)
            Button(action: retry) { Label("Réessayer", systemImage: "arrow.clockwise").wideLabel() }
                .buttonStyle(.bordered)
                .tint(.ember)
        }
        .forgeCard()
    }
}

/// Le score, dans un anneau qui se remplit.
struct ScoreRing: View {
    let score: SecurityScore
    @ScaledMetric(relativeTo: .largeTitle) private var scaledSide: CGFloat = 112
    @State private var shown = 0.0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var side: CGFloat { min(scaledSide, 190) }

    var body: some View {
        ZStack {
            Circle().stroke(Color.track, lineWidth: 11)
            Circle()
                .trim(from: 0, to: shown)
                .stroke(score.color, style: StrokeStyle(lineWidth: 11, lineCap: .round))
                .rotationEffect(.degrees(-90))
            VStack(spacing: 0) {
                Text("\(Int(score.value))")
                    .font(.system(.largeTitle, design: .rounded).weight(.heavy))
                    .foregroundStyle(Color.textPrimary)
                Text("sur 100").font(.caption2).foregroundStyle(Color.textSecondary)
            }
            .lineLimit(1)
            .minimumScaleFactor(0.5)
            .padding(16)
        }
        .frame(width: side, height: side)
        .onAppear { fill() }
        .onChange(of: score.value) { fill() }
        .accessibilityElement()
        .accessibilityLabel("Score de sécurité")
        .accessibilityValue("\(Int(score.value)) sur 100, \(score.verdict)")
    }

    private func fill() {
        withAnimation(reduceMotion ? nil : .spring(response: 0.9, dampingFraction: 0.85)) {
            shown = Double(score.value) / 100
        }
    }
}

extension SecurityScore {
    var color: Color {
        switch value {
        case 95...: SecretStrength.excellent.color
        case 80..<95: SecretStrength.strong.color
        case 50..<80: SecretStrength.weak.color
        default: SecretStrength.veryWeak.color
        }
    }
}

extension FindingSeverity {
    var color: Color {
        switch self {
        case .critical: .danger
        case .high: .failure
        case .medium: .warning
        case .low: .gold
        case .advice: .violet
        }
    }
}

extension EventSeverity {
    var color: Color {
        switch self {
        case .info: .textSecondary
        case .notice: .gold
        case .warning: .danger
        }
    }
}

/// Une ligne du journal.
struct JournalRow: View {
    let entry: JournalEntry
    let names: [UUID: NamedSubject]
    /// Vrai : le jour est dit aussi, hors d'une liste rangée par jour.
    var showsDay = false
    let open: (ControlRoute) -> Void

    private var route: ControlRoute? { entry.subject.flatMap { names[$0]?.route } }

    private var detail: String {
        let time = entry.at.formatted(date: .omitted, time: .shortened)
        let when = showsDay ? "\(entry.at.relativeDay()), \(time)" : time
        return [when, entry.detail(names)].compactMap { $0 }.joined(separator: " · ")
    }

    var body: some View {
        ControlRow(
            title: entry.label, detail: detail,
            symbol: entry.severity == .warning ? "exclamationmark.triangle.fill" : entry.category.symbol,
            color: entry.severity.color, action: route.map { route in { open(route) } }
        )
    }
}
