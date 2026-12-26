import SwiftUI

/// Le journal du coffre : ce qui s'y est passé, sur cet appareil. Filtré, résumé, effaçable.
struct JournalView: View {
    let open: (ControlRoute) -> Void

    var body: some View {
        VaultGate(opensAtOnce: true) { JournalList(open: open) }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ForgeBackground(intensity: 0.5))
            .navigationTitle("Journal")
            .navigationBarTitleDisplayMode(.inline)
    }
}

private struct JournalList: View {
    let open: (ControlRoute) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var choice = JournalChoice()
    @State private var page: JournalPage?
    @State private var problem: String?
    @State private var attempt = 0
    @State private var isConfirming = false

    private struct Query: Equatable {
        var choice: JournalChoice
        var revision: Int
        var isOpen: Bool
        var attempt: Int
    }

    var body: some View {
        List {
            filters
            if let problem {
                Section {
                    ErrorLine(message: problem)
                    Button("Réessayer") { attempt += 1 }
                }
                .listRowBackground(Color.surface)
            }
            if let page {
                if page.entries.isEmpty { empty } else { summary(page) }
                ForEach(page.days()) { day in
                    Section {
                        ForEach(day.entries) { entry in
                            JournalRow(entry: entry, names: page.names, open: open)
                        }
                    } header: {
                        Text(day.start.relativeDay().capitalizedFirst).formNote()
                    }
                    .listRowBackground(Color.surface)
                }
                if page.hasMore {
                    Section {
                        Button("Afficher les lignes plus anciennes") { choice.limit += JournalChoice.page }
                    }
                    .listRowBackground(Color.surface)
                }
            } else if problem == nil {
                ProgressView().frame(maxWidth: .infinity).listRowBackground(Color.clear)
            }
        }
        .scrollContentBackground(.hidden)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button(role: .destructive) { isConfirming = true } label: { Image(systemName: "trash") }
                    .accessibilityLabel("Effacer le journal")
                    .disabled(page == nil)
            }
        }
        .confirmationDialog("Effacer le journal\u{202F}?", isPresented: $isConfirming, titleVisibility: .visible) {
            Button("Effacer tout le journal", role: .destructive, action: clear)
        } message: {
            Text("Toutes ses lignes disparaissent, filtrées ou non, sans retour possible. Une seule restera, qui dit qu'il a été effacé. Vos entrées ne changent pas.")
        }
        .task(id: Query(choice: choice, revision: vault.revision, isOpen: vault.isOpen, attempt: attempt)) { await load() }
    }

    private var filters: some View {
        Section {
            Picker(selection: limited(\.period)) {
                ForEach(JournalChoice.Period.allCases) { Text($0.label).tag($0) }
            } label: {
                Label("Période", systemImage: "calendar")
            }
            Picker(selection: limited(\.category)) {
                Text("Toutes").tag(EventCategory?.none)
                ForEach(EventCategory.allCases, id: \.self) { Text($0.label).tag(EventCategory?.some($0)) }
            } label: {
                Label("Famille", systemImage: "square.grid.2x2.fill")
            }
            Picker(selection: limited(\.severity)) {
                ForEach(EventSeverity.allCases, id: \.self) { Text($0.filterLabel).tag($0) }
            } label: {
                Label("Importance", systemImage: "exclamationmark.triangle.fill")
            }
        } footer: {
            Text("Le journal reste dans ce coffre, sur cet appareil\u{A0}: ni synchronisé, ni sauvegardé. Il garde un an, et 2\u{A0}000 lignes au plus. Il ne contient aucun secret. Remplir un mot de passe, un code ou une passkey n'y laisse pas de ligne\u{A0}: seul ce que le remplissage automatique enregistre y figure.").formNote()
        }
        .listRowBackground(Color.surface)
    }

    /// Un autre filtre repart de la première page.
    private func limited<Value>(_ path: WritableKeyPath<JournalChoice, Value>) -> Binding<Value> {
        Binding(get: { choice[keyPath: path] }, set: {
            choice[keyPath: path] = $0
            choice.limit = JournalChoice.page
        })
    }

    private func summary(_ page: JournalPage) -> some View {
        Section {
            VStack(alignment: .leading, spacing: 6) {
                Text(counted(Int(clamping: page.summary.total), "événement", "événements"))
                    .font(.headline)
                    .foregroundStyle(Color.textPrimary)
                if let first = page.summary.first {
                    Text("Depuis le \(first.formatted(date: .long, time: .shortened))")
                        .font(.footnote)
                        .foregroundStyle(Color.textSecondary)
                }
                ForEach(page.highlights(), id: \.self) { line in
                    Text(line).font(.footnote).foregroundStyle(Color.textSecondary)
                }
            }
            .accessibilityElement(children: .combine)
        } header: {
            Text("Résumé").formNote()
        }
        .listRowBackground(Color.surface)
    }

    private var empty: some View {
        ContentUnavailableView {
            Label("Rien à montrer", systemImage: "list.bullet.rectangle")
        } description: {
            Text(choice.isFiltering ? "Aucune ligne ne répond à ce choix." : "Le journal est vide.").formNote()
        }
        .listRowBackground(Color.clear)
    }

    private func load() async {
        guard vault.isOpen else { return }
        let choice = choice
        do {
            let page = try await vault.read { try $0.journalPage(choice) }
            guard !Task.isCancelled else { return }
            (self.page, problem) = (page, nil)
        } catch {
            if vault.isOpen, !Task.isCancelled { problem = error.localizedDescription }
        }
    }

    private func clear() {
        Task {
            guard await vault.authorize(.delete, reason: "Effacez le journal du coffre") else { return }
            do {
                let count = try await vault.change(.none) { try $0.clearJournal() }
                Haptics.warning()
                choice = JournalChoice()
                toasts.show("Journal effacé\u{A0}: \(counted(Int(clamping: count), "ligne", "lignes"))", symbol: "trash.fill")
            } catch {
                toasts.show(error)
            }
        }
    }
}

private extension String {
    var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
}
