import SwiftUI

/// Un projet : ses environnements, leur comparaison, et de quoi le modifier.
struct ProjectView: View {
    let id: UUID

    var body: some View {
        VaultReader { [id] in try $0.project(id) } content: { ProjectSheet(project: $0) }
            .toolScreen("Projet")
    }
}

private struct ProjectSheet: View {
    let project: ProjectSummary
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    @State private var isEditing = false
    @State private var isReordering = false
    @State private var isBackingUp = false
    @State private var isAdding = false
    @State private var newName = ""
    @State private var isConfirmingDeletion = false

    var body: some View {
        ToolScroll {
            VStack(alignment: .leading, spacing: 6) {
                Text(project.name).font(.title2.weight(.bold)).accessibilityAddTraits(.isHeader)
                if !project.description.isEmpty {
                    Text(project.description).font(.subheadline).foregroundStyle(Color.textSecondary)
                }
                Text(project.contents).font(.footnote).foregroundStyle(Color.textSecondary)
            }
            if let pair = project.firstComparison {
                NavigationLink {
                    CompareEnvironmentsView(project: project, left: pair.left, right: pair.right)
                } label: {
                    ToolCard(
                        title: "Comparer deux environnements",
                        detail: "Ce qui manque d'un côté, ce qui diffère, ce qui ne devrait pas être identique.",
                        symbol: "arrow.left.arrow.right", tint: .gold
                    )
                }
                .buttonStyle(PressableStyle())
            }
            SectionTitle(title: "Environnements", symbol: "square.stack.3d.up.fill")
            CardGrid {
                ForEach(project.environments, id: \.name) { environment in
                    NavigationLink {
                        EnvironmentView(project: project.id, name: environment.name)
                    } label: {
                        ToolCard(
                            title: environment.name, detail: counted(environment.secrets, "secret", "secrets"),
                            symbol: "square.stack.3d.up.fill"
                        )
                    }
                    .buttonStyle(PressableStyle())
                }
            }
            Button {
                (newName, isAdding) = ("", true)
            } label: {
                Label("Ajouter un environnement", systemImage: "plus").wideLabel()
            }
            .buttonStyle(.bordered)
            .tint(.ember)
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button { isEditing = true } label: { Label("Modifier", systemImage: "pencil") }
                    if project.environments.count > 1 {
                        Button { isReordering = true } label: {
                            Label("Ordre des environnements", systemImage: "arrow.up.arrow.down")
                        }
                    }
                    Button { isBackingUp = true } label: { Label("Exporter chiffré", systemImage: "lock.doc") }
                    Button(role: .destructive) { isConfirmingDeletion = true } label: {
                        Label("Supprimer le projet", systemImage: "trash")
                    }
                } label: {
                    Image(systemName: "ellipsis.circle")
                }
                .accessibilityLabel("Actions du projet")
            }
        }
        .sheet(isPresented: $isEditing) { ProjectEditView(project: project) }
        .sheet(isPresented: $isReordering) { EnvironmentOrderView(project: project) }
        .sheet(isPresented: $isBackingUp) { ChosenBackupView(selection: BackupSelection(projects: [project.id]), isExport: true) }
        .alert("Nouvel environnement", isPresented: $isAdding) {
            TextField("Nom", text: $newName).textInputAutocapitalization(.never)
            Button("Annuler", role: .cancel) {}
            Button("Ajouter") { addEnvironment() }
        } message: {
            Text("Par exemple\u{A0}: recette, préproduction.")
        }
        .confirmationDialog("Supprimer «\u{A0}\(project.name)\u{A0}»\u{202F}?", isPresented: $isConfirmingDeletion, titleVisibility: .visible) {
            Button("Supprimer le projet", role: .destructive) { delete() }
        } message: {
            Text(project.secretCount == 0
                ? "Ses environnements disparaissent avec lui."
                : "Ses environnements disparaissent. \(counted(project.secretCount, "secret reste", "secrets restent")) dans le coffre, sans projet.")
        }
    }

    private func addEnvironment() {
        let name = newName, id = project.id
        toasts.perform("Environnement ajouté") {
            try await vault.change(.shared) { try $0.addEnvironment(project: id, name: name) }
        }
    }

    private func delete() {
        let id = project.id
        toasts.perform("Projet supprimé", symbol: "trash.fill") {
            // Refermé d'abord : sinon l'écran dirait un instant que le projet est introuvable.
            dismiss()
            try await vault.change { _ = try $0.deleteProject(id: id) }
        }
    }
}

// MARK: - Ordonner

/// L'ordre des environnements d'un projet, à changer du doigt, ou par les actions de VoiceOver.
struct EnvironmentOrderView: View {
    let project: ProjectSummary
    @State private var order: [String]
    @Environment(VaultStore.self) private var vault

    init(project: ProjectSummary) {
        self.project = project
        _order = State(initialValue: project.environments.map(\.name))
    }

    private var hasChanged: Bool { order != project.environments.map(\.name) }

    var body: some View {
        FormSheet(
            title: "Ordre", action: "Enregistrer", canSave: hasChanged, hasChanged: hasChanged,
            isSorting: true, save: save
        ) {
            Section {
                ForEach(order, id: \.self) { name in
                    Label(name, systemImage: "square.stack.3d.up.fill")
                        .frame(minHeight: 44)
                        .accessibilityElement(children: .combine)
                        .accessibilityActions {
                            if name != order.first { Button("Monter") { move(name, by: -1) } }
                            if name != order.last { Button("Descendre") { move(name, by: 1) } }
                        }
                }
                .onMove { order.move(fromOffsets: $0, toOffset: $1) }
            } footer: {
                Text("Faites glisser les poignées. Le projet les montre dans cet ordre, et les compare deux à deux en commençant par les premiers.").formNote()
            }
        }
    }

    private func move(_ name: String, by step: Int) {
        guard let index = order.firstIndex(of: name), order.indices.contains(index + step) else { return }
        order.swapAt(index, index + step)
        VoiceOver.say("\(name), \(index + step + 1) sur \(order.count)")
    }

    private func save() async throws {
        let (id, order) = (project.id, order)
        try await vault.change(.shared) { try $0.reorderEnvironments(project: id, order: order) }
    }
}

// MARK: - Comparer

/// Deux environnements côte à côte, par noms de variables : aucune valeur n'est montrée.
struct CompareEnvironmentsView: View {
    let project: ProjectSummary
    @State private var left: String
    @State private var right: String

    init(project: ProjectSummary, left: String, right: String) {
        self.project = project
        _left = State(initialValue: left)
        _right = State(initialValue: right)
    }

    var body: some View {
        ToolScroll {
            // L'un sous l'autre : côte à côte, « développement » ne tient pas en grand texte.
            VStack(spacing: 8) {
                picker("Premier", $left)
                picker("Second", $right)
                Button {
                    withAnimation(.snappy) { (left, right) = (right, left) }
                } label: {
                    Label("Échanger", systemImage: "arrow.up.arrow.down").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
                .accessibilityLabel("Échanger les deux environnements")
            }
            .forgeCard(padding: 12)
            if left == right {
                RemarkLine("Choisissez deux environnements différents.")
            } else {
                VaultReader { [id = project.id, left, right] in
                    try $0.compareEnvironments(project: id, left: left, right: right)
                } content: {
                    ComparisonResult(project: project.id, left: left, right: right, comparison: $0)
                }
                .id([left, right])
            }
        }
        .toolScreen("Comparer")
    }

    private func picker(_ title: String, _ selection: Binding<String>) -> some View {
        CardPicker(title: title, selection: selection) {
            ForEach(project.environments, id: \.name) { Text($0.name).tag($0.name) }
        }
        .accessibilityLabel("\(title) environnement")
    }
}

private struct ComparisonResult: View {
    let project: UUID
    let left: String
    let right: String
    let comparison: EnvironmentComparison
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var kind = TestSecretKind.apiKey
    @State private var home: UUID?
    @State private var isConfirming = false

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            if comparison.isEmpty {
                RemarkLine("Ces deux environnements sont vides.")
            } else {
                VStack(alignment: .leading, spacing: 4) {
                    if comparison.missingLeft.isEmpty, comparison.missingRight.isEmpty {
                        RemarkLine("Les deux définissent les mêmes variables.", symbol: "checkmark.circle.fill", color: .success)
                            .padding(.bottom, 6)
                    }
                    NameList(
                        title: "Manquent dans «\u{A0}\(right)\u{A0}»", names: comparison.missingRight,
                        symbol: "minus.circle.fill", tint: .danger
                    )
                    NameList(
                        title: "Manquent dans «\u{A0}\(left)\u{A0}»", names: comparison.missingLeft,
                        symbol: "minus.circle.fill", tint: .danger
                    )
                    NameList(
                        title: "Même valeur des deux côtés", names: comparison.identical,
                        symbol: "equal.circle.fill", tint: .warning,
                        note: "Un secret partagé entre un essai et la production expose la seconde si le premier fuit."
                    )
                    NameList(
                        title: "Valeurs différentes", names: comparison.different,
                        symbol: "checkmark.circle.fill", tint: .success
                    )
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .forgeCard()
            }
            if !comparison.missingRight.isEmpty { fill }
        }
    }

    /// Des secrets de test pour ce qui manque : aucune valeur n'est copiée.
    private var fill: some View {
        VStack(alignment: .leading, spacing: 12) {
            Label("Compléter «\u{A0}\(right)\u{A0}»", systemImage: "testtube.2").font(.headline)
            Text("KeyForge y crée un secret de test, neuf et reconnaissable (test_only_…), pour chaque variable manquante. Rien n'est copié depuis «\u{A0}\(left)\u{A0}».")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
            CardPicker(title: "Genre", selection: $kind) {
                ForEach(TestSecretKind.allCases, id: \.self) { Text($0.label).tag($0) }
            }
            VaultPicker(isInCard: true, selection: $home)
            Button { isConfirming = true } label: {
                Label("Créer \(counted(comparison.missingRight.count, "secret de test", "secrets de test"))", systemImage: "plus").wideLabel()
            }
            .buttonStyle(.bordered)
            .tint(.ember)
            .disabled(home == nil)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .confirmationDialog("Créer des secrets de test\u{202F}?", isPresented: $isConfirming, titleVisibility: .visible) {
            Button("Créer dans «\u{A0}\(right)\u{A0}»") { create() }
        } message: {
            Text("Aucun service ne les acceptera\u{A0}: ils servent aux essais, pas à la production.")
        }
    }

    private func create() {
        guard let home else { return }
        let (project, left, right, kind) = (project, left, right, kind)
        toasts.perform {
            let count = try await vault.change {
                try $0.fillWithTestSecrets(project: project, source: left, target: right, vault: home, kind: kind)
            }
            toasts.show(counted(count, "secret de test créé", "secrets de test créés"))
        }
    }
}
