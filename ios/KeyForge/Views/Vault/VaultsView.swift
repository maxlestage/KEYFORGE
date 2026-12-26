import SwiftUI

/// Les coffres : les créer, les nommer, les reconnaître à leur couleur, les supprimer.
struct VaultsView: View {
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var editing: Editing?
    @State private var deleting: VaultSummary?

    private struct Editing: Identifiable {
        let id = UUID()
        /// `nil` : un coffre neuf.
        var vault: VaultSummary?
    }

    var body: some View {
        List {
            Section {
                ForEach(vault.vaults) { row($0) }
            } footer: {
                Text(vault.vaults.count > 1
                    ? "Chaque coffre a sa propre clé de chiffrement. Une entrée se déplace de l'un à l'autre avec son historique."
                    : "Un seul coffre suffit souvent. Un second sert à séparer, par exemple, la maison et le travail.").formNote()
            }
            Section {
                Button { editing = Editing() } label: { Label("Nouveau coffre", systemImage: "plus.circle.fill") }
                    .listRowBackground(Color.surface.opacity(0.85))
            }
        }
        .scrollContentBackground(.hidden)
        .background(ForgeBackground(intensity: 0.5))
        .navigationTitle("Coffres")
        .navigationBarTitleDisplayMode(.inline)
        .sheet(item: $editing) { editing in VaultEditorView(edited: editing.vault) }
        .confirmationDialog(
            deleting.map { "Supprimer le coffre «\u{A0}\($0.details.name)\u{A0}»\u{202F}?" } ?? "",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            titleVisibility: .visible, presenting: deleting
        ) { home in
            Button(home.total == 0 ? "Supprimer" : "Supprimer avec \(counted(home.total, "entrée", "entrées"))", role: .destructive) {
                delete(home)
            }
        } message: { home in
            Text(home.total == 0
                ? "Ce coffre est vide."
                : "\(home.contents), leur historique et leurs fichiers s'effacent pour toujours, sans passer par la corbeille. Pour les garder, déplacez-les d'abord.")
        }
    }

    private func row(_ home: VaultSummary) -> some View {
        Button { editing = Editing(vault: home) } label: {
            HStack(spacing: 14) {
                VaultBadge(details: home.details)
                VStack(alignment: .leading, spacing: 3) {
                    Text(home.details.name).font(.body.weight(.semibold)).foregroundStyle(Color.textPrimary)
                    Text(home.total == 0 ? "Vide" : home.contents)
                        .font(.subheadline)
                        .foregroundStyle(Color.textSecondary)
                }
                Spacer(minLength: 0)
                Image(systemName: "pencil").foregroundStyle(Color.textSecondary).accessibilityHidden(true)
            }
            .padding(.vertical, 4)
            .contentShape(Rectangle())
            .accessibilityElement(children: .combine)
        }
        .buttonStyle(.plain)
        .accessibilityHint("Modifie son nom, son symbole et sa couleur")
        .listRowBackground(Color.surface.opacity(0.85))
        .swipeActions(edge: .trailing, allowsFullSwipe: false) { deleteButton(home) }
        .contextMenu { deleteButton(home) }
    }

    /// Le dernier coffre reste.
    @ViewBuilder
    private func deleteButton(_ home: VaultSummary) -> some View {
        if vault.vaults.count > 1 {
            Button { deleting = home } label: { Label("Supprimer", systemImage: "trash") }.tint(.danger)
        }
    }

    private func delete(_ home: VaultSummary) {
        Task {
            guard await vault.authorize(.delete, reason: "Supprimez le coffre «\u{A0}\(home.details.name)\u{A0}»") else { return }
            ItemActions(vault, toasts).run("Coffre supprimé", symbol: "trash.fill") {
                try await vault.deleteVault(home.id)
                Haptics.warning()
            }
        }
    }
}

private extension VaultSummary {
    var total: Int { Int(clamping: active) + Int(clamping: archived) + Int(clamping: trashed) }

    /// « 12 entrées, 2 archivées, 1 à la corbeille ».
    var contents: String {
        [
            counted(Int(clamping: active), "entrée", "entrées"),
            archived > 0 ? counted(Int(clamping: archived), "archivée", "archivées") : nil,
            trashed > 0 ? "\(trashed)\u{A0}à\u{A0}la\u{A0}corbeille" : nil,
        ].compactMap { $0 }.joined(separator: ", ")
    }
}

/// Le nom, le symbole et la couleur d'un coffre.
struct VaultEditorView: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    private let edited: UUID?
    /// L'aspect tel qu'il est rangé. Une icône ou une couleur que cette version ne connaît pas se montre
    /// autrement ; tant qu'on n'y touche pas, elle reste.
    private let original: VaultDetails?
    private let shownColor: VaultColor
    @State private var name: String
    @State private var symbol: String
    @State private var color: VaultColor
    @State private var isSaving = false
    @State private var problem: String?
    @Environment(VaultStore.self) private var vault
    @Environment(\.dismiss) private var dismiss
    @ScaledMetric(wrappedValue: 52, relativeTo: .title2) private var side: CGFloat

    /// `nil` : un coffre neuf.
    init(edited: VaultSummary?) {
        let color = edited.flatMap { VaultColor(rawValue: $0.details.color) } ?? .ember
        (self.edited, original, shownColor) = (edited?.id, edited?.details, color)
        _name = State(initialValue: edited?.details.name ?? "")
        _symbol = State(initialValue: edited?.details.symbol ?? VaultDetails.defaultSymbol)
        _color = State(initialValue: color)
    }

    private var details: VaultDetails { VaultDetails(name: name.trimmed, icon: symbol, color: color.rawValue) }

    /// Une barre de navigation ne passe pas à la ligne : plus court dès que le texte grandit.
    private var screenTitle: String {
        let isShort = typeSize > .large
        return edited == nil ? (isShort ? "Nouveau" : "Nouveau coffre") : (isShort ? "Modifier" : "Modifier le coffre")
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    VStack(spacing: 14) {
                        VaultBadge(details: details, side: 84)
                        TextField("Nom du coffre", text: $name, prompt: .hint("Nom (ex. Travail)"))
                            .font(.title3.weight(.semibold))
                            .multilineTextAlignment(.center)
                    }
                    .padding(.vertical, 8)
                    if let problem {
                        ErrorLine(message: problem)
                    }
                }
                Section {
                    grid {
                        ForEach(VaultColor.allCases) { choice in
                            cell(choice.label, isOn: color == choice) { color = choice } content: {
                                Circle().fill(choice.color).padding(10)
                            }
                        }
                    }
                } header: {
                    Text("Couleur").formNote()
                }
                Section {
                    grid {
                        ForEach(VaultDetails.symbols, id: \.name) { choice in
                            cell(choice.label, isOn: symbol == choice.name) { symbol = choice.name } content: {
                                Image(systemName: choice.name)
                                    .font(.title3)
                                    .minimumScaleFactor(0.5)
                                    .foregroundStyle(symbol == choice.name ? color.color : Color.textPrimary)
                            }
                        }
                    }
                } header: {
                    Text("Symbole").formNote()
                }
            }
            .scrollContentBackground(.hidden)
            .background(Color.ink)
            .disabled(isSaving)
            .navigationTitle(screenTitle)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Annuler") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Enregistrer") { save() }.bold().keyboardShortcut("s").disabled(isSaving || name.trimmed.isEmpty)
                }
            }
        }
        .presentationDragIndicator(.visible)
    }

    private func grid(@ViewBuilder _ content: () -> some View) -> some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: side), spacing: 10)], spacing: 10, content: content)
            .padding(.vertical, 6)
    }

    private func cell(
        _ label: String, isOn: Bool, choose: @escaping () -> Void, @ViewBuilder content: () -> some View
    ) -> some View {
        Button {
            Haptics.selection()
            choose()
        } label: {
            content()
                .frame(maxWidth: .infinity)
                .frame(height: side)
                .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(Color.surfaceHigh))
                .overlay {
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .strokeBorder(isOn ? Color.ember : Color.line, lineWidth: isOn ? 2.5 : 1)
                }
        }
        .buttonStyle(PressableStyle())
        .accessibilityLabel(label)
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }

    private func save() {
        isSaving = true
        problem = nil
        var details = details
        if let original {
            if symbol == original.symbol { details.icon = original.icon }
            if color == shownColor { details.color = original.color }
        }
        let saved = details
        Task {
            defer { isSaving = false }
            do {
                if let edited { try await vault.updateVault(edited, saved) } else { try await vault.createVault(saved) }
                Haptics.success()
                dismiss()
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }
}
