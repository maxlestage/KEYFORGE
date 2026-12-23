import SwiftUI

/// Une liste du coffre et sa fiche : côte à côte quand la largeur le permet, l'une puis l'autre sinon.
/// Le coffre fermé s'ouvre ici, et referme la fiche en se verrouillant.
///
/// À placer dans une `NavigationStack`. Les fiches portent leur propre en-tête : elles n'ont ni titre ni
/// bouton dans la barre, qui appartient à la liste.
struct VaultColumns<Route: Hashable, Content: View, Detail: View>: View {
    @Binding var route: Route?
    /// Ce que dit la seconde colonne tant que rien n'est choisi.
    let placeholder: String
    let symbol: String
    @ViewBuilder let list: Content
    @ViewBuilder let detail: (Route) -> Detail
    @Environment(VaultStore.self) private var vault
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var width: CGFloat = 0

    /// Aux tailles d'accessibilité, deux colonnes couperaient les mots.
    private var isWide: Bool { width >= 820 && !typeSize.isAccessibilitySize }
    private var isShown: Bool { vault.showsContent }

    var body: some View {
        VaultGate(opensAtOnce: true) {
            HStack(spacing: 0) {
                // La même liste dans les deux cas : tourner l'iPad ne perd ni la recherche ni la position.
                list.frame(maxWidth: isWide ? 360 : .infinity, maxHeight: .infinity)
                if isWide {
                    Divider().overlay(Color.line)
                    Group {
                        if let route {
                            detail(route).id(route)
                        } else {
                            ContentUnavailableView {
                                Label(placeholder, systemImage: symbol)
                            }
                        }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
        .environment(\.isInColumns, isWide)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background {
            GeometryReader { proxy in
                Color.clear
                    .onAppear { width = proxy.size.width }
                    .onChange(of: proxy.size.width) { _, new in width = new }
            }
        }
        .background(ForgeBackground(intensity: 0.5))
        .navigationDestination(item: Binding(
            // Largeur pas encore mesurée : attendre, plutôt que d'ouvrir une fiche pour la refermer aussitôt.
            get: { width == 0 || isWide || !isShown ? nil : route },
            set: { if !isWide { route = $0 } }
        )) { route in
            detail(route)
                // Une identité remplacée laisse la place à la nouvelle : une autre fiche, sans l'ancien état.
                .id(route)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(ForgeBackground(intensity: 0.5))
                .navigationBarTitleDisplayMode(.inline)
        }
        .onChange(of: isShown) { _, isShown in
            if !isShown { route = nil }
        }
    }
}

private struct InColumnsKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// Vrai quand la fiche est à côté de la liste : la ligne choisie se montre.
    var isInColumns: Bool {
        get { self[InColumnsKey.self] }
        set { self[InColumnsKey.self] = newValue }
    }
}

/// Une ligne de liste qui ouvre une fiche.
struct RouteRow<Route: Hashable, Content: View>: View {
    let to: Route
    @Binding var route: Route?
    @ViewBuilder let content: Content
    @Environment(\.isInColumns) private var isInColumns
    @Environment(\.dynamicTypeSize) private var typeSize

    private var isChosen: Bool { isInColumns && route == to }

    var body: some View {
        Button {
            route = to
        } label: {
            HStack(spacing: 12) {
                content
                Spacer(minLength: 0)
                if !typeSize.isAccessibilitySize {
                    Image(systemName: "chevron.forward")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(Color.textSecondary)
                        .accessibilityHidden(true)
                }
            }
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .listRowBackground(isChosen ? Color.surfaceHigh : Color.surface.opacity(0.85))
        .accessibilityAddTraits(isChosen ? .isSelected : [])
    }
}

/// Le symbole et les textes d'une ligne. Aux tailles d'accessibilité, le symbole laisse sa place au texte,
/// et la marque passe dessous.
struct ForgeRowLabel: View {
    let title: String
    var detail: String?
    let symbol: String
    var tint: Color = .ember
    /// La marque d'un état, à droite, et ce qu'en dit VoiceOver.
    var mark: (symbol: String, color: Color, label: String)?
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let isLarge = typeSize.isAccessibilitySize
        let layout = isLarge ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8)) : AnyLayout(HStackLayout(spacing: 14))
        layout {
            if !isLarge {
                Image(systemName: symbol)
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(tint)
                    .frame(minWidth: 30)
                    .accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: 3) {
                Text(title)
                    .font(.body.weight(.semibold))
                    .foregroundStyle(Color.textPrimary)
                if let detail {
                    Text(detail).font(.subheadline).foregroundStyle(Color.textSecondary)
                }
            }
            .multilineTextAlignment(.leading)
            if let mark {
                if !isLarge { Spacer(minLength: 0) }
                Image(systemName: mark.symbol)
                    .foregroundStyle(mark.color)
                    .accessibilityLabel(mark.label)
            }
        }
        .padding(.vertical, 4)
    }
}

/// Ce dont une lecture du coffre dépend : à donner à `.task(id:)`.
struct VaultVersion: Equatable {
    var revision: Int
    var isOpen: Bool
}

extension VaultStore {
    var version: VaultVersion { VaultVersion(revision: revision, isOpen: isOpen) }

    /// Vrai tant que ce qui vient du coffre reste à l'écran : ouvert, ou un instant en arrière-plan.
    var showsContent: Bool { phase == .open || phase == .suspended }
}
