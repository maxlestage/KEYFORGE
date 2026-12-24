import SwiftUI

/// Un secret de développement : sa valeur, masquée, son échéance, et son renouvellement.
struct DeveloperSecretView: View {
    let id: UUID

    var body: some View {
        VaultReader { [id] in try $0.developerSecret(id) } content: { DeveloperSecretSheet(secret: $0) }
            .toolScreen("Secret")
    }
}

private struct DeveloperSecretSheet: View {
    let secret: DeveloperSecret
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    @State private var isRenewing = false
    @State private var isAttaching = false

    private var place: String {
        [secret.projectName, secret.secret.environment].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }

    var body: some View {
        ToolScroll {
            VStack(alignment: .leading, spacing: 6) {
                CodeName(name: secret.secret.name, font: .system(.title3, design: .monospaced))
                    .accessibilityAddTraits(.isHeader)
                if !place.isEmpty { Text(place).font(.subheadline).foregroundStyle(Color.textSecondary) }
                if !secret.secret.service.isEmpty {
                    Label(secret.secret.service, systemImage: "server.rack")
                        .font(.subheadline)
                        .foregroundStyle(Color.textSecondary)
                }
            }
            CardGrid {
                SecretField(item: secret.id, field: ItemField(
                    label: "Valeur", symbol: "key.fill", kind: .secret, value: secret.secret.value
                ))
                .forgeCard()
                rotation
            }
            NavigationLink {
                VaultDetailView(id: secret.id)
            } label: {
                ToolCard(
                    title: "Fiche complète", detail: "Notes, étiquettes, et tout ce que l'entrée contient.",
                    symbol: "doc.text.magnifyingglass", tint: .violet
                )
            }
            .buttonStyle(PressableStyle())
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button { isRenewing = true } label: { Label("Renouveler", systemImage: "arrow.triangle.2.circlepath") }
                    Button { isAttaching = true } label: {
                        Label(secret.secret.project == nil ? "Rattacher à un projet" : "Changer de projet", systemImage: "folder")
                    }
                    Button(role: .destructive, action: trash) { Label("Supprimer", systemImage: "trash") }
                } label: {
                    Image(systemName: "ellipsis.circle")
                }
                .accessibilityLabel("Actions du secret")
            }
        }
        .sheet(isPresented: $isRenewing) { RenewSecretView(id: secret.id, name: secret.secret.name) }
        .sheet(isPresented: $isAttaching) { SecretPlaceView(secret: secret) }
    }

    private var rotation: some View {
        VStack(alignment: .leading, spacing: 14) {
            SectionTitle(title: "Renouvellement", symbol: "arrow.triangle.2.circlepath")
            RotationLabel(rotation: secret.rotation)
            if let date = secret.secret.rotatedAt {
                Text("Renouvelé le \(date.formatted(date: .long, time: .omitted))")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
            }
            CardPicker(
                title: "Rythme", selection: Binding(get: { secret.secret.rotateEveryDays }, set: setRotation)
            ) {
                ForEach(RotationPeriod.choices(current: secret.secret.rotateEveryDays), id: \.self) {
                    Text(RotationPeriod.label($0)).tag($0)
                }
            }
            Button { isRenewing = true } label: {
                Label("Renouveler", systemImage: "arrow.triangle.2.circlepath")
            }
            .buttonStyle(EmberButtonStyle())
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }

    private func setRotation(_ days: UInt32?) {
        let id = secret.id
        guard days != secret.secret.rotateEveryDays else { return }
        toasts.perform(days == nil ? "Plus de rappel" : "Rythme enregistré") {
            try await vault.change { _ = try $0.setRotation(id: id, everyDays: days) }
        }
    }

    private func trash() {
        let id = secret.id
        toasts.perform("À la corbeille pour trente jours", symbol: "trash") {
            // Refermé d'abord : l'écran n'a plus rien à relire.
            dismiss()
            try await vault.trash([id])
        }
    }
}

// MARK: - Rattacher

/// Le projet et l'environnement d'une clé d'API, ou aucun.
struct SecretPlaceView: View {
    let secret: DeveloperSecret
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    /// `nil` : pas encore lus.
    @State private var projects: [ProjectSummary]?
    @State private var problem: String?
    @State private var attempt = 0
    @State private var place: SecretPlace?

    init(secret: DeveloperSecret) {
        self.secret = secret
        _place = State(initialValue: Self.place(of: secret))
    }

    private var current: SecretPlace? { Self.place(of: secret) }

    private static func place(of secret: DeveloperSecret) -> SecretPlace? {
        secret.secret.project.map { SecretPlace(project: $0, environment: secret.secret.environment) }
    }

    var body: some View {
        FormSheet(
            title: "Projet", action: "Enregistrer", canSave: projects != nil && place != current, hasChanged: place != current,
            save: save
        ) {
            Section {
                CodeName(name: secret.secret.name)
                row("Aucun projet", nil)
            } footer: {
                Text("Sa valeur, son échéance et son historique ne changent pas.").formNote()
            }
            if let projects {
                ForEach(projects) { project in
                    Section {
                        ForEach(project.environments, id: \.name) { environment in
                            row(environment.name, SecretPlace(project: project.id, environment: environment.name))
                        }
                    } header: {
                        Text(project.name).formNote()
                    }
                }
            } else if let problem {
                Section {
                    ErrorLine(message: problem)
                    Button("Réessayer") { attempt += 1 }.frame(minHeight: 44)
                }
            } else {
                ProgressView().frame(maxWidth: .infinity)
            }
        }
        .task(id: attempt) { await load() }
    }

    private func load() async {
        problem = nil
        do {
            projects = try await vault.read { try $0.projects() }
        } catch {
            problem = error.localizedDescription
        }
    }

    private func row(_ title: String, _ choice: SecretPlace?) -> some View {
        Button {
            Haptics.selection()
            place = choice
        } label: {
            HStack {
                Text(title).foregroundStyle(Color.textPrimary)
                Spacer(minLength: 12)
                if place == choice {
                    Image(systemName: "checkmark").foregroundStyle(Color.ember).accessibilityHidden(true)
                }
            }
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .accessibilityAddTraits(place == choice ? .isSelected : [])
    }

    private func save() async throws {
        let (id, place) = (secret.id, place)
        try await vault.change { try $0.attach(id, to: place) }
        toasts.show(place == nil ? "Clé détachée de son projet" : "Clé rattachée", symbol: "folder.fill")
    }
}

// MARK: - Renouveler

/// La nouvelle valeur d'un secret : celle que le service vient d'émettre, ou une valeur tirée ici.
struct RenewSecretView: View {
    private enum Source: CaseIterable {
        case issued, forged
        var label: String { self == .issued ? "Saisie" : "Générée" }
    }

    let id: UUID
    let name: String
    @State private var source = Source.issued
    @State private var value: SecretString = ""
    @State private var format = ForgedValueFormat.token
    @State private var expires = false
    @State private var expiry = Date().addingTimeInterval(90 * 86_400)
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts

    var body: some View {
        FormSheet(
            title: "Renouveler", action: "Renouveler", canSave: source == .forged || !value.isEmpty,
            hasChanged: !value.isEmpty, save: save
        ) {
            Section {
                CodeName(name: name)
                Picker("Nouvelle valeur", selection: $source) {
                    ForEach(Source.allCases, id: \.self) { Text($0.label).tag($0) }
                }
                .pickerStyle(.segmented)
            } footer: {
                Text(source == .issued
                    ? "Créez d'abord la nouvelle clé chez le service qui l'émet, puis collez-la ici."
                    : "Pour un secret que vous choisissez vous-même. Copiez-le ensuite là où il sert.").formNote()
            }
            Section {
                switch source {
                case .issued: SecretInput(title: "Nouvelle valeur", text: $value.value, allowsLines: true)
                case .forged:
                    Picker("Format", selection: $format) {
                        ForEach(ForgedValueFormat.allCases) { Text($0.label).tag($0) }
                    }
                }
            }
            Section {
                Toggle(isOn: $expires) { Label("Cette valeur expire", systemImage: "calendar.badge.clock") }
                    .tint(.ember)
                if expires {
                    DatePicker("Expire le", selection: $expiry, in: Date().addingTimeInterval(86_400)..., displayedComponents: .date)
                }
            } footer: {
                Text("L'ancienne valeur reste dans l'historique de l'entrée.").formNote()
            }
        }
    }

    private func save() async throws {
        let (id, value, date) = (id, value, expires ? expiry : nil)
        let recipe = source == .forged ? format.recipe : nil
        try await vault.change { session in
            if let recipe {
                _ = try session.renewSecretWith(id: id, recipe: recipe, expiresAt: date)
            } else {
                _ = try session.renewSecret(id: id, value: value, expiresAt: date)
            }
        }
        self.value = ""
        toasts.show("Secret renouvelé", symbol: "arrow.triangle.2.circlepath")
    }
}
