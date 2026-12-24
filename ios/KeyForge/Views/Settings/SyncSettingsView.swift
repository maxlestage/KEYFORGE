import SwiftUI

/// La synchronisation iCloud : une page des réglages, que l'accueil ouvre aussi.
struct SyncSettingsView: View {
    var body: some View {
        Form { SyncSection() }.settingsPage("iCloud")
    }
}

/// La synchronisation : ce qui part, ce qui reste, où elle en est, et l'ancienne copie de KeyForge 1.
private struct SyncSection: View {
    private enum Question: Identifiable {
        case enable, disable, eraseOldCopy
        /// L'ancienne copie n'a pas pu être relue : pourquoi.
        case eraseUnread(String)
        /// La copie d'iCloud ne se lit pas entièrement ici : pourquoi.
        case disableUnread(String, erasingOldCopy: Bool)

        var id: String {
            switch self {
            case .enable: "enable"
            case .disable: "disable"
            case .eraseOldCopy: "erase"
            case .eraseUnread: "unread"
            case .disableUnread: "disable-unread"
            }
        }

        var isAboutOldCopy: Bool {
            switch self {
            case .enable, .disable, .disableUnread: false
            case .eraseOldCopy, .eraseUnread: true
            }
        }

        var title: String {
            switch self {
            case .enable: "Synchroniser avec iCloud\u{202F}?"
            case .disable: "Couper la synchronisation\u{202F}?"
            case .eraseOldCopy: "Effacer l'ancienne copie\u{202F}?"
            case .eraseUnread: "L'ancienne copie ne se lit pas"
            case .disableUnread: "Tout n'a pas pu être reçu"
            }
        }

        var message: String {
            switch self {
            case .enable:
                "Partent\u{A0}: coffres, entrées (clés SSH et certificats compris), codes, passkeys, corbeille, projets et réglages partagés, sur tous les appareils de votre compte Apple.\n\nRestent ici\u{A0}: fichiers joints, identités avec leurs clés privées, contacts, historique, journal et sauvegardes."
            case .disable:
                "Ce qu'iCloud contient est d'abord reçu ici, puis effacé pour tous les appareils de votre compte. Chacun garde son coffre entier, et les changements ne circulent plus."
            case .eraseOldCopy:
                "À faire quand tous vos appareils ont la nouvelle version de KeyForge\u{A0}: un appareil resté sur l'ancienne ne se synchronisera plus. Ce qu'elle contient est d'abord réuni avec ce coffre."
            case .eraseUnread(let reason):
                "\(reason)\n\nL'effacer sans la relire perd ce qu'elle seule contient."
            case .disableUnread(let reason, _):
                "\(reason)\n\nCouper quand même efface d'iCloud ce qui n'a pas été reçu ici. Vos autres appareils gardent leur coffre."
            }
        }
    }

    @Environment(VaultStore.self) private var vault
    @Environment(ToastCenter.self) private var toasts
    @State private var question: Question?
    @State private var isWorking = false

    private var sync: SyncStatus { vault.status?.sync ?? SyncStatus() }

    var body: some View {
        Section {
            asking(toggle, aboutOldCopy: false)
            if sync.mode == .on, !vault.isMissing {
                Button {
                    work("Coffre à jour", "checkmark.icloud.fill") {
                        guard await vault.unlock() else { throw KeyForgeError.locked }
                        await vault.syncNow()
                    }
                } label: {
                    Label("Synchroniser maintenant", systemImage: "arrow.triangle.2.circlepath")
                }
            }
            if let problem = sync.problem {
                RemarkLine(problem, symbol: "exclamationmark.icloud.fill", color: .warning)
            }
            if !sync.ignored.isEmpty {
                DisclosureGroup {
                    ForEach(reasons, id: \.label) { reason in
                        LabeledContent(reason.label) { Text("\(reason.count)").formNote() }.font(.footnote)
                    }
                } label: {
                    RemarkLine(
                        "\(counted(sync.ignored.count, "élément laissé", "éléments laissés")) de côté, sans être effacés",
                        symbol: "exclamationmark.triangle.fill", color: .warning
                    )
                }
            }
            if sync.hasOldCopy {
                RemarkLine(
                    "La copie que KeyForge 1 partageait est encore dans iCloud. Elle sert aux appareils pas encore à jour.",
                    symbol: "clock.arrow.circlepath", color: .gold
                )
                if let problem = sync.oldCopyProblem {
                    RemarkLine(problem, symbol: "exclamationmark.triangle.fill", color: .warning)
                }
                asking(eraseButton, aboutOldCopy: true)
            }
        } header: {
            Text("Synchronisation").formNote()
        } footer: {
            Text("Comme l'app Mots de passe d'Apple, le coffre passe par votre trousseau iCloud, chiffré de bout en bout, et chaque élément y est scellé par KeyForge. Activée ici, la synchronisation l'est sur tous vos appareils connectés au même compte, avec «\u{A0}Mots de passe et trousseau\u{A0}» activé dans iCloud. Les clés de ce coffre restent sur l'appareil. Votre identité Brocolis et vos fichiers joints ne partent pas.").formNote()
        }
        .disabled(isWorking)
        .listRowBackground(Color.surface)
    }

    /// La question se pose depuis la ligne qui l'a fait naître : posée sur la section, elle le serait
    /// depuis chacune de ses lignes.
    private func asking(_ row: some View, aboutOldCopy: Bool) -> some View {
        row.alert(
            question?.title ?? "",
            isPresented: Binding(
                get: { question?.isAboutOldCopy == aboutOldCopy }, set: { if !$0 { question = nil } }
            ),
            presenting: question
        ) { question in
            answers(question)
            Button("Annuler", role: .cancel) {}
        } message: { question in
            Text(question.message)
        }
    }

    private var toggle: some View {
        Toggle(isOn: Binding(get: { sync.mode != .off }, set: { question = $0 ? .enable : .disable })) {
            Label {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Synchroniser avec iCloud")
                    Text(sync.isIncomplete ? sync.title : sync.detail).font(.caption).foregroundStyle(Color.textSecondary)
                }
            } icon: {
                Image(systemName: sync.mode == .off ? "icloud.slash" : "icloud.fill")
            }
        }
    }

    private var eraseButton: some View {
        Button(role: .destructive) { question = .eraseOldCopy } label: {
            Label("Effacer l'ancienne copie d'iCloud", systemImage: "trash").foregroundStyle(Color.danger)
        }
    }

    private var reasons: [(label: String, count: Int)] {
        Dictionary(grouping: sync.ignored, by: \.reason.label)
            .map { (label: $0.key, count: $0.value.count) }
            .sorted { $0.label < $1.label }
    }

    @ViewBuilder
    private func answers(_ question: Question) -> some View {
        switch question {
        case .enable:
            Button("Synchroniser") {
                work("Synchronisation activée", "icloud.fill") { try await vault.setSync(true) }
            }
        case .disable:
            Button("Couper", role: .destructive) {
                disable(erasingOldCopy: false)
            }
            if sync.hasOldCopy {
                Button("Couper et effacer aussi la copie de KeyForge 1", role: .destructive) {
                    disable(erasingOldCopy: true)
                }
            }
        case .disableUnread(_, let erasingOldCopy):
            Button("Couper quand même", role: .destructive) {
                work("Synchronisation coupée", "icloud.slash") {
                    try await vault.setSync(false, erasingOldCopy: erasingOldCopy, evenUnread: true)
                }
            }
        case .eraseOldCopy:
            Button("Effacer", role: .destructive) { eraseOldCopy() }
        case .eraseUnread:
            Button("Effacer sans la relire", role: .destructive) {
                work("Ancienne copie effacée", "trash.fill") { try await vault.eraseKeyForge1CloudCopy(evenUnread: true) }
            }
        }
    }

    private func disable(erasingOldCopy: Bool) {
        isWorking = true
        Task {
            defer { isWorking = false }
            do {
                try await vault.setSync(false, erasingOldCopy: erasingOldCopy)
                toasts.show("Synchronisation coupée", symbol: "icloud.slash")
            } catch CloudSyncError.unread(let reason) {
                question = .disableUnread(reason, erasingOldCopy: erasingOldCopy)
            } catch {
                toasts.show(error)
            }
        }
    }

    private func eraseOldCopy() {
        isWorking = true
        Task {
            defer { isWorking = false }
            do {
                try await vault.eraseKeyForge1CloudCopy()
                toasts.show("Ancienne copie effacée", symbol: "trash.fill")
            } catch let error as StartupError {
                question = .eraseUnread(error.message)
            } catch {
                toasts.show(error)
            }
        }
    }

    private func work(_ done: String, _ symbol: String, _ body: @escaping @MainActor () async throws -> Void) {
        isWorking = true
        Task {
            defer { isWorking = false }
            do {
                try await body()
                // La raison d'une fusion manquée reste affichée dans la section.
                guard vault.status?.sync.problem == nil else { return Haptics.warning() }
                Haptics.success()
                toasts.show(done, symbol: symbol)
            } catch {
                toasts.show(error)
            }
        }
    }
}
