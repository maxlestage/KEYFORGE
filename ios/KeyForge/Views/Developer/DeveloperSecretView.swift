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
    @Environment(AppNavigation.self) private var navigation
    @Environment(\.dismiss) private var dismiss
    @State private var isAttaching = false
    @State private var isDating = false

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
                    Button(action: renew) { Label("Renouveler", systemImage: "arrow.triangle.2.circlepath") }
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
        .sheet(isPresented: $isAttaching) { SecretPlaceView(secret: secret) }
        .sheet(isPresented: $isDating) { SecretExpiryView(secret: secret) }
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
            if let date = secret.expiresAt {
                VStack(alignment: .leading, spacing: 0) {
                    Text("Cette valeur \(date > .now ? "expire" : "a expiré") le \(date.formatted(date: .long, time: .omitted))")
                        .font(.footnote)
                        .foregroundStyle(Color.textSecondary)
                    HStack(spacing: 28) {
                        Button { isDating = true } label: { Text("Modifier").linkLabel() }
                            .accessibilityLabel("Modifier l'échéance de cette valeur")
                        Button(action: removeExpiry) { Text("Retirer").linkLabel() }
                            .accessibilityLabel("Retirer l'échéance de cette valeur")
                    }
                    // Deux mots côte à côte, même aux tailles d'accessibilité.
                    .lineLimit(1)
                    .minimumScaleFactor(0.6)
                }
            } else {
                Button { isDating = true } label: { Text("Ajouter une échéance").multilineTextAlignment(.leading).linkLabel() }
            }
            CardPicker(
                title: "Rythme", selection: Binding(get: { secret.secret.rotateEveryDays }, set: setRotation)
            ) {
                ForEach(RotationPeriod.choices(current: secret.secret.rotateEveryDays), id: \.self) {
                    Text(RotationPeriod.label($0)).tag($0)
                }
            }
            Button(action: renew) {
                Label("Renouveler", systemImage: "arrow.triangle.2.circlepath")
            }
            .buttonStyle(EmberButtonStyle())
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }

    private func renew() { navigation.sheet = .renewSecret(secret.id, name: secret.secret.name) }

    private func setRotation(_ days: UInt32?) {
        let id = secret.id
        guard days != secret.secret.rotateEveryDays else { return }
        toasts.perform(RotationPeriod.confirmation(days, expiresAt: secret.expiresAt)) {
            try await vault.change { _ = try $0.setRotation(id: id, everyDays: days) }
        }
    }

    private func removeExpiry() {
        let id = secret.id
        toasts.perform("Échéance retirée") { try await vault.change { try $0.setExpiry(nil, of: id) } }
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
    @State private var isCreating = false
    @State private var isNaming = false
    @State private var name = ""
    /// L'échec d'un rattachement repris sous un autre nom.
    @State private var refusal: String?
    @Environment(\.dismiss) private var dismiss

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
                if let refusal { ErrorLine(message: refusal) }
                CodeName(name: secret.secret.name)
                row("Aucun projet", nil)
            } footer: {
                Text("Sa valeur, son échéance et son historique ne changent pas.").formNote()
            }
            if let projects, projects.isEmpty {
                Section {
                    Text("Aucun projet pour l'instant.").foregroundStyle(Color.textSecondary)
                    Button { isCreating = true } label: { Label("Créer un projet", systemImage: "plus") }
                        .frame(minHeight: 44)
                }
            } else if let projects {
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
        .sheet(isPresented: $isCreating, onDismiss: { attempt += 1 }) { ProjectEditView(project: nil) }
        .asksVariableName($name, isPresented: $isNaming) { attachNamed() }
    }

    private func load() async {
        (projects, problem) = (nil, nil)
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
        refusal = nil
        do {
            try await attach()
        } catch {
            guard await asksName(typed: nil, after: error) else { throw error }
            throw CancellationError()
        }
    }

    private func attach(named name: String? = nil) async throws {
        let (id, place) = (secret.id, place)
        try await vault.change { try $0.attach(id, to: place, named: name) }
        toasts.show(place == nil ? "Clé détachée de son projet" : "Clé rattachée", symbol: "folder.fill")
    }

    /// Vrai si le nom de la clé est en cause : l'alerte en demande un autre.
    private func asksName(typed: String?, after error: any Error) async -> Bool {
        guard let asked = await vault.nameToAsk(for: secret.id, typed: typed, after: error) else { return false }
        (name, isNaming) = (asked, true)
        return true
    }

    private func attachNamed() {
        let name = name
        Task {
            do {
                try await attach(named: name)
                Haptics.success()
                dismiss()
            } catch {
                Haptics.warning()
                if await !asksName(typed: name, after: error) { refusal = error.localizedDescription }
            }
        }
    }
}

// MARK: - Échéance

/// « Cette valeur expire », et quand. En lignes de formulaire.
struct ExpiryRows: View {
    @Binding var expiry: Date?

    var body: some View {
        Toggle(isOn: Binding(get: { expiry != nil }, set: { expiry = $0 ? ExpiryChoice.usual : nil })) {
            Label("Cette valeur expire", systemImage: "calendar.badge.clock")
        }
        .tint(.ember)
        if let date = expiry { ExpiryPicker(date: Binding(get: { date }, set: { expiry = $0 })) }
    }
}

struct ExpiryPicker: View {
    @Binding var date: Date

    var body: some View {
        DatePicker("Expire le", selection: $date, in: ExpiryChoice.earliest..., displayedComponents: .date)
    }
}

/// L'échéance d'une valeur déjà rangée : la donner, ou la corriger.
struct SecretExpiryView: View {
    let secret: DeveloperSecret
    @State private var date: Date
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts

    init(secret: DeveloperSecret) {
        self.secret = secret
        _date = State(initialValue: ExpiryChoice.start(from: secret.expiresAt))
    }

    var body: some View {
        FormSheet(title: "Échéance", action: "Enregistrer", canSave: date != secret.expiresAt, hasChanged: false, save: save) {
            Section {
                CodeName(name: secret.secret.name)
                ExpiryPicker(date: $date)
            } footer: {
                Text("Celle que le service a donnée à cette valeur, qui ne change pas. KeyForge la signale trente jours avant.").formNote()
            }
        }
    }

    private func save() async throws {
        let (id, date) = (secret.id, date)
        try await vault.change { try $0.setExpiry(date, of: id) }
        toasts.show("Échéance enregistrée", symbol: "calendar.badge.clock")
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
    @State private var forge = ForgedValue()
    @State private var expiry: Date?
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts

    var body: some View {
        FormSheet(
            title: "Renouveler", action: "Valider", canSave: source == .forged ? forge.isReady : !value.isEmpty,
            hasChanged: source == .forged || !value.isEmpty, needsVault: true, save: save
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
                    Picker("Format", selection: $forge.format) {
                        ForEach(ForgedValueFormat.allCases) { Text($0.label).tag($0) }
                    }
                    // Au-dessus des réglages, qui vont et viennent, et de la valeur, dont la hauteur change.
                    Button {
                        Haptics.tap(.medium)
                        forge.draw()
                    } label: {
                        Label("Tirer une autre valeur", systemImage: "arrow.clockwise")
                    }
                    ForgedValueControls(forge: $forge)
                    SecretInput(title: "Nouvelle valeur", text: $forge.value.value, allowsLines: true, isShown: true)
                }
            }
            Section {
                ExpiryRows(expiry: $expiry)
            } footer: {
                Text("L'ancienne valeur reste dans l'historique de l'entrée.").formNote()
            }
        }
        // Montrée avant de remplacer quoi que ce soit.
        .onChange(of: source) { if source == .forged, forge.value.isEmpty { forge.draw() } }
    }

    private func save() async throws {
        let (id, value, date) = (id, source == .forged ? forge.value : value, expiry)
        try await vault.change { _ = try $0.renewSecret(id: id, value: value, expiresAt: date) }
        (self.value, forge) = ("", ForgedValue())
        toasts.show("Secret renouvelé", symbol: "arrow.triangle.2.circlepath")
    }
}
