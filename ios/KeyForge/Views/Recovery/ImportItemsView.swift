import SwiftUI

/// Importer d'un autre gestionnaire : le fichier, ce qui entrerait, le coffre d'arrivée, puis l'import.
/// Une feuille complète.
struct ImportItemsView: View {
    var body: some View {
        ImportItems().toolSheet("Importer")
    }
}

private struct ImportItems: View {
    private enum Phase: Equatable {
        case choosing
        /// Une sauvegarde de KeyForge 1 : il faut sa phrase.
        case phrase
        /// Un CSV inconnu : l'utilisateur désigne les colonnes.
        case columns(CsvColumns)
        case reading
        case preview(ImportPreview)
        case importing
        case done(ImportOutcome)
    }

    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var phase = Phase.choosing
    @State private var isPicking = false
    /// Le fichier d'origine, lu sur place : KeyForge n'en fait pas de copie.
    @State private var file: PickedFile?
    @State private var phrase: SecretString = ""
    @State private var reveals = false
    @State private var columns: CsvColumnMap?
    /// Le tableau dont les colonnes viennent d'être désignées : elles se corrigent depuis l'aperçu.
    @State private var table: CsvColumns?
    /// Le fichier lu, secrets compris ; le coffre l'oublie en se fermant.
    @State private var pending: PendingImport?
    @State private var home: UUID?
    @State private var keepsDuplicates = false
    @State private var isRestoring = false
    /// Le fichier refusé, quand c'est une sauvegarde de KeyForge : elle se restaure.
    @State private var refusedBackup: URL?
    @State private var problem: String?
    @State private var presence = ScreenPresence()

    private var isWorking: Bool { phase == .reading || phase == .importing }

    var body: some View {
        Group {
            switch phase {
            case .choosing: ToolScroll { choose }
            case .phrase: ToolScroll { askPhrase }
            case .columns(let columns): choice(of: columns)
            case .reading: ToolScroll { WorkingView(title: "Lecture du fichier", message: nil).forgeCard() }
            case .preview(let preview): review(preview)
            case .importing:
                ToolScroll { WorkingView(title: "Import en cours", message: "Tout, ou rien\u{A0}: gardez KeyForge ouvert.").forgeCard() }
            case .done(let outcome): ToolScroll { result(outcome) }
            }
        }
        .interactiveDismissDisabled(isWorking)
        .fileImporter(isPresented: $isPicking, allowedContentTypes: [.data, .text]) { result in
            forget()
            switch result {
            case .success(let url):
                file = PickedFile(url: url)
                read()
            case .failure(let error): problem = error.localizedDescription
            }
        }
        .sheet(isPresented: $isRestoring) {
            BackupView(mode: .importing, file: refusedBackup)
        }
        .onAppear { home = home ?? vault.vaults.first?.id }
        // Le coffre s'est refermé un instant, et le fichier lu avec lui.
        .onChange(of: vault.phase) { _, phase in
            if phase != .open, case .preview = self.phase {
                forget()
                problem = "Le fichier s'est refermé avec le coffre. Choisissez-le de nouveau."
            }
        }
        .tracksPresence(presence)
        .onDisappear(perform: forget)
    }

    /// Oublie le fichier et tout ce qui en a été lu.
    private func forget() {
        pending?.close()
        (pending, file, columns, table, phrase, problem, refusedBackup) = (nil, nil, nil, nil, "", nil, nil)
        if case .done = phase { return }
        phase = .choosing
    }

    // MARK: Le fichier

    private var choose: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("Le fichier exporté", systemImage: "square.and.arrow.down.fill").font(.headline)
            Text("Dans l'autre app, cherchez «\u{A0}Exporter\u{A0}», puis choisissez ici le fichier obtenu. KeyForge reconnaît ceux de Mots de passe d'Apple, Chrome, Edge, Firefox, Bitwarden, 1Password, Dashlane et KeyForge, et lit tout autre CSV.")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
            RemarkLine("Vous verrez ce qui entrerait avant que rien ne soit écrit. Un import n'efface et ne remplace jamais rien.")
            if let problem { ErrorLine(message: problem) }
            if refusedBackup != nil {
                Button { isRestoring = true } label: {
                    Label("Restaurer cette sauvegarde", systemImage: "arrow.counterclockwise").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
            }
            Button { isPicking = true } label: { Label("Choisir un fichier", systemImage: "folder.fill") }
                .buttonStyle(EmberButtonStyle())
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }

    private var askPhrase: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("Une sauvegarde de KeyForge 1", systemImage: "lock.doc.fill").font(.headline)
            Text("Saisissez sa phrase pour la lire. Pour garder la version la plus récente de chaque entrée, restaurez-la plutôt.")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
            PhraseField(phrase: $phrase, reveals: $reveals)
            if let problem { ErrorLine(message: problem) }
            Button(action: read) { Label("Lire le fichier", systemImage: "lock.open.fill") }
                .buttonStyle(EmberButtonStyle())
                .disabled(phrase.isEmpty)
            Button(action: forget) { Text("Choisir un autre fichier").wideLabel() }
                .buttonStyle(.bordered)
                .tint(.ember)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
    }

    /// Lit le fichier, avec ce que l'utilisateur a déjà donné. N'écrit rien.
    private func read() {
        guard let file else { return }
        let options = ImportOptions(phrase: phrase.isEmpty ? nil : phrase, columns: columns)
        let before = phase
        (phase, problem) = (.reading, nil)
        Task {
            do {
                try await file.waitForDownload()
                let read = try await vault.keepingOpen {
                    try await vault.read { session in
                        try file.access { try session.readImport(file: $0, options: options) }
                    }
                }
                // L'écran s'est fermé pendant la lecture : ces secrets ne restent pas en mémoire.
                guard !presence.isGone else { return read.close() }
                pending = read
                phrase = ""
                guard let home else {
                    forget()
                    return problem = "Aucun coffre où ranger ces entrées."
                }
                phase = .preview(try await vault.read { try $0.previewImport(pending: read, vault: home) })
            } catch {
                await refused(error, file, before)
            }
        }
    }

    /// Le cœur demande une phrase ou des colonnes, ou refuse pour de bon.
    private func refused(_ error: any Error, _ file: PickedFile, _ before: Phase) async {
        let code = (error as? KeyForgeError)?.code
        if code == .passphraseRequired { return phase = .phrase }
        if code == .unsupported, columns == nil,
           let found = try? await Task.detached(operation: { try file.access { try readCsvColumns(file: $0) } }).value, found.names.count > 1 {
            (columns, table) = (found.suggested, found)
            return phase = .columns(found)
        }
        Haptics.warning()
        problem = error.localizedDescription
        switch before {
        case .phrase, .columns:
            phase = before
        default:
            pending?.close()
            (pending, self.file, phase) = (nil, nil, .choosing)
            refusedBackup = code == .refused ? file.url : nil
        }
    }

    // MARK: Les colonnes

    private func choice(of found: CsvColumns) -> some View {
        let map = Binding(get: { columns ?? found.suggested }, set: { columns = $0 })
        return Form {
            Section {
                if let problem { ErrorLine(message: problem) }
                Text("KeyForge ne connaît pas ce tableau. Dites-lui à quoi servent ses colonnes.").font(.subheadline)
                Toggle("La première ligne nomme les colonnes", isOn: map.hasHeader).tint(.ember)
            }
            .listRowBackground(Color.surface)
            Section {
                ForEach(CsvField.allCases) { field in
                    Picker(field.label, selection: Binding(
                        get: { map.wrappedValue[keyPath: field.column] },
                        set: { index in map.wrappedValue.assign(index, to: field) }
                    )) {
                        Text("Aucune").tag(Int?.none)
                        ForEach(found.names.indices, id: \.self) { index in
                            Text(found.name(index, hasHeader: map.wrappedValue.hasHeader)).tag(Int?.some(index))
                        }
                    }
                }
            } header: {
                Text("Colonnes").formNote()
            } footer: {
                Text("Une colonne non désignée est laissée de côté.").formNote()
            }
            .listRowBackground(Color.surface)
            Section { anotherFile }.listRowBackground(Color.surface)
        }
        .pickerStyle(.menu)
        .scrollContentBackground(.hidden)
        .safeAreaInset(edge: .bottom) {
            confirm("Lire le tableau", "tablecells.fill", isEnabled: map.wrappedValue.isUsable, action: read)
        }
    }

    private var anotherFile: some View {
        Button(action: forget) { Label("Choisir un autre fichier", systemImage: "folder.fill") }
    }

    /// Le bouton principal d'une longue liste, toujours en vue.
    private func confirm(_ title: String, _ symbol: String, isEnabled: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) { Label(title, systemImage: symbol) }
            .buttonStyle(EmberButtonStyle())
            .disabled(!isEnabled)
            .forgeColumn()
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(.ultraThinMaterial)
    }

    // MARK: Ce qui entrerait

    private func review(_ preview: ImportPreview) -> some View {
        let new = preview.entries(.new), duplicates = preview.entries(.duplicate), incomplete = preview.entries(.incomplete)
        let count = preview.count(keepingDuplicates: keepsDuplicates)
        return List {
            Section {
                LabeledContent("Format reconnu") { Text(preview.source).formNote() }
                VaultPicker(title: "Coffre d'arrivée", selection: $home).pickerStyle(.menu)
                if !duplicates.isEmpty {
                    Toggle(isOn: $keepsDuplicates) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Importer aussi les doublons")
                            Text("\(counted(duplicates.count, "entrée est déjà", "entrées sont déjà")) dans ce coffre ou dans le fichier, à l'identique.")
                                .font(.footnote)
                                .foregroundStyle(Color.textSecondary)
                        }
                    }
                    .tint(.ember)
                }
                if let problem { ErrorLine(message: problem) }
            }
            .listRowBackground(Color.surface)
            Section {
                if let table {
                    Button { reassign(table) } label: { Label("Revoir les colonnes", systemImage: "tablecells.fill") }
                }
                anotherFile
            }
            .listRowBackground(Color.surface)
            group("Nouvelles", new)
            group("En double", duplicates)
            group("Impossibles à importer", incomplete, note: "Un document ou une identité\u{A0}: son contenu n'est pas dans ce fichier.")
            if !preview.ignored.isEmpty {
                Section {
                    ForEach(preview.ignored, id: \.position) { line in
                        RemarkLine("Ligne \(line.position)\u{A0}: \(line.reason)", symbol: "exclamationmark.triangle.fill", color: .warning)
                    }
                } header: {
                    Text("Illisibles\u{A0}: \(preview.ignored.count)").formNote()
                }
                .listRowBackground(Color.surface)
            }
        }
        .scrollContentBackground(.hidden)
        .safeAreaInset(edge: .bottom) {
            confirm(
                count == 0 ? "Rien de nouveau à importer" : "Importer \(counted(count, "entrée", "entrées"))",
                "square.and.arrow.down.fill", isEnabled: count > 0 && home != nil, action: run
            )
        }
        .onChange(of: home) { _, home in if let home { weigh(home) } }
    }

    /// Revient aux colonnes, telles que l'utilisateur les a désignées. Rien n'a été écrit.
    private func reassign(_ table: CsvColumns) {
        pending?.close()
        (pending, problem) = (nil, nil)
        phase = .columns(table)
    }

    @ViewBuilder
    private func group(_ title: String, _ lines: [ImportLine], note: String? = nil) -> some View {
        if !lines.isEmpty {
            Section {
                ForEach(Array(lines.enumerated()), id: \.offset) { _, line in ImportRow(line: line) }
            } header: {
                Text("\(title)\u{A0}: \(lines.count)").formNote()
            } footer: {
                if let note { Text(note).formNote() }
            }
            .listRowBackground(Color.surface)
        }
    }

    /// Un autre coffre a d'autres doublons.
    private func weigh(_ home: UUID) {
        guard let pending else { return }
        Task {
            do {
                let preview = try await vault.read { try $0.previewImport(pending: pending, vault: home) }
                if home == self.home, case .preview = phase { phase = .preview(preview) }
            } catch {
                // L'aperçu a pu être quitté entre-temps, et le fichier lu avec lui.
                if case .preview = phase { problem = error.localizedDescription }
            }
        }
    }

    private func run() {
        guard let pending, let home else { return }
        let before = phase, keeps = keepsDuplicates
        (phase, problem) = (.importing, nil)
        Task {
            do {
                let outcome = try await vault.keepingOpen {
                    try await vault.change { try $0.importItems(pending: pending, vault: home, keepDuplicates: keeps) }
                }
                phase = .done(outcome)
                forget()
                Haptics.success()
            } catch {
                Haptics.warning()
                phase = before
                problem = error.localizedDescription
            }
        }
    }

    // MARK: Résultat

    private func result(_ outcome: ImportOutcome) -> some View {
        VStack(spacing: 16) {
            AnimatedCheck(checked: true, size: 64).padding(.top, 6).accessibilityHidden(true)
            Text(outcome.summary).font(.title3.weight(.bold)).multilineTextAlignment(.center)
            RemarkLine(
                "Le fichier d'origine contient toujours vos mots de passe en clair. Supprimez-le, et videz la corbeille où il va.",
                symbol: "exclamationmark.triangle.fill", color: .danger
            )
            if !outcome.created.isEmpty {
                Button {
                    toasts.perform("Import défait\u{A0}: entrées à la corbeille", symbol: "arrow.uturn.backward") {
                        try await vault.trash(outcome.created)
                        phase = .choosing
                    }
                } label: {
                    Label("Défaire l'import", systemImage: "arrow.uturn.backward").wideLabel()
                }
                .buttonStyle(.bordered)
                .tint(.ember)
                .accessibilityHint("Met les entrées importées à la corbeille")
            }
        }
        .frame(maxWidth: .infinity)
        .forgeCard()
    }
}

/// Une entrée du fichier, et ce qui y a changé à la lecture.
private struct ImportRow: View {
    let line: ImportLine

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Label(line.summary.title.isEmpty ? "Sans titre" : line.summary.title, systemImage: line.summary.kind.symbol)
            if !line.summary.subtitle.isEmpty {
                AddressText(line.summary.subtitle, isValue: true).font(.footnote).foregroundStyle(Color.textSecondary)
            }
            ForEach(line.notices, id: \.self) { RemarkLine($0) }
        }
        .accessibilityElement(children: .combine)
    }
}
