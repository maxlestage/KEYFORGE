import SwiftUI

/// Un environnement : ses variables, sans leurs valeurs, et le passage par un fichier `.env`.
struct EnvironmentView: View {
    let project: UUID
    /// Il change quand on renomme l'environnement ici.
    @State private var name: String

    init(project: UUID, name: String) {
        self.project = project
        _name = State(initialValue: name)
    }

    var body: some View {
        VaultReader { [project, name] in
            try $0.environmentSecrets(project: project, environment: name)
        } content: {
            EnvironmentSheet(project: project, name: $name, secrets: $0)
        }
        .id(name)
        .toolScreen(name)
    }
}

private struct EnvironmentSheet: View {
    private enum Errand: String, Identifiable {
        case attaching, importing, exporting
        var id: Self { self }
    }

    let project: UUID
    @Binding var name: String
    let secrets: [SecretSummary]
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(AppNavigation.self) private var navigation
    @Environment(\.dismiss) private var dismiss
    @State private var errand: Errand?
    @State private var isRenaming = false
    @State private var newName = ""
    @State private var isConfirmingRemoval = false

    var body: some View {
        Group {
            if secrets.isEmpty {
                ContentUnavailableView {
                    Label("Aucun secret", systemImage: "curlybraces")
                } description: {
                    Text("Ajoutez une variable, ou importez le fichier .env de cet environnement.").formNote()
                } actions: {
                    Button { errand = .importing } label: { Label("Importer un .env", systemImage: "square.and.arrow.down") }
                        .buttonStyle(EmberButtonStyle(compact: true))
                    Button(action: add) { Label("Ajouter un secret", systemImage: "plus") }
                        .buttonStyle(.bordered)
                        .tint(.ember)
                }
                .scrollsWhenTooTall()
            } else {
                ToolScroll {
                    CardGrid {
                        ForEach(secrets, id: \.item.id) { secret in
                            NavigationLink {
                                DeveloperSecretView(id: secret.item.id)
                            } label: {
                                SecretRow(name: secret.name, detail: secret.service, rotation: secret.rotation)
                                    .forgeCard(padding: 14)
                            }
                            .buttonStyle(PressableStyle())
                        }
                    }
                }
            }
        }
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Menu {
                    Button { errand = .importing } label: { Label("Importer un .env", systemImage: "square.and.arrow.down") }
                    Button { errand = .attaching } label: { Label("Rattacher une clé du coffre", systemImage: "folder.badge.plus") }
                    if !secrets.isEmpty {
                        Button { errand = .exporting } label: { Label("Exporter en .env", systemImage: "square.and.arrow.up") }
                    }
                    Button { (newName, isRenaming) = (name, true) } label: { Label("Renommer", systemImage: "pencil") }
                    if secrets.isEmpty {
                        Button(role: .destructive) { isConfirmingRemoval = true } label: {
                            Label("Retirer l'environnement", systemImage: "trash")
                        }
                    }
                } label: {
                    Image(systemName: "ellipsis.circle")
                }
                .accessibilityLabel("Actions de l'environnement")
                Button(action: add) { Image(systemName: "plus.circle.fill").font(.title3) }
                    .accessibilityLabel("Ajouter un secret")
            }
        }
        .sheet(item: $errand) { errand in
            switch errand {
            case .attaching: AttachSecretView(place: SecretPlace(project: project, environment: name))
            case .importing: ImportDotenvView(project: project, environment: name)
            case .exporting: ExportDotenvView(project: project, environment: name, count: secrets.count)
            }
        }
        .alert("Renommer l'environnement", isPresented: $isRenaming) {
            TextField("Nom", text: $newName).textInputAutocapitalization(.never)
            Button("Annuler", role: .cancel) {}
            Button("Renommer") { rename() }
        } message: {
            Text("Ses secrets le suivent.")
        }
        .confirmationDialog("Retirer «\u{A0}\(name)\u{A0}»\u{202F}?", isPresented: $isConfirmingRemoval, titleVisibility: .visible) {
            Button("Retirer", role: .destructive) { remove() }
        } message: {
            Text("Cet environnement est vide.")
        }
    }

    private func add() { navigation.sheet = .newSecret(project: project, environment: name) }

    private func rename() {
        let (project, old, new) = (project, name, newName.trimmingCharacters(in: .whitespacesAndNewlines))
        guard old != new else { return }
        toasts.perform("Environnement renommé") {
            // Le renommage part avant que l'écran ne relise sous le nouveau nom.
            name = new
            do {
                try await vault.change { try $0.renameEnvironment(project: project, name: old, newName: new) }
            } catch {
                name = old
                throw error
            }
        }
    }

    private func remove() {
        let (project, name) = (project, name)
        toasts.perform("Environnement retiré", symbol: "trash.fill") {
            // Un secret archivé suffit à le retenir : l'écran reste alors ouvert.
            try await vault.change(.shared) { try $0.removeEnvironment(project: project, name: name) }
            dismiss()
        }
    }
}

// MARK: - Ajouter un secret

struct AddSecretView: View {
    let project: UUID
    let environment: String
    @State private var name = ""
    @State private var forge = ForgedValue()
    /// Tirée au hasard, la valeur se montre.
    @State private var isShown = false
    @State private var service = ""
    @State private var home: UUID?
    @State private var period: UInt32?
    @State private var expiry: Date?
    @Environment(VaultStore.self) private var vault

    var body: some View {
        FormSheet(
            title: "Nouveau secret", action: "Ajouter", canSave: !name.isEmpty && forge.isReady && home != nil,
            hasChanged: !name.isEmpty || !forge.value.isEmpty || !service.isEmpty, needsVault: true, save: save
        ) {
            Section {
                TextField("NOM_DE_VARIABLE", text: $name, prompt: .hint("NOM_DE_VARIABLE"))
                    .font(.system(.body, design: .monospaced))
                    .textInputAutocapitalization(.characters)
                    .autocorrectionDisabled()
                    .keyboardType(.asciiCapable)
            } header: {
                Text("Nom de la variable").formNote()
            } footer: {
                Text("Lettres, chiffres et «\u{A0}_\u{A0}», sans chiffre au début.").formNote()
            }
            Section {
                // Le menu, puis les réglages, au-dessus de la valeur : sa hauteur change à chaque tirage.
                ForgeValueMenu { format in
                    forge.draw(format)
                    isShown = true
                }
                ForgedValueControls(forge: $forge)
                SecretInput(title: "Valeur", text: $forge.value.value, allowsLines: true, reveals: $isShown)
            } header: {
                Text("Valeur").formNote()
            }
            Section {
                TextField("Service", text: $service, prompt: .hint("Service (facultatif)"))
                VaultPicker(selection: $home)
            } footer: {
                Text("Qui a émis cette clé. Le secret est rangé dans «\u{A0}\(environment)\u{A0}».").formNote()
            }
            Section {
                Picker("Rythme", selection: $period) {
                    ForEach(RotationPeriod.choices(current: period), id: \.self) { Text(RotationPeriod.label($0)).tag($0) }
                }
                ExpiryRows(expiry: $expiry)
            } header: {
                Text("Renouvellement").formNote()
            } footer: {
                Text("KeyForge le signale trente jours avant la première des deux dates.").formNote()
            }
        }
    }

    private func save() async throws {
        guard let home else { return }
        let project = project
        let secret = NewSecret(
            vault: home, environment: environment, name: name.trimmingCharacters(in: .whitespacesAndNewlines),
            value: forge.value, service: service.trimmingCharacters(in: .whitespacesAndNewlines),
            expiresAt: expiry, rotateEveryDays: period
        )
        try await vault.change { _ = try $0.addSecret(project: project, secret: secret) }
    }
}

// MARK: - Rattacher une clé

/// Les clés d'API du coffre, à ranger dans cet environnement.
struct AttachSecretView: View {
    let place: SecretPlace

    var body: some View {
        VaultReader { [place] in try $0.attachableSecrets(to: place) } content: {
            AttachSecretList(place: place, secrets: $0)
        }
        .toolSheet("Rattacher une clé")
    }
}

private struct AttachSecretList: View {
    let place: SecretPlace
    let secrets: [AttachableSecret]
    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @Environment(\.dismiss) private var dismiss
    @State private var working: UUID?
    @State private var problem: String?
    /// La clé à qui il manque un nom de variable.
    @State private var unnamed: AttachableSecret?
    @State private var isNaming = false
    @State private var name = ""

    var body: some View {
        if secrets.isEmpty {
            ContentUnavailableView {
                Label("Aucune autre clé d'API", systemImage: "key.slash")
            } description: {
                Text("Votre coffre n'a pas de clé d'API en usage en dehors de «\u{A0}\(place.environment)\u{A0}».").formNote()
            }
        } else {
            ToolScroll {
                RemarkLine("La clé entre dans «\u{A0}\(place.environment)\u{A0}». Si elle était ailleurs, elle quitte cette place. Sa valeur et son historique ne changent pas.")
                if let problem { ErrorLine(message: problem) }
                CardGrid {
                    ForEach(secrets) { secret in
                        Button { attach(secret) } label: {
                            ToolCard(
                                title: secret.item.title.isEmpty ? "Sans titre" : secret.item.title,
                                detail: secret.place ?? "Dans aucun projet", symbol: "key.fill"
                            )
                        }
                        .buttonStyle(PressableStyle())
                        .accessibilityHint("La rattache à cet environnement")
                    }
                }
                .disabled(working != nil)
            }
            .asksVariableName($name, isPresented: $isNaming) {
                if let unnamed { attach(unnamed, named: name) }
            }
        }
    }

    private func attach(_ secret: AttachableSecret, named name: String? = nil) {
        let place = place
        (working, problem) = (secret.id, nil)
        Task {
            defer { working = nil }
            do {
                try await vault.change { try $0.attach(secret.id, to: place, named: name) }
                Haptics.success()
                toasts.show("Clé rattachée", symbol: "folder.fill")
                dismiss()
            } catch {
                Haptics.warning()
                if let asked = await vault.nameToAsk(for: secret.id, typed: name, after: error) {
                    (self.name, unnamed, isNaming) = (asked, secret, true)
                } else {
                    problem = error.localizedDescription
                }
            }
        }
    }
}

extension View {
    /// Demande le nom de variable d'une clé que le sien empêche de rattacher.
    func asksVariableName(_ name: Binding<String>, isPresented: Binding<Bool>, attach: @escaping () -> Void) -> some View {
        alert("Nom de la variable", isPresented: isPresented) {
            TextField("NOM_DE_VARIABLE", text: name).textInputAutocapitalization(.characters).autocorrectionDisabled()
            Button("Annuler", role: .cancel) {}
            Button("Rattacher", action: attach)
        } message: {
            Text("Lettres, chiffres et «\u{A0}_\u{A0}», sans chiffre au début. La clé gardera ce nom.")
        }
    }
}

// MARK: - Tirer une valeur

/// Tirer une valeur au hasard, selon un format sans caractère à échapper.
struct ForgeValueMenu: View {
    let use: (ForgedValueFormat) -> Void

    var body: some View {
        Menu {
            ForEach(ForgedValueFormat.allCases) { format in
                Button(format.label) {
                    Haptics.tap(.medium)
                    use(format)
                }
            }
        } label: {
            Label("Générer une valeur", systemImage: "wand.and.stars")
        }
    }
}

/// Les réglages de la valeur tirée, en lignes de formulaire. Ils s'effacent dès qu'on la modifie à la main.
struct ForgedValueControls: View {
    @Binding var forge: ForgedValue

    var body: some View {
        if forge.isDrawn {
            if let size = forge.format.size {
                LengthSlider(title: size.title, value: $forge.size, range: size.range, unit: size.unit)
            }
            if forge.format == .apiKey {
                TextOption(title: "Préfixe", text: $forge.prefix, hint: "key_")
            }
            if let problem = forge.problem { ErrorLine(message: problem) }
        }
    }
}

// MARK: - Importer un fichier .env

/// Un `.env` à lire : ce qui changerait, puis l'import. Rien n'est supprimé.
private struct ImportDotenvView: View {
    private struct Reading {
        var file: Dotenv
        var changes: DotenvChanges
        var home: UUID
    }

    let project: UUID
    let environment: String
    @Environment(VaultStore.self) private var vault
    @State private var isPicking = false
    @State private var isWorking = false
    /// Le fichier lu, secrets compris : oublié dès l'import fait.
    @State private var reading: Reading?
    @State private var home: UUID?
    @State private var done: DotenvChanges?
    @State private var problem: String?

    var body: some View {
        ToolScroll {
            if let done {
                result(done)
            } else if let reading {
                preview(reading)
            } else {
                choose
            }
        }
        .animation(.snappy, value: done)
        .interactiveDismissDisabled(isWorking)
        .fileImporter(isPresented: $isPicking, allowedContentTypes: [.data, .text]) { result in
            guard case .success(let url) = result else {
                if case .failure(let error) = result { problem = error.localizedDescription }
                return
            }
            let file = PickedFile(url: url)
            read(after: file.waitForDownload) { try file.access { try Dotenv.read(file: $0) } }
        }
        .onAppear { home = home ?? vault.vaults.first?.id }
        .onDisappear { reading = nil }
        .toolSheet("Importer un .env")
    }

    private var choose: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("Le fichier .env", systemImage: "doc.plaintext.fill").font(.headline)
            Text("Ses variables entrent dans «\u{A0}\(environment)\u{A0}». Vous verrez d'abord ce qui changerait.")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
            if let problem { ErrorLine(message: problem) }
            VStack(spacing: 12) {
                Button { isPicking = true } label: { Label("Choisir un fichier", systemImage: "folder").wideLabel() }
                Button(action: paste) { Label("Coller le texte", systemImage: "doc.on.clipboard").wideLabel() }
            }
            .buttonStyle(.bordered)
            .tint(.ember)
            if isWorking { ProgressView().frame(maxWidth: .infinity) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .disabled(isWorking)
    }

    private func preview(_ reading: Reading) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            Label(
                reading.changes.isEmpty ? "Rien à changer" : "Ce qui va changer",
                systemImage: reading.changes.isEmpty ? "checkmark.circle.fill" : "list.bullet.rectangle"
            )
            .font(.headline)
            DotenvChangesList(changes: reading.changes)
            NameList(
                title: "Lignes fautives", names: reading.file.issues().map(\.label),
                symbol: "exclamationmark.triangle.fill", tint: .warning
            )
            if !reading.changes.created.isEmpty {
                VaultPicker(title: "Coffre des nouvelles", isInCard: true, selection: $home)
            }
            if !reading.changes.updated.isEmpty {
                RemarkLine("L'ancienne valeur d'un secret renouvelé reste dans son historique.")
            }
            if let problem { ErrorLine(message: problem) }
            Button(action: run) {
                Label("Importer dans «\u{A0}\(environment)\u{A0}»", systemImage: "square.and.arrow.down.fill")
            }
            .buttonStyle(EmberButtonStyle())
            .disabled(reading.changes.isEmpty || isWorking)
            Button { self.reading = nil } label: { Text("Choisir un autre fichier").wideLabel() }
                .buttonStyle(.bordered)
                .tint(.ember)
                .disabled(isWorking)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }

    private func result(_ changes: DotenvChanges) -> some View {
        VStack(spacing: 14) {
            AnimatedCheck(checked: true, size: 64).padding(.top, 6).accessibilityHidden(true)
            Text(changes.summary).font(.title3.weight(.bold)).multilineTextAlignment(.center)
            RemarkLine("Le fichier d'origine est toujours en clair là où il était. S'il ne sert plus, supprimez-le.")
        }
        .frame(maxWidth: .infinity)
        .forgeCard()
    }

    private func paste() {
        guard let text = UIPasteboard.general.string, !text.isEmpty else {
            return problem = "Le presse-papiers ne contient pas de texte."
        }
        read { try Dotenv.parse(text: SecretString(text)) }
    }

    private func read(
        after wait: @escaping @Sendable () async throws -> Void = {}, _ body: @escaping @Sendable () throws -> Dotenv
    ) {
        guard let home else { return problem = "Aucun coffre où ranger ces secrets." }
        let (project, environment) = (project, environment)
        (isWorking, problem) = (true, nil)
        Task {
            defer { isWorking = false }
            do {
                try await wait()
                let (file, changes) = try await vault.read { session in
                    let file = try body()
                    return (file, try session.previewDotenv(project: project, environment: environment, vault: home, file: file))
                }
                reading = Reading(file: file, changes: changes, home: home)
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }

    private func run() {
        guard let file = reading?.file, let home else { return }
        let (project, environment) = (project, environment)
        (isWorking, problem) = (true, nil)
        Task {
            defer { isWorking = false }
            do {
                done = try await vault.change {
                    try $0.importDotenv(project: project, environment: environment, vault: home, file: file)
                }
                reading = nil
                Haptics.success()
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }
}

private struct DotenvChangesList: View {
    let changes: DotenvChanges

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            NameList(title: "Ajoutées", names: changes.created, symbol: "plus.circle.fill", tint: .success)
            NameList(title: "Renouvelées", names: changes.updated, symbol: "arrow.triangle.2.circlepath", tint: .gold)
            if changes.unchanged > 0 {
                RemarkLine(
                    counted(changes.unchanged, "variable a déjà cette valeur", "variables ont déjà cette valeur"),
                    symbol: "checkmark.circle.fill", color: .success
                )
            }
            NameList(title: "Laissées de côté", names: changes.skipped.map(\.label), symbol: "minus.circle.fill", tint: .warning)
        }
    }
}

// MARK: - Exporter en .env

struct ExportDotenvView: View {
    let project: UUID
    let environment: String
    let count: Int
    @Environment(VaultStore.self) private var vault
    @State private var export: DotenvExport?
    @State private var presence = ScreenPresence()
    @State private var isWorking = false
    @State private var problem: String?
    @State private var isBackingUp = false

    var body: some View {
        ToolScroll {
            if let export {
                PlaintextFileCard(
                    file: export.path, contents: counted(export.count, "secret", "secrets"),
                    remarks: export.skipped.map { "Laissée de côté\u{A0}: " + $0.label }
                ) { self.export = nil }
            } else {
                VStack(alignment: .leading, spacing: 16) {
                    Label("Un fichier sans protection", systemImage: "exclamationmark.triangle.fill")
                        .font(.headline)
                        .foregroundStyle(Color.danger)
                    Text("\(counted(count, "secret sera écrit", "secrets seront écrits")) en clair, depuis «\u{A0}\(environment)\u{A0}». Quiconque lit ce fichier peut s'en servir\u{A0}: ne le mettez ni dans un dépôt, ni dans une messagerie.")
                        .font(.subheadline)
                    ForgeNote("Pour une copie à garder ou à déplacer, exportez plutôt tout le projet dans un fichier qu'une phrase protège.")
                    Button { isBackingUp = true } label: { Label("Exporter chiffré", systemImage: "lock.doc.fill") }
                        .buttonStyle(EmberButtonStyle())
                        .disabled(isWorking)
                    if let problem { ErrorLine(message: problem) }
                    Button(action: run) {
                        Label("Exporter en clair", systemImage: "square.and.arrow.up").wideLabel()
                    }
                    .buttonStyle(.bordered)
                    .tint(.danger)
                    .disabled(isWorking)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .forgeCard()
            }
        }
        .sheet(isPresented: $isBackingUp) { ChosenBackupView(selection: BackupSelection(projects: [project]), isExport: true) }
        .tracksPresence(presence)
        .toolSheet("Exporter en .env")
    }

    private func run() {
        let (project, environment) = (project, environment)
        (problem, isWorking) = (nil, true)
        Task {
            defer { isWorking = false }
            guard await vault.authorize(.export, reason: "Exportez ces secrets en clair") else { return }
            do {
                export = try await vault.writeCopy(for: presence) {
                    try $0.exportDotenv(project: project, environment: environment)
                }
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }
}
