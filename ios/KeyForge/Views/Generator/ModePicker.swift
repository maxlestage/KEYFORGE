import SwiftUI

/// Le mode du générateur : une grille où chaque nom se lit en entier. Aux tailles d'accessibilité, un menu,
/// qu'une grille de grands textes repousserait hors de l'écran.
struct ModePicker: View {
    @Environment(GeneratorModel.self) private var model
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .footnote) private var cellHeight: CGFloat = 62
    @Namespace private var selection

    private static let modes = secretModes()

    var body: some View {
        if typeSize.isAccessibilitySize { menu } else { grid }
    }

    private var menu: some View {
        @Bindable var model = model
        return Menu {
            Picker("Mode", selection: $model.mode) {
                ForEach(Self.modes, id: \.mode) { Label($0.title, systemImage: $0.mode.symbol).tag($0.mode) }
            }
        } label: {
            HStack(spacing: 12) {
                Text(Self.modes.first { $0.mode == model.mode }?.title ?? "")
                    .font(.headline)
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Image(systemName: "chevron.up.chevron.down")
            }
            .foregroundStyle(Color.textPrimary)
            .forgeCard(padding: 16)
        }
        .accessibilityLabel("Mode")
        .accessibilityValue(Self.modes.first { $0.mode == model.mode }?.title ?? "")
    }

    private var grid: some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 4), count: 3), spacing: 4) {
            ForEach(Self.modes, id: \.mode) { cell($0) }
        }
        .padding(5)
        .background(RoundedRectangle(cornerRadius: Theme.corner, style: .continuous).fill(Color.surface))
        .overlay(RoundedRectangle(cornerRadius: Theme.corner, style: .continuous).strokeBorder(Color.line))
    }

    private func cell(_ info: SecretModeInfo) -> some View {
        let isSelected = model.mode == info.mode
        return Button {
            Haptics.selection()
            withAnimation(.spring(response: 0.4, dampingFraction: 0.78)) { model.mode = info.mode }
        } label: {
            VStack(spacing: 5) {
                Image(systemName: info.mode.symbol)
                // Deux lignes : « Mot de passe » passe à la ligne entre deux mots plutôt que de rétrécir.
                Text(info.shortTitle).lineLimit(2).multilineTextAlignment(.center)
            }
            .font(.footnote.weight(.semibold))
            .foregroundStyle(isSelected ? Color.onAccent : Color.textSecondary)
            .padding(.horizontal, 4)
            .frame(maxWidth: .infinity, minHeight: cellHeight)
            .background {
                if isSelected {
                    RoundedRectangle(cornerRadius: Theme.corner - 5, style: .continuous)
                        .fill(Theme.ember)
                        .matchedGeometryEffect(id: "mode", in: selection)
                        .shadow(color: .ember.opacity(0.4), radius: 10)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(info.title)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .accessibilityShowsLargeContentViewer {
            Label(info.title, systemImage: info.mode.symbol)
        }
    }
}

// MARK: - Profils

/// Des réglages prêts : en choisir un règle le générateur, et tire un secret.
struct ProfileListView: View {
    @Environment(GeneratorModel.self) private var model
    @Environment(\.dismiss) private var dismiss

    private static let profiles = secretProfiles()

    var body: some View {
        NavigationStack {
            ToolScroll {
                CardGrid {
                    ForEach(Self.profiles, id: \.profile) { profile in
                        let isSelected = model.matches(profile.recipe)
                        Button {
                            Haptics.tap(.medium)
                            model.apply(profile.recipe)
                            dismiss()
                        } label: {
                            ToolCard(
                                title: profile.title, detail: profile.explanation, symbol: profile.profile.symbol,
                                note: isSelected ? "Réglage actuel" : nil
                            )
                        }
                        .buttonStyle(PressableStyle())
                        .accessibilityAddTraits(isSelected ? .isSelected : [])
                    }
                }
            }
            .background(ForgeBackground(intensity: 0.4))
            .navigationTitle("Profils")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Fermer") { dismiss() }
                }
            }
        }
        .presentationDragIndicator(.visible)
    }
}
