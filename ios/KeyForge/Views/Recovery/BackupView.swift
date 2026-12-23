import SwiftUI
import UniformTypeIdentifiers

/// La sauvegarde chiffrée du coffre : la faire (une phrase, un fichier `.keyforge` à garder où l'on veut),
/// ou la restaurer, avec un aperçu avant d'écrire. Les sauvegardes texte de KeyForge 1 se restaurent aussi.
struct BackupView: View {
    enum Mode: String, Identifiable {
        case exporting, importing
        var id: String { rawValue }
    }

    let mode: Mode
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            VaultGate(opensAtOnce: true, isRestoreScreen: mode == .importing) {
                ScrollView {
                    Group {
                        switch mode {
                        case .exporting: CreateBackupPane()
                        case .importing: RestorePane()
                        }
                    }
                    .padding(20)
                    .forgeColumn()
                }
                .scrollDismissesKeyboard(.interactively)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ForgeBackground(intensity: 0.5))
            .navigationTitle(mode == .exporting ? "Sauvegarder" : "Restaurer")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Fermer") { dismiss() }
                }
            }
        }
        .presentationDragIndicator(.visible)
        .showsToasts()
    }
}

// MARK: - Restaurer

private struct RestorePane: View {
    private enum Phase: Equatable {
        case form
        case opening
        case preview
        case restoring
        case done(RestoreReport)
    }

    @Environment(VaultStore.self) private var vault
    @State private var phase = Phase.form
    /// La copie de travail du fichier choisi ou du texte collé.
    @State private var file: URL?
    @State private var fileName = ""
    @State private var info: BackupInfo?
    @State private var phrase: SecretString = ""
    @State private var reveals = false
    @State private var isPicking = false
    @State private var problem: String?
    /// La phrase demande plus de calcul que conseillé : l'utilisateur peut l'accepter.
    @State private var isHeavy = false
    /// La sauvegarde ouverte ; le coffre la ferme en se fermant.
    @State private var backup: OpenedBackup?
    @State private var strategy = RestoreStrategy.merge
    @State private var changes: RestoreChanges?
    @State private var isConfirming = false
    @State private var presence = ScreenPresence()

    var body: some View {
        Group {
            switch phase {
            case .form:
                form.transition(.opacity)
            case .opening:
                WorkingView(title: "Ouverture de la sauvegarde", message: "Elle est lue et vérifiée en entier.")
                    .forgeCard()
                    .transition(.opacity)
            case .preview:
                if let backup { preview(backup).transition(.opacity) }
            case .restoring:
                WorkingView(title: "Restauration en cours", message: "Tout, ou rien\u{A0}: gardez KeyForge ouvert.")
                    .forgeCard()
                    .transition(.opacity)
            case .done(let report):
                result(report).transition(.scale(scale: 0.9).combined(with: .opacity))
            }
        }
        .animation(.spring(response: 0.5, dampingFraction: 0.82), value: phase)
        .fileImporter(isPresented: $isPicking, allowedContentTypes: [.data, .text]) { result in
            switch result {
            case .success(let url): take(url.lastPathComponent) { try WorkFolder.copy(url) }
            case .failure(let error): problem = error.localizedDescription
            }
        }
        .onChange(of: vault.isOpen) { _, isOpen in
            // Le coffre s'est fermé, la sauvegarde avec lui : la rouvrir.
            if !isOpen, phase == .preview {
                (backup, changes, phase) = (nil, nil, .form)
                problem = "La sauvegarde s'est refermée avec le coffre. Rouvrez-la."
            }
        }
        .tracksPresence(presence)
        .onDisappear {
            backup?.close()
            WorkFolder.remove(file)
        }
    }

    // MARK: Choisir et ouvrir

    private var form: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("La sauvegarde", systemImage: "doc.text.fill")
                .font(.headline)
            Text("Un fichier .keyforge, ou une sauvegarde texte de KeyForge 1, à ouvrir ou à coller.")
                .font(.subheadline)
                .foregroundStyle(Color.textSecondary)
            AdaptiveRow {
                Button {
                    isPicking = true
                } label: {
                    Label("Choisir un fichier", systemImage: "folder").wideLabel()
                }
                Button {
                    guard let text = UIPasteboard.general.string else {
                        return problem = "Le presse-papiers ne contient pas de texte."
                    }
                    take("Texte collé") {
                        let file = try WorkFolder.make().appendingPathComponent("collé.txt")
                        try Data(text.utf8).write(to: file, options: .completeFileProtection)
                        return file
                    }
                } label: {
                    Label("Coller le texte", systemImage: "doc.on.clipboard").wideLabel()
                }
            }
            .buttonStyle(.bordered)
            .tint(.ember)

            if let info {
                VStack(alignment: .leading, spacing: 4) {
                    Label(info.format == .keyForge ? "Sauvegarde KeyForge" : "Sauvegarde de KeyForge 1", systemImage: "checkmark.seal.fill")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Color.success)
                    Text("\(fileName) · \(Int64(clamping: info.size).formatted(.byteCount(style: .file)))")
                        .font(.caption)
                        .foregroundStyle(Color.textSecondary)
                }
                .accessibilityElement(children: .combine)
            }

            PhraseField(phrase: $phrase, reveals: $reveals)

            if let problem { ErrorLine(message: problem) }
            if isHeavy {
                Button { open(acceptingCost: true) } label: { Text("Ouvrir quand même").barLabel() }
                    .buttonStyle(.bordered)
                    .tint(.ember)
            }

            Button {
                open(acceptingCost: false)
            } label: {
                Label("Ouvrir et voir le contenu", systemImage: "lock.open.fill")
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(EmberButtonStyle())
            .disabled(info == nil || phrase.isEmpty)
        }
        .forgeCard()
        .animation(.snappy, value: info)
    }

    /// Garde une copie du fichier et lit son en-tête, hors du fil principal.
    private func take(_ name: String, _ copy: @escaping @Sendable () throws -> URL) {
        (problem, info, isHeavy) = (nil, nil, false)
        WorkFolder.remove(file)
        file = nil
        Task {
            do {
                let (copy, read) = try await Task.detached {
                    let file = try copy()
                    do {
                        return (file, try inspectBackup(file: file))
                    } catch {
                        WorkFolder.remove(file)
                        throw error
                    }
                }.value
                (file, info, fileName) = (copy, read, name)
            } catch {
                problem = error.localizedDescription
                Haptics.warning()
            }
        }
    }

    private func open(acceptingCost: Bool) {
        guard let file else { return }
        (problem, isHeavy) = (nil, false)
        phase = .opening
        let phrase = phrase, strategy = strategy, limit = acceptingCost ? info?.cost : nil
        Task {
            do {
                try await vault.prepareToRestore()
                let (opened, changes) = try await vault.keepingOpen {
                    try await vault.read { session in
                        let opened = try session.openBackup(file: file, phrase: phrase, limit: limit)
                        return (opened, try session.previewRestore(backup: opened, strategy: strategy))
                    }
                }
                // L'écran s'est fermé pendant l'ouverture : la sauvegarde ne reste pas en mémoire.
                guard !presence.isGone else { return opened.close() }
                (backup, self.changes, phase) = (opened, changes, .preview)
                Haptics.success()
            } catch {
                // Un refus à cause du calcul demandé peut se lever ; les autres, non.
                isHeavy = (error as? KeyForgeError)?.code == .refused && !acceptingCost && isCostly
                problem = error.localizedDescription
                phase = .form
                Haptics.warning()
            }
        }
    }

    private var isCostly: Bool { info?.isCostly ?? false }

    // MARK: Aperçu

    private func preview(_ backup: OpenedBackup) -> some View {
        let content = backup.preview()
        return VStack(alignment: .leading, spacing: 16) {
            Label("Sauvegarde du \(content.createdAt.formatted(date: .long, time: .shortened))", systemImage: "shippingbox.fill")
                .font(.headline)
            VStack(alignment: .leading, spacing: 6) {
                count(content.items, "entrée", "entrées", "key.fill")
                count(content.files, "fichier joint", "fichiers joints", "doc.fill")
                count(content.identities, "identité", "identités", "person.text.rectangle.fill")
                count(content.contacts, "contact", "contacts", "person.2.fill")
                count(content.projects, "projet", "projets", "curlybraces")
            }

            Divider().overlay(Color.line)
            Picker("Comment restaurer", selection: $strategy) {
                Text("Réunir").tag(RestoreStrategy.merge)
                Text("Copier").tag(RestoreStrategy.copies)
                Text("Remplacer").tag(RestoreStrategy.replace)
            }
            .pickerStyle(.segmented)
            Text(explanation).font(.footnote).foregroundStyle(Color.textSecondary)

            if let changes {
                VStack(alignment: .leading, spacing: 6) {
                    count(changes.summary.created, "élément ajouté", "éléments ajoutés", "plus.circle.fill")
                    count(changes.summary.replaced, "élément remplacé", "éléments remplacés", "arrow.triangle.2.circlepath")
                    count(changes.summary.unchanged, "élément déjà en place", "éléments déjà en place", "checkmark.circle.fill")
                    count(changes.summary.conflicts, "contradiction réglée", "contradictions réglées", "arrow.triangle.branch")
                    count(UInt64(changes.missing.count), "renvoi vers un élément absent", "renvois vers des éléments absents", "questionmark.circle.fill")
                    if changes.settings {
                        Label("Les réglages de confidentialité de la sauvegarde remplacent les vôtres", systemImage: "gearshape.fill")
                    }
                    if !changes.deleted.isEmpty {
                        Label("\(counted(changes.deleted.count, "élément effacé", "éléments effacés")) de ce coffre", systemImage: "trash.fill")
                            .foregroundStyle(Color.danger)
                    }
                }
                .font(.subheadline)
            } else {
                ProgressView().frame(maxWidth: .infinity)
            }

            if let problem { ErrorLine(message: problem) }

            Button {
                if strategy == .replace { isConfirming = true } else { restore(backup) }
            } label: {
                Label("Restaurer", systemImage: "arrow.down.doc.fill").frame(maxWidth: .infinity)
            }
            .buttonStyle(EmberButtonStyle())
            .disabled(changes == nil)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .onChange(of: strategy) { _, strategy in weigh(backup, strategy) }
        .confirmationDialog("Remplacer le contenu du coffre\u{202F}?", isPresented: $isConfirming, titleVisibility: .visible) {
            Button("Remplacer", role: .destructive) { restore(backup) }
        } message: {
            // L'effacement voyage comme les autres.
            Text("Ce coffre revient à l'état de la sauvegarde. Ce qu'elle ne contient pas est effacé"
                + (vault.status?.sync.mode == .on ? ", ici et sur vos autres appareils synchronisés." : "."))
        }
    }

    private var explanation: String {
        switch strategy {
        case .merge: "La version la plus récente de chaque entrée gagne, l'autre va dans son historique. Rien n'est effacé."
        case .copies: "Tout est ajouté à côté de ce que vous avez déjà, même en double."
        case .replace: "Le coffre revient à l'état de la sauvegarde\u{202F}; ce qu'elle ne contient pas est effacé."
        }
    }

    @ViewBuilder
    private func count(_ value: UInt64, _ one: String, _ many: String, _ symbol: String) -> some View {
        if value > 0 { Label(counted(Int(clamping: value), one, many), systemImage: symbol).font(.subheadline) }
    }

    private func weigh(_ backup: OpenedBackup, _ strategy: RestoreStrategy) {
        (changes, problem) = (nil, nil)
        Task {
            do {
                let found = try await vault.read { try $0.previewRestore(backup: backup, strategy: strategy) }
                // Un autre choix a pu être fait entre-temps.
                if strategy == self.strategy { changes = found }
            } catch {
                problem = error.localizedDescription
            }
        }
    }

    private func restore(_ backup: OpenedBackup) {
        guard let changes else { return }
        problem = nil
        Task {
            if strategy == .replace {
                guard await vault.authorize(.delete, reason: "Remplacez le contenu du coffre") else { return }
            }
            phase = .restoring
            do {
                let report = try await vault.keepingOpen {
                    try await vault.restore(backup, strategy, changesSettings: changes.settings)
                }
                backup.close()
                self.backup = nil
                phrase = ""
                phase = .done(report)
                Haptics.success()
            } catch VaultStoreError.authenticationRefused {
                phase = .preview
            } catch {
                problem = error.localizedDescription
                phase = vault.isOpen ? .preview : .form
                Haptics.warning()
            }
        }
    }

    private func result(_ report: RestoreReport) -> some View {
        let summary = report.changes.summary
        let count = summary.created + summary.replaced
        return VStack(spacing: 14) {
            AnimatedCheck(checked: true, size: 64)
                .padding(.top, 6)
            Text(count == 0
                ? "Tout était déjà en place"
                : counted(Int(clamping: count), "élément restauré", "éléments restaurés"))
                .font(.title3.weight(.bold))
            Text(report.verified
                ? "Tout a été relu et correspond à la sauvegarde."
                : "La relecture n'a pas tout retrouvé. Gardez la sauvegarde, et restaurez-la de nouveau.")
                .font(.subheadline)
                .multilineTextAlignment(.center)
                .foregroundStyle(report.verified ? Color.textSecondary : Color.warning)
        }
        .frame(maxWidth: .infinity)
        .forgeCard()
    }
}

// MARK: - Éléments

/// Un champ de phrase secrète, masquée ou visible.
struct PhraseField: View {
    @Binding var phrase: SecretString
    @Binding var reveals: Bool
    private let placeholder = "Phrase de la sauvegarde"

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "key.fill")
                .foregroundStyle(Color.ember)
                .accessibilityHidden(true)
            Group {
                if reveals {
                    TextField(placeholder, text: $phrase.value, prompt: .hint(placeholder))
                        .font(.body.monospaced())
                } else {
                    SecureField(placeholder, text: $phrase.value, prompt: .hint(placeholder))
                }
            }
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            Button {
                withAnimation(.snappy) { reveals.toggle() }
            } label: {
                Image(systemName: reveals ? "eye.slash.fill" : "eye.fill")
                    .contentTransition(.symbolEffect(.replace))
                    .foregroundStyle(Color.textSecondary)
                    .tapTarget()
            }
            .accessibilityLabel(reveals ? "Masquer la phrase" : "Afficher la phrase")
        }
        .padding(14)
        .background(Color.well, in: RoundedRectangle(cornerRadius: 14))
        .overlay(
            RoundedRectangle(cornerRadius: 14)
                .strokeBorder(phrase.isEmpty ? Color.line : Color.ember.opacity(0.5), lineWidth: 1)
        )
    }
}
