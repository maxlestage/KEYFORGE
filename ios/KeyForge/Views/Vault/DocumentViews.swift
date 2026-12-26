import PhotosUI
import QuickLook
import SwiftUI
import UniformTypeIdentifiers

/// Le fichier d'un document : le voir, l'exporter, le remplacer, le vérifier.
///
/// Voir et exporter passent par une copie de travail en clair, que le cœur écrit et efface. Elle ne vit
/// que le temps de l'écran qui s'en sert.
struct DocumentCard: View {
    private enum Work {
        case opening, exporting, replacing

        var title: String {
            switch self {
            case .opening: "Ouverture du document"
            case .exporting: "Préparation de la copie"
            case .replacing: "Remplacement du fichier"
            }
        }

        var note: String {
            switch self {
            case .opening, .exporting: "Le document est déchiffré dans une copie, effacée dès qu'elle a servi."
            case .replacing: "Le nouveau fichier est chiffré dans le coffre. L'ancien reste dans l'historique."
            }
        }

        /// Ce qui est vrai une fois arrêtée.
        func stopped(_ halt: OperationHalt) -> String {
            switch self {
            case .opening: halt.message("L'ouverture", "Aucune copie n'est restée.")
            case .exporting: halt.message("La préparation", "Aucune copie n'est restée.")
            case .replacing: halt.message("L'opération", "Le document n'a pas changé.")
            }
        }
    }

    let item: Item
    @Environment(VaultStore.self) private var vault
    @Environment(AppSettings.self) private var settings
    @Environment(ToastCenter.self) private var toasts
    @State private var details: DocumentDetails?
    @State private var problem: String?
    /// La relecture du fichier, qui ne dit pas où elle en est.
    @State private var isVerifying = false
    @State private var operation = LongOperation()
    /// Ce que fait `operation`.
    @State private var work = Work.opening
    /// La dernière opération n'est pas allée à son terme.
    @State private var halt: String?
    @State private var preview: URL?
    @State private var export: ExportedCopy?
    @State private var isReplacing = false
    @State private var isConfirmingExport = false
    @State private var isBackingUp = false
    @State private var presence = ScreenPresence()

    private var isTrashed: Bool { item.trashedAt != nil }

    private var name: String {
        if case .document(let document) = item.payload { return details?.fileName ?? document.fileName }
        return ""
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            AdaptiveRow(spacing: 14) {
                Image(systemName: DocumentSymbol.of(name))
                    .font(.largeTitle)
                    .foregroundStyle(Theme.ember)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 4) {
                    Text(name).font(.headline)
                    if let details {
                        Text("\(Int64(clamping: details.size).formatted(.byteCount(style: .file))) · ajouté le \(details.addedAt.formatted(date: .long, time: .omitted))")
                            .font(.subheadline)
                            .foregroundStyle(Color.textSecondary)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .accessibilityElement(children: .combine)
            if let problem {
                ErrorLine(message: problem)
            }
            if let halt { HaltLine(halt) }
            if isVerifying {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Relecture du fichier…").foregroundStyle(Color.textSecondary)
                }
                .accessibilityElement(children: .combine)
            }
            if operation.isLasting {
                OperationView(title: work.title, note: work.note, operation: operation, subject: .document)
            } else {
                buttons
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .task(id: item) { await load() }
        // Personne n'attend plus la copie. Un remplacement, lui, va à son terme.
        .onDisappear { if work != .replacing { operation.stop() } }
        .previewsWorkingCopy($preview)
        .exportsWorkingCopy($export)
        .tracksPresence(presence)
        .confirmationDialog("Exporter ce document\u{202F}?", isPresented: $isConfirmingExport, titleVisibility: .visible) {
            Button("Copie chiffrée…") { isBackingUp = true }
            Button("Exporter une copie en clair", role: .destructive) { send() }
        } message: {
            Text("Une copie en clair n'est plus chiffrée\u{A0}: quiconque ouvre le fichier peut le lire. La copie chiffrée est une sauvegarde de ce seul document, protégée par une phrase.")
        }
        .sheet(isPresented: $isBackingUp) { ChosenBackupView(selection: BackupSelection(items: [item.id]), isExport: true) }
        .fileImporter(isPresented: $isReplacing, allowedContentTypes: [.data]) { result in replace(result) }
    }

    private var buttons: some View {
        VStack(spacing: 10) {
            if details != nil {
                Button { look() } label: { Label("Aperçu", systemImage: "eye.fill").frame(maxWidth: .infinity) }
                    .buttonStyle(EmberButtonStyle())
                AdaptiveRow(spacing: 10) {
                    Button { isConfirmingExport = true } label: { Label("Exporter", systemImage: "square.and.arrow.up").wideLabel() }
                    Button { verify() } label: { Label("Vérifier", systemImage: "checkmark.shield").wideLabel() }
                }
            }
            if !isTrashed, details != nil || problem != nil {
                Button { isReplacing = true } label: {
                    Label("Remplacer le fichier", systemImage: "arrow.triangle.2.circlepath").wideLabel()
                }
            }
        }
        .buttonStyle(.bordered)
        .tint(.ember)
        .disabled(isVerifying || operation.isRunning)
    }

    private func load() async {
        let id = item.id
        do {
            details = try await vault.read { try $0.document(id: id) }
            problem = nil
        } catch {
            guard vault.isOpen, !Task.isCancelled else { return }
            details = nil
            problem = error.localizedDescription
        }
    }

    /// Fait `body` en disant où il en est, et de quoi l'arrêter : un grand fichier prend du temps.
    private func run(_ work: Work, _ body: @escaping @MainActor (OperationTracker) async throws -> Void) {
        guard !operation.isRunning else { return }
        (self.work, halt) = (work, nil)
        Task {
            do {
                try await operation.run { trackers in try await vault.keepingOpen { try await body(trackers[0]) } }
            } catch {
                if let stopped = OperationHalt(error) { halt = work.stopped(stopped) } else { toasts.show(error) }
            }
        }
    }

    private func look() {
        let id = item.id
        Task {
            guard await vault.authorizePreview(settings.policy) else { return }
            run(.opening) { tracker in
                preview = try await vault.writeCopy(for: presence) { try $0.exportDocument(id: id, tracker: tracker) }
            }
        }
    }

    private func send() {
        let id = item.id
        Task {
            guard await vault.authorize(.export, reason: "Exportez ce document") else { return }
            run(.exporting) { tracker in
                export = try await vault.writeCopy(for: presence) { try $0.exportDocument(id: id, tracker: tracker) }
                    .map(ExportedCopy.init)
            }
        }
    }

    private func verify() {
        let id = item.id
        (isVerifying, halt) = (true, nil)
        Task {
            defer { isVerifying = false }
            do {
                try await vault.keepingOpen { try await vault.read { try $0.verifyDocument(id: id) } }
                Haptics.success()
                toasts.show("Fichier intact", symbol: "checkmark.shield.fill")
            } catch {
                toasts.show(error)
            }
        }
    }

    private func replace(_ result: Result<URL, any Error>) {
        let id = item.id
        switch result {
        case .failure(let error):
            toasts.show(error)
        case .success(let url):
            run(.replacing) { tracker in
                let file = PickedFile(url: url)
                try await Task.detached { try file.download() }.value
                let outcome = try await vault.change { session in
                    try file.access {
                        try session.replaceDocument(id: id, file: $0, fileName: file.name, mime: file.mime, tracker: tracker)
                    }
                }
                toasts.show(outcome == .unchanged ? "C'est déjà ce fichier" : "Fichier remplacé, l'ancien est dans l'historique")
            }
        }
    }
}

/// Un symbole d'après l'extension du fichier.
enum DocumentSymbol {
    static func of(_ name: String) -> String {
        guard let type = UTType(filenameExtension: (name as NSString).pathExtension) else { return "doc.fill" }
        if type.conforms(to: .image) { return "photo.fill" }
        if type.conforms(to: .movie) { return "film.fill" }
        if type.conforms(to: .audio) { return "waveform" }
        if type.conforms(to: .pdf) || type.conforms(to: .text) { return "doc.text.fill" }
        if type.conforms(to: .archive) { return "doc.zipper" }
        return "doc.fill"
    }
}

// MARK: - Copies de travail

/// Une copie en clair, le temps de la donner à une autre app.
struct ExportedCopy: Identifiable {
    let id = UUID()
    let url: URL

    init(_ url: URL) { self.url = url }
}

extension VaultStore {
    /// L'aperçu d'iOS permet aussi de partager le fichier : l'ouvrir demande ce que demande un export, en
    /// une seule fois.
    func authorizePreview(_ policy: PrivacyPolicy) async -> Bool {
        await authorize(policy.authToExport ? .export : .reveal, reason: "Affichez ce document")
    }

    fileprivate func clearCopies() {
        Task { try? await read { try $0.clearExports() } }
    }
}

extension View {
    /// Montre une copie de travail avec l'aperçu d'iOS, puis l'efface.
    func previewsWorkingCopy(_ copy: Binding<URL?>) -> some View {
        modifier(CopyPreview(copy: copy))
    }

    /// Donne une copie de travail à la feuille de partage d'iOS, puis l'efface.
    func exportsWorkingCopy(_ copy: Binding<ExportedCopy?>) -> some View {
        modifier(CopyExport(copy: copy))
    }
}

private struct CopyPreview: ViewModifier {
    @Binding var copy: URL?
    @Environment(VaultStore.self) private var vault

    func body(content: Content) -> some View {
        content
            .quickLookPreview($copy)
            .onChange(of: copy) { old, new in
                if old != nil, new == nil { vault.clearCopies() }
            }
            // Le coffre fermé, le cœur a déjà effacé la copie : l'aperçu ne doit pas lui survivre.
            .onChange(of: vault.phase) { _, phase in
                if phase != .open { copy = nil }
            }
    }
}

private struct CopyExport: ViewModifier {
    @Binding var copy: ExportedCopy?
    @Environment(VaultStore.self) private var vault

    func body(content: Content) -> some View {
        content
            .sheet(item: $copy, onDismiss: { vault.clearCopies() }) { copy in
                ShareSheet(file: copy.url) { _ in self.copy = nil }
                    .presentationDetents([.medium, .large])
                    .ignoresSafeArea()
            }
            .onChange(of: vault.phase) { _, phase in
                if phase != .open { copy = nil }
            }
    }
}

/// Partage un fichier autant de fois qu'il le faut. `ShareLink` proposerait aussi de le copier : un contenu
/// en clair resterait dans le presse-papiers, sans délai, sur tous les appareils.
struct ShareFileButton: View {
    let file: URL
    /// Appelée quand le fichier est vraiment parti quelque part, et non quand la feuille se ferme.
    var onShared: @MainActor () -> Void = {}
    @State private var isSharing = false

    var body: some View {
        Button { isSharing = true } label: {
            Label("Enregistrer ou partager", systemImage: "square.and.arrow.up").frame(maxWidth: .infinity)
        }
        .buttonStyle(EmberButtonStyle())
        .sheet(isPresented: $isSharing) {
            ShareSheet(file: file) { isShared in
                isSharing = false
                if isShared { onShared() }
            }
                .presentationDetents([.medium, .large])
                .ignoresSafeArea()
        }
    }
}

/// La feuille de partage d'iOS, qui dit quand elle a fini : la copie en clair s'efface alors.
private struct ShareSheet: UIViewControllerRepresentable {
    let file: URL
    /// Reçoit vrai si le fichier a été donné à une autre app.
    let onDone: @MainActor (Bool) -> Void

    func makeUIViewController(context: Context) -> UIActivityViewController {
        let sheet = UIActivityViewController(activityItems: [file], applicationActivities: nil)
        // Le presse-papiers garderait un contenu en clair, ou l'adresse d'un fichier déjà effacé.
        sheet.excludedActivityTypes = [.copyToPasteboard]
        sheet.completionWithItemsHandler = { _, isShared, _, _ in onDone(isShared) }
        return sheet
    }

    func updateUIViewController(_ sheet: UIActivityViewController, context: Context) {}
}

// MARK: - Ajouter

/// Ajouter des documents depuis Fichiers ou Photos. Chacun est chiffré dès qu'il est choisi.
struct AddDocumentsView: View {
    @Environment(VaultStore.self) private var vault
    @Environment(\.dismiss) private var dismiss
    @State private var home: UUID?
    @State private var entries: [Entry] = []
    @State private var isPickingFiles = false
    @State private var photos: [PhotosPickerItem] = []
    @State private var problem: String?
    @State private var operation = LongOperation()
    /// Le fichier en cours.
    @State private var current: UUID?
    /// L'utilisateur a arrêté l'ajout : les fichiers suivants n'entrent pas non plus.
    @State private var isStopped = false

    private struct Entry: Identifiable {
        enum State: Equatable { case waiting, done, stopped, failed(String) }

        let id = UUID()
        var name: String
        var state = State.waiting
        /// Son entrée, une fois chiffré.
        var item: UUID?
    }

    /// Reçoit les entrées créées, à la fermeture.
    private let onDone: ([UUID]) -> Void

    init(home: UUID? = nil, onDone: @escaping ([UUID]) -> Void = { _ in }) {
        self.onDone = onDone
        _home = State(initialValue: home)
    }

    private var isWorking: Bool { entries.contains { $0.state == .waiting } }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Button { isPickingFiles = true } label: {
                        Label("Choisir dans Fichiers", systemImage: "folder.fill").frame(minHeight: 32)
                    }
                    PhotosPicker(
                        selection: $photos, matching: .any(of: [.images, .videos]), preferredItemEncoding: .current
                    ) {
                        Label("Choisir dans Photos", systemImage: "photo.on.rectangle.angled").frame(minHeight: 32)
                    }
                    if vault.vaults.count > 1 {
                        Picker(selection: $home) {
                            ForEach(vault.vaults) { Text($0.details.name).tag(Optional($0.id)) }
                        } label: {
                            Label("Coffre", systemImage: "lock.shield.fill")
                        }
                    }
                } footer: {
                    Text("KeyForge en garde une copie chiffrée. L'original reste où il est\u{A0}: effacez-le si vous ne voulez plus qu'il soit lisible. Un document ne se synchronise pas\u{A0}: seule une sauvegarde l'emporte ailleurs.").formNote()
                }
                .disabled(isWorking)
                if let problem {
                    Section { ErrorLine(message: problem) }
                }
                // Un seul petit fichier se range sans que rien n'apparaisse pour disparaître aussitôt.
                if let index = entries.firstIndex(where: { $0.id == current }), entries.count > 1 || operation.isLasting {
                    Section {
                        OperationView(
                            title: "Ajout de «\u{A0}\(entries[index].name)\u{A0}»",
                            note: "Le fichier est chiffré dans le coffre. Annuler garde ceux qui y sont déjà, et rien de celui-ci.",
                            operation: operation, subject: .document,
                            detail: entries.count > 1 ? "Fichier \(index + 1) sur \(entries.count)" : nil, stop: stop
                        )
                    }
                }
                if !entries.isEmpty {
                    Section {
                        ForEach(entries) { row($0) }
                    } header: {
                        Text("Documents").formNote()
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Color.ink)
            .navigationTitle("Ajouter un document")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(entries.isEmpty ? "Fermer" : "Terminé") {
                        onDone(entries.compactMap(\.item))
                        dismiss()
                    }
                    .bold()
                    .disabled(isWorking)
                }
            }
        }
        .presentationDragIndicator(.visible)
        .interactiveDismissDisabled(isWorking)
        .onAppear { home = home ?? vault.vaults.first?.id }
        // Ouverte depuis l'accueil, cette feuille n'est pas dans le coffre : elle se ferme avec lui.
        .onChange(of: vault.showsContent) { _, isShown in if !isShown { dismiss() } }
        .fileImporter(isPresented: $isPickingFiles, allowedContentTypes: [.data], allowsMultipleSelection: true) { result in
            switch result {
            case .success(let urls): add(urls.map { url in (url.lastPathComponent, { PickedFile(url: url) }) })
            case .failure(let error): problem = error.localizedDescription
            }
        }
        .onChange(of: photos) { _, picked in
            guard !picked.isEmpty else { return }
            photos = []
            add(picked.enumerated().map { index, item in
                ("Photo \(index + 1)", {
                    guard let photo = try await item.loadTransferable(type: PickedPhoto.self) else {
                        throw CocoaError(.fileReadUnknown)
                    }
                    return photo.file
                })
            })
        }
    }

    private func row(_ entry: Entry) -> some View {
        HStack(spacing: 12) {
            switch entry.state {
            case .waiting: ProgressView()
            case .done: Image(systemName: "checkmark.circle.fill").foregroundStyle(Color.success)
            case .stopped: Image(systemName: "stop.circle.fill").foregroundStyle(Color.gold)
            case .failed: Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Color.failure)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(entry.name)
                switch entry.state {
                case .waiting: Text(entry.id == current ? "Chiffrement…" : "En attente").font(.footnote).foregroundStyle(Color.textSecondary)
                case .done: Text("Chiffré dans le coffre").font(.footnote).foregroundStyle(Color.textSecondary)
                case .stopped: Text("Arrêté\u{A0}: il n'est pas dans le coffre").font(.footnote).foregroundStyle(Color.textSecondary)
                case .failed(let reason): Text(reason).font(.footnote).foregroundStyle(Color.failure)
                }
            }
        }
        .accessibilityElement(children: .combine)
    }

    /// Un fichier après l'autre ; l'échec de l'un n'arrête pas les suivants.
    private func add(_ files: [(name: String, load: @MainActor () async throws -> PickedFile)]) {
        (problem, isStopped) = (nil, false)
        let waiting = files.map { Entry(name: $0.name) }
        entries += waiting
        let home = home
        Task {
            await vault.keepingOpen {
                for (entry, source) in zip(waiting, files) {
                    guard !isStopped else {
                        set(entry.id) { $0.state = .stopped }
                        continue
                    }
                    current = entry.id
                    do {
                        // Attendre une photo ou iCloud Drive fait partie de l'opération : elle s'arrête aussi.
                        let (name, item) = try await operation.run { trackers in
                            let file = try await source.load()
                            defer { file.discard() }
                            return (file.name, try await store(file, in: home, trackers[0]))
                        }
                        set(entry.id) { ($0.name, $0.state, $0.item) = (name, .done, item) }
                    } catch {
                        let isHalted = OperationHalt(error) != nil
                        set(entry.id) { $0.state = isHalted ? .stopped : .failed(error.localizedDescription) }
                    }
                }
                current = nil
            }
            let hasFailed = entries.contains { if case .failed = $0.state { true } else { false } }
            if hasFailed || isStopped { Haptics.warning() } else { Haptics.success() }
            let ids = Set(waiting.map(\.id)), done = entries.count { ids.contains($0.id) && $0.state == .done }
            VoiceOver.say(
                counted(done, "document ajouté", "documents ajoutés") + (done < ids.count ? " sur \(ids.count)" : "")
            )
        }
    }

    private func stop() {
        isStopped = true
        operation.stop()
    }

    private func store(_ file: PickedFile, in home: UUID?, _ tracker: OperationTracker) async throws -> UUID {
        try await Task.detached { try file.download() }.value
        return try await vault.change { session in
            guard let vault = try home ?? session.vaults().first?.id else { throw KeyForgeError.locked }
            let document = NewDocument(vault: vault, mime: file.mime, fileName: file.name)
            return try file.access { try session.addDocument(file: $0, document: document, tracker: tracker) }
        }
    }

    private func set(_ id: UUID, _ change: (inout Entry) -> Void) {
        if let index = entries.firstIndex(where: { $0.id == id }) { change(&entries[index]) }
    }
}
