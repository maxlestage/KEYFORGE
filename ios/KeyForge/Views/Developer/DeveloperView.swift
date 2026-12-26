import SwiftUI

/// Le module Développeur : les secrets à renouveler, puis les projets.
///
/// À placer dans une pile de navigation : `NavigationStack { DeveloperView() }`.
struct DeveloperView: View {
    var body: some View {
        VaultReader { try $0.developerOverview() } content: { DeveloperHome(overview: $0) }
            .toolScreen("Développeur")
    }
}

private struct DeveloperHome: View {
    let overview: DeveloperOverview
    @State private var isCreating = false

    var body: some View {
        Group {
            if overview.projects.isEmpty, overview.due.isEmpty {
                ContentUnavailableView {
                    Label("Aucun projet", systemImage: "curlybraces")
                } description: {
                    Text("Un projet range ses variables par environnement\u{A0}: développement, test, production. Elles restent chiffrées dans votre coffre, et s'importent d'un fichier .env.").formNote()
                } actions: {
                    Button { isCreating = true } label: { Label("Créer un projet", systemImage: "plus") }
                        .buttonStyle(EmberButtonStyle(compact: true))
                }
                .scrollsWhenTooTall()
            } else {
                ToolScroll {
                    if !overview.due.isEmpty { DueSecretsCard(overview: overview) }
                    if overview.projects.isEmpty {
                        Button { isCreating = true } label: {
                            ToolCard(title: "Créer un projet", detail: "Ses variables, rangées par environnement.", symbol: "plus")
                        }
                        .buttonStyle(PressableStyle())
                    } else {
                        SectionTitle(title: "Projets", symbol: "curlybraces")
                        CardGrid {
                            ForEach(overview.projects) { project in
                                NavigationLink {
                                    ProjectView(id: project.id)
                                } label: {
                                    ProjectCard(project: project)
                                }
                                .buttonStyle(PressableStyle())
                            }
                        }
                    }
                }
            }
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { isCreating = true } label: { Image(systemName: "plus.circle.fill").font(.title3) }
                    .accessibilityLabel("Créer un projet")
            }
        }
        .sheet(isPresented: $isCreating) { ProjectEditView(project: nil) }
    }
}

private struct ProjectCard: View {
    let project: ProjectSummary

    var body: some View {
        ToolCard(
            title: project.name, detail: project.description.isEmpty ? project.contents : project.description,
            symbol: "folder.fill", tint: .violet, note: project.description.isEmpty ? nil : project.contents
        )
    }
}

/// Les secrets échus ou bientôt échus, le plus urgent d'abord.
private struct DueSecretsCard: View {
    let overview: DeveloperOverview
    @State private var showsAll = false

    private var shown: ArraySlice<DueSecret> { overview.due.prefix(showsAll ? .max : 5) }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionTitle(title: "À renouveler", symbol: "arrow.triangle.2.circlepath")
            ForEach(shown, id: \.item) { secret in
                NavigationLink {
                    DeveloperSecretView(id: secret.item)
                } label: {
                    SecretRow(name: secret.name, detail: overview.place(of: secret), rotation: secret.rotation)
                }
                .buttonStyle(.plain)
            }
            if overview.due.count > shown.count {
                Button { withAnimation(.snappy) { showsAll = true } } label: {
                    Text("Tout voir (\(overview.due.count))").linkLabel()
                }
            }
        }
        .forgeCard()
    }
}

/// Une variable : son nom, d'où elle vient, son échéance si elle presse.
struct SecretRow: View {
    let name: String
    let detail: String
    let rotation: RotationState

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                CodeName(name: name)
                if !detail.isEmpty { Text(detail).font(.footnote).foregroundStyle(Color.textSecondary) }
                if rotation.isPressing { RotationLabel(rotation: rotation) }
            }
            .multilineTextAlignment(.leading)
            .frame(maxWidth: .infinity, alignment: .leading)
            Image(systemName: "chevron.right")
                .font(.footnote.weight(.bold))
                .foregroundStyle(Color.textSecondary)
                .accessibilityHidden(true)
        }
        .frame(minHeight: 44)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

struct RotationLabel: View {
    let rotation: RotationState

    private var tint: Color {
        switch rotation {
        case .unscheduled: .textSecondary
        case .upToDate: .success
        case .dueSoon: .warning
        case .overdue: .danger
        }
    }

    var body: some View {
        Label(rotation.label, systemImage: rotation.symbol)
            .font(.footnote.weight(.semibold))
            .foregroundStyle(tint)
    }
}

// MARK: - Créer ou renommer un projet

struct ProjectEditView: View {
    /// `nil` : un projet neuf.
    let project: ProjectSummary?
    @State private var name: String
    @State private var details: String
    @Environment(VaultStore.self) private var vault

    init(project: ProjectSummary?) {
        self.project = project
        _name = State(initialValue: project?.name ?? "")
        _details = State(initialValue: project?.description ?? "")
    }

    private var hasChanged: Bool { name != project?.name ?? "" || details != project?.description ?? "" }

    var body: some View {
        FormSheet(
            title: project == nil ? "Nouveau projet" : "Modifier le projet",
            action: project == nil ? "Créer" : "Enregistrer",
            canSave: !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, hasChanged: hasChanged,
            save: save
        ) {
            Section {
                TextField("Nom", text: $name, prompt: .hint("Nom"))
                TextField("Description", text: $details, prompt: .hint("Description"), axis: .vertical).lineLimit(1...4)
            } footer: {
                if project == nil {
                    Text("Trois environnements sont créés\u{A0}: développement, test et production. Vous pourrez les changer.").formNote()
                }
            }
        }
    }

    private func save() async throws {
        let (id, name, details) = (project?.id, name, details)
        try await vault.change(.shared) { session in
            if let id {
                try session.updateProject(id: id, name: name, description: details)
            } else {
                _ = try session.createProject(name: name, description: details)
            }
        }
    }
}

/// Un formulaire dans une feuille : annuler, enregistrer, et l'échec du cœur en tête.
struct FormSheet<Content: View>: View {
    let title: String
    let action: String
    let canSave: Bool
    /// La saisie se perdrait : la feuille ne se ferme pas d'un glissement.
    let hasChanged: Bool
    /// Ses lignes se rangent, poignées montrées.
    var isSorting = false
    /// Elle montre ce qui vient du coffre : verrouillé, elle le cache et garde la saisie.
    var needsVault = false
    let save: @MainActor () async throws -> Void
    @ViewBuilder let content: Content
    @State private var isSaving = false
    @State private var problem: String?
    @Environment(VaultStore.self) private var vault
    @Environment(\.dismiss) private var dismiss

    private var isLocked: Bool { needsVault && !vault.isOpen }

    var body: some View {
        NavigationStack {
            Group {
                if needsVault { VaultGate { form } } else { form }
            }
            .background(Color.ink)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Annuler") { dismiss() }.disabled(isSaving)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(action) { run() }.bold().keyboardShortcut("s").disabled(isSaving || !canSave || isLocked)
                }
            }
        }
        .presentationDragIndicator(.visible)
        .showsToasts()
        .interactiveDismissDisabled(hasChanged || isSaving)
    }

    private var form: some View {
        Form {
            if let problem {
                Section { ErrorLine(message: problem) }
            }
            content
        }
        // Ici, et non autour de la pile de navigation : elle donne à son contenu son propre mode.
        .transformEnvironment(\.editMode) { if isSorting { $0 = .constant(.active) } }
        .scrollContentBackground(.hidden)
        .disabled(isSaving)
    }

    private func run() {
        (isSaving, problem) = (true, nil)
        Task {
            defer { isSaving = false }
            do {
                try await save()
                Haptics.success()
                dismiss()
            } catch VaultStoreError.authenticationRefused, is CancellationError {
                // La saisie reste là. Annulé : l'écran pose lui-même une question avant de poursuivre.
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }
}
