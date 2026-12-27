import SwiftUI

/// Les versions passées d'une entrée : les lire, les comparer à celle d'aujourd'hui, y revenir.
struct ItemHistoryView: View {
    let id: UUID
    @Environment(VaultStore.self) private var vault
    @Environment(\.dismiss) private var dismiss
    /// `nil` : pas encore lues.
    @State private var revisions: [RevisionSummary]?
    @State private var problem: String?

    var body: some View {
        Group {
            if let revisions, !revisions.isEmpty {
                list(revisions)
            } else if revisions != nil {
                ContentUnavailableView {
                    Label("Aucune version passée", systemImage: "clock.arrow.circlepath")
                } description: {
                    Text("À chaque modification, KeyForge garde ici le contenu précédent.").formNote()
                }
            } else if let problem {
                ContentUnavailableView("Historique illisible", systemImage: "exclamationmark.triangle.fill", description: Text(problem))
            } else {
                ProgressView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color.ink)
        .navigationDestination(for: RevisionRoute.self) { route in
            RevisionView(item: id, revision: route.id, replacedAt: route.replacedAt) { dismiss() }
        }
        .inSheet("Historique")
        .task(id: vault.revision) {
            do {
                revisions = try await vault.revisions(of: id)
            } catch {
                if vault.isOpen { problem = error.localizedDescription }
            }
        }
    }

    private struct RevisionRoute: Hashable {
        var id: UUID
        var replacedAt: Date
    }

    private func list(_ revisions: [RevisionSummary]) -> some View {
        List {
            Section {
                ForEach(revisions) { revision in
                    NavigationLink(value: RevisionRoute(id: revision.id, replacedAt: revision.replacedAt)) {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Jusqu'au \(revision.replacedAt.formatted(date: .long, time: .shortened))")
                                .font(.body.weight(.semibold))
                            AddressText([revision.title, revision.subtitle].filter { !$0.isEmpty }.joined(separator: " · "))
                                .font(.subheadline)
                                .foregroundStyle(Color.textSecondary)
                            if revision.secretReplaced {
                                Label("Le secret a changé ensuite", systemImage: "key.fill")
                                    .font(.caption)
                                    .foregroundStyle(Color.gold)
                            }
                        }
                        .padding(.vertical, 4)
                    }
                    .listRowBackground(Color.surface)
                }
            } footer: {
                Text("KeyForge garde les vingt dernières versions, sur cet appareil.").formNote()
            }
        }
        .scrollContentBackground(.hidden)
    }
}

/// Une version passée, et ce qui a changé depuis.
private struct RevisionView: View {
    private enum Tab: Hashable { case changes, whole }

    let item: UUID
    let revision: UUID
    let replacedAt: Date
    /// Appelé une fois revenu à cette version.
    let onRestored: () -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(AppSettings.self) private var settings
    @Environment(ToastCenter.self) private var toasts
    @State private var past: Item?
    @State private var problem: String?
    @State private var changes: [FieldChange] = []
    @State private var tab = Tab.changes
    @State private var isConfirming = false
    @State private var isRestoring = false
    @State private var copy: URL?
    @State private var operation = LongOperation()
    @State private var halt: String?
    @State private var presence = ScreenPresence()

    var body: some View {
        ScrollView {
            VStack(spacing: 18) {
                Text("Cette version a été remplacée le \(replacedAt.formatted(date: .long, time: .shortened)).")
                    .font(.subheadline)
                    .foregroundStyle(Color.textSecondary)
                    .multilineTextAlignment(.center)
                if let past {
                    Picker("Affichage", selection: $tab) {
                        Text("Différences").tag(Tab.changes)
                        Text("Version entière").tag(Tab.whole)
                    }
                    .pickerStyle(.segmented)
                    VStack(alignment: .leading, spacing: 16) {
                        if tab == .changes { differences } else { whole(past) }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .forgeCard()
                    if case .document = past.payload {
                        if let halt { HaltLine(halt) }
                        if operation.isLasting {
                            OperationView(
                                title: "Ouverture du document", note: "Il est déchiffré dans une copie, effacée dès qu'elle a servi.",
                                operation: operation, subject: .document
                            )
                            .forgeCard()
                        } else {
                            Button { preview() } label: { Label("Voir le fichier de cette version", systemImage: "eye").wideLabel() }
                                .buttonStyle(.bordered)
                                .tint(.ember)
                                .disabled(operation.isRunning)
                        }
                    }
                    Button { isConfirming = true } label: {
                        Label("Revenir à cette version", systemImage: "arrow.uturn.backward").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(EmberButtonStyle())
                    .disabled(isRestoring || changes.isEmpty)
                } else if let problem {
                    ErrorLine(message: problem).forgeCard()
                } else {
                    ProgressView()
                }
            }
            .padding(20)
            .forgeColumn()
        }
        .background(Color.ink)
        .navigationTitle("Version passée")
        .navigationBarTitleDisplayMode(.inline)
        .previewsWorkingCopy($copy)
        .tracksPresence(presence)
        // Personne n'attend plus la copie.
        .onDisappear(perform: operation.stop)
        .task(id: vault.revision) { await load() }
        .confirmationDialog("Revenir à cette version\u{202F}?", isPresented: $isConfirming, titleVisibility: .visible) {
            Button("Revenir à cette version") { restore() }
        } message: {
            Text("Le contenu d'aujourd'hui rejoindra l'historique\u{A0}: rien ne se perd. Le coffre et le favori ne changent pas.")
        }
    }

    private func load() async {
        problem = nil
        do {
            let revision = revision, item = item
            let (past, now) = try await vault.read { (try $0.revision(id: revision), try $0.item(id: item)) }
            guard !Task.isCancelled else { return }
            (self.past, changes) = (past, past.changes(to: now))
        } catch {
            if vault.isOpen, !Task.isCancelled { problem = error.localizedDescription }
        }
    }

    @ViewBuilder
    private var differences: some View {
        if changes.isEmpty {
            Text("Cette version a le même contenu que l'entrée d'aujourd'hui.").foregroundStyle(Color.textSecondary)
        }
        ForEach(changes) { change in
            if change.id > 0 { Divider().overlay(Color.line) }
            VStack(alignment: .leading, spacing: 12) {
                Label(change.label, systemImage: change.symbol).font(.headline)
                if change.kind == .code {
                    Text("Le générateur de codes a changé.").foregroundStyle(Color.textSecondary)
                } else {
                    side("Dans cette version", change.before, change)
                    side("Aujourd'hui", change.after, change)
                }
            }
        }
    }

    @ViewBuilder
    private func side(_ title: String, _ value: SecretString?, _ change: FieldChange) -> some View {
        if let value, !value.isEmpty {
            SecretField(item: item, field: ItemField(label: title, symbol: "clock", kind: change.kind, value: value))
        } else {
            VStack(alignment: .leading, spacing: 4) {
                Label(title, systemImage: "clock").font(.caption.weight(.semibold)).foregroundStyle(Color.textSecondary)
                Text("Absent").italic().foregroundStyle(Color.textSecondary)
            }
        }
    }

    @ViewBuilder
    private func whole(_ past: Item) -> some View {
        Text(past.title).font(.title3.weight(.bold)).accessibilityAddTraits(.isHeader)
        ForEach(past.displayFields()) { field in
            Divider().overlay(Color.line)
            if field.kind == .code, let text = past.otpText {
                OneTimeCodeCard(source: .past(item, text))
            } else {
                SecretField(item: item, field: field)
            }
        }
    }

    private func preview() {
        let revision = revision
        ItemActions(vault, toasts).run {
            guard await vault.authorizePreview(settings.policy) else { return }
            halt = nil
            do {
                copy = try await operation.run { trackers in
                    try await vault.writeCopy(for: presence) { try $0.exportDocumentVersion(revision: revision, tracker: trackers[0]) }
                }
            } catch {
                guard let stopped = OperationHalt(error) else { throw error }
                halt = stopped.message("L'ouverture", "Aucune copie n'est restée.")
            }
        }
    }

    private func restore() {
        isRestoring = true
        Task {
            defer { isRestoring = false }
            do {
                try await vault.restoreRevision(revision)
                Haptics.success()
                toasts.show("Version remise en place", symbol: "arrow.uturn.backward")
                onRestored()
            } catch {
                toasts.show(error)
            }
        }
    }
}
