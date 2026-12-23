import PhotosUI
import QuickLook
import SwiftUI
import UniformTypeIdentifiers

/// Le fichier d'un document : le voir, l'exporter, le remplacer, le vérifier.
///
/// Voir et exporter passent par une copie de travail en clair, que le cœur écrit et efface. Elle ne vit
/// que le temps de l'écran qui s'en sert.
struct DocumentCard: View {
    let item: Item
    @Environment(VaultStore.self) private var vault
    @Environment(AppSettings.self) private var settings
    @Environment(ToastCenter.self) private var toasts
    @State private var details: DocumentDetails?
    @State private var problem: String?
    @State private var working: String?
    @State private var preview: URL?
    @State private var export: ExportedCopy?
    @State private var isReplacing = false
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
            if let working {
                HStack(spacing: 10) {
                    ProgressView()
                    Text(working).foregroundStyle(Color.textSecondary)
                }
                .accessibilityElement(children: .combine)
            }
            VStack(spacing: 10) {
                if details != nil {
                    Button { look() } label: { Label("Aperçu", systemImage: "eye.fill").frame(maxWidth: .infinity) }
                        .buttonStyle(EmberButtonStyle())
                    AdaptiveRow(spacing: 10) {
                        Button { send() } label: { Label("Exporter", systemImage: "square.and.arrow.up").wideLabel() }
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
            .disabled(working != nil)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .task(id: item) { await load() }
        .previewsWorkingCopy($preview)
        .exportsWorkingCopy($export)
        .tracksPresence(presence)
        .fileImporter(isPresented: $isReplacing, allowedContentTypes: [.data]) { result in replace(result) }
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

    /// Fait `body` en disant ce qui se passe : un grand fichier prend du temps.
    private func run(_ label: String, _ body: @escaping @MainActor () async throws -> Void) {
        working = label
        Task {
            defer { working = nil }
            do {
                try await vault.keepingOpen { try await body() }
            } catch {
                toasts.show(error)
            }
        }
    }

    private func look() {
        let id = item.id
        Task {
            guard await vault.authorizePreview(settings.policy) else { return }
            run("Ouverture…") { preview = try await vault.writeCopy(for: presence) { try $0.exportDocument(id: id) } }
        }
    }

    private func send() {
        let id = item.id
        Task {
            guard await vault.authorize(.export, reason: "Exportez ce document") else { return }
            run("Préparation…") {
                export = try await vault.writeCopy(for: presence) { try $0.exportDocument(id: id) }.map(ExportedCopy.init)
            }
        }
    }

    private func verify() {
        let id = item.id
        run("Relecture du fichier…") {
            try await vault.read { try $0.verifyDocument(id: id) }
            Haptics.success()
            toasts.show("Fichier intact", symbol: "checkmark.shield.fill")
        }
    }

    private func replace(_ result: Result<URL, any Error>) {
        let id = item.id
        switch result {
        case .failure(let error):
            toasts.show(error)
        case .success(let url):
            run("Remplacement…") {
                let file = PickedFile(url: url)
                try await Task.detached { try file.download() }.value
                let outcome = try await vault.change { session in
                    try file.access { try session.replaceDocument(id: id, file: $0, fileName: file.name, mime: file.mime) }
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

    private struct Entry: Identifiable {
        enum State: Equatable { case waiting, done, failed(String) }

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
            case .failed: Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Color.failure)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(entry.name)
                switch entry.state {
                case .waiting: Text("Chiffrement…").font(.footnote).foregroundStyle(Color.textSecondary)
                case .done: Text("Chiffré dans le coffre").font(.footnote).foregroundStyle(Color.textSecondary)
                case .failed(let reason): Text(reason).font(.footnote).foregroundStyle(Color.failure)
                }
            }
        }
        .accessibilityElement(children: .combine)
    }

    /// Un fichier après l'autre ; l'échec de l'un n'arrête pas les suivants.
    private func add(_ files: [(name: String, load: @MainActor () async throws -> PickedFile)]) {
        problem = nil
        let waiting = files.map { Entry(name: $0.name) }
        entries += waiting
        let home = home
        Task {
            await vault.keepingOpen {
                for (entry, source) in zip(waiting, files) {
                    do {
                        let file = try await source.load()
                        defer { file.discard() }
                        let item = try await store(file, in: home)
                        set(entry.id) { ($0.name, $0.state, $0.item) = (file.name, .done, item) }
                    } catch {
                        set(entry.id) { $0.state = .failed(error.localizedDescription) }
                    }
                }
            }
            let hasFailed = entries.contains { if case .failed = $0.state { true } else { false } }
            if hasFailed { Haptics.warning() } else { Haptics.success() }
        }
    }

    private func store(_ file: PickedFile, in home: UUID?) async throws -> UUID {
        try await Task.detached { try file.download() }.value
        return try await vault.change { session in
            guard let vault = try home ?? session.vaults().first?.id else { throw KeyForgeError.locked }
            let document = NewDocument(vault: vault, mime: file.mime, fileName: file.name)
            return try file.access { try session.addDocument(file: $0, document: document) }
        }
    }

    private func set(_ id: UUID, _ change: (inout Entry) -> Void) {
        if let index = entries.firstIndex(where: { $0.id == id }) { change(&entries[index]) }
    }
}
