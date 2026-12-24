import SwiftUI
import Vision
import VisionKit

// Les codes de validation (2FA) dans l'app : le code du moment sur la fiche d'une
// entrée, le scanner de QR code, et l'accueil d'un lien `otpauth://` ouvert par iOS.

/// Le code du moment et le temps qu'il lui reste, ou le suivant d'un générateur à compteur.
struct OneTimeCodeCard: View {
    enum Source: Equatable {
        /// Une entrée du coffre.
        case item(UUID)
        /// Celui d'une version passée de cette entrée.
        case past(UUID, SecretString)
        /// Un lien ou une clé secrète, pas encore rangé.
        case link(SecretString)
    }

    private enum Reading: Equatable {
        case code(SecretString, until: Date, period: TimeInterval)
        /// À compteur : un code se demande, et ne se redemande pas.
        case onDemand
        case failed(String)
    }

    private struct Trigger: Equatable {
        var source: Source
        var revision: Int
        var isOpen: Bool
        var isShown: Bool
    }

    let source: Source
    /// Dans une liste, dont la ligne dit déjà de quoi il s'agit.
    var isCompact = false
    /// L'écran a déjà demandé l'authentification pour tous ses codes.
    var isRevealed = false
    @Environment(VaultStore.self) private var vault
    @Environment(AppSettings.self) private var settings
    @Environment(ToastCenter.self) private var toasts
    @State private var reading: Reading?
    /// Quand le code a été montré, si la politique veut une authentification d'abord.
    @State private var revealedAt: Date?
    /// Le dernier code à compteur rendu.
    @State private var drawn: SecretString?

    private var isPast: Bool {
        if case .past = source { true } else { false }
    }

    /// Un code pas encore rangé vient d'être saisi : il n'y a rien à protéger.
    private var isShown: Bool {
        if case .link = source { return true }
        return isRevealed || revealedAt != nil || !settings.policy.authToReveal
    }

    var body: some View {
        HStack(spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
                if !isCompact {
                    // Pas un `Label` : dans une liste, l'icône y réserve une large colonne.
                    HStack(spacing: 6) {
                        Image(systemName: "clock.badge.checkmark.fill").accessibilityHidden(true)
                        Text("Code de validation")
                    }
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Color.textSecondary)
                }
                content
            }
            Spacer(minLength: 0)
            if case .code(let code, let end, let period) = reading {
                countdown(to: end, period: period)
                copyButton(code)
            } else if let drawn {
                copyButton(drawn)
            }
        }
        .task(id: Trigger(source: source, revision: vault.revision, isOpen: vault.isOpen, isShown: isShown)) {
            guard isShown else { return (reading, drawn) = (nil, nil) }
            await follow()
        }
        .task(id: revealedAt) {
            guard revealedAt != nil else { return }
            try? await Task.sleep(for: .seconds(settings.policy.revealTimeout))
            if !Task.isCancelled { revealedAt = nil }
        }
    }

    @ViewBuilder
    private var content: some View {
        switch reading {
        case .code(let code, _, _):
            digits(code)
        case .onDemand:
            if let drawn { digits(drawn) }
            if case .item(let id) = source {
                Button { draw(id) } label: { Text("Code suivant").barLabel() }
                    .buttonStyle(.bordered)
                    .tint(.ember)
            } else {
                Text(isPast ? "Code à compteur\u{A0}: revenez à cette version pour en obtenir un." : "Code à compteur\u{A0}: enregistrez-le pour en obtenir un.")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
            }
        case .failed(let message):
            Text(message).font(.footnote).foregroundStyle(Color.warning)
        case nil:
            digits("••••••").accessibilityHidden(true)
            if !isShown, !isCompact {
                Button(action: reveal) { Text("Afficher le code").barLabel() }.buttonStyle(.bordered).tint(.ember)
            }
        }
    }

    private func reveal() {
        Task {
            if await vault.authorize(.reveal, reason: "Affichez ce code") { revealedAt = Date() }
        }
    }

    private func digits(_ code: SecretString) -> some View {
        Text(groupedCode(code: code).value)
            .font(.system(isCompact ? .title2 : .title, design: .monospaced).weight(.bold))
            .foregroundStyle(Color.textPrimary)
            .lineLimit(1)
            .minimumScaleFactor(0.5)
            .contentTransition(.numericText())
    }

    private func countdown(to end: Date, period: TimeInterval) -> some View {
        TimelineView(.periodic(from: .now, by: 1)) { timeline in
            let remaining = max(0, Int(end.timeIntervalSince(timeline.date).rounded(.up)))
            ZStack {
                Circle().stroke(Color.line, lineWidth: 4)
                Circle()
                    .trim(from: 0, to: CGFloat(remaining) / CGFloat(max(period, 1)))
                    .stroke(remaining <= 5 ? Color.danger : Color.gold, style: StrokeStyle(lineWidth: 4, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                Text("\(remaining)")
                    .font(.caption.monospacedDigit().weight(.bold))
                    .lineLimit(1)
                    .minimumScaleFactor(0.4)
                    .padding(6)
            }
            .frame(width: 38, height: 38)
            .accessibilityElement()
            .accessibilityLabel("Encore \(counted(remaining, "seconde", "secondes"))")
        }
    }

    private func copyButton(_ code: SecretString) -> some View {
        Button {
            Task { await copy(code) }
        } label: {
            Image(systemName: "doc.on.doc").foregroundStyle(Color.gold).tapTarget()
        }
        .buttonStyle(.borderless)
        .accessibilityLabel("Copier le code de validation")
    }

    private func copy(_ shown: SecretString) async {
        var code = shown, owner: UUID?
        switch source {
        case .item(let id), .past(let id, _):
            guard await vault.authorize(.copy, reason: "Copiez ce code") else { return }
            // Le temps de s'authentifier, le suivant a pu prendre sa place.
            if case .code(let now, _, _) = reading { code = now }
            owner = id
        case .link: break
        }
        Clipboard.copy(code, policy: settings.policy)
        Haptics.success()
        toasts.show("Code copié", symbol: "doc.on.doc.fill")
        if let owner { await vault.noteSecretAccess(owner) }
    }

    /// Demande le code, puis le suivant à chaque échéance.
    private func follow() async {
        while !Task.isCancelled {
            do {
                switch try await current() {
                case .timed(let code, let seconds, let period):
                    let end = Date().addingTimeInterval(TimeInterval(seconds))
                    withAnimation(.snappy) { reading = .code(code, until: end, period: TimeInterval(period)) }
                    try await Task.sleep(for: .seconds(TimeInterval(max(seconds, 1)) + 0.05))
                case .onDemand:
                    return reading = .onDemand
                }
            } catch is CancellationError {
                return
            } catch {
                // Le coffre s'est fermé : la carte se relit quand il se rouvre.
                if !isLocked(error) { reading = .failed(error.localizedDescription) }
                return
            }
        }
    }

    private func current() async throws -> ValidationCode {
        switch source {
        case .item(let id): try await vault.code(id)
        case .past(_, let text), .link(let text): try otpCode(text: text)
        }
    }

    private func isLocked(_ error: any Error) -> Bool {
        (error as? KeyForgeError)?.code == .locked
    }

    private func draw(_ id: UUID) {
        Task {
            guard await vault.authorize(.reveal, reason: "Obtenez le code suivant") else { return }
            do {
                let code = try await vault.nextCode(id)
                Haptics.success()
                withAnimation(.snappy) { drawn = code }
            } catch {
                toasts.show(error)
            }
        }
    }
}

// MARK: - Scanner

/// L'appareil photo, à la recherche d'un QR code.
struct QRScannerView: UIViewControllerRepresentable {
    let onCode: (String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(onCode: onCode) }

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])],
            qualityLevel: .balanced,
            recognizesMultipleItems: false,
            isHighFrameRateTrackingEnabled: false,
            isHighlightingEnabled: true
        )
        scanner.delegate = context.coordinator
        return scanner
    }

    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
        if !scanner.isScanning { try? scanner.startScanning() }
    }

    static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Coordinator) {
        scanner.stopScanning()
    }

    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        private let onCode: (String) -> Void
        private var done = false

        init(onCode: @escaping (String) -> Void) { self.onCode = onCode }

        func dataScanner(
            _ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem], allItems: [RecognizedItem]
        ) {
            for item in addedItems {
                guard !done, case .barcode(let barcode) = item, let text = barcode.payloadStringValue else { continue }
                done = true
                onCode(text)
            }
        }
    }
}

/// La feuille du scanner : le premier QR code lu est rendu, puis elle se ferme.
struct QRScannerSheet: View {
    var hint = "Visez le QR code affiché par le site. Si l'image reste noire, autorisez l'appareil photo dans Réglages → Apps → KeyForge."
    var unavailable = "Cet appareil ne peut pas scanner de QR code\u{A0}: collez la clé secrète affichée par le site."
    let onCode: (String) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                if DataScannerViewController.isSupported {
                    QRScannerView { text in
                        Haptics.success()
                        onCode(text)
                        dismiss()
                    }
                    .ignoresSafeArea(edges: .bottom)
                    .overlay(alignment: .bottom) {
                        Text(hint)
                            .font(.footnote)
                            .foregroundStyle(Color.textPrimary)
                            .multilineTextAlignment(.center)
                            .padding(14)
                            // Presque opaque : l'image de l'appareil photo peut être noire ou blanche.
                            .background(Color.surface.opacity(0.92), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                            .padding(20)
                    }
                } else {
                    ContentUnavailableView {
                        Label("Scanner indisponible", systemImage: "qrcode.viewfinder")
                    } description: {
                        Text(unavailable).formNote()
                    }
                }
            }
            .background(Color.ink)
            .navigationTitle("Scanner le QR code")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Annuler") { dismiss() }
                }
            }
        }
    }
}

// MARK: - Lien otpauth://

/// Un code de validation reçu par un lien ou un QR code `otpauth://` ouvert par iOS.
struct IncomingOneTimeCode: Identifiable {
    let id = UUID()
    let details: OtpDetails
}

/// Où ranger le code reçu : dans une entrée du coffre, ou dans une nouvelle.
struct OneTimeCodeSetupView: View {
    let details: OtpDetails
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        NavigationStack {
            VaultGate(opensAtOnce: true) {
                OneTimeCodePicker(details: details) { dismiss() }
            }
            .background(Color.ink)
            .navigationTitle(typeSize > .xLarge ? "Nouveau code" : "Nouveau code de validation")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Annuler") { dismiss() }
                }
            }
        }
        .presentationDragIndicator(.visible)
        .showsToasts()
    }
}

private struct OneTimeCodePicker: View {
    let details: OtpDetails
    let onDone: () -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(AppNavigation.self) private var navigation
    @Environment(ToastCenter.self) private var toasts
    @State private var creating: NewLogin?
    @State private var replacing: ItemSummary?
    @State private var search = ""
    @State private var candidates: [ItemSummary] = []
    @State private var problem: String?

    private struct Query: Equatable {
        var text: String
        var revision: Int
        var isOpen: Bool
    }

    var body: some View {
        List {
            Section {
                VStack(alignment: .leading, spacing: 10) {
                    Text(details.issuer.isEmpty ? "Code de validation" : details.issuer)
                        .font(.headline)
                    if !details.account.isEmpty {
                        Text(details.account).font(.subheadline).foregroundStyle(Color.textSecondary)
                    }
                    OneTimeCodeCard(source: .link(details.uri))
                }
                .padding(.vertical, 4)
            } footer: {
                Text("Si le site demande un code pour terminer, copiez celui-ci.").formNote()
            }
            .listRowBackground(Color.surface)

            Section {
                Button {
                    creating = NewLogin(draft: LoginDraft(
                        title: details.issuer, username: details.account, otp: details.uri
                    ))
                } label: {
                    Label("Nouvelle entrée", systemImage: "plus.circle.fill")
                }
                if let problem {
                    ErrorLine(message: problem)
                }
            }
            .listRowBackground(Color.surface)

            if !candidates.isEmpty {
                Section {
                    ForEach(candidates) { item in
                        Button {
                            if item.hasOtp { replacing = item } else { attach(to: item.id) }
                        } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(item.title).foregroundStyle(Color.textPrimary)
                                Text(item.hasOtp ? "A déjà un code\u{A0}: il sera remplacé" : item.subtitle.isEmpty ? item.site ?? "" : item.subtitle)
                                    .font(.caption)
                                    .foregroundStyle(item.hasOtp ? Color.gold : Color.textSecondary)
                            }
                        }
                    }
                } header: {
                    Text("Ajouter à une entrée du coffre").formNote()
                }
                .listRowBackground(Color.surface)
            }
        }
        .scrollContentBackground(.hidden)
        .searchable(text: $search, prompt: "Rechercher dans le coffre")
        .task(id: Query(text: search, revision: vault.revision, isOpen: vault.isOpen)) { await load() }
        .confirmationDialog(
            "Remplacer le code\u{202F}?", isPresented: Binding(get: { replacing != nil }, set: { if !$0 { replacing = nil } }),
            titleVisibility: .visible, presenting: replacing
        ) { item in
            Button("Remplacer le code de «\u{A0}\(item.title)\u{A0}»", role: .destructive) { attach(to: item.id) }
        } message: { _ in
            Text("L'ancien restera dans l'historique de l'entrée.")
        }
        .sheet(item: $creating) { new in
            LoginEditView(new: new.draft) { finish($0) }
        }
    }

    /// Les entrées qui évoquent l'émetteur d'abord, puis les autres.
    private func load() async {
        guard vault.isOpen else { return }
        let logins = ItemFilter(state: .active, kinds: [.login])
        let issuer = details.issuer.trimmingCharacters(in: .whitespaces)
        let text = search.trimmingCharacters(in: .whitespaces)
        guard let all = try? await vault.items(ItemQuery(filter: logins, sort: text.isEmpty ? .title : .relevance, text: text))
        else { return }
        var close: [ItemSummary] = []
        if !issuer.isEmpty, text.isEmpty {
            close = (try? await vault.items(ItemQuery(filter: logins, sort: .relevance, text: issuer))) ?? []
        }
        guard !Task.isCancelled else { return }
        let first = Set(close.map(\.id))
        candidates = close + all.filter { !first.contains($0.id) }
    }

    private func attach(to id: UUID) {
        let uri = details.uri
        Task {
            do {
                try await vault.change { session in
                    var item = try session.item(id: id)
                    guard case .login(var login) = item.payload else { throw ItemEditError.kindChanged }
                    login.otp = uri
                    item.payload = .login(login)
                    _ = try session.saveItem(item: item)
                }
                finish([id])
            } catch {
                Haptics.warning()
                problem = error.localizedDescription
            }
        }
    }

    private func finish(_ ids: [UUID]) {
        Haptics.success()
        toasts.show("Code de validation rangé dans le coffre", symbol: "clock.badge.checkmark.fill")
        if vault.isOpen { navigation.showAdded(ids) }
        onDone()
    }
}
