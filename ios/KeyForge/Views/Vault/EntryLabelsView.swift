import SwiftUI

/// Les dossiers et les étiquettes de tous les coffres : les compter, les renommer, les supprimer.
struct EntryLabelsView: View {
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VaultReader { try $0.entryLabels() } content: { EntryLabelList(labels: $0) }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ForgeBackground(intensity: 0.5))
            // Une barre de navigation ne passe pas à la ligne.
            .navigationTitle(typeSize > .large ? "Rangement" : "Dossiers et étiquettes")
            .navigationBarTitleDisplayMode(.inline)
    }
}

private struct EntryLabelList: View {
    let labels: [EntryLabel]
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var renaming: EntryLabel?
    @State private var deleting: EntryLabel?

    var body: some View {
        Group {
            if labels.isEmpty {
                ContentUnavailableView {
                    Label("Aucun dossier, aucune étiquette", systemImage: "folder")
                } description: {
                    Text("Ils se choisissent en modifiant une entrée, ou avec «\u{A0}Ranger\u{A0}» pour plusieurs à la fois.").formNote()
                }
                .scrollsWhenTooTall()
            } else {
                list
            }
        }
        .sheet(item: $renaming) { RenameLabelView(label: $0, labels: labels) }
        .confirmationDialog(
            deleting.map { "Supprimer \($0.kind == .folder ? "le dossier" : "l'étiquette") «\u{A0}\($0.name)\u{A0}»\u{202F}?" } ?? "",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            titleVisibility: .visible, presenting: deleting
        ) { label in
            Button("Supprimer", role: .destructive) { delete(label) }
        } message: { label in
            Text(label.deletionNote(among: labels))
        }
    }

    private var list: some View {
        List {
            Section {
                Text("Renommer ou supprimer vaut pour tous les coffres, archives et corbeille comprises. Aucune entrée n'est effacée.")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
                    .listRowBackground(Color.clear)
            }
            section("Dossiers", labels.filter { $0.kind == .folder })
            section("Étiquettes", labels.filter { $0.kind == .tag })
        }
        .scrollContentBackground(.hidden)
    }

    @ViewBuilder
    private func section(_ title: String, _ labels: [EntryLabel]) -> some View {
        if !labels.isEmpty {
            Section {
                ForEach(labels) { row($0) }
            } header: {
                Text(title).formNote()
            }
        }
    }

    private func row(_ label: EntryLabel) -> some View {
        Menu {
            Button { renaming = label } label: { Label("Renommer", systemImage: "pencil") }
            deleteButton(label, role: .destructive)
        } label: {
            HStack(spacing: 12) {
                Image(systemName: label.kind == .folder ? "folder.fill" : "tag.fill").foregroundStyle(Color.ember)
                VStack(alignment: .leading, spacing: 2) {
                    Text(label.shortName).foregroundStyle(Color.textPrimary)
                    Text(label.contents).font(.footnote).foregroundStyle(Color.textSecondary)
                }
                .multilineTextAlignment(.leading)
                Spacer(minLength: 0)
                Image(systemName: "ellipsis").foregroundStyle(Color.textSecondary)
            }
            // Au-delà, le nom n'aurait plus de place.
            .padding(.leading, CGFloat(min(label.depth, 4)) * 20)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        // Le chemin entier : le retrait ne s'entend pas.
        .accessibilityLabel("\(label.name), \(label.contents)")
        .listRowBackground(Color.surface.opacity(0.85))
        .swipeActions(edge: .trailing, allowsFullSwipe: false) { deleteButton(label).tint(.danger) }
    }

    /// Sans rôle, un glissement ne retire pas la ligne avant la confirmation.
    private func deleteButton(_ label: EntryLabel, role: ButtonRole? = nil) -> some View {
        Button(role: role) { deleting = label } label: { Label("Supprimer", systemImage: "trash") }
    }

    private func delete(_ label: EntryLabel) {
        toasts.perform(label.kind == .folder ? "Dossier supprimé" : "Étiquette supprimée", symbol: "trash.fill") {
            try await vault.delete(label)
        }
    }
}

/// Le nouveau nom d'un dossier, chemin compris, ou d'une étiquette.
struct RenameLabelView: View {
    let label: EntryLabel
    let labels: [EntryLabel]
    @State private var name: String
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts

    init(label: EntryLabel, labels: [EntryLabel], name: String? = nil) {
        (self.label, self.labels) = (label, labels)
        _name = State(initialValue: name ?? label.name)
    }

    private var isFolder: Bool { label.kind == .folder }
    private var newName: String { label.tidied(name) }
    private var hasChanged: Bool { newName != label.name }

    var body: some View {
        let other = label.merging(into: name, among: labels)
        FormSheet(
            title: "Renommer", action: other == nil ? "Valider" : "Réunir", canSave: hasChanged && !newName.isEmpty && !label.isReserved(name),
            hasChanged: hasChanged, save: save
        ) {
            Section {
                TextField("Nom", text: $name, prompt: .hint(isFolder ? "Travail/Clients" : "Nom"))
                    .autocorrectionDisabled()
                if label.isReserved(name) {
                    RemarkLine.warning("KeyForge réserve ce nom aux messages reçus. Choisissez-en un autre.")
                } else if let other {
                    RemarkLine.warning(
                        "«\u{A0}\(other.name)\u{A0}» existe déjà (\(other.contents)). Les deux seront réunis, sans pouvoir être séparés ensuite."
                    )
                }
            } header: {
                Text(isFolder ? "Dossier" : "Étiquette").formNote()
            } footer: {
                Text((isFolder
                    ? "Ses entrées et ses sous-dossiers suivent. Une barre «\u{A0}/\u{A0}» le range dans un autre dossier. "
                    : "Les entrées qui la portent suivent. ")
                    + "Cela vaut pour tous les coffres, archives et corbeille comprises.").formNote()
            }
        }
    }

    private func save() async throws {
        try await vault.rename(label, to: newName)
        toasts.show(isFolder ? "Dossier renommé" : "Étiquette renommée", symbol: isFolder ? "folder.fill" : "tag.fill")
    }
}
