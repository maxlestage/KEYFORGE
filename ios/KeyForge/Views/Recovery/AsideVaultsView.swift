import SwiftUI

/// Les coffres mis de côté : gardés entiers quand l'utilisateur est reparti d'un coffre neuf ou restauré.
/// Regarder ce qu'ils contiennent, y revenir, ou les effacer pour de bon.
///
/// Sert aussi coffre fermé, ou en panne : revenir est alors une issue.
struct AsideVaultsView: View {
    var body: some View {
        AsideVaults()
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ForgeBackground(intensity: 0.5))
            .navigationTitle("Coffres mis de côté")
            .navigationBarTitleDisplayMode(.inline)
    }

    /// Le même, dans une feuille.
    static func sheet() -> some View { AsideVaultsView().inSheet("Coffres mis de côté") }
}

private struct AsideVaults: View {
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.scenePhase) private var scenePhase
    /// `nil` : pas encore lus.
    @State private var vaults: [AsideVault]?
    @State private var problem: String?
    /// Le coffre dont on attend quelque chose.
    @State private var busy: UUID?
    @State private var shown: AsideContents?
    @State private var returning: AsideVault?
    @State private var erasing: AsideVault?
    /// Celui dont on reprend les identifiants.
    @State private var taking: LeftCopy?
    /// Ceux qui viennent de refuser de s'ouvrir, pour de bon.
    @State private var lost: Set<UUID> = []

    /// Ce qui a pu changer la liste. Le compte rendu d'une reprise, par-dessus cet écran, efface aussi une copie.
    private struct Moment: Equatable {
        var status: VaultStatus?
        var report: UUID?
    }

    /// Un autre coffre est en place : effacer celui-ci ne laisse pas l'appareil sans rien.
    private var canErase: Bool {
        if case .closed(let left) = vault.status?.state { left != .returning } else { false }
    }

    var body: some View {
        Group {
            if let vaults, vaults.isEmpty {
                ContentUnavailableView {
                    Label("Aucun coffre mis de côté", systemImage: "archivebox")
                } description: {
                    Text("Quand vous repartez d'un coffre neuf ou d'une sauvegarde, l'ancien est gardé ici.").formNote()
                }
            } else {
                ToolScroll {
                    if let problem { ErrorLine(message: problem) }
                    if let vaults {
                        RemarkLine("Ce qui est ici est chiffré, avec ses clés, sur cet appareil seulement. Rien n'en est synchronisé, ni proposé au remplissage automatique.")
                        CardGrid { ForEach(vaults) { card($0) } }
                    } else if problem == nil {
                        ProgressView().frame(maxWidth: .infinity)
                    }
                }
            }
        }
        .task(id: Moment(status: vault.status, report: vault.copyReport?.id)) { await load() }
        .sheet(item: $shown) { AsideContentsView(contents: $0) }
        .sheet(item: $taking) { copy in
            CopySheet(copy: copy) {
                taking = nil
                Task { await load() }
            }
        }
        // Ces titres viennent d'un coffre fermé : rien ne les garde à l'écran.
        .onChange(of: scenePhase) { _, phase in if phase == .background { shown = nil } }
        .onChange(of: vault.showsContent) { _, isShown in if !isShown { (shown, taking) = (nil, nil) } }
        .confirmationDialog(
            "Revenir à ce coffre\u{202F}?", isPresented: asks($returning), titleVisibility: .visible, presenting: returning
        ) { aside in
            Button("Revenir à ce coffre") { goBack(to: aside) }
        } message: { _ in
            Text(returnMessage)
        }
        .confirmationDialog(
            "Effacer ce coffre pour de bon\u{202F}?", isPresented: asks($erasing), titleVisibility: .visible, presenting: erasing
        ) { aside in
            Button("Effacer définitivement", role: .destructive) { erase(aside) }
        } message: { aside in
            Text(aside.hasDatabase
                ? "Entrées, fichiers joints, identités et clés de ce coffre seront effacés de cet appareil, sans retour possible. Votre coffre actuel ne change pas."
                : "Cette copie sera effacée de cet appareil, sans retour possible. Votre coffre actuel ne change pas.")
        }
    }

    private func asks(_ choice: Binding<AsideVault?>) -> Binding<Bool> {
        Binding(get: { choice.wrappedValue != nil }, set: { if !$0 { choice.wrappedValue = nil } })
    }

    private var returnMessage: String {
        let current = canErase
            ? "Votre coffre actuel sera mis de côté à son tour, entier, avec ses clés\u{A0}: vous pourrez y revenir ici."
            : "Le coffre en panne sera mis de côté, sans être effacé."
        return vault.status?.sync.mode == .on
            ? current + " iCloud est actif\u{A0}: le coffre repris sera réuni avec la copie du compte."
            : current
    }

    // MARK: Une carte

    private func card(_ aside: AsideVault) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .top, spacing: 14) {
                SymbolBadge(symbol: aside.hasDatabase ? "archivebox.fill" : "key.viewfinder", tint: aside.wasReadable ? .violet : .gold)
                VStack(alignment: .leading, spacing: 4) {
                    Text(aside.title).font(.headline).foregroundStyle(Color.textPrimary)
                    ForEach(aside.details, id: \.self) { Text($0).font(.subheadline).foregroundStyle(Color.textSecondary) }
                }
            }
            .accessibilityElement(children: .combine)
            if busy == aside.id {
                ProgressView().frame(maxWidth: .infinity, minHeight: 44).accessibilityLabel("En cours")
            } else {
                if aside.hasDatabase {
                    AdaptiveRow {
                        Button { look(into: aside) } label: { Label("Ouvrir", systemImage: "eye.fill").wideLabel() }
                        Button { returning = aside } label: { Label("Y revenir", systemImage: "arrow.uturn.backward").wideLabel() }
                    }
                    .buttonStyle(.bordered)
                    .tint(.ember)
                }
                let isLost = lost.contains(aside.id)
                if isLost { ForgeNote("Il ne s'ouvre plus, mais ses identifiants sont gardés à part\u{A0}: vous pouvez les reprendre.") }
                if aside.needsImport || isLost {
                    Button { taking = aside.leftCopy } label: {
                        Label("Reprendre ses identifiants", systemImage: "key.fill").wideLabel()
                    }
                    .buttonStyle(.bordered)
                    .tint(.ember)
                    .disabled(!vault.isOpen)
                    if !vault.isOpen { ForgeNote("Ouvrez d'abord votre coffre\u{A0}: ils y entreront.") }
                }
                Button(role: .destructive) { erasing = aside } label: { Label("Effacer", systemImage: "trash").wideLabel() }
                    .buttonStyle(.bordered)
                    .tint(.danger)
                    .disabled(!canErase)
                if !canErase { ForgeNote("Il ne s'efface pas tant qu'aucun autre coffre en état n'est en place.") }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard(padding: 16)
        .disabled(busy != nil)
    }

    // MARK: Gestes

    private func load() async {
        do {
            let found = try await vault.asideVaults()
            guard !Task.isCancelled else { return }
            (vaults, problem) = (found, nil)
        } catch {
            guard !Task.isCancelled else { return }
            problem = error.localizedDescription
        }
    }

    private func run(_ aside: AsideVault, _ body: @escaping @MainActor () async throws -> Void) {
        (busy, problem) = (aside.id, nil)
        Task {
            defer { busy = nil }
            do {
                try await body()
            } catch VaultStoreError.authenticationRefused {
                // Rien n'a changé.
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
                if aside.isLost(after: error) { lost.insert(aside.id) }
            }
        }
    }

    private func look(into aside: AsideVault) {
        run(aside) { shown = try await vault.asideContents(aside.id) }
    }

    private func goBack(to aside: AsideVault) {
        run(aside) {
            if try await vault.returnTo(aside.id) {
                Haptics.success()
                toasts.show("Vous êtes revenu à ce coffre. L'autre est mis de côté.", symbol: "arrow.uturn.backward")
            } else {
                toasts.show("Le retour n'est pas terminé. Déverrouillez le coffre pour le finir\u{A0}: rien n'est perdu.", symbol: "exclamationmark.triangle.fill")
            }
        }
    }

    private func erase(_ aside: AsideVault) {
        run(aside) {
            guard await vault.authorize(.delete, reason: "Effacez ce coffre mis de côté") else { return }
            try await vault.eraseAside(aside.id)
            await load()
            Haptics.warning()
            toasts.show("Coffre mis de côté effacé", symbol: "trash.fill")
        }
    }
}

/// La proposition. Elle se ferme sur le compte rendu, que `RootView` montre par-dessus l'app : il reste ainsi
/// quand le coffre se verrouille, qui emporte cet écran.
private struct CopySheet: View {
    let copy: LeftCopy
    let close: () -> Void
    @Environment(VaultStore.self) private var vault

    var body: some View {
        LeftCopyView(copy: copy, laterTitle: "Annuler", onLater: close)
            .presentationDragIndicator(.visible)
            .showsToasts()
            .onChange(of: vault.copyReport?.id) { _, id in if id == copy.id { close() } }
    }
}

extension AsideVault {
    var title: String {
        if isReinstall { return "Installation précédente" }
        if !hasDatabase { return "Coffre disparu" }
        return wasReadable ? "Ancien coffre" : "Coffre qui ne s'ouvrait plus"
    }

    var details: [String] {
        guard hasDatabase else {
            let date = setAsideAt.map { ["Trouvé le \($0.formatted(date: .long, time: .shortened))"] } ?? []
            return date + [isReinstall
                ? "Son coffre est parti avec l'app. Il en reste la copie chiffrée du remplissage automatique."
                : "Sa base avait disparu. Il en reste la copie chiffrée du remplissage automatique."]
        }
        var lines: [String] = []
        if let setAsideAt { lines.append("Mis de côté le \(setAsideAt.formatted(date: .long, time: .shortened))") }
        if let changedAt { lines.append("Dernière écriture le \(changedAt.formatted(date: .long, time: .omitted))") }
        lines.append(fileSize(size))
        return lines
    }
}

/// Ce que contient un coffre mis de côté : les noms, jamais les secrets. Pour s'en servir, y revenir.
struct AsideContentsView: View {
    let contents: AsideContents
    @State private var search = ""

    private var items: [ItemSummary] {
        let text = search.trimmingCharacters(in: .whitespaces)
        return text.isEmpty ? contents.items : contents.items.filter {
            $0.title.localizedStandardContains(text) || $0.subtitle.localizedStandardContains(text)
        }
    }

    var body: some View {
        List {
            if search.isEmpty {
                Section {
                    ForEach(contents.lines, id: \.label) { Label($0.label, systemImage: $0.symbol) }
                } footer: {
                    Text("Ce coffre s'ouvre bien. Il est déjà refermé, et n'a pas changé. Pour lire un secret, revenez à ce coffre\u{A0}: l'actuel sera gardé.").formNote()
                }
                .listRowBackground(Color.surface)
            }
            if !items.isEmpty {
                Section {
                    ForEach(items) { item in
                        ItemRow(item: item, home: contents.vaults.count > 1 ? contents.vaults.first { $0.id == item.vault }?.details.name : nil)
                    }
                } header: {
                    Text("Entrées").formNote()
                }
                .listRowBackground(Color.surface)
            } else if !search.isEmpty {
                ContentUnavailableView("Aucun résultat", systemImage: "magnifyingglass").listRowBackground(Color.clear)
            }
        }
        .scrollContentBackground(.hidden)
        .background(ForgeBackground(intensity: 0.5))
        .searchable(text: $search, prompt: "Rechercher une entrée")
        .inSheet("Dans ce coffre")
    }
}

extension AsideContents {
    /// Une ligne par genre présent.
    var lines: [(label: String, symbol: String)] {
        var lines: [(String, String)] = []
        func add(_ count: Int, _ one: String, _ many: String, _ symbol: String) {
            if count > 0 { lines.append((counted(count, one, many), symbol)) }
        }
        add(vaults.count, "coffre", "coffres", "lock.shield.fill")
        add(items.count, "entrée", "entrées", "key.fill")
        add(trashed, "entrée à la corbeille", "entrées à la corbeille", "trash.fill")
        add(identities, "identité", "identités", "person.text.rectangle.fill")
        add(contacts, "contact", "contacts", "person.2.fill")
        add(projects, "projet", "projets", "curlybraces")
        return lines
    }
}
